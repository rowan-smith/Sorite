//! EM-009: Git is the bundled extension `sorite.git`, binding the version
//! control contracts to the compiled-in Git provider. With it enabled
//! nothing changes; disabled, Git repositories are unmanaged folders, no
//! Git process, status, marker or probe remains, and the version control
//! infrastructure keeps serving another provider (a synthetic one here).
//! Enabling it again restores everything; a disable is remembered.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extensions::Lifecycle;
use ide_core::text::EditCommand;
use ide_core::vcs::RepoStatus;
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

fn options(base: &Path) -> IdeOptions {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(20);
    options.vcs_providers = vec![Arc::new(Synthetic)];
    options
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-q"]);
    fs::write(root.join("src/a.txt"), "one\ntwo\n").unwrap();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    fs::write(root.join("src/a.txt"), "one\nTWO\n").unwrap();
    let depot = root.join("depot");
    fs::create_dir_all(depot.join(".synthetic")).unwrap();
    fs::write(depot.join("asset.bin"), "x").unwrap();
    fs::write(depot.join(".synthetic/status"), "asset.bin\n").unwrap();
    let mut ide = Ide::new(options(&base));
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        base,
        root,
        ide,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&mut self.ide) {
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

    /// Discovery finished and every repository's status is read; returns
    /// the providers of the repositories found.
    fn ready(&mut self) -> Vec<String> {
        self.settle("every status", |ide| {
            let repos = ide.vcs_repositories();
            !ide.vcs_discovering()
                && !repos.is_empty()
                && repos
                    .iter()
                    .all(|r| !r.refreshing && !matches!(r.status, RepoStatus::Loading))
        });
        let mut providers: Vec<String> = self
            .ide
            .vcs_repositories()
            .into_iter()
            .map(|r| r.provider)
            .collect();
        providers.sort();
        providers
    }
}

fn provider_ids(ide: &Ide) -> Vec<String> {
    ide.vcs_providers().into_iter().map(|p| p.id).collect()
}

#[test]
fn git_is_a_bundled_extension_that_binds_the_version_control_contracts() {
    let mut f = fixture();
    let record = f.ide.extensions().get("sorite.git").expect("sorite.git");
    assert_eq!(
        record.source,
        ide_core::extensions::ExtensionSource::Bundled
    );
    assert!(record.is_enabled());
    assert_eq!(record.lifecycle, Lifecycle::Inactive, "lazy until used");
    assert_eq!(provider_ids(&f.ide), ["git", "synthetic"]);
    // Nothing has started.
    assert_eq!(f.ide.vcs_live_processes(), 0);
    assert!(!f.ide.toolchains_active().contains(&"git".to_owned()));

    f.ide.vcs_activate();
    assert_eq!(
        f.ide.extensions().get("sorite.git").unwrap().lifecycle,
        Lifecycle::Active,
        "turning version control on wakes it"
    );
    let bindings: Vec<_> = f
        .ide
        .capability_states()
        .iter()
        .filter(|c| c.extension == "sorite.git")
        .cloned()
        .collect();
    let mut contracts: Vec<&str> = bindings
        .iter()
        .map(|c| c.binding.contract.as_str())
        .collect();
    contracts.sort();
    assert_eq!(
        contracts,
        [
            "sorite.vcs.conflicts",
            "sorite.vcs.diff",
            "sorite.vcs.history",
            "sorite.vcs.operations",
            "sorite.vcs.provider"
        ]
    );
    for b in &bindings {
        assert_eq!(
            b.status,
            ide_extensions::contracts::BindingStatus::Available,
            "{}",
            b.binding.contract
        );
    }
    // The provider header keeps its id (the alias of sorite.git/git).
    let headers: Vec<String> = f
        .ide
        .provider_headers()
        .iter()
        .map(|h| h.id.to_string())
        .collect();
    assert!(
        headers.contains(&"sorite.vcs/git".to_owned()),
        "{headers:?}"
    );
    assert_eq!(f.ready(), ["git", "synthetic"], "behaviour unchanged");
}

#[test]
fn disabling_git_leaves_unmanaged_folders_and_the_other_provider_working() {
    let mut f = fixture();
    f.ide.vcs_activate();
    assert_eq!(f.ready(), ["git", "synthetic"]);
    let a = f.root.join("src/a.txt");
    let asset = f.root.join("depot/asset.bin");
    let doc = f.ide.open_file(&a).unwrap();
    f.settle("Git markers", |ide| ide.vcs_document_changes(doc).is_some());
    assert_eq!(f.ide.vcs_path_status(&a).unwrap().provider, "git");
    f.settle("Git's probes", |ide| {
        ide.toolchains_active().contains(&"git".to_owned())
    });

    let log = f.root.join("build.log");
    assert!(f.ide.exclusions().status(&log, false).ignored());

    f.ide.set_extension_enabled("sorite.git", false).unwrap();
    assert_eq!(provider_ids(&f.ide), ["synthetic"]);
    assert!(
        !f.ide.exclusions().status(&log, false).ignored(),
        ".gitignore no longer applies"
    );
    assert!(
        f.ide.vcs_path_status(&a).is_none(),
        "its statuses go at once"
    );
    assert!(
        f.ide.vcs_document_changes(doc).is_none(),
        "and its change markers"
    );
    assert_eq!(f.ready(), ["synthetic"], "Git repositories are unmanaged");
    assert!(f.ide.vcs_owner(&a).is_none());
    // The synthetic provider still serves its repository.
    let status = f.ide.vcs_path_status(&asset).expect("synthetic status");
    assert_eq!(status.provider, "synthetic");
    assert_eq!(status.change, Change::Modified);
    // No Git process, probe or watcher folder remains; editing the file
    // brings nothing back.
    f.settle("no Git process", |ide| ide.vcs_live_processes() == 0);
    assert!(!f.ide.toolchains_active().contains(&"git".to_owned()));
    f.ide.edit(doc, EditCommand::Type("x".into()));
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    assert!(f.ide.vcs_document_changes(doc).is_none());
    assert_eq!(f.ide.vcs_live_processes(), 0);
    let record = f.ide.extensions().get("sorite.git").unwrap();
    assert_eq!(record.lifecycle, Lifecycle::Disabled);
    assert!(record.teardown.is_none());
    // Turning version control on again does not wake it or Git.
    f.ide.vcs_refresh();
    assert_eq!(f.ready(), ["synthetic"]);
    assert_eq!(
        f.ide.extensions().get("sorite.git").unwrap().lifecycle,
        Lifecycle::Disabled
    );

    // Enabling restores repositories, statuses and markers.
    f.ide.set_extension_enabled("sorite.git", true).unwrap();
    assert_eq!(provider_ids(&f.ide), ["git", "synthetic"]);
    assert_eq!(f.ready(), ["git", "synthetic"]);
    assert_eq!(f.ide.vcs_path_status(&a).unwrap().provider, "git");
    f.settle("Git markers again", |ide| {
        ide.vcs_document_changes(doc).is_some()
    });
    assert!(f.ide.toolchains_active().contains(&"git".to_owned()));
    assert!(f.ide.exclusions().status(&log, false).ignored());
}

#[test]
fn a_disabled_git_stays_out_in_the_next_session() {
    let mut f = fixture();
    f.ide.set_extension_enabled("sorite.git", false).unwrap();
    drop(std::mem::replace(&mut f.ide, Ide::new(options(&f.base))));
    f.ide.open_workspace(&f.root).unwrap();
    assert!(!f.ide.extensions().get("sorite.git").unwrap().is_enabled());
    assert_eq!(provider_ids(&f.ide), ["synthetic"]);
    f.ide.vcs_activate();
    assert_eq!(f.ready(), ["synthetic"]);
    assert!(f.ide.vcs_path_status(&f.root.join("src/a.txt")).is_none());
    assert!(!f.ide.toolchains_active().contains(&"git".to_owned()));
    assert!(
        !f.ide
            .exclusions()
            .status(&f.root.join("x.log"), false)
            .ignored()
    );
    // The toolchain listing does not probe for Git either.
    f.ide.toolchains_activate_all();
    assert!(!f.ide.toolchains_active().contains(&"git".to_owned()));
    assert_eq!(f.ide.vcs_live_processes(), 0);
}
