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
            contract_version: ide_vcs::CONTRACT_VERSION,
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
    assert_eq!(spec.version, ide_vcs::CONTRACT_VERSION);
    for id in ["sorite.vcs.provider", "sorite.vcs.diff"] {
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
    // Later VCS contracts stay unsupported until their tasks.
    for id in [
        "sorite.vcs.operations",
        "sorite.vcs.history",
        "sorite.vcs.conflicts",
    ] {
        let spec = ide_core::extensions::contracts::CONTRACTS
            .iter()
            .find(|c| c.id == id)
            .unwrap();
        assert!(matches!(
            spec.status,
            ide_core::extensions::contracts::ContractStatus::Unsupported(_)
        ));
    }
}
