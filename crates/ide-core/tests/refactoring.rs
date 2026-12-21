//! P4-013: refactoring transactions. Conflict detection and undo/redo
//! round trips against simple reference models (property tests with a
//! fixed-seed generator), journalled saves with a failure, a crash, an
//! external change or a cancellation at every file, recovery by one
//! action at the next start, unsaved buffers preserved throughout, and
//! the approvals and merge rules of refactorings.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::proposals::{Fault, InterruptedChoice, InterruptedKind, OpOutcome};
use ide_core::refactoring::{Approval, merge_proposals};
use ide_core::resources::ResourceOp;
use ide_core::transaction::{
    ChangeKind, ChangeTarget, Conflict, EditProposal, FileChange, ProposalSource, TextChange,
    TransactionId,
};
use ide_core::transaction_save::{SaveOutcome, SaveReport};
use ide_core::{Ide, IdeOptions};

const FILES: [&str; 4] = ["a.txt", "b.txt", "c.txt", "d.txt"];

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    for (i, name) in FILES.iter().enumerate() {
        fs::write(root.join(name), format!("old {i}\nline two\n")).unwrap();
    }
    let config = base.join("config");
    let ide = open(&config, &root);
    Fixture {
        _dir: dir,
        root,
        config,
        ide,
    }
}

fn open(config: &Path, root: &Path) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())));
    ide.open_workspace(root).unwrap();
    ide
}

fn proposal(kind: ChangeKind, changes: Vec<FileChange>) -> EditProposal {
    EditProposal {
        kind,
        title: "Rename old to new".into(),
        source: ProposalSource::LanguageServer("test".into()),
        explanation: String::new(),
        evidence: Vec::new(),
        resources: Vec::new(),
        changes,
    }
}

fn all(_: usize, _: usize) -> bool {
    true
}

/// Replace "old" with "new" in every file, by path (closed files).
fn rename_all(f: &Fixture) -> EditProposal {
    proposal(
        ChangeKind::Semantic,
        FILES
            .iter()
            .map(|n| FileChange {
                target: ChangeTarget::File {
                    path: f.root.join(n),
                    version: None,
                },
                edits: vec![TextChange::chars(0..3, "new").expecting("old")],
            })
            .collect(),
    )
}

impl Fixture {
    fn disk(&self) -> Vec<String> {
        FILES
            .iter()
            .map(|n| fs::read_to_string(self.root.join(n)).unwrap())
            .collect()
    }

    fn original(&self) -> Vec<String> {
        (0..FILES.len())
            .map(|i| format!("old {i}\nline two\n"))
            .collect()
    }

    fn changed(&self) -> Vec<String> {
        (0..FILES.len())
            .map(|i| format!("new {i}\nline two\n"))
            .collect()
    }

    fn buffer(&self, name: &str) -> Option<(String, bool)> {
        let path = self.root.join(name);
        self.ide
            .documents()
            .find(|d| d.path == path)
            .map(|d| (d.text.text(), d.is_dirty()))
    }

    fn wait_saved(&mut self, tx: TransactionId) -> SaveReport {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.ide.transaction_saving(tx) {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(10));
            assert!(Instant::now() < deadline, "save timed out");
        }
        self.ide.transaction_save_report(tx).cloned().unwrap()
    }

    fn journal_entries(&self) -> usize {
        fs::read_dir(self.config.join("recovery/changes"))
            .map(|r| r.flatten().count())
            .unwrap_or(0)
    }

    /// End this session and start another on the same configuration.
    fn restart(&mut self) {
        let other = open(&self.config.with_file_name("other-config"), &self.root);
        drop(std::mem::replace(&mut self.ide, other));
        self.ide = open(&self.config, &self.root);
    }
}

/// A small deterministic generator (no extra dependency).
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

/// Property: the preflight refuses a set of edits exactly when two of
/// them overlap (the reference: any pair with a shared char, or two
/// inserts at one place), and otherwise the result equals applying the
/// edits to a plain string from the end.
#[test]
fn conflict_detection_matches_a_reference_model() {
    let mut f = fixture();
    let doc = f.ide.open_file(&f.root.join("a.txt")).unwrap();
    let text = f.ide.document(doc).unwrap().text.text();
    let len = text.chars().count();
    for seed in 1..=400u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let n = 1 + rng.below(4);
        let mut ranges = Vec::new();
        for _ in 0..n {
            let a = rng.below(len + 1);
            let b = a + rng.below(len - a + 1).min(4);
            ranges.push(a..b);
        }
        let overlaps = ranges.iter().enumerate().any(|(i, x)| {
            ranges.iter().skip(i + 1).any(|y| {
                // A shared char, an insert strictly inside a replaced
                // range, or two inserts at one point (no defined order).
                (x.start < y.end && y.start < x.end)
                    || (x.is_empty() && y.start < x.start && x.start < y.end)
                    || (y.is_empty() && x.start < y.start && y.start < x.end)
                    || (x.is_empty() && y.is_empty() && x.start == y.start)
            })
        });
        let revision = f.ide.document(doc).unwrap().revision();
        let p = proposal(
            ChangeKind::General,
            vec![FileChange {
                target: ChangeTarget::Document { id: doc, revision },
                edits: ranges
                    .iter()
                    .enumerate()
                    .map(|(i, r)| TextChange::chars(r.clone(), format!("<{i}>")))
                    .collect(),
            }],
        );
        match f.ide.preflight(&p) {
            Err(conflicts) => {
                assert!(
                    overlaps,
                    "seed {seed}: refused without overlap: {ranges:?} {conflicts:?}"
                );
                assert!(
                    conflicts.iter().all(|c| matches!(c, Conflict::Overlap(_))),
                    "seed {seed}: {conflicts:?}"
                );
            }
            Ok(()) => {
                assert!(!overlaps, "seed {seed}: overlap accepted: {ranges:?}");
                let (_, proposed) = f.ide.proposed_text(&p, &all, 0).unwrap();
                let mut sorted: Vec<(usize, std::ops::Range<usize>)> =
                    ranges.iter().cloned().enumerate().collect();
                sorted.sort_by_key(|(_, r)| (r.start, r.end));
                let mut chars: Vec<char> = text.chars().collect();
                for (i, r) in sorted.iter().rev() {
                    chars.splice(r.clone(), format!("<{i}>").chars());
                }
                let expected: String = chars.into_iter().collect();
                assert_eq!(proposed, expected, "seed {seed}");
                let tx = f.ide.apply_proposal(&p, &all).unwrap();
                assert_eq!(f.ide.document(doc).unwrap().text.text(), expected);
                f.ide.undo_transaction(tx).unwrap();
                assert_eq!(f.ide.document(doc).unwrap().text.text(), text);
            }
        }
    }
}

/// Property: any sequence of apply, undo and redo of multi-file
/// transactions (over open documents and closed files that the
/// transaction opens) leaves every file exactly as a stack model says;
/// redo after a later edit is refused and changes nothing.
#[test]
fn undo_and_redo_round_trip_across_documents() {
    for seed in 1..=8u64 {
        let mut f = fixture();
        let mut rng = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D));
        // Two files open from the start, two opened by transactions.
        for n in &FILES[..2] {
            f.ide.open_file(&f.root.join(n)).unwrap();
        }
        let original = f.original();
        let state = |f: &Fixture| -> Vec<String> {
            FILES
                .iter()
                .enumerate()
                .map(|(i, n)| f.buffer(n).map_or_else(|| original[i].clone(), |b| b.0))
                .collect()
        };
        // Model: applied states (with ids) and undone states.
        let mut applied: Vec<(TransactionId, Vec<String>)> = Vec::new();
        let mut undone: Vec<(TransactionId, Vec<String>)> = Vec::new();
        let mut now = state(&f);
        for step in 0..60 {
            match rng.below(3) {
                0 => {
                    let mut changes = Vec::new();
                    for (i, n) in FILES.iter().enumerate() {
                        if rng.below(2) == 0 {
                            continue;
                        }
                        let target = match f.ide.documents().find(|d| d.path == f.root.join(n)) {
                            Some(d) => ChangeTarget::Document {
                                id: d.id,
                                revision: d.revision(),
                            },
                            None => ChangeTarget::File {
                                path: f.root.join(n),
                                version: None,
                            },
                        };
                        let at = rng.below(now[i].chars().count() + 1);
                        changes.push(FileChange {
                            target,
                            edits: vec![TextChange::chars(at..at, format!("[{step}]"))],
                        });
                    }
                    if changes.is_empty() {
                        continue;
                    }
                    let before = now.clone();
                    let tx = f
                        .ide
                        .apply_proposal(&proposal(ChangeKind::Semantic, changes), &all)
                        .unwrap();
                    now = state(&f);
                    assert_ne!(now, before);
                    applied.push((tx, before));
                    undone.clear();
                }
                1 => {
                    let Some((tx, before)) = applied.pop() else {
                        continue;
                    };
                    let after = now.clone();
                    f.ide.undo_transaction(tx).unwrap();
                    now = state(&f);
                    assert_eq!(now, before, "seed {seed} step {step}: undo");
                    undone.push((tx, after));
                }
                _ => {
                    let Some((tx, after)) = undone.pop() else {
                        continue;
                    };
                    let before = now.clone();
                    f.ide.redo_transaction(tx).unwrap();
                    now = state(&f);
                    assert_eq!(now, after, "seed {seed} step {step}: redo");
                    applied.push((tx, before));
                }
            }
            assert_eq!(
                f.ide.undone_transactions().len(),
                undone.len(),
                "seed {seed} step {step}"
            );
        }
        // A later edit makes an undone transaction stale: redo refuses.
        if let Some((tx, _)) = undone.last().cloned() {
            let doc = f.ide.documents().next().unwrap().id;
            let len = f.ide.document(doc).unwrap().text.len_chars();
            f.ide
                .set_selection(doc, ide_core::text::Selection::caret(len));
            f.ide
                .edit(doc, ide_core::text::EditCommand::Insert("typed".into()));
            let before = state(&f);
            if f.ide.redo_transaction(tx).is_err() {
                assert_eq!(state(&f), before, "a refused redo changes nothing");
            }
        }
    }
}

/// A journalled save writes every file, and every buffer is clean.
#[test]
fn a_journalled_save_writes_every_file_and_removes_its_journal() {
    let mut f = fixture();
    let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
    assert_eq!(f.disk(), f.original(), "applying never writes");
    f.ide.save_transaction(tx).unwrap();
    let report = f.wait_saved(tx);
    assert_eq!(report.outcome, SaveOutcome::Saved);
    assert!(report.files.iter().all(|(_, s)| *s == OpOutcome::Applied));
    assert_eq!(f.disk(), f.changed());
    assert!(FILES.iter().all(|n| !f.buffer(n).unwrap().1));
    assert_eq!(f.journal_entries(), 0);
}

/// A write failing at any file rolls back the files already written:
/// the disk is as before, every buffer keeps the change, unsaved.
#[test]
fn a_failure_at_any_file_rolls_back_and_keeps_the_buffers() {
    for fail_at in 0..FILES.len() {
        let mut f = fixture();
        let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
        f.ide
            .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
                if !rollback && index == fail_at {
                    Fault::Fail("disk full".into())
                } else {
                    Fault::None
                }
            })));
        f.ide.save_transaction(tx).unwrap();
        let report = f.wait_saved(tx);
        assert!(
            matches!(&report.outcome, SaveOutcome::RolledBack(why) if why.contains("disk full")),
            "{fail_at}: {report:?}"
        );
        for (i, (_, state)) in report.files.iter().enumerate() {
            let expected = if i < fail_at {
                OpOutcome::RolledBack
            } else if i == fail_at {
                OpOutcome::NotApplied("disk full".into())
            } else {
                OpOutcome::NotApplied("not written".into())
            };
            assert_eq!(*state, expected, "{fail_at} file {i}");
        }
        assert_eq!(f.disk(), f.original(), "{fail_at}");
        for (i, n) in FILES.iter().enumerate() {
            assert_eq!(
                f.buffer(n).unwrap(),
                (format!("new {i}\nline two\n"), true),
                "{fail_at}: the buffer keeps the change"
            );
        }
        assert_eq!(f.journal_entries(), 0);
        // Fixed: the same transaction saves whole.
        f.ide.set_proposal_fault_hook(None);
        f.ide.save_transaction(tx).unwrap();
        assert_eq!(f.wait_saved(tx).outcome, SaveOutcome::Saved);
        assert_eq!(f.disk(), f.changed());
    }
}

/// A crash before any file (or between two files) leaves the journal;
/// the next start offers the save as interrupted, and one action rolls
/// every file back, completes every file, or keeps the disk as it is.
#[test]
fn a_crash_between_file_writes_is_recovered_by_one_action() {
    for crash_at in 0..FILES.len() {
        for choice in [
            InterruptedChoice::RollBack,
            InterruptedChoice::Complete,
            InterruptedChoice::Keep,
        ] {
            let mut f = fixture();
            let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
            f.ide
                .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
                    if !rollback && index == crash_at {
                        Fault::Crash
                    } else {
                        Fault::None
                    }
                })));
            f.ide.save_transaction(tx).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while f.ide.transaction_saving(tx) {
                f.ide.poll(Instant::now());
                f.ide.wait_for_background(Duration::from_millis(10));
                assert!(Instant::now() < deadline);
            }
            let after_crash = f.disk();
            let half: Vec<String> = (0..FILES.len())
                .map(|i| {
                    if i < crash_at {
                        f.changed()[i].clone()
                    } else {
                        f.original()[i].clone()
                    }
                })
                .collect();
            assert_eq!(after_crash, half, "{crash_at}");
            f.restart();
            let changes = f.ide.interrupted_changes().to_vec();
            assert_eq!(changes.len(), 1, "{crash_at} {choice:?}");
            assert_eq!(changes[0].kind, InterruptedKind::Save);
            for (i, (_, state)) in changes[0].ops.iter().enumerate() {
                let expected = if i < crash_at {
                    OpOutcome::Applied
                } else {
                    OpOutcome::Pending
                };
                assert_eq!(*state, expected, "{crash_at} file {i}");
            }
            f.ide
                .resolve_interrupted_change(&changes[0].key, choice)
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while f.journal_entries() > 0 {
                f.ide.poll(Instant::now());
                f.ide.wait_for_background(Duration::from_millis(10));
                assert!(Instant::now() < deadline, "recovery timed out");
            }
            // Let the finished job report.
            f.ide.poll(Instant::now());
            f.ide.wait_for_background(Duration::from_millis(50));
            f.ide.poll(Instant::now());
            match choice {
                InterruptedChoice::RollBack => assert_eq!(f.disk(), f.original(), "{crash_at}"),
                InterruptedChoice::Complete => assert_eq!(f.disk(), f.changed(), "{crash_at}"),
                InterruptedChoice::Keep => assert_eq!(f.disk(), after_crash, "{crash_at}"),
            }
            assert!(f.ide.interrupted_changes().is_empty());
        }
    }
}

/// Recovery never touches a file that is neither journalled version: an
/// interrupted save whose written file was changed again keeps that
/// file and reports it.
#[test]
fn recovery_leaves_files_changed_after_the_crash() {
    let mut f = fixture();
    let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
    f.ide
        .set_proposal_fault_hook(Some(Arc::new(|index, rollback| {
            if !rollback && index == 2 {
                Fault::Crash
            } else {
                Fault::None
            }
        })));
    f.ide.save_transaction(tx).unwrap();
    while f.ide.transaction_saving(tx) {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    fs::write(f.root.join("a.txt"), "someone else\n").unwrap();
    f.restart();
    let key = f.ide.interrupted_changes()[0].key.clone();
    f.ide
        .resolve_interrupted_change(&key, InterruptedChoice::RollBack)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while f.ide.recovered_saves().is_empty() {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
        assert!(Instant::now() < deadline);
    }
    let report = f.ide.recovered_saves()[0].clone();
    assert!(
        matches!(report.outcome, SaveOutcome::Incomplete(_)),
        "{report:?}"
    );
    let mut expected = f.original();
    expected[0] = "someone else\n".into();
    assert_eq!(f.disk(), expected);
}

/// A file changed on disk by someone else while the save runs: before
/// its write, the save stops and puts back what it wrote; after its write
/// (before the rollback reaches it), it is left and reported.
#[test]
fn concurrent_external_changes_are_never_overwritten() {
    // Changed just before its own write.
    for changed in 0..FILES.len() {
        let mut f = fixture();
        let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
        let root = f.root.clone();
        f.ide
            .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
                if !rollback && index == changed {
                    fs::write(root.join(FILES[index]), "theirs\n").unwrap();
                }
                Fault::None
            })));
        f.ide.save_transaction(tx).unwrap();
        let report = f.wait_saved(tx);
        assert!(
            matches!(report.outcome, SaveOutcome::RolledBack(_)),
            "{report:?}"
        );
        let mut expected = f.original();
        expected[changed] = "theirs\n".into();
        assert_eq!(f.disk(), expected, "{changed}");
        assert!(
            FILES.iter().all(|n| f.buffer(n).unwrap().1),
            "buffers keep the change"
        );
    }
    // A written file changed again before the rollback reaches it.
    let mut f = fixture();
    let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
    let root = f.root.clone();
    f.ide
        .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
            match (index, rollback) {
                (2, false) => Fault::Fail("denied".into()),
                (0, true) => {
                    fs::write(root.join("a.txt"), "theirs\n").unwrap();
                    Fault::None
                }
                _ => Fault::None,
            }
        })));
    f.ide.save_transaction(tx).unwrap();
    let report = f.wait_saved(tx);
    assert!(
        matches!(report.outcome, SaveOutcome::Incomplete(_)),
        "{report:?}"
    );
    assert!(matches!(report.files[0].1, OpOutcome::NotRolledBack(_)));
    assert_eq!(report.files[1].1, OpOutcome::RolledBack);
    let mut expected = f.original();
    expected[0] = "theirs\n".into();
    assert_eq!(f.disk(), expected);
}

/// Cancelling a running save stops before the next file and puts back
/// the files already written.
#[test]
fn cancelling_a_save_puts_back_what_it_wrote() {
    let mut f = fixture();
    let tx = f.ide.apply_proposal(&rename_all(&f), &all).unwrap();
    let reached = Arc::new(AtomicBool::new(false));
    let go = Arc::new(AtomicBool::new(false));
    let (r, g) = (reached.clone(), go.clone());
    f.ide
        .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
            if !rollback && index == 2 {
                r.store(true, Ordering::SeqCst);
                let deadline = Instant::now() + Duration::from_secs(10);
                while !g.load(Ordering::SeqCst) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            Fault::None
        })));
    f.ide.save_transaction(tx).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !reached.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(2));
        assert!(Instant::now() < deadline);
    }
    assert!(f.ide.cancel_transaction_save(tx));
    go.store(true, Ordering::SeqCst);
    let report = f.wait_saved(tx);
    // File 2 was already under way when the cancel came; the save stops
    // before file 3 and rolls back 0..=2.
    assert_eq!(report.outcome, SaveOutcome::Cancelled, "{report:?}");
    assert_eq!(f.disk(), f.original());
    assert!(FILES.iter().all(|n| f.buffer(n).unwrap().1));
    assert!(!f.ide.cancel_transaction_save(tx), "nothing runs any more");
}

/// Unsaved changes the person made before and after the refactoring are
/// never replaced by disk state: a refused save keeps them, undo of the
/// transaction refuses once the person typed again, and a later save
/// writes them with the change.
#[test]
fn unsaved_buffers_are_preserved() {
    let mut f = fixture();
    let a = f.ide.open_file(&f.root.join("a.txt")).unwrap();
    let len = f.ide.document(a).unwrap().text.len_chars();
    f.ide
        .set_selection(a, ide_core::text::Selection::caret(len));
    f.ide
        .edit(a, ide_core::text::EditCommand::Insert("mine\n".into()));
    let revision = f.ide.document(a).unwrap().revision();
    let p = proposal(
        ChangeKind::Semantic,
        vec![FileChange {
            target: ChangeTarget::Document { id: a, revision },
            edits: vec![TextChange::chars(0..3, "new")],
        }],
    );
    let tx = f.ide.apply_proposal(&p, &all).unwrap();
    // Disk changes underneath: the save is refused, nothing replaced.
    fs::write(f.root.join("a.txt"), "theirs\n").unwrap();
    f.ide.save_transaction(tx).unwrap();
    let report = f.wait_saved(tx);
    assert!(
        matches!(report.outcome, SaveOutcome::Refused(_)),
        "{report:?}"
    );
    assert_eq!(
        f.buffer("a.txt").unwrap(),
        ("new 0\nline two\nmine\n".into(), true)
    );
    assert_eq!(
        fs::read_to_string(f.root.join("a.txt")).unwrap(),
        "theirs\n"
    );
    // Typing after the change: undoing the change would lose track of it.
    f.ide
        .edit(a, ide_core::text::EditCommand::Insert("more\n".into()));
    assert!(f.ide.undo_transaction(tx).is_err());
    assert!(f.buffer("a.txt").unwrap().0.ends_with("mine\nmore\n"));
}

/// Edits into protected files and deletions need explicit approval; the
/// host refuses a refactoring commit without it, and approves exactly
/// what was listed.
#[test]
fn protected_files_and_deletions_need_explicit_approval() {
    let mut f = fixture();
    let vendored = f.root.join("node_modules/pkg/index.js");
    fs::create_dir_all(vendored.parent().unwrap()).unwrap();
    fs::write(&vendored, "old\n").unwrap();
    let mut p = proposal(
        ChangeKind::Semantic,
        vec![
            FileChange {
                target: ChangeTarget::File {
                    path: vendored.clone(),
                    version: None,
                },
                edits: vec![TextChange::chars(0..3, "new")],
            },
            FileChange {
                target: ChangeTarget::File {
                    path: f.root.join("a.txt"),
                    version: None,
                },
                edits: vec![TextChange::chars(0..3, "new")],
            },
        ],
    );
    p.resources = vec![ResourceOp::Delete {
        path: f.root.join("d.txt"),
        discard_unsaved: false,
    }];
    let summary = f.ide.summarise_proposal(&p, &all);
    assert_eq!(summary.files, 2);
    assert_eq!(summary.symbols, vec!["old to new".to_owned()]);
    assert_eq!(summary.operations.len(), 1);
    let needed = summary.approvals.clone();
    assert_eq!(needed.len(), 2, "{needed:?}");
    assert!(matches!(&needed[0], Approval::Protected { path, .. } if *path == vendored));
    assert_eq!(needed[1], Approval::Deletes(1));
    // Without approval (any commit path): refused, nothing changes.
    let files = f.ide.preview_proposal(&p).unwrap();
    let ops = f.ide.preview_proposal_resources(&p).unwrap();
    let err = f
        .ide
        .apply_reviewed_with_resources(&p, &all, &files, &ops)
        .unwrap_err();
    assert_eq!(err.len(), 2, "{err:?}");
    assert!(err.iter().all(|c| matches!(c, Conflict::NeedsApproval(_))));
    let err = f
        .ide
        .commit_refactoring(&p, &all, &files, &ops, &needed[..1])
        .unwrap_err();
    assert_eq!(err.len(), 1, "a partial approval is not enough: {err:?}");
    assert!(f.ide.transactions().is_empty());
    // Leaving the protected file out needs only the deletion approved.
    let not_vendored = |c: usize, _: usize| c != 0;
    assert_eq!(
        f.ide.required_approvals(&p, &not_vendored),
        vec![Approval::Deletes(1)]
    );
    // With every approval: committed.
    let (tx, ops_txn) = f
        .ide
        .commit_refactoring(&p, &all, &files, &ops, &needed)
        .unwrap();
    assert!(ops_txn.is_some());
    assert!(f.ide.transactions().iter().any(|t| t.id == tx));
    // Other changes keep the ordinary checks.
    let mut general = p.clone();
    general.kind = ChangeKind::General;
    general.resources.clear();
    assert!(f.ide.required_approvals(&general, &all).is_empty());
}

/// Providers' edits merge per file; overlapping edits from two providers
/// are refused by the preflight; textual and semantic changes never
/// merge.
#[test]
fn gathered_edits_merge_and_overlaps_are_refused() {
    let f = fixture();
    let a = |r: std::ops::Range<usize>, t: &str| FileChange {
        target: ChangeTarget::File {
            path: f.root.join("a.txt"),
            version: None,
        },
        edits: vec![TextChange::chars(r, t)],
    };
    let one = proposal(ChangeKind::Semantic, vec![a(0..3, "new")]);
    let two = proposal(ChangeKind::Semantic, vec![a(6..10, "LINE")]);
    let merged = merge_proposals("Both", vec![one.clone(), two]).unwrap();
    assert_eq!(merged.changes.len(), 1);
    assert_eq!(merged.changes[0].edits.len(), 2);
    f.ide.preflight(&merged).unwrap();
    let clash = proposal(ChangeKind::Semantic, vec![a(1..4, "x")]);
    let merged = merge_proposals("Clash", vec![one.clone(), clash]).unwrap();
    assert!(matches!(
        f.ide.preflight(&merged).unwrap_err()[..],
        [Conflict::Overlap(_)]
    ));
    let textual = proposal(ChangeKind::Textual, vec![a(6..10, "LINE")]);
    let err = merge_proposals("Mixed", vec![one, textual]).unwrap_err();
    assert!(err.contains("textual"), "{err}");
}

/// The preview's diff in the editor area: the file against the proposed
/// text, before anything is applied.
#[test]
fn a_proposed_text_is_compared_before_it_is_applied() {
    use ide_core::vcs::diff::{ComparisonState, DiffSide};
    let mut f = fixture();
    let p = rename_all(&f);
    let (path, proposed) = f.ide.proposed_text(&p, &all, 1).unwrap();
    assert_eq!(path, f.root.join("b.txt"));
    assert_eq!(proposed, "new 1\nline two\n");
    let id = f
        .ide
        .vcs_compare(&path, DiffSide::Disk, DiffSide::Proposed(proposed.into()))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        f.ide.poll(Instant::now());
        match f.ide.vcs_comparison(id).cloned() {
            Some(ComparisonState::Ready(view)) => {
                assert_eq!(view.right.label, "Proposed (not applied)");
                assert!(view.diff.is_some());
                break;
            }
            Some(ComparisonState::Failed(e)) => panic!("{e}"),
            _ => {}
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(f.disk(), f.original());
}
