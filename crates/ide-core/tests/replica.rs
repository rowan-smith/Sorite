//! Editor replica sync (Phase 2.5): incremental UTF-16 updates against a
//! base revision, the change feed for backend edits, atomic validation and
//! convergence of a replica with the authoritative document.

use std::fs;
use std::path::PathBuf;

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::replica::{
    FeedEntry, MAX_FEED_ENTRIES, ReplicaChange, ReplicaError, ReplicaLimits, ReplicaUpdate,
    SyncOutcome,
};
use ide_core::text::{EditGroupHint, Revision};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture(files: &[(&str, &[u8])]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    for (name, bytes) in files {
        fs::write(root.join(name), bytes).unwrap();
    }
    Fixture {
        config: base.join("config"),
        root,
        _dir: dir,
    }
}

fn open(f: &Fixture, name: &str) -> (Ide, DocumentId) {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    let id = ide.open_file(&f.root.join(name)).unwrap();
    (ide, id)
}

fn change(from: usize, to: usize, insert: &str) -> ReplicaChange {
    ReplicaChange {
        from_utf16: from,
        to_utf16: to,
        insert: insert.into(),
    }
}

fn update(changes: Vec<ReplicaChange>, hint: EditGroupHint) -> ReplicaUpdate {
    ReplicaUpdate {
        changes,
        hint,
        seal_before: false,
        selection: None,
    }
}

fn typed(at: usize, ch: &str) -> ReplicaUpdate {
    let mut u = update(vec![change(at, at, ch)], EditGroupHint::Typing);
    let end = at + ch.encode_utf16().count();
    u.selection = Some((end, end));
    u
}

fn sync(ide: &mut Ide, id: DocumentId, base: Revision, updates: Vec<ReplicaUpdate>) -> SyncOutcome {
    ide.sync_replica(id, base, updates, ReplicaLimits::default())
        .unwrap()
}

fn text(ide: &Ide, id: DocumentId) -> String {
    ide.document(id).unwrap().text.text()
}

fn revision(ide: &Ide, id: DocumentId) -> Revision {
    ide.document(id).unwrap().revision()
}

/// Apply feed entries to a UTF-16 replica, as the WebView does.
fn apply_feed(replica: &mut Vec<u16>, entries: &[FeedEntry]) {
    for e in entries {
        let insert: Vec<u16> = e.insert.encode_utf16().collect();
        replica.splice(e.from_utf16..e.to_utf16, insert);
    }
}

#[test]
fn typing_applies_at_base_and_undoes_as_one_word() {
    let f = fixture(&[("a.txt", b"x\n")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    let out = sync(
        &mut ide,
        id,
        base,
        vec![typed(0, "a"), typed(1, "b"), typed(2, "c")],
    );
    let SyncOutcome::Applied(state) = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(text(&ide, id), "abcx\n");
    assert_eq!(
        state.revision,
        Revision(base.0 + 3),
        "one revision per primitive"
    );
    assert_eq!(state.len_utf16, 5);
    assert_eq!(state.selection, (3, 3));
    assert!(state.dirty);
    ide.undo(id);
    assert_eq!(text(&ide, id), "x\n", "typing merged into one undo step");
}

#[test]
fn seal_before_starts_a_new_undo_step() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    let mut second = typed(1, "b");
    second.seal_before = true;
    sync(&mut ide, id, base, vec![typed(0, "a"), second]);
    ide.undo(id);
    assert_eq!(text(&ide, id), "a");
}

#[test]
fn multi_change_update_uses_pre_update_coordinates() {
    let f = fixture(&[("a.txt", b"one two three")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    // Replace "one" and "three" in one transaction, CodeMirror order.
    let u = update(
        vec![change(0, 3, "1"), change(8, 13, "3")],
        EditGroupHint::Standalone,
    );
    sync(&mut ide, id, base, vec![u]);
    assert_eq!(text(&ide, id), "1 two 3");
    ide.undo(id);
    assert_eq!(text(&ide, id), "one two three", "one undo step");
}

#[test]
fn stale_base_answers_behind_with_backend_changes() {
    let f = fixture(&[("a.txt", b"hello")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    sync(&mut ide, id, base, vec![typed(5, "!")]);
    let confirmed = revision(&ide, id);
    let mut replica: Vec<u16> = "hello!".encode_utf16().collect();
    // Backend-originated edit: undo.
    ide.undo(id);
    let out = sync(&mut ide, id, confirmed, vec![typed(6, "?")]);
    let SyncOutcome::Behind { changes, state } = out else {
        panic!("expected behind, got {out:?}");
    };
    assert_eq!(text(&ide, id), "hello", "nothing applied from a stale base");
    apply_feed(&mut replica, &changes);
    assert_eq!(String::from_utf16(&replica).unwrap(), "hello");
    assert_eq!(state.revision, revision(&ide, id));
    assert_eq!(changes.last().unwrap().revision, state.revision);
}

#[test]
fn future_base_is_refused() {
    let f = fixture(&[("a.txt", b"a")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = Revision(revision(&ide, id).0 + 10);
    assert_eq!(
        ide.sync_replica(id, base, vec![typed(0, "x")], ReplicaLimits::default()),
        Err(ReplicaError::FutureRevision(base.0))
    );
}

#[test]
fn invalid_updates_change_nothing() {
    let f = fixture(&[("a.txt", "a\u{1F600}b".as_bytes())]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    // Coordinates are those after the first update has typed "z":
    // "za" + U+1F600 (units 2..4) + "b", length 5.
    let cases = vec![
        ("inside surrogate pair", vec![change(3, 3, "x")]),
        ("past the end", vec![change(5, 6, "")]),
        ("reversed", vec![change(3, 1, "")]),
        ("overlap", vec![change(0, 2, "x"), change(1, 3, "y")]),
        ("out of order", vec![change(3, 3, "x"), change(0, 0, "y")]),
    ];
    for (name, changes) in cases {
        // A valid first update must not be applied either.
        let updates = vec![typed(0, "z"), update(changes, EditGroupHint::Standalone)];
        let err = ide
            .sync_replica(id, base, updates, ReplicaLimits::default())
            .unwrap_err();
        assert!(
            matches!(err, ReplicaError::Invalid { update: 1, .. }),
            "{name}: {err:?}"
        );
        assert_eq!(text(&ide, id), "a\u{1F600}b", "{name}");
        assert_eq!(revision(&ide, id), base, "{name}");
    }
    let mut bad_selection = typed(0, "z");
    bad_selection.selection = Some((3, 3)); // inside the pair after "z"
    assert!(
        ide.sync_replica(id, base, vec![bad_selection], ReplicaLimits::default())
            .is_err()
    );
    assert_eq!(revision(&ide, id), base);
}

#[test]
fn oversized_requests_are_refused_whole() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    let limits = ReplicaLimits {
        max_updates: 2,
        max_changes: 2,
        max_insert_bytes: 4,
    };
    let three = vec![typed(0, "a"), typed(1, "b"), typed(2, "c")];
    assert_eq!(
        ide.sync_replica(id, base, three, limits),
        Err(ReplicaError::TooLarge("updates"))
    );
    let big = vec![update(
        vec![change(0, 0, "hello")],
        EditGroupHint::Standalone,
    )];
    assert_eq!(
        ide.sync_replica(id, base, big, limits),
        Err(ReplicaError::TooLarge("inserted text"))
    );
    assert_eq!(text(&ide, id), "");
}

#[test]
fn feed_overflow_asks_for_a_snapshot() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    let mut rev = base;
    for at in 0..(MAX_FEED_ENTRIES + 10) {
        let out = sync(&mut ide, id, rev, vec![typed(at, "x")]);
        let SyncOutcome::Applied(state) = out else {
            panic!()
        };
        rev = state.revision;
    }
    assert!(ide.replica_changes_since(id, base).is_none());
    let out = sync(&mut ide, id, base, vec![]);
    assert!(matches!(out, SyncOutcome::Resync(_)), "{out:?}");
    let (snapshot, state) = ide.replica_snapshot(id).unwrap();
    assert_eq!(snapshot.len(), MAX_FEED_ENTRIES + 10);
    assert_eq!(state.revision, rev);
    // Recent history is still served.
    assert_eq!(
        ide.replica_changes_since(id, Revision(rev.0 - 5))
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn reload_reaches_the_replica_as_one_change() {
    let f = fixture(&[("a.txt", b"old\n")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    fs::write(f.root.join("a.txt"), "new text\n").unwrap();
    ide.reload(id).unwrap();
    let changes = ide.replica_changes_since(id, base).unwrap();
    let mut replica: Vec<u16> = "old\n".encode_utf16().collect();
    apply_feed(&mut replica, &changes);
    assert_eq!(String::from_utf16(&replica).unwrap(), "new text\n");
}

#[test]
fn line_endings_bom_and_lone_cr_survive_a_replica_save() {
    let f = fixture(&[("a.txt", b"\xEF\xBB\xBFone\r\ntwo\rthree\r\n")]);
    let (mut ide, id) = open(&f, "a.txt");
    let (snapshot, state) = ide.replica_snapshot(id).unwrap();
    // The replica sees LF line breaks and keeps the lone CR as a character.
    assert_eq!(snapshot, "one\ntwo\rthree\n");
    sync(
        &mut ide,
        id,
        state.revision,
        vec![update(vec![change(4, 4, "2\n")], EditGroupHint::Standalone)],
    );
    ide.save(id).unwrap();
    assert_eq!(
        fs::read(f.root.join("a.txt")).unwrap(),
        b"\xEF\xBB\xBFone\r\n2\r\ntwo\rthree\r\n"
    );
    assert!(!ide.replica_state(id).unwrap().dirty);
}

#[test]
fn selection_only_update_sets_the_selection_of_record() {
    let f = fixture(&[("a.txt", "ab\u{e9}".as_bytes())]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    let mut u = update(vec![], EditGroupHint::Standalone);
    u.selection = Some((1, 3));
    let out = sync(&mut ide, id, base, vec![u]);
    assert!(matches!(out, SyncOutcome::Applied(_)));
    assert_eq!(ide.selected_text(id).as_deref(), Some("b\u{e9}"));
    assert_eq!(revision(&ide, id), base, "selection changes no revision");
}

/// Deterministic xorshift so failures reproduce.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "a",
    "\u{1F600}",
    "e\u{301}",
    "\n",
    "\r",
    "\u{5d0}",
    "xy",
    "",
];

/// A random valid update for UTF-16 text: one or two ascending changes on
/// scalar boundaries.
fn random_update(rng: &mut Rng, text: &str) -> (ReplicaUpdate, String) {
    let boundaries: Vec<usize> = {
        let mut b: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| text[..i].encode_utf16().count())
            .collect();
        b.push(text.encode_utf16().count());
        b
    };
    let from_index = rng.below(boundaries.len());
    // Delete up to three scalars.
    let to_index = (from_index + rng.below(4)).min(boundaries.len() - 1);
    let (from, to) = (boundaries[from_index], boundaries[to_index]);
    let mut changes = vec![change(from, to, PIECES[rng.below(PIECES.len())])];
    if rng.below(3) == 0
        && let Some(&at) = boundaries.get(to_index + 1)
    {
        changes.push(change(at, at, PIECES[rng.below(PIECES.len())]));
    }
    let mut units: Vec<u16> = text.encode_utf16().collect();
    for c in changes.iter().rev() {
        units.splice(c.from_utf16..c.to_utf16, c.insert.encode_utf16());
    }
    let hint = if rng.below(2) == 0 {
        EditGroupHint::Typing
    } else {
        EditGroupHint::Standalone
    };
    (update(changes, hint), String::from_utf16(&units).unwrap())
}

/// Model-based check: a replica that sends updates, and on `Behind`
/// applies the feed and drops its unsent work (the WebView rebases it;
/// that part is covered by the frontend tests), always ends equal to the
/// authoritative text, including after backend undo and redo.
#[test]
fn replica_converges_with_backend_undo_and_redo() {
    for seed in 1..=40u64 {
        let f = fixture(&[("a.txt", "start\n".as_bytes())]);
        let (mut ide, id) = open(&f, "a.txt");
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (mut replica, state) = ide.replica_snapshot(id).unwrap();
        let mut confirmed = state.revision;
        for step in 0..150 {
            match rng.below(6) {
                0 => ide.undo(id),
                1 => ide.redo(id),
                _ => {
                    let (u, next) = random_update(&mut rng, &replica);
                    match sync(&mut ide, id, confirmed, vec![u]) {
                        SyncOutcome::Applied(state) => {
                            replica = next;
                            confirmed = state.revision;
                        }
                        SyncOutcome::Behind { changes, state } => {
                            let mut units: Vec<u16> = replica.encode_utf16().collect();
                            apply_feed(&mut units, &changes);
                            replica = String::from_utf16(&units).unwrap();
                            confirmed = state.revision;
                        }
                        SyncOutcome::Resync(_) => {
                            let (t, s) = ide.replica_snapshot(id).unwrap();
                            replica = t;
                            confirmed = s.revision;
                        }
                    }
                }
            }
            // Catch up as the WebView does after a documentChanged event.
            if let Some(changes) = ide.replica_changes_since(id, confirmed) {
                let mut units: Vec<u16> = replica.encode_utf16().collect();
                apply_feed(&mut units, &changes);
                replica = String::from_utf16(&units).unwrap();
                confirmed = revision(&ide, id);
            }
            assert_eq!(replica, text(&ide, id), "seed {seed} step {step}");
            assert_eq!(
                replica.encode_utf16().count(),
                ide.replica_state(id).unwrap().len_utf16
            );
        }
    }
}
