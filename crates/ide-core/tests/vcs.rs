//! Phase 3 task 006: version control in the core. Nothing runs before a
//! consumer activates it; then repositories are discovered, status is read
//! through the provider and indexed per path (folders summarise), the
//! watcher refreshes it, ignore rules are explained and a reviewed rule
//! proposed, a synthetic second provider shares a mixed workspace, and
//! removing a folder or closing the workspace cancels and forgets.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::vcs::RepoStatus;
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions};
use ide_vcs::model::capabilities;
use ide_vcs::{
    Capability, Change, FileStatus, Label, Offer, Repository, StatusContext, StatusReport,
    VcsError, VcsProvider,
};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// Repositories are folders holding `.synthetic/`; every file listed in
/// `.synthetic/status` is modified.
#[derive(Debug)]
struct Synthetic;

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
            capabilities: capabilities(&[Capability::Status]),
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
            revision: Some("change 7".into()),
        }]
    }
    fn status(&self, repo: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        let text = fs::read_to_string(repo.storage.join("status")).unwrap_or_default();
        Ok(StatusReport {
            files: text
                .lines()
                .map(|l| FileStatus {
                    path: repo.root.join(l),
                    is_dir: false,
                    change: Change::Modified,
                    states: vec![Label::new("synthetic.pending", "Pending")],
                })
                .collect(),
            revision: repo.revision.clone(),
            ..StatusReport::default()
        })
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-q"]);
    fs::write(root.join("src/a.txt"), "one\n").unwrap();
    fs::write(root.join("src/b.txt"), "two\n").unwrap();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    // A synthetic repository nested in the Git one.
    let depot = root.join("depot");
    fs::create_dir_all(depot.join(".synthetic")).unwrap();
    fs::write(depot.join("asset.bin"), "x").unwrap();
    fs::write(depot.join(".synthetic/status"), "asset.bin\n").unwrap();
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
        base,
        root,
        ide,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&self.ide) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:#?}",
                self.ide.vcs_repositories()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ready(&mut self) {
        self.settle("every status", |ide| {
            let repos = ide.vcs_repositories();
            !ide.vcs_discovering()
                && !repos.is_empty()
                && repos
                    .iter()
                    .all(|r| !r.refreshing && !matches!(r.status, RepoStatus::Loading))
        });
    }
}

#[test]
fn nothing_runs_until_activated_then_status_is_indexed_and_refreshed() {
    let mut f = fixture();
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!f.ide.vcs_active());
    assert!(f.ide.vcs_repositories().is_empty());
    assert_eq!(f.ide.vcs_live_processes(), 0);

    fs::write(f.root.join("src/a.txt"), "changed\n").unwrap();
    fs::write(f.root.join("new.txt"), "n\n").unwrap();
    f.ide.vcs_activate();
    f.ready();
    let repos = f.ide.vcs_repositories();
    assert_eq!(repos.len(), 2, "{repos:#?}");
    let outer = &repos[0];
    assert_eq!((outer.provider.as_str(), &outer.root), ("git", &f.root));
    assert_eq!(outer.revision.as_deref(), Some("main"));
    assert!(outer.capabilities.contains(&"ignore"));
    assert!(
        outer
            .provider_capabilities
            .iter()
            .any(|c| c.id == "git.index")
    );
    let depot = &repos[1];
    assert_eq!(depot.provider, "synthetic");
    assert_eq!(depot.capabilities, ["status"]);
    assert!(depot.provider_capabilities.is_empty());

    let a = f.ide.vcs_path_status(&f.root.join("src/a.txt")).unwrap();
    assert_eq!(a.change, Change::Modified);
    assert!(!a.inherited);
    let src = f.ide.vcs_path_status(&f.root.join("src")).unwrap();
    assert!(src.inherited && src.change == Change::Modified);
    assert_eq!(
        f.ide
            .vcs_path_status(&f.root.join("new.txt"))
            .unwrap()
            .change,
        Change::Untracked
    );
    assert!(f.ide.vcs_path_status(&f.root.join("src/b.txt")).is_none());
    // The nested synthetic repository owns its files: Git's untracked
    // `depot/` is not shown as Git's.
    let asset = f
        .ide
        .vcs_path_status(&f.root.join("depot/asset.bin"))
        .unwrap();
    assert_eq!(asset.provider, "synthetic");
    assert_eq!(
        f.ide.vcs_owner(&f.root.join("depot/x")).unwrap().provider,
        "synthetic"
    );
    let depot_dir = f.ide.vcs_path_status(&f.root.join("depot")).unwrap();
    assert_eq!(depot_dir.provider, "synthetic");
    assert!(depot_dir.inherited);
    assert_eq!(
        f.ide.vcs_changes("git", &f.root).len(),
        2,
        "{:?}",
        f.ide.vcs_changes("git", &f.root)
    );

    // The watcher refreshes: staging in a terminal changes the index.
    let version = f.ide.vcs_version();
    git(&f.root, &["add", "src/a.txt"]);
    let a_txt = f.root.join("src/a.txt");
    f.settle("the staged state", |ide| {
        ide.vcs_version() > version
            && ide
                .vcs_path_status(&a_txt)
                .is_some_and(|s| s.states.iter().any(|l| l.id == "git.staged"))
    });
    // A new file in a watched folder.
    fs::write(f.root.join("later.txt"), "l\n").unwrap();
    let later = f.root.join("later.txt");
    f.settle("later.txt untracked", |ide| {
        ide.vcs_path_status(&later).is_some()
    });
    // A change in a folder nobody expanded (not watched) is seen when the
    // window regains focus.
    fs::write(f.root.join("src/b.txt"), "changed\n").unwrap();
    f.ide.check_external_changes_async();
    let b_txt = f.root.join("src/b.txt");
    f.settle("b.txt modified", |ide| {
        ide.vcs_path_status(&b_txt).is_some()
    });
    f.ready();
    assert_eq!(f.ide.vcs_live_processes(), 0, "status runs finish");
}

#[test]
fn an_ignore_rule_is_added_to_a_file_with_windows_line_endings() {
    let mut f = fixture();
    let ignore = f.root.join(".gitignore");
    fs::write(&ignore, "*.log\r\n*.tmp\r\n").unwrap();
    f.ide.vcs_activate();
    f.ready();
    fs::write(f.root.join("src/one.txt"), "x").unwrap();
    let proposal = f
        .ide
        .vcs_propose_ignore(&f.root.join("src/one.txt"), false)
        .unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    f.ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert!(f.ide.save_all().is_empty());
    f.settle("the save", |_| {
        fs::read_to_string(&ignore).is_ok_and(|t| t.contains("one"))
    });
    assert_eq!(
        fs::read_to_string(&ignore).unwrap(),
        "*.log\r\n*.tmp\r\n/src/one.txt\r\n"
    );
}

#[test]
fn ignore_rules_are_explained_proposed_and_stop_at_other_repositories() {
    let mut f = fixture();
    fs::write(f.root.join("debug.log"), "x").unwrap();
    fs::write(f.root.join("depot/inner.log"), "x").unwrap();
    let why = f
        .ide
        .vcs_explain_ignore(&f.root.join("debug.log"), false)
        .unwrap();
    assert_eq!(why.source, f.root.join(".gitignore"));
    assert_eq!((why.line, why.pattern.as_str()), (1, "*.log"));
    // Before the registry is known Git's rules reach into the folder; once
    // it is, the synthetic repository is its own boundary.
    f.ide.vcs_activate();
    f.ready();
    assert!(
        f.ide
            .vcs_explain_ignore(&f.root.join("depot/inner.log"), false)
            .is_none()
    );
    assert!(
        !f.ide
            .exclusions()
            .status(&f.root.join("depot/inner.log"), false)
            .ignored()
    );
    assert!(
        f.ide
            .exclusions()
            .status(&f.root.join("debug.log"), false)
            .ignored()
    );

    // A reviewed edit appends the rule; nothing is written until applied.
    fs::write(f.root.join("src/tmp.txt"), "x").unwrap();
    let proposal = f
        .ide
        .vcs_propose_ignore(&f.root.join("src/tmp.txt"), false)
        .unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join(".gitignore")).unwrap(),
        "*.log\n"
    );
    assert_eq!(proposal.changes.len(), 1);
    assert_eq!(proposal.changes[0].edits[0].new_text, "/src/tmp.txt\n");
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    f.ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert!(f.ide.save_all().is_empty());
    let tmp = f.root.join("src/tmp.txt");
    f.settle("the new rule", |ide| {
        ide.exclusions().status(&tmp, false).ignored()
    });
    assert_eq!(
        fs::read_to_string(f.root.join(".gitignore")).unwrap(),
        "*.log\n/src/tmp.txt\n"
    );
    // Not in a repository of a provider with rules: nothing to propose.
    assert!(
        f.ide
            .vcs_propose_ignore(&f.root.join("depot/asset.bin"), false)
            .is_err()
    );
    assert!(
        f.ide
            .vcs_propose_ignore(&f.base.join("elsewhere"), false)
            .is_err()
    );
}

#[test]
fn closing_or_removing_folders_cancels_and_forgets() {
    let mut f = fixture();
    let second = f.base.join("second");
    fs::create_dir_all(&second).unwrap();
    git(&second, &["init", "-q"]);
    f.ide.add_roots(vec![second.clone()]).unwrap();
    f.settle("both roots", |ide| ide.roots().len() == 2);
    f.ide.vcs_activate();
    f.ready();
    assert!(f.ide.vcs_repositories().iter().any(|r| r.root == second));

    let id = f
        .ide
        .roots()
        .iter()
        .find(|r| r.root() == second)
        .unwrap()
        .id();
    f.ide.remove_root(id).unwrap();
    let gone = second.clone();
    f.settle("the removed root forgotten", |ide| {
        ide.vcs_repositories().iter().all(|r| r.root != gone)
    });
    f.ready();
    assert!(f.ide.vcs_repositories().iter().any(|r| r.root == f.root));

    f.ide.vcs_deactivate();
    assert!(f.ide.vcs_repositories().is_empty());
    assert!(
        f.ide
            .vcs_path_status(&f.root.join("depot/asset.bin"))
            .is_none()
    );
    assert_eq!(f.ide.vcs_live_processes(), 0);
}

#[test]
fn the_provider_contract_is_listed_at_the_version_this_build_implements() {
    let spec = ide_core::extensions::contracts::CONTRACTS
        .iter()
        .find(|c| c.id == "sorite.vcs.provider")
        .unwrap();
    assert_eq!(spec.contract_version(), ide_vcs::CONTRACT_VERSION);
    for id in [
        "sorite.vcs.provider",
        "sorite.vcs.diff",
        "sorite.vcs.operations",
        "sorite.vcs.history",
        "sorite.vcs.conflicts",
    ] {
        let spec = ide_core::extensions::contracts::CONTRACTS
            .iter()
            .find(|c| c.id == id)
            .unwrap();
        assert_eq!(
            spec.status,
            ide_core::extensions::contracts::ContractStatus::Implemented,
            "{id}"
        );
    }
}

/// A provider whose status reads are slow and counted, and fail on demand:
/// repositories are folders holding `.counted/`.
#[derive(Debug, Default)]
struct Counted {
    calls: std::sync::atomic::AtomicU32,
    running: std::sync::atomic::AtomicU32,
    most_at_once: std::sync::atomic::AtomicU32,
    fail: std::sync::atomic::AtomicBool,
}

impl VcsProvider for Counted {
    fn id(&self) -> &str {
        "counted"
    }
    fn label(&self) -> &str {
        "Counted"
    }
    fn offer(&self) -> Offer {
        Offer {
            contract: ide_vcs::CONTRACT_VERSION,
            capabilities: capabilities(&[Capability::Status]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".counted"]
    }
    fn probe(&self, dir: &Path) -> Vec<Repository> {
        let storage = dir.join(".counted");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![Repository {
            provider: "counted".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: None,
        }]
    }
    fn status(&self, _: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        use std::sync::atomic::Ordering::SeqCst;
        self.calls.fetch_add(1, SeqCst);
        let now = self.running.fetch_add(1, SeqCst) + 1;
        self.most_at_once.fetch_max(now, SeqCst);
        std::thread::sleep(Duration::from_millis(40));
        self.running.fetch_sub(1, SeqCst);
        if self.fail.load(SeqCst) {
            return Err(VcsError::Failed("broken on purpose".into()));
        }
        Ok(StatusReport::default())
    }
}

fn counted_fixture(
    provider: Arc<Counted>,
    focus_interval: Duration,
) -> (tempfile::TempDir, PathBuf, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join(".counted")).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    options.vcs.debounce = Duration::from_millis(20);
    options.vcs.focus_interval = focus_interval;
    options.vcs.retry_base = Duration::from_millis(300);
    options.vcs.retry_max = Duration::from_millis(600);
    options.vcs_providers = vec![provider];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    (dir, root, ide)
}

fn run_for(ide: &mut Ide, how_long: Duration, mut each: impl FnMut(&mut Ide, u32)) {
    let end = Instant::now() + how_long;
    let mut i = 0;
    while Instant::now() < end {
        each(ide, i);
        i += 1;
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Regression (Windows console windows): every status launch flashed a
/// window that took focus, the window regained it, and focus refreshed
/// every status again. Focus and watcher storms must fold into a bounded
/// number of reads, never more than one in flight per repository.
#[test]
fn focus_and_change_storms_fold_into_one_read_at_a_time() {
    use std::sync::atomic::Ordering::SeqCst;
    let provider = Arc::new(Counted::default());
    let (_dir, root, mut ide) = counted_fixture(Arc::clone(&provider), Duration::from_millis(400));
    ide.vcs_activate();
    run_for(&mut ide, Duration::from_millis(500), |_, _| {});
    let first = provider.calls.load(SeqCst);
    assert!(first >= 1, "the first read ran");

    // Two seconds of focus changes every few milliseconds, with files
    // changing in the repository at the same time.
    run_for(&mut ide, Duration::from_secs(2), |ide, i| {
        ide.check_external_changes_async();
        if i % 4 == 0 {
            fs::write(root.join(format!("f{}.txt", i % 8)), i.to_string()).unwrap();
        }
    });
    run_for(&mut ide, Duration::from_millis(800), |_, _| {});
    let calls = provider.calls.load(SeqCst) - first;
    let counters = ide.vcs_counters();
    assert_eq!(
        provider.most_at_once.load(SeqCst),
        1,
        "one read at a time per repository"
    );
    // Each read takes 40 ms: an unfolded storm would be hundreds.
    assert!(calls <= 40, "{calls} reads for a 2 s storm: {counters:?}");
    assert!(counters.focus_coalesced > 50, "{counters:?}");
    // Whether watcher-driven requests fold too depends on when the OS
    // delivers file events relative to the 40 ms reads (a CI runner saw
    // none arrive during a read); the bound on `calls` above is the
    // guarantee.
    assert_eq!(ide.vcs_live_processes(), 0);
}

/// A repository whose status keeps failing is not read again on every
/// change: automatic reads back off, the failure is shown, and asking to
/// refresh tries again at once.
#[test]
fn failing_reads_back_off_instead_of_retrying_in_a_loop() {
    use std::sync::atomic::Ordering::SeqCst;
    let provider = Arc::new(Counted::default());
    provider.fail.store(true, SeqCst);
    // Focus may refresh every 20 ms here: only the back-off holds reads.
    let (_dir, root, mut ide) = counted_fixture(Arc::clone(&provider), Duration::from_millis(20));
    ide.vcs_activate();
    // The first read fails; a loaded runner may take a while to finish it.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ide
        .vcs_repositories()
        .first()
        .is_some_and(|r| matches!(r.status, RepoStatus::Failed(_)))
    {
        assert!(Instant::now() < deadline, "{:?}", ide.vcs_repositories());
        run_for(&mut ide, Duration::from_millis(50), |_, _| {});
    }
    assert!(matches!(
        ide.vcs_repositories()[0].status,
        RepoStatus::Failed(ref m) if m.contains("broken on purpose")
    ));
    let first = provider.calls.load(SeqCst);
    // Focus changes and file changes every few milliseconds for 2 s.
    run_for(&mut ide, Duration::from_secs(2), |ide, i| {
        ide.check_external_changes_async();
        if i % 2 == 0 {
            fs::write(root.join("f.txt"), i.to_string()).unwrap();
        }
    });
    let calls = provider.calls.load(SeqCst) - first;
    let counters = ide.vcs_counters();
    // Back-off 300 ms, then 600 ms (capped): about four reads in 2 s.
    assert!(
        calls <= 6,
        "{calls} reads of a failing repository: {counters:?}"
    );
    assert!(
        counters.held_back > 0 && counters.retries > 0,
        "{counters:?}"
    );

    provider.fail.store(false, SeqCst);
    let before = provider.calls.load(SeqCst);
    ide.vcs_refresh();
    run_for(&mut ide, Duration::from_millis(300), |_, _| {});
    assert!(
        provider.calls.load(SeqCst) > before,
        "refresh reads at once"
    );
    assert!(matches!(
        ide.vcs_repositories()[0].status,
        RepoStatus::Ready(_)
    ));
}

/// 036: the AI's changes context comes through the provider-neutral
/// interfaces, so a mixed workspace shares each repository's changes with
/// its own provider, revision and labels; Git-only labels (staged) appear
/// only for Git's files, and the synthetic provider's only for its own.
#[test]
fn ai_changes_context_covers_git_and_the_synthetic_provider() {
    use ide_core::ai::host::{AiHost, ContextRequest};
    let mut f = fixture();
    fs::write(f.root.join("src/a.txt"), "changed\n").unwrap();
    git(&f.root, &["add", "src/a.txt"]);
    f.ide.vcs_activate();
    f.ready();
    let text = f.ide.ai_context(&ContextRequest::VcsChanges).unwrap().text;
    let (git_part, synthetic_part) = text.split_once("repository depot").unwrap();
    assert!(
        git_part.contains("repository . (provider: Git, revision: main)"),
        "{text}"
    );
    assert!(git_part.contains("modified src/a.txt [Staged]"), "{text}");
    assert!(
        synthetic_part.contains("(provider: Synthetic, revision: change 7)"),
        "{text}"
    );
    assert!(
        synthetic_part.contains("modified depot/asset.bin [Pending]"),
        "{text}"
    );
    // Each provider's labels stay with its own files; its storage is
    // never named.
    assert!(!git_part.contains("Pending") && !synthetic_part.contains("Staged"));
    assert!(!text.contains(".synthetic"), "{text}");
}

/// Measurement (P4H-009): what version control costs Sorite's main thread
/// in a large repository when one file, and when thousands, changed.
#[test]
#[ignore = "measurement"]
fn measure_a_large_repository() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    let file = |i: usize| root.join(format!("d{}/e{}/f{i}.rs", i % 40, i % 400));
    let write = |i: usize, text: &str| {
        fs::create_dir_all(file(i).parent().unwrap()).unwrap();
        fs::write(file(i), text).unwrap();
    };
    for i in 0..20_000 {
        write(i, "fn a() {}\n");
    }
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "all"]);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.vcs_activate();
    let until = |ide: &mut Ide, what: &str, changes: usize| {
        let (began, mut turns) = (Instant::now(), Vec::new());
        loop {
            let turn = Instant::now();
            ide.poll(turn);
            turns.push(turn.elapsed());
            let repos = ide.vcs_repositories();
            let read = repos.first().map(|r| ide.vcs_changes("git", &r.root).len());
            if read == Some(changes) && turns.len() > 20 {
                break;
            }
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "{what}: {read:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        turns.sort();
        println!(
            "{what}: {changes} changes after {:?}, longest turns {:?}",
            began.elapsed(),
            &turns[turns.len() - 3..]
        );
    };
    until(&mut ide, "opened", 0);
    write(1, "fn b() {}\n");
    ide.vcs_refresh();
    until(&mut ide, "one file", 1);
    for i in 0..4_000 {
        write(i, "fn b() {}\n");
        write(20_000 + i, "fn new() {}\n");
    }
    ide.vcs_refresh();
    until(&mut ide, "8,000 files", 8_000);
    write(5_000, "fn b() {}\n");
    ide.vcs_refresh();
    until(&mut ide, "one more", 8_001);
}
