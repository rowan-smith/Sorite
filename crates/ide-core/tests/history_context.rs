//! P4-032: history at the point of use. In a Git repository with a known
//! history, the history context of a Rust file counts the file's
//! revisions, finds the symbol at the caret and lists exactly the
//! revisions that changed its lines (followed as lines above it are
//! added), and names the file that changed with it. A synthetic non-Git
//! provider without line-range history gives the file's counts and
//! co-change through the same contract and says the symbol part is
//! unsupported. A long history is read only up to its bound, and a
//! cancelled computation leaves nothing behind.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::history_context::{
    HistoryContext, HistoryContextState, MAX_FILE_REVISIONS, SymbolPart,
};
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions};
use ide_vcs::diff::{Content, Snapshot};
use ide_vcs::model::capabilities;
use ide_vcs::{
    Capability, Change, HistoryPage, HistoryQuery, HistoryScope, Offer, Repository, RevisionChange,
    RevisionDetail, RevisionInfo, StatusContext, StatusReport, VcsError, VcsProvider,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Ann",
            "-c",
            "user.email=ann@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, files: &[(&str, &str)], message: &str) {
    for (file, text) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", message]);
}

fn lib(total_body: &str, other_body: &str, header: &str) -> String {
    format!(
        "{header}pub fn total(values: &[i64]) -> i64 {{\n    {total_body}\n}}\n\npub fn other() -> i64 {{\n    {other_body}\n}}\n"
    )
}

/// One provider (`synthetic`) with three revisions, each changing
/// `f.rs` and `g.txt`, and no line-range history.
#[derive(Debug)]
struct Synthetic;

fn change(n: usize) -> RevisionInfo {
    RevisionInfo {
        id: format!("c{n}"),
        short_id: format!("c{n}"),
        parents: Vec::new(),
        author: "s".into(),
        email: String::new(),
        time: n as i64,
        subject: format!("change {n}"),
        refs: Vec::new(),
        path: None,
    }
}

impl VcsProvider for Synthetic {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn offer(&self) -> Offer {
        Offer {
            contract: ide_vcs::CONTRACT_VERSION,
            capabilities: capabilities(&[
                Capability::Status,
                Capability::Content,
                Capability::History,
            ]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".synthetic"]
    }
    fn probe(&self, dir: &Path) -> Vec<Repository> {
        let storage = dir.join(".synthetic");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![Repository {
            provider: "synthetic".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: Some("change 3".into()),
        }]
    }
    fn status(&self, repo: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        Ok(StatusReport {
            revision: repo.revision.clone(),
            ..StatusReport::default()
        })
    }
    fn content(
        &self,
        _: &Repository,
        path: &Path,
        _: &str,
        _: &StatusContext,
    ) -> Result<Snapshot, VcsError> {
        Ok(Snapshot {
            content: Content::Text(fs::read_to_string(path).unwrap_or_default()),
            token: String::new(),
        })
    }
    fn history(
        &self,
        _: &Repository,
        query: &HistoryQuery,
        _: &StatusContext,
    ) -> Result<HistoryPage, VcsError> {
        assert!(
            !matches!(query.scope, HistoryScope::Lines { .. }),
            "line history was asked of a provider that does not offer it"
        );
        Ok(HistoryPage {
            revisions: (1..=3).rev().map(change).collect(),
            graph: None,
            next: None,
        })
    }
    fn revision(
        &self,
        repo: &Repository,
        id: &str,
        _: &StatusContext,
    ) -> Result<RevisionDetail, VcsError> {
        let n: usize = id[1..]
            .parse()
            .map_err(|_| VcsError::Refused("no".into()))?;
        Ok(RevisionDetail {
            info: change(n),
            committer: "s".into(),
            commit_time: n as i64,
            message: format!("change {n}"),
            message_truncated: false,
            compared_with: String::new(),
            changes: ["f.rs", "g.txt"]
                .iter()
                .map(|p| RevisionChange {
                    path: repo.root.join(p),
                    old_path: None,
                    change: Change::Modified,
                })
                .collect(),
            changes_truncated: false,
        })
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(build: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    build(&root);
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    options.vcs.debounce = Duration::from_millis(20);
    options.vcs_providers = vec![Arc::new(Synthetic)];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn context(&mut self, file: &str, line: u32) -> HistoryContext {
        self.ide.vcs_activate();
        self.settle("the repositories", |ide| {
            !ide.vcs_discovering() && !ide.vcs_repositories().is_empty()
        });
        let doc = self.ide.open_file(&self.root.join(file)).unwrap();
        self.ide.request_history_context(doc, line).unwrap();
        self.settle("the history context", |ide| {
            !matches!(
                ide.history_context().map(|v| &v.state),
                Some(HistoryContextState::Computing)
            )
        });
        match &self.ide.history_context().unwrap().state {
            HistoryContextState::Ready(c) => (**c).clone(),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_symbols_revisions_match_the_known_history_and_co_change_is_counted() {
    let mut f = fixture(|root| {
        git(root, &["init", "-q"]);
        commit(
            root,
            &[
                ("src/lib.rs", &lib("values.iter().sum()", "1", "")),
                ("src/main.rs", "fn main() {}\n"),
            ],
            "Add totals",
        );
        commit(
            root,
            &[
                ("src/lib.rs", &lib("values.iter().copied().sum()", "1", "")),
                ("src/main.rs", "fn main() { }\n"),
            ],
            "Fix totals (#12)",
        );
        commit(
            root,
            &[
                ("src/lib.rs", &lib("values.iter().copied().sum()", "2", "")),
                ("notes.md", "n\n"),
            ],
            "Change other",
        );
        commit(
            root,
            &[
                ("src/lib.rs", &lib("values.iter().sum::<i64>()", "2", "")),
                ("src/main.rs", "fn main() {  }\n"),
            ],
            "Typed sum",
        );
        // Lines above it: `total` moves down but does not change.
        commit(
            root,
            &[(
                "src/lib.rs",
                &lib("values.iter().sum::<i64>()", "2", "//! Totals.\n\n"),
            )],
            "Document the module",
        );
    });
    // The caret in `total`'s body (line 3 after the two-line header).
    let c = f.context("src/lib.rs", 3);
    assert_eq!(c.provider, "git");
    assert_eq!(c.file.revisions, 5);
    assert!(!c.file.capped);
    assert_eq!(c.file.recent, 5);
    assert_eq!(c.file.last.as_ref().unwrap().subject, "Document the module");
    assert_eq!(c.file.last.as_ref().unwrap().author, "Ann");
    let SymbolPart::Ready(s) = &c.symbol else {
        panic!("{:?}", c.symbol);
    };
    assert_eq!(s.name, "total");
    assert_eq!((s.start, s.end), (3, 5));
    let subjects: Vec<&str> = s.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, ["Typed sum", "Fix totals (#12)", "Add totals"]);
    assert_eq!(s.frequency.revisions, 3);
    // No hosted repository was detected: no review links are invented.
    assert!(!c.reviews_linked && s.revisions.iter().all(|r| r.reviews.is_empty()));
    // main.rs changed with it three times; notes.md once (not listed).
    assert_eq!(c.co_changes.len(), 1, "{:?}", c.co_changes);
    assert_eq!(c.co_changes[0].path, f.root.join("src/main.rs"));
    assert_eq!(c.co_changes[0].together, 3);
    assert_eq!(c.co_change_revisions, 5);

    // The same caret line again does nothing; a line in `other` finds it.
    let doc = f.ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    f.ide.request_history_context(doc, 4).unwrap();
    assert!(matches!(
        f.ide.history_context().unwrap().state,
        HistoryContextState::Ready(_)
    ));
    let c = f.context("src/lib.rs", 8);
    let SymbolPart::Ready(s) = &c.symbol else {
        panic!("{:?}", c.symbol);
    };
    assert_eq!(s.name, "other");
    let subjects: Vec<&str> = s.revisions.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, ["Change other", "Add totals"]);
    // Outside every declaration: no symbol.
    let c = f.context("src/lib.rs", 0);
    assert_eq!(c.symbol, SymbolPart::NoSymbol);

    // The symbol's history opens as a history view of its lines.
    let id = f
        .ide
        .vcs_open_line_history(&f.root.join("src/lib.rs"), 3, 5, "total")
        .unwrap();
    f.settle("the line history", |ide| {
        ide.vcs_history(id).is_some_and(|v| !v.loading)
    });
    let view = f.ide.vcs_history(id).unwrap();
    assert_eq!(view.revisions.len(), 3, "{:?}", view.error);
    assert!(view.graph.is_none());
}

#[test]
fn a_provider_without_line_history_still_gives_counts_and_co_change() {
    let mut f = fixture(|root| {
        fs::create_dir_all(root.join(".synthetic")).unwrap();
        fs::write(root.join("f.rs"), "fn f() {\n    1\n}\n").unwrap();
    });
    let c = f.context("f.rs", 1);
    assert_eq!(c.provider, "synthetic");
    assert_eq!(c.file.revisions, 3);
    assert!(
        matches!(&c.symbol, SymbolPart::Unsupported(why) if why.contains("synthetic")),
        "{:?}",
        c.symbol
    );
    assert_eq!(c.co_changes.len(), 1);
    assert_eq!(c.co_changes[0].path, f.root.join("g.txt"));
    assert_eq!(c.co_changes[0].together, 3);
    let err = f
        .ide
        .vcs_open_line_history(&f.root.join("f.rs"), 1, 3, "f")
        .unwrap_err();
    assert!(err.contains("no history of lines"), "{err}");
}

#[test]
fn a_long_history_is_read_to_its_bound_and_cancelling_leaves_nothing() {
    let mut f = fixture(|root| {
        git(root, &["init", "-q"]);
        // 600 revisions of one file, written in one fast-import stream.
        let mut stream = String::new();
        for i in 1..=600 {
            let text = format!("pub fn n() -> i64 {{\n    {i}\n}}\n");
            let message = format!("change {i}\n");
            stream.push_str(&format!(
                "commit refs/heads/main\ncommitter Ann <ann@example.invalid> {} +0000\ndata {}\n{message}",
                1_700_000_000 + i,
                message.len()
            ));
            stream.push_str(&format!("M 644 inline n.rs\ndata {}\n{text}\n", text.len()));
        }
        let mut child = Command::new("git")
            .current_dir(root)
            .args(["fast-import", "--quiet"])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", root)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stream.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
        git(root, &["checkout", "-q", "main"]);
    });
    let started = Instant::now();
    let c = f.context("n.rs", 1);
    println!(
        "600-revision file: history context in {:?}",
        started.elapsed()
    );
    assert_eq!(c.file.revisions, MAX_FILE_REVISIONS);
    assert!(c.file.capped);
    let SymbolPart::Ready(s) = &c.symbol else {
        panic!("{:?}", c.symbol);
    };
    assert_eq!(
        s.frequency.revisions,
        ide_core::history_context::MAX_SYMBOL_REVISIONS
    );
    assert!(s.frequency.capped);
    assert_eq!(s.revisions.len(), ide_core::history_context::MAX_LISTED);

    // Cancel right after asking: nothing is kept.
    let doc = f.ide.open_file(&f.root.join("n.rs")).unwrap();
    f.ide.refresh_history_context(doc, 1).unwrap();
    f.ide.clear_history_context();
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(f.ide.history_context().is_none());
}
