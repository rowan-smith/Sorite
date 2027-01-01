//! PF-008: one proposal lifecycle (ADR 0058). Plain-data proposals from
//! other callers are converted, held for review and approved only by the
//! person; text-only commits are one transaction (property tests); mixed
//! proposals journal, stop at the first failure and roll back what they
//! can (fault injection at every step); a crash leaves an interrupted
//! change the next start offers.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
use ide_core::config::ConfigPaths;
use ide_core::contracts::wire::{
    self, CallerRecord, Change, ContractError, Expect, Position, RelPath, RootId, TextEdit,
    TextTarget, WorkspacePath,
};
use ide_core::proposals::{
    Fault, InterruptedChoice, OpOutcome, PENDING_LIFETIME, ProposalId, file_version,
};
use ide_core::resources::ResourceTxnId;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    config: PathBuf,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    for (name, text) in [
        ("a.txt", "alpha\n"),
        ("c.txt", "gamma\n"),
        ("z.txt", "zeta\n"),
        ("t.txt", "one\ntwo\n"),
    ] {
        fs::write(root.join(name), text).unwrap();
    }
    let config = base.join("config");
    let ide = open(&config, &root);
    Fixture {
        _dir: dir,
        config,
        root,
        ide,
    }
}

fn open(config: &Path, root: &Path) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.to_path_buf())));
    ide.open_workspace(root).unwrap();
    ide
}

fn cx(caller: Caller) -> CallContext {
    CallContext::new(caller, CancelToken::new(), Deadline::NONE)
}

fn agent(run: u64) -> Caller {
    Caller::Agent {
        run,
        provider: "p".into(),
        model: "m".into(),
    }
}

impl Fixture {
    fn at(&self, rel: &str) -> WorkspacePath {
        WorkspacePath {
            root: RootId(self.ide.roots()[0].id().0),
            path: RelPath::parse(rel).unwrap(),
        }
    }

    fn version(&self, rel: &str) -> wire::FileVersion {
        file_version(&self.root.join(rel)).unwrap()
    }

    /// Text edit of `t.txt`, a folder, a move, a copy and a delete, in
    /// that (commit) order.
    fn mixed(&self) -> wire::Proposal {
        wire::Proposal {
            title: "Mixed change".into(),
            source: CallerRecord::User,
            explanation: String::new(),
            evidence: Vec::new(),
            changes: vec![
                Change::Text {
                    target: TextTarget::File {
                        path: self.at("t.txt"),
                    },
                    expect: Expect::File {
                        version: self.version("t.txt"),
                    },
                    edits: vec![TextEdit {
                        start: Position {
                            line: 0,
                            character: 0,
                        },
                        end: Position {
                            line: 0,
                            character: 3,
                        },
                        text: "ONE".into(),
                    }],
                },
                Change::Delete {
                    path: self.at("z.txt"),
                    expect: self.version("z.txt"),
                },
                Change::Copy {
                    from: self.at("c.txt"),
                    to: self.at("c2.txt"),
                    expect: self.version("c.txt"),
                },
                Change::Move {
                    from: self.at("a.txt"),
                    to: self.at("b.txt"),
                    expect: self.version("a.txt"),
                },
                Change::CreateFolder { path: self.at("n") },
            ],
        }
    }

    fn submit(&mut self, caller: Caller, proposal: &wire::Proposal) -> ProposalId {
        self.ide
            .submit_proposal(&cx(caller), proposal, Instant::now())
            .unwrap()
    }

    fn approve(&mut self, id: ProposalId) -> Option<ResourceTxnId> {
        let (files, ops) = self.ide.review_proposal(id).unwrap();
        self.ide
            .approve_proposal(
                &ide_core::access::user(),
                id,
                &|_, _| true,
                &files,
                &ops,
                Instant::now(),
            )
            .unwrap()
            .1
    }

    fn finish(&mut self, id: ResourceTxnId) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut notices = Vec::new();
        loop {
            let mut events = self.ide.poll(Instant::now());
            events.extend(self.ide.wait_for_background(Duration::from_millis(10)));
            for e in events {
                if let ide_core::IdeEvent::Notice(n) = e {
                    notices.push(n.text().to_owned());
                }
            }
            let record = self
                .ide
                .resource_transactions()
                .iter()
                .find(|r| r.id == id)
                .unwrap();
            if !record.running {
                return notices;
            }
            assert!(Instant::now() < deadline, "timed out");
        }
    }

    fn outcomes(&self, id: ResourceTxnId) -> Vec<OpOutcome> {
        self.ide
            .resource_transactions()
            .iter()
            .find(|r| r.id == id)
            .unwrap()
            .outcomes
            .clone()
    }

    fn journals(&self) -> usize {
        fs::read_dir(self.config.join("recovery/changes"))
            .map(|r| r.flatten().count())
            .unwrap_or(0)
    }

    fn tree(&self) -> Vec<(String, Option<String>)> {
        let mut out = Vec::new();
        for entry in walk(&self.root) {
            let rel = entry
                .strip_prefix(&self.root)
                .unwrap()
                .display()
                .to_string();
            out.push((rel, fs::read_to_string(&entry).ok()));
        }
        out.sort();
        out
    }

    fn text_of(&self, rel: &str) -> Option<String> {
        let path = self.root.join(rel);
        self.ide
            .documents()
            .find(|d| d.path == path)
            .map(|d| d.text.text())
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.push(path.clone());
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn an_agents_proposal_is_reviewed_and_committed_in_adr_order() {
    let mut f = fixture();
    let proposal = f.mixed();
    let id = f.submit(agent(1), &proposal);
    let pending = &f.ide.pending_proposals()[0];
    assert!(matches!(pending.proposer, CallerRecord::Agent { .. }));
    let (files, ops) = f.ide.review_proposal(id).unwrap();
    assert_eq!(files.len(), 1);
    // Create, then move and copy (given order), then delete.
    let order: Vec<&str> = ops
        .iter()
        .map(|o| o.description.split(' ').next().unwrap())
        .collect();
    assert_eq!(order, ["Create", "Copy", "Move", "Delete"]);
    let txn = f.approve(id).expect("file operations");
    assert!(f.ide.pending_proposals().is_empty());
    f.finish(txn);
    assert_eq!(f.outcomes(txn), vec![OpOutcome::Applied; 4]);
    assert!(f.root.join("n").is_dir() && f.root.join("b.txt").exists());
    assert!(!f.root.join("a.txt").exists() && !f.root.join("z.txt").exists());
    assert_eq!(
        fs::read_to_string(f.root.join("c2.txt")).unwrap(),
        "gamma\n"
    );
    // The text is an unsaved buffer; the file on disk is untouched.
    assert_eq!(f.text_of("t.txt").unwrap(), "ONE\ntwo\n");
    assert_eq!(
        fs::read_to_string(f.root.join("t.txt")).unwrap(),
        "one\ntwo\n"
    );
    assert_eq!(
        f.journals(),
        0,
        "the journal goes once the change completed"
    );
    let audit = f.ide.access_audit();
    assert!(audit.iter().any(|e| matches!(
        &e.outcome,
        ide_core::access::AuditOutcome::Outcome(o) if o.starts_with("committed proposal from agent")
    )));
}

#[test]
fn only_the_person_approves_and_never_through_a_delegate() {
    let mut f = fixture();
    let proposal = f.mixed();
    let id = f.submit(agent(1), &proposal);
    let (files, ops) = f.ide.review_proposal(id).unwrap();
    let through = cx(Caller::User).delegate(agent(1), Deadline::NONE).unwrap();
    for approver in [
        cx(agent(1)),
        cx(agent(2)),
        through,
        cx(Caller::FirstParty("x")),
    ] {
        let err = f
            .ide
            .approve_proposal(&approver, id, &|_, _| true, &files, &ops, Instant::now())
            .unwrap_err();
        assert!(matches!(err.error, ContractError::Denied { .. }), "{err}");
    }
    assert_eq!(f.ide.pending_proposals().len(), 1);
    assert!(f.root.join("a.txt").exists(), "nothing applied");
    assert!(f.ide.reject_proposal(id));
    assert!(f.ide.review_proposal(id).is_err());
}

#[test]
fn bad_proposals_are_refused_before_review() {
    let mut f = fixture();
    let agent = cx(agent(1));
    let now = Instant::now();
    // Escaping paths cannot even be named.
    assert!(RelPath::parse("../outside").is_err());
    assert!(RelPath::parse("/etc/passwd").is_err());
    // Through a link: refused by the engine.
    #[cfg(unix)]
    {
        let outside = f.root.parent().unwrap().join("outside.txt");
        fs::write(&outside, "x").unwrap();
        std::os::unix::fs::symlink(&outside, f.root.join("link.txt")).unwrap();
        let mut p = f.mixed();
        p.changes = vec![Change::Delete {
            path: f.at("link.txt"),
            expect: wire::FileVersion { len: 0, hash: 0 },
        }];
        assert!(f.ide.submit_proposal(&agent, &p, now).is_err());
        assert!(outside.exists());
    }
    // Overlapping edits.
    let mut p = f.mixed();
    if let Change::Text { edits, .. } = &mut p.changes[0] {
        edits.push(TextEdit {
            start: Position {
                line: 0,
                character: 1,
            },
            end: Position {
                line: 0,
                character: 2,
            },
            text: "x".into(),
        });
    }
    let err = f.ide.submit_proposal(&agent, &p, now).unwrap_err();
    assert!(matches!(err.error, ContractError::Invalid { .. }), "{err}");
    // Oversized.
    let mut p = f.mixed();
    p.changes = (0..=wire::MAX_CHANGES)
        .map(|i| Change::CreateFolder {
            path: f.at(&format!("d{i}")),
        })
        .collect();
    let err = f.ide.submit_proposal(&agent, &p, now).unwrap_err();
    assert!(matches!(err.error, ContractError::Limit { .. }), "{err}");
    // A changed base: stale, with what the file is now.
    let p = f.mixed();
    fs::write(f.root.join("t.txt"), "changed\n").unwrap();
    let err = f.ide.submit_proposal(&agent, &p, now).unwrap_err();
    assert_eq!(err.error, ContractError::Stale);
    let current = err
        .current
        .iter()
        .find(|c| c.path.ends_with("t.txt"))
        .unwrap();
    assert_eq!(current.version, file_version(&f.root.join("t.txt")));
    // An open document at another revision.
    let doc = f.ide.open_file(&f.root.join("c.txt")).unwrap();
    let mut p = f.mixed();
    p.changes = vec![Change::Text {
        target: TextTarget::Document {
            doc: ide_core::invalidations::document(doc),
        },
        expect: Expect::Revision { revision: 999 },
        edits: vec![TextEdit {
            start: Position {
                line: 0,
                character: 0,
            },
            end: Position {
                line: 0,
                character: 0,
            },
            text: "x".into(),
        }],
    }];
    let err = f.ide.submit_proposal(&agent, &p, now).unwrap_err();
    assert_eq!(err.error, ContractError::Stale);
    // Extensions have no grant to propose yet.
    let ext = cx(Caller::Extension(ide_core::access::InstallId::new(
        "local-1",
        ide_core::access::ExtensionId::parse("acme.tool").unwrap(),
    )));
    let p = {
        fs::write(f.root.join("t.txt"), "one\ntwo\n").unwrap();
        f.mixed()
    };
    let err = f.ide.submit_proposal(&ext, &p, now).unwrap_err();
    assert!(matches!(err.error, ContractError::Denied { .. }), "{err}");
    // A source changes between review and approval.
    let id = f.ide.submit_proposal(&agent, &p, now).unwrap();
    let (files, ops) = f.ide.review_proposal(id).unwrap();
    fs::write(f.root.join("a.txt"), "alpha changed\n").unwrap();
    let err = f
        .ide
        .approve_proposal(
            &ide_core::access::user(),
            id,
            &|_, _| true,
            &files,
            &ops,
            now,
        )
        .unwrap_err();
    assert_eq!(err.error, ContractError::Stale, "{err}");
    assert!(f.root.join("a.txt").exists());
}

#[test]
fn pending_proposals_are_bounded_per_caller_and_expire() {
    let mut f = fixture();
    let now = Instant::now();
    let mut p = f.mixed();
    p.changes = vec![Change::CreateFolder { path: f.at("x") }];
    for _ in 0..ide_core::proposals::MAX_PENDING_PER_CALLER {
        f.ide.submit_proposal(&cx(agent(1)), &p, now).unwrap();
    }
    let err = f.ide.submit_proposal(&cx(agent(1)), &p, now).unwrap_err();
    assert!(matches!(err.error, ContractError::Limit { .. }));
    // Another caller still can.
    f.ide.submit_proposal(&cx(agent(2)), &p, now).unwrap();
    f.ide.expire_proposals(now + PENDING_LIFETIME);
    assert!(f.ide.pending_proposals().is_empty());
    assert!(f.ide.access_audit().iter().any(|e| matches!(
        &e.outcome,
        ide_core::access::AuditOutcome::Outcome(o) if o.starts_with("expired")
    )));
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

/// Text-only proposals over open documents: each commits as one
/// transaction or not at all, undo restores the exact prior text, and a
/// stale base never commits.
#[test]
fn text_only_proposals_commit_whole_and_undo_exactly() {
    let mut f = fixture();
    let names = ["a.txt", "c.txt", "t.txt"];
    let docs: Vec<_> = names
        .iter()
        .map(|n| f.ide.open_file(&f.root.join(n)).unwrap())
        .collect();
    for seed in 1..=6u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for _ in 0..150 {
            let before: Vec<String> = docs
                .iter()
                .map(|d| f.ide.document(*d).unwrap().text.text())
                .collect();
            let mut changes = Vec::new();
            for (i, doc) in docs.iter().enumerate() {
                if rng.below(2) == 0 {
                    continue;
                }
                let lines: Vec<&str> = before[i].split('\n').collect();
                let line = rng.below(lines.len()) as u32;
                let len = lines[line as usize].chars().count() as u32;
                let a = rng.below(len as usize + 1) as u32;
                let b = a + rng.below((len - a) as usize + 1) as u32;
                let revision = f.ide.document(*doc).unwrap().revision().0;
                let stale = rng.below(5) == 0;
                changes.push(Change::Text {
                    target: TextTarget::Document {
                        doc: ide_core::invalidations::document(*doc),
                    },
                    expect: Expect::Revision {
                        revision: if stale { revision + 1 } else { revision },
                    },
                    edits: vec![TextEdit {
                        start: Position { line, character: a },
                        end: Position { line, character: b },
                        text: ["", "x", "yz\n", "é"][rng.below(4)].into(),
                    }],
                });
            }
            if changes.is_empty() {
                continue;
            }
            let stale = changes.iter().any(|c| {
                matches!(c, Change::Text { target: TextTarget::Document { doc }, expect: Expect::Revision { revision }, .. }
                    if docs.iter().any(|d| ide_core::invalidations::document(*d) == *doc
                        && f.ide.document(*d).unwrap().revision().0 != *revision))
            });
            let p = wire::Proposal {
                title: "Random".into(),
                source: CallerRecord::User,
                explanation: String::new(),
                evidence: Vec::new(),
                changes,
            };
            match f.ide.submit_proposal(&cx(agent(seed)), &p, Instant::now()) {
                Err(err) => {
                    assert!(stale, "refused without a stale base: {err}");
                    assert_eq!(err.error, ContractError::Stale);
                }
                Ok(id) => {
                    assert!(!stale, "a stale base was accepted");
                    let (files, ops) = f.ide.review_proposal(id).unwrap();
                    let (txn, none) = f
                        .ide
                        .approve_proposal(
                            &ide_core::access::user(),
                            id,
                            &|_, _| true,
                            &files,
                            &ops,
                            Instant::now(),
                        )
                        .unwrap();
                    assert!(none.is_none());
                    if rng.below(2) == 0 {
                        f.ide.undo_transaction(txn).unwrap();
                        let after: Vec<String> = docs
                            .iter()
                            .map(|d| f.ide.document(*d).unwrap().text.text())
                            .collect();
                        assert_eq!(after, before, "undo restores the exact text");
                    }
                }
            }
            let after: Vec<String> = docs
                .iter()
                .map(|d| f.ide.document(*d).unwrap().text.text())
                .collect();
            if stale {
                assert_eq!(after, before, "nothing of a refused proposal applies");
            }
        }
    }
}

/// How a step is made to fail.
#[derive(Debug, Clone, Copy)]
enum Kind {
    /// Injected, as a full disk or a denied permission would.
    Injected,
    /// The source changes underneath just before the step.
    Changed,
    /// The target appears just before the step.
    TargetExists,
}

/// Fail each of the four operations in each way: the reported outcome
/// matches the file system, what was done is rolled back (a deletion is
/// reported as not rolled back), the text is undone, nothing is lost.
#[test]
fn a_failure_at_any_step_rolls_back_and_reports_every_operation() {
    for kind in [Kind::Injected, Kind::Changed, Kind::TargetExists] {
        for step in 0..4usize {
            let mut f = fixture();
            let original = f.tree();
            let proposal = f.mixed();
            let id = f.submit(agent(1), &proposal);
            let root = f.root.clone();
            // Steps: 0 create n, 1 copy c -> c2, 2 move a -> b, 3 delete z.
            let (source, target): (Option<&str>, Option<&str>) = match step {
                0 => (None, Some("n")),
                1 => (Some("c.txt"), Some("c2.txt")),
                2 => (Some("a.txt"), Some("b.txt")),
                _ => (Some("z.txt"), None),
            };
            let applicable = match kind {
                Kind::Injected => true,
                Kind::Changed => source.is_some(),
                Kind::TargetExists => target.is_some(),
            };
            if !applicable {
                continue;
            }
            f.ide
                .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
                    if rollback || index != step {
                        return Fault::None;
                    }
                    match kind {
                        Kind::Injected => Fault::Fail("no space left on device (injected)".into()),
                        Kind::Changed => {
                            fs::write(root.join(source.unwrap()), "changed underneath\n").unwrap();
                            Fault::None
                        }
                        Kind::TargetExists => {
                            fs::write(root.join(target.unwrap()), "someone else's\n").unwrap();
                            Fault::None
                        }
                    }
                })));
            let txn = f.approve(id).unwrap();
            let notices = f.finish(txn);
            let outcomes = f.outcomes(txn);
            assert!(
                notices
                    .iter()
                    .any(|n| n.contains(&format!("step {} of 4 failed", step + 1))),
                "{kind:?} {step}: {notices:?}"
            );
            for (i, o) in outcomes.iter().enumerate() {
                if i < step {
                    assert_eq!(*o, OpOutcome::RolledBack, "{kind:?} {step}: op {i}");
                } else {
                    assert!(
                        matches!(o, OpOutcome::NotApplied(_)),
                        "{kind:?} {step}: op {i} {o:?}"
                    );
                }
            }
            // The tree is what it was, except what the fault itself wrote.
            let mut expected = original.clone();
            match (kind, source, target) {
                (Kind::Changed, Some(s), _) => {
                    for e in expected.iter_mut().filter(|e| e.0 == s) {
                        e.1 = Some("changed underneath\n".into());
                    }
                }
                (Kind::TargetExists, _, Some(t)) => {
                    expected.push((t.into(), Some("someone else's\n".into())));
                    expected.sort();
                }
                _ => {}
            }
            assert_eq!(f.tree(), expected, "{kind:?} {step}");
            assert_eq!(
                f.text_of("t.txt"),
                None,
                "the text edit was undone and its buffer closed"
            );
            assert_eq!(f.journals(), 0);
        }
    }
}

/// Rollback never overwrites what changed after a step ran.
#[test]
fn rollback_leaves_content_that_changed_after_the_step() {
    let mut f = fixture();
    let proposal = f.mixed();
    let id = f.submit(agent(1), &proposal);
    let root = f.root.clone();
    f.ide
        .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
            match (rollback, index) {
                (false, 3) => Fault::Fail("injected".into()),
                // Rollback steps run newest first: 0 undoes the move, 1 the
                // copy. Someone edits the copy before it is removed.
                (true, 1) => {
                    fs::write(root.join("c2.txt"), "edited copy\n").unwrap();
                    Fault::None
                }
                _ => Fault::None,
            }
        })));
    let txn = f.approve(id).unwrap();
    f.finish(txn);
    let outcomes = f.outcomes(txn);
    assert_eq!(outcomes[0], OpOutcome::RolledBack);
    assert!(
        matches!(&outcomes[1], OpOutcome::NotRolledBack(why) if why.contains("changed")),
        "{outcomes:?}"
    );
    assert_eq!(outcomes[2], OpOutcome::RolledBack);
    assert_eq!(
        fs::read_to_string(f.root.join("c2.txt")).unwrap(),
        "edited copy\n"
    );
    assert!(f.root.join("a.txt").exists() && !f.root.join("b.txt").exists());
}

/// The process dies before each step: the next start shows the change
/// with each operation's state; rolling back restores the tree, keeping
/// leaves it.
#[test]
fn an_interrupted_change_is_offered_at_the_next_start() {
    for crash_at in 0..=4usize {
        for choice in [InterruptedChoice::RollBack, InterruptedChoice::Keep] {
            let mut f = fixture();
            let original = f.tree();
            let proposal = f.mixed();
            let id = f.submit(agent(1), &proposal);
            f.ide
                .set_proposal_fault_hook(Some(Arc::new(move |index, rollback| {
                    if !rollback && index == crash_at {
                        Fault::Crash
                    } else {
                        Fault::None
                    }
                })));
            let txn = f.approve(id).unwrap();
            f.finish(txn);
            if crash_at == 4 {
                // Past the last step there is nothing to interrupt.
                assert_eq!(f.journals(), 0);
                continue;
            }
            assert_eq!(f.journals(), 1);
            let after_crash = f.tree();
            // A new session on the same configuration.
            let config = f.config.clone();
            let root = f.root.clone();
            // The old session ends before the new one starts.
            let other = open(&config.with_file_name("other-config"), &root);
            drop(std::mem::replace(&mut f.ide, other));
            f.ide = open(&config, &root);
            let changes = f.ide.interrupted_changes().to_vec();
            assert_eq!(changes.len(), 1, "{crash_at}");
            assert!(
                f.ide
                    .resolve_interrupted_change(&changes[0].key, InterruptedChoice::Complete)
                    .is_err(),
                "only a save can be completed"
            );
            let states: Vec<&OpOutcome> = changes[0].ops.iter().map(|(_, s)| s).collect();
            for (i, s) in states.iter().enumerate() {
                if i < crash_at {
                    assert_eq!(**s, OpOutcome::Applied, "{crash_at} op {i}");
                } else {
                    assert_eq!(**s, OpOutcome::Pending, "{crash_at} op {i}");
                }
            }
            assert!(changes[0].text.is_some());
            let rolled = f
                .ide
                .resolve_interrupted_change(&changes[0].key, choice)
                .unwrap();
            match choice {
                InterruptedChoice::Keep => {
                    assert!(rolled.is_none());
                    assert_eq!(f.tree(), after_crash);
                }
                InterruptedChoice::RollBack => {
                    f.finish(rolled.unwrap());
                    assert_eq!(f.tree(), original, "{crash_at}");
                }
                InterruptedChoice::Complete => unreachable!("not offered"),
            }
            assert_eq!(f.journals(), 0);
            assert!(f.ide.interrupted_changes().is_empty());
        }
    }
}

/// Every module of the core that writes a file or changes a document's
/// text without the commit function is a reviewed list; the modules that
/// serve agents never do, and reach documents only through a proposal.
#[test]
fn writers_are_enumerated_and_agents_only_propose() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let disk = [
        "fs::write(",
        "create_new(true)",
        "fs::rename(",
        "remove_file(",
        "remove_dir(",
        "remove_dir_all(",
        "rename_no_replace(",
        "write_config_file(",
        "write_flushed(",
    ];
    let text = [
        ".text.apply(",
        ".text\n                .apply(",
        "replace_ranges(",
        "replace_all_text(",
    ];
    let mut lines = Vec::new();
    let mut files: Vec<PathBuf> = fs::read_dir(&src)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Sources may be checked out with CRLF (Windows); the patterns
        // below are written with LF.
        let body = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        // Unit tests write fixtures; only product code counts.
        let product = body.split("#[cfg(test)]\nmod tests").next().unwrap();
        let writes_disk = disk.iter().any(|p| product.contains(p));
        let writes_text = text.iter().any(|p| product.contains(p));
        if name.starts_with("ai_") {
            assert!(
                !writes_disk && !writes_text && !product.contains(".edit("),
                "{name} serves agents and must only propose"
            );
        }
        if writes_disk || writes_text {
            lines.push(format!(
                "{name}{}{}",
                if writes_disk { " disk" } else { "" },
                if writes_text { " text" } else { "" }
            ));
        }
    }
    let table = lines.join("\n") + "\n";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/writers.txt");
    if std::env::var_os("UPDATE_WRITERS").is_some() {
        fs::write(&fixture, &table).unwrap();
    }
    let reviewed = fs::read_to_string(&fixture).unwrap_or_default();
    let reviewed: String = reviewed
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(
        reviewed,
        table,
        "a module writes files or text directly: review it and list it in {}",
        fixture.display()
    );
}

/// A committed mixed proposal is undone as one step: its file operations
/// and its text.
#[test]
fn a_committed_mixed_proposal_undoes_as_one_step() {
    let mut f = fixture();
    let original = f.tree();
    let proposal = f.mixed();
    let id = f.submit(agent(1), &proposal);
    let txn = f.approve(id).unwrap();
    f.finish(txn);
    assert_eq!(f.text_of("t.txt").unwrap(), "ONE\ntwo\n");
    f.ide.undo_resources(txn).unwrap();
    f.finish(txn);
    assert_eq!(
        f.text_of("t.txt"),
        None,
        "the text was undone and its buffer closed"
    );
    // Everything but the deletion is back.
    let mut expected = original;
    expected.retain(|(name, _)| name != "z.txt");
    assert_eq!(f.tree(), expected);
}

/// "Undo Last Multi-File Change" knows a change by its text. The files that
/// were moved or made with it go back too, and nothing does when one of them
/// has newer edits.
#[test]
fn undoing_the_text_of_a_change_undoes_its_files() {
    let mut f = fixture();
    let original = f.tree();
    let proposal = f.mixed();
    let id = f.submit(agent(1), &proposal);
    let txn = f.approve(id).unwrap();
    f.finish(txn);
    let made = f.tree();
    let change = f.ide.transactions().last().unwrap().id;
    let doc = f.ide.transactions().last().unwrap().documents[0].0;
    f.ide.edit(doc, EditCommand::Insert("newer".into()));
    assert!(f.ide.undo_change(change).is_err());
    assert_eq!(f.tree(), made);

    let mut f = fixture();
    let proposal = f.mixed();
    let id = f.submit(agent(1), &proposal);
    let txn = f.approve(id).unwrap();
    f.finish(txn);
    let change = f.ide.transactions().last().unwrap().id;
    f.ide.undo_change(change).unwrap();
    f.finish(txn);
    let mut expected = original;
    expected.retain(|(name, _)| name != "z.txt");
    assert_eq!(f.tree(), expected);
    assert!(f.ide.undone_transactions().is_empty());
}
