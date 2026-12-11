//! Editor replica sync (Phase 2.5): incremental UTF-16 updates against a
//! base revision, the change feed for backend edits, atomic validation and
//! convergence of a replica with the authoritative document.

use std::fs;
use std::path::PathBuf;

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::replica::{
    FeedEntry, HistoryOutcome, MAX_FEED_ENTRIES, MAX_TOTAL_FEED_BYTES, ReplicaChange, ReplicaError,
    ReplicaLimits, ReplicaUpdate, SyncOutcome, TxnStatus, utf16_digest,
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
        secondary: None,
    }
}

fn typed(at: usize, ch: &str) -> ReplicaUpdate {
    let mut u = update(vec![change(at, at, ch)], EditGroupHint::Typing);
    let end = at + ch.encode_utf16().count();
    u.selection = Some((end, end));
    u
}

fn sync(ide: &mut Ide, id: DocumentId, base: Revision, updates: Vec<ReplicaUpdate>) -> SyncOutcome {
    ide.sync_replica(id, base, None, updates, ReplicaLimits::default())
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
        ide.sync_replica(
            id,
            base,
            None,
            vec![typed(0, "x")],
            ReplicaLimits::default()
        ),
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
            .sync_replica(id, base, None, updates, ReplicaLimits::default())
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
        ide.sync_replica(
            id,
            base,
            None,
            vec![bad_selection],
            ReplicaLimits::default()
        )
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
        ide.sync_replica(id, base, None, three, limits),
        Err(ReplicaError::TooLarge("updates"))
    );
    let big = vec![update(
        vec![change(0, 0, "hello")],
        EditGroupHint::Standalone,
    )];
    assert_eq!(
        ide.sync_replica(id, base, None, big, limits),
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
                        SyncOutcome::Duplicate { .. } => unreachable!("no transaction ids here"),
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

// ---- 004A: transaction identity, lost replies, journals, budgets ----

fn sync_txn(
    ide: &mut Ide,
    id: DocumentId,
    base: Revision,
    txn: &str,
    updates: Vec<ReplicaUpdate>,
) -> Result<SyncOutcome, ReplicaError> {
    ide.sync_replica(id, base, Some(txn), updates, ReplicaLimits::default())
}

#[test]
fn repeated_transaction_after_a_lost_reply_is_not_applied_twice() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    let first = sync_txn(
        &mut ide,
        id,
        base,
        "c1:1",
        vec![typed(0, "a"), typed(1, "b")],
    )
    .unwrap();
    let SyncOutcome::Applied(state) = first else {
        panic!("applied: {first:?}")
    };
    // The reply is lost; the client sends the same request again.
    let again = sync_txn(
        &mut ide,
        id,
        base,
        "c1:1",
        vec![typed(0, "a"), typed(1, "b")],
    )
    .unwrap();
    assert_eq!(
        again,
        SyncOutcome::Duplicate {
            applied: state.revision,
            changes: Some(vec![]),
            state: state.clone(),
        }
    );
    assert_eq!(text(&ide, id), "ab", "applied once");

    // A backend edit after the lost reply comes back as changes after it.
    ide.undo(id);
    let late = sync_txn(
        &mut ide,
        id,
        base,
        "c1:1",
        vec![typed(0, "a"), typed(1, "b")],
    )
    .unwrap();
    let SyncOutcome::Duplicate {
        applied,
        changes: Some(after),
        state,
    } = late
    else {
        panic!("duplicate with changes: {late:?}")
    };
    assert_eq!(applied, Revision(base.0 + 2));
    let mut replica: Vec<u16> = "ab".encode_utf16().collect();
    apply_feed(&mut replica, &after);
    assert_eq!(String::from_utf16(&replica).unwrap(), text(&ide, id));
    assert_eq!(state.revision, revision(&ide, id));
}

#[test]
fn repeated_undo_transaction_undoes_once() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    sync(&mut ide, id, base, vec![typed(0, "one")]);
    let mut seal = typed(3, " two");
    seal.seal_before = true;
    let mid = revision(&ide, id);
    sync(&mut ide, id, mid, vec![seal]);
    let at = revision(&ide, id);
    let done = ide.replica_history(id, at, Some("c1:u1"), false).unwrap();
    assert!(
        matches!(
            done,
            HistoryOutcome::Done {
                changes: Some(_),
                ..
            }
        ),
        "{done:?}"
    );
    assert_eq!(text(&ide, id), "one");
    // Lost reply: the same undo again from the same base.
    let again = ide.replica_history(id, at, Some("c1:u1"), false).unwrap();
    let HistoryOutcome::Done {
        changes: Some(changes),
        ..
    } = again
    else {
        panic!("done: {again:?}")
    };
    assert_eq!(text(&ide, id), "one", "not undone twice");
    let mut replica: Vec<u16> = "one two".encode_utf16().collect();
    apply_feed(&mut replica, &changes);
    assert_eq!(String::from_utf16(&replica).unwrap(), "one");
    // An undo from a stale base does nothing and returns the changes.
    let stale = ide.replica_history(id, mid, Some("c1:u2"), false).unwrap();
    assert!(matches!(stale, HistoryOutcome::Behind { .. }), "{stale:?}");
    assert_eq!(text(&ide, id), "one");
}

#[test]
fn probing_an_unknown_transaction_abandons_it() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    sync_txn(&mut ide, id, base, "c1:1", vec![typed(0, "a")]).unwrap();
    assert_eq!(
        ide.replica_txn_probe(id, "c1:1").unwrap(),
        TxnStatus::Applied(Revision(base.0 + 1))
    );
    // Reload while c1:2 was in flight and had not reached the core.
    assert_eq!(
        ide.replica_txn_probe(id, "c1:2").unwrap(),
        TxnStatus::Unknown
    );
    let now = revision(&ide, id);
    assert_eq!(
        sync_txn(&mut ide, id, now, "c1:2", vec![typed(1, "b")]),
        Err(ReplicaError::Abandoned),
        "a late copy is refused"
    );
    assert_eq!(text(&ide, id), "a");
    assert_eq!(
        ide.replica_txn_status(id, "c1:2").unwrap(),
        TxnStatus::Abandoned
    );
}

#[test]
fn malformed_transaction_ids_are_refused() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    let base = revision(&ide, id);
    for bad in ["", "has space", "ü", &"x".repeat(65)] {
        assert_eq!(
            sync_txn(&mut ide, id, base, bad, vec![typed(0, "a")]),
            Err(ReplicaError::InvalidTxn),
            "{bad:?}"
        );
    }
    assert_eq!(text(&ide, id), "");
}

#[test]
fn transaction_records_are_bounded() {
    let f = fixture(&[("a.txt", b"")]);
    let (mut ide, id) = open(&f, "a.txt");
    for i in 0..200 {
        let base = revision(&ide, id);
        sync_txn(&mut ide, id, base, &format!("c:{i}"), vec![typed(i, "x")]).unwrap();
    }
    assert_eq!(
        ide.replica_txn_status(id, "c:0").unwrap(),
        TxnStatus::Unknown
    );
    assert!(matches!(
        ide.replica_txn_status(id, "c:199").unwrap(),
        TxnStatus::Applied(_)
    ));
}

fn reference_digest(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for unit in text.encode_utf16() {
        hash ^= u64::from(unit);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[test]
fn digest_covers_content_not_only_length() {
    let f = fixture(&[("a.txt", "ab\u{1F600}\r\n".as_bytes())]);
    let (ide, id) = open(&f, "a.txt");
    let (rev, digest) = ide.replica_digest(id).unwrap();
    assert_eq!(rev, revision(&ide, id));
    assert_eq!(digest, reference_digest(&text(&ide, id)));
    // Same length, different content: different digest.
    assert_ne!(
        utf16_digest(&ide_core::text::Rope::from_str("ba")),
        utf16_digest(&ide_core::text::Rope::from_str("ab"))
    );
    // Known value, also asserted by the client's test.
    assert_eq!(reference_digest("a\u{1F600}"), 0x74ce_b516_f0f7_6d59);
}

#[test]
fn change_feeds_share_a_global_memory_budget() {
    let names: Vec<String> = (0..8).map(|i| format!("f{i}.txt")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    let f = fixture(&files);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    let chunk = "y".repeat(512 * 1024);
    let mut opened = Vec::new();
    for name in &names {
        let id = ide.open_file(&f.root.join(name)).unwrap();
        opened.push((id, revision(&ide, id)));
        for _ in 0..6 {
            let base = revision(&ide, id);
            let len = text(&ide, id).len();
            sync(
                &mut ide,
                id,
                base,
                vec![update(
                    vec![change(len, len, &chunk)],
                    EditGroupHint::Standalone,
                )],
            );
        }
    }
    let total = ide.replica_feed_bytes();
    assert!(
        total <= MAX_TOTAL_FEED_BYTES,
        "{total} > {MAX_TOTAL_FEED_BYTES}"
    );
    // A replica at the opening revision either gets every change since
    // (and converges) or must resync; trimmed feeds never hand out a
    // partial history.
    let mut resyncs = 0;
    for (id, base0) in opened {
        match sync(&mut ide, id, base0, vec![]) {
            SyncOutcome::Resync(_) => resyncs += 1,
            SyncOutcome::Behind { changes, .. } => {
                let mut replica: Vec<u16> = Vec::new();
                apply_feed(&mut replica, &changes);
                assert!(
                    replica.len() == text(&ide, id).len(),
                    "partial history for {id:?}"
                );
            }
            other => panic!("unexpected {}", matches!(other, SyncOutcome::Applied(_))),
        }
    }
    assert!(resyncs > 0, "the budget trimmed some feed");
}

#[test]
fn background_open_reports_progress() {
    let f = fixture(&[("a.txt", b"hello")]);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    let path = f.root.join("a.txt");
    ide.open_file_async(&path).unwrap();
    assert!(ide.is_opening(&path));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while ide.is_opening(&path) {
        assert!(std::time::Instant::now() < deadline, "open did not finish");
        ide.poll(std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(ide.documents().any(|d| d.text.text() == "hello"));
    let missing = f.root.join("missing.txt");
    ide.open_file_async(&missing).unwrap();
    while ide.is_opening(&missing) {
        assert!(
            std::time::Instant::now() < deadline,
            "failed open did not finish"
        );
        ide.poll(std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A keystroke at every caret (CodeMirror's order: ascending, pre-update
/// coordinates), with the carets after it.
fn typed_at(carets: &[usize], ch: &str) -> (ReplicaUpdate, Vec<usize>) {
    let n = ch.encode_utf16().count();
    let changes = carets.iter().map(|&c| change(c, c, ch)).collect();
    let after: Vec<usize> = carets
        .iter()
        .enumerate()
        .map(|(i, &c)| c + n * (i + 1))
        .collect();
    let mut u = update(changes, EditGroupHint::Typing);
    u.selection = Some((after[0], after[0]));
    u.secondary = Some(after[1..].iter().map(|&c| (c, c)).collect());
    (u, after)
}

#[test]
fn multi_cursor_typing_is_one_undo_step_and_restores_every_caret() {
    let f = fixture(&[("m.txt", "a😀\nb\nc\n".as_bytes())]);
    let (mut ide, id) = open(&f, "m.txt");
    // Carets after "a😀", "b" and "c" (UTF-16: the emoji is two units).
    let mut carets = vec![3, 5, 7];
    let first = carets.clone();
    // Place the carets first (a selection-only update).
    let mut place = update(vec![], EditGroupHint::Standalone);
    place.selection = Some((3, 3));
    place.secondary = Some(vec![(5, 5), (7, 7)]);
    let base = revision(&ide, id);
    sync(&mut ide, id, base, vec![place]);
    for ch in ["x", "y", "é"] {
        let (u, after) = typed_at(&carets, ch);
        let base = revision(&ide, id);
        let SyncOutcome::Applied(state) = sync(&mut ide, id, base, vec![u]) else {
            panic!("applied")
        };
        assert_eq!(state.secondary.len(), 2);
        carets = after;
    }
    assert_eq!(text(&ide, id), "a😀xyé\nbxyé\ncxyé\n");
    let base = revision(&ide, id);
    let HistoryOutcome::Done { state, .. } = ide.replica_history(id, base, None, false).unwrap()
    else {
        panic!("undo done")
    };
    assert_eq!(
        text(&ide, id),
        "a😀\nb\nc\n",
        "one undo step for the word at every caret"
    );
    assert_eq!(state.selection, (first[0], first[0]));
    assert_eq!(
        state.secondary,
        vec![(5, 5), (7, 7)],
        "every caret restored"
    );
    let base = revision(&ide, id);
    let HistoryOutcome::Done { state, .. } = ide.replica_history(id, base, None, true).unwrap()
    else {
        panic!("redo done")
    };
    assert_eq!(text(&ide, id), "a😀xyé\nbxyé\ncxyé\n");
    assert_eq!(state.secondary, vec![(11, 11), (16, 16)]);
}

#[test]
fn core_edits_clear_secondary_selections_and_bad_ranges_are_refused() {
    let f = fixture(&[("m.txt", b"ab\ncd\n")]);
    let (mut ide, id) = open(&f, "m.txt");
    let mut place = update(vec![], EditGroupHint::Standalone);
    place.selection = Some((2, 2));
    place.secondary = Some(vec![(5, 5)]);
    let (u, _) = typed_at(&[2, 5], "!");
    let base = revision(&ide, id);
    sync(&mut ide, id, base, vec![place]);
    let base = revision(&ide, id);
    sync(&mut ide, id, base, vec![u]);
    assert_eq!(ide.replica_state(id).unwrap().secondary.len(), 1);
    // An undo outside the replica path, then an ordinary core edit.
    ide.undo(id);
    assert_eq!(
        ide.replica_state(id).unwrap().secondary,
        vec![(5, 5)],
        "undo restores them"
    );
    ide.redo(id);
    let base = revision(&ide, id);
    sync(&mut ide, id, base, vec![typed(0, "z")]);
    assert!(
        ide.replica_state(id).unwrap().secondary.is_empty(),
        "a single-selection edit leaves one selection"
    );
    let mut bad = update(vec![], EditGroupHint::Standalone);
    bad.selection = Some((0, 0));
    bad.secondary = Some(vec![(99, 99)]);
    let base = revision(&ide, id);
    let err = ide
        .sync_replica(id, base, None, vec![bad], ReplicaLimits::default())
        .unwrap_err();
    assert!(matches!(err, ReplicaError::Invalid { .. }), "{err:?}");
    let mut many = update(vec![], EditGroupHint::Standalone);
    many.selection = Some((0, 0));
    many.secondary = Some(vec![(0, 0); ide_core::text::MAX_SELECTION_RANGES]);
    let base = revision(&ide, id);
    let err = ide
        .sync_replica(id, base, None, vec![many], ReplicaLimits::default())
        .unwrap_err();
    assert!(matches!(err, ReplicaError::Invalid { .. }), "{err:?}");
}

#[test]
fn the_core_edit_command_applies_typing_rules_at_every_caret() {
    use ide_core::text::{EditCommand, Movement, Selection, SelectionSet};
    let f = fixture(&[("m.rs", b"f\ng\nh\n")]);
    let (mut ide, id) = open(&f, "m.rs");
    let carets = |ide: &Ide| {
        let state = ide.replica_state(id).unwrap();
        (state.selection, state.secondary)
    };
    ide.set_selections(
        id,
        SelectionSet::new(
            Selection::caret(3),
            vec![
                Selection::caret(1),
                Selection::caret(5),
                Selection::caret(5),
            ],
        ),
    );
    assert_eq!(
        carets(&ide),
        ((3, 3), vec![(1, 1), (5, 5)]),
        "duplicates merge; the primary keeps its place"
    );
    ide.edit(id, EditCommand::Type("(".into()));
    ide.edit(id, EditCommand::Type("x".into()));
    assert_eq!(text(&ide, id), "f(x)\ng(x)\nh(x)\n");
    assert_eq!(carets(&ide), ((8, 8), vec![(3, 3), (13, 13)]));
    ide.edit(id, EditCommand::Type(")".into()));
    assert_eq!(
        text(&ide, id),
        "f(x)\ng(x)\nh(x)\n",
        "each caret steps over"
    );
    // Every caret moves; undo and redo restore all of them.
    ide.move_caret(id, Movement::Left, false);
    assert_eq!(carets(&ide), ((8, 8), vec![(3, 3), (13, 13)]));
    ide.edit(id, EditCommand::Backspace);
    assert_eq!(text(&ide, id), "f()\ng()\nh()\n");
    ide.undo(id);
    assert_eq!(text(&ide, id), "f(x)\ng(x)\nh(x)\n");
    assert_eq!(carets(&ide), ((8, 8), vec![(3, 3), (13, 13)]));
    ide.redo(id);
    assert_eq!(carets(&ide), ((6, 6), vec![(2, 2), (10, 10)]));
    // Backspace in the empty pairs removes each pair.
    ide.edit(id, EditCommand::Backspace);
    assert_eq!(text(&ide, id), "f\ng\nh\n");
    // A plain selection replaces them all.
    ide.set_selection(id, Selection::caret(0));
    assert_eq!(carets(&ide), ((0, 0), vec![]));
    ide.edit(id, EditCommand::Type("z".into()));
    assert_eq!(text(&ide, id), "zf\ng\nh\n");
}
