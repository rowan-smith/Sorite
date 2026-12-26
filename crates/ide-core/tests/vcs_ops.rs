//! Phase 3 task 008: the shared operation framework in the core. A
//! synthetic provider runs one confirmed operation through it; Git
//! operations target the repository that owns the path in a mixed
//! workspace; the core refuses unconfirmed risky plans, plans that need
//! execution permission the folder lacks, operations that would overwrite
//! unsaved buffers, and plans reviewed before the repositories changed.
//! Afterwards branches, statuses and open documents are refreshed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::text::{EditCommand, Selection};
use ide_core::vcs::RepoStatus;
use ide_core::vcs::ops::{OperationTarget, RunState};
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions};
use ide_vcs::model::capabilities;
use ide_vcs::{
    Capability, Impact, Label, Offer, OperationContext, OperationOutcome, OperationPlan,
    OperationRequest, OperationSpec, Repository, StatusContext, StatusReport, Target, VcsError,
    VcsProvider,
};

fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Repositories hold `.synthetic/`. One operation, `synthetic.snapshot`,
/// writes `snapshot.txt` in the working tree; it is destructive (needs
/// confirmation) and runs no repository code.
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
            capabilities: capabilities(&[Capability::Status, Capability::Operations]),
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
        Ok(StatusReport {
            revision: repo.revision.clone(),
            ..StatusReport::default()
        })
    }
    fn operations(&self, target: Target<'_>) -> Vec<OperationSpec> {
        match target {
            Target::Repository(_) => vec![OperationSpec {
                id: "synthetic.snapshot".into(),
                label: "Snapshot".into(),
                group: Label::new("synthetic.main", "Main"),
                params: Vec::new(),
                impact: Impact {
                    destructive: true,
                    changes_working_tree: true,
                    ..Impact::default()
                },
            }],
            Target::Folder(_) => Vec::new(),
        }
    }
    fn plan_operation(
        &self,
        target: Target<'_>,
        request: &OperationRequest,
    ) -> Result<OperationPlan, VcsError> {
        if request.operation != "synthetic.snapshot" {
            return Err(VcsError::Refused("unknown".into()));
        }
        Ok(OperationPlan {
            operation: request.operation.clone(),
            label: "Snapshot".into(),
            summary: format!("Snapshot {}", target.path().display()),
            commands: vec!["snapshot".into()],
            affected: vec!["snapshot.txt".into()],
            impact: self.operations(target)[0].impact,
            repository_code: Vec::new(),
            warnings: Vec::new(),
            creates: None,
        })
    }
    fn run_operation(
        &self,
        target: Target<'_>,
        _request: &OperationRequest,
        ctx: &OperationContext,
    ) -> Result<OperationOutcome, VcsError> {
        assert!(!ctx.consent.repository_code, "nothing asked for it");
        (ctx.progress)("writing");
        fs::write(target.path().join("snapshot.txt"), "snap\n").unwrap();
        Ok(OperationOutcome {
            message: "snapshot taken".into(),
            ..OperationOutcome::default()
        })
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    for (k, v) in [
        ("user.name", "t"),
        ("user.email", "t@example.invalid"),
        ("commit.gpgSign", "false"),
    ] {
        git(dir, &["config", k, v]);
    }
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    // Two Git repositories and a synthetic one side by side.
    repo(&root.join("app"));
    repo(&root.join("lib"));
    fs::create_dir_all(root.join("depot/.synthetic")).unwrap();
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
        let deadline = Instant::now() + Duration::from_secs(20);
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

    fn ready(&mut self) {
        self.ide.vcs_activate();
        self.settle("every status", |ide| {
            let repos = ide.vcs_repositories();
            !ide.vcs_discovering()
                && repos.len() == 3
                && repos
                    .iter()
                    .all(|r| !r.refreshing && !matches!(r.status, RepoStatus::Loading))
        });
    }

    fn target(&mut self, path: &Path, provider: &str) -> OperationTarget {
        let offers = self.ide.vcs_operations(path);
        offers
            .into_iter()
            .find(|o| o.target.provider == provider)
            .unwrap_or_else(|| panic!("no {provider} operations for {}", path.display()))
            .target
    }

    fn finish(&mut self, run: u64) -> RunState {
        self.settle("the operation", |ide| {
            ide.vcs_operations_running() == 0
                && !matches!(
                    ide.vcs_operation_run(run).map(|r| &r.state),
                    Some(RunState::Running { .. })
                )
        });
        self.ide.vcs_operation_run(run).unwrap().state.clone()
    }
}

#[test]
fn a_synthetic_provider_runs_a_confirmed_operation() {
    let mut f = fixture();
    f.ready();
    let depot = f.root.join("depot");
    let target = f.target(&depot, "synthetic");
    assert!(target.repository);
    let plan = f
        .ide
        .vcs_plan_operation(&target, OperationRequest::new("synthetic.snapshot"))
        .unwrap();
    assert!(plan.needs_confirmation);
    assert!(plan.needs_permission.is_none(), "runs no repository code");
    let (title, message) = f.ide.vcs_operation_approval(plan.id).unwrap().unwrap();
    assert_eq!(title, "Snapshot");
    assert!(message.contains("cannot be recovered"), "{message}");
    // Not confirmed: refused, and the plan is used up.
    assert!(f.ide.vcs_run_operation(plan.id, false).is_err());
    assert!(f.ide.vcs_run_operation(plan.id, true).is_err());
    let plan = f
        .ide
        .vcs_plan_operation(&target, OperationRequest::new("synthetic.snapshot"))
        .unwrap();
    let run = f.ide.vcs_run_operation(plan.id, true).unwrap();
    match f.finish(run) {
        RunState::Done(outcome) => assert_eq!(outcome.message, "snapshot taken"),
        other => panic!("{other:?}"),
    }
    assert!(depot.join("snapshot.txt").is_file());
    // Unknown operations are refused by the provider.
    assert!(
        f.ide
            .vcs_plan_operation(&target, OperationRequest::new("synthetic.nuke"))
            .is_err()
    );
}

#[test]
fn git_operations_target_the_owning_repository_and_need_permission() {
    let mut f = fixture();
    f.ready();
    let lib = f.root.join("lib");
    let target = f.target(&lib.join("a.txt"), "git");
    assert_eq!(target.path, lib);
    let create = || {
        OperationRequest::new("git.branch-create")
            .arg("name", "feature")
            .arg("switch", "true")
    };
    // Switching may run hooks and filters: the folder is not trusted.
    let plan = f.ide.vcs_plan_operation(&target, create()).unwrap();
    assert!(plan.needs_permission.is_some());
    let err = f.ide.vcs_run_operation(plan.id, false).unwrap_err();
    assert!(err.contains("restricted"), "{err}");
    // A ref-only operation runs hardened without permission.
    let plan = f
        .ide
        .vcs_plan_operation(
            &target,
            OperationRequest::new("git.branch-create")
                .arg("name", "plain")
                .arg("switch", "false"),
        )
        .unwrap();
    assert!(plan.needs_permission.is_none() && !plan.needs_confirmation);
    let run = f.ide.vcs_run_operation(plan.id, false).unwrap();
    assert!(matches!(f.finish(run), RunState::Done(_)));
    assert_eq!(git(&lib, &["branch", "--list", "plain"]), "plain");
    assert!(git(&f.root.join("app"), &["branch", "--list", "plain"]).is_empty());

    f.ide.set_workspace_trust(true).unwrap();
    f.ready();
    let plan = f.ide.vcs_plan_operation(&target, create()).unwrap();
    let run = f.ide.vcs_run_operation(plan.id, false).unwrap();
    assert!(
        matches!(f.finish(run), RunState::Done(_)),
        "{:?}",
        f.ide.vcs_operation_runs()
    );
    assert_eq!(git(&lib, &["branch", "--show-current"]), "feature");
    assert_eq!(
        git(&f.root.join("app"), &["branch", "--show-current"]),
        "main"
    );
    // The registry is read again: the branch name is current.
    f.settle("the new branch name", |ide| {
        ide.vcs_repositories()
            .iter()
            .any(|r| r.root.ends_with("lib") && r.revision.as_deref() == Some("feature"))
    });
}

#[test]
fn unsaved_buffers_and_stale_plans_are_protected() {
    let mut f = fixture();
    f.ide.set_workspace_trust(true).unwrap();
    f.ready();
    let app = f.root.join("app");
    git(&app, &["branch", "other"]);
    let target = f.target(&app, "git");
    let doc = f.ide.open_file(&app.join("a.txt")).unwrap();
    f.ide.set_selection(doc, Selection::caret(0));
    f.ide.edit(doc, EditCommand::Type("unsaved ".into()));
    let switch = || OperationRequest::new("git.switch").arg("branch", "other");
    let plan = f.ide.vcs_plan_operation(&target, switch()).unwrap();
    let err = f.ide.vcs_run_operation(plan.id, false).unwrap_err();
    assert!(err.contains("Save or close a.txt"), "{err}");
    assert_eq!(git(&app, &["branch", "--show-current"]), "main");
    f.ide.save(doc).unwrap();
    f.settle("the saved file", |_| true);

    // A plan reviewed on another branch is refused.
    let plan = f.ide.vcs_plan_operation(&target, switch()).unwrap();
    let on = |f: &mut Fixture, branch: &str| {
        f.ide.vcs_refresh();
        f.settle("rediscovery", |ide| {
            !ide.vcs_discovering()
                && ide
                    .vcs_repositories()
                    .iter()
                    .any(|r| r.root.ends_with("app") && r.revision.as_deref() == Some(branch))
        });
    };
    git(&app, &["branch", "elsewhere"]);
    git(&app, &["symbolic-ref", "HEAD", "refs/heads/elsewhere"]);
    on(&mut f, "elsewhere");
    let err = f.ide.vcs_run_operation(plan.id, false).unwrap_err();
    assert!(err.contains("review it again"), "{err}");
    git(&app, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    on(&mut f, "main");

    // Commit the saved change; the switch then runs and the document
    // follows the file on disk.
    let commit = f
        .ide
        .vcs_plan_operation(
            &target,
            OperationRequest::new("git.commit")
                .arg("message", "edit")
                .arg("all", "true"),
        )
        .unwrap();
    let run = f.ide.vcs_run_operation(commit.id, false).unwrap();
    assert!(
        matches!(f.finish(run), RunState::Done(_)),
        "{:?}",
        f.ide.vcs_operation_runs()
    );
    f.ready_again();
    let plan = f.ide.vcs_plan_operation(&target, switch()).unwrap();
    let run = f.ide.vcs_run_operation(plan.id, false).unwrap();
    assert!(
        matches!(f.finish(run), RunState::Done(_)),
        "{:?}",
        f.ide.vcs_operation_runs()
    );
    f.settle("the document reloaded", |ide| {
        ide.document(doc).unwrap().text.text() == "one\n"
    });
}

/// Sorite looks for repositories again on its own, for example when files
/// change. That alone used to refuse what the person had just reviewed.
#[test]
fn a_reviewed_plan_survives_finding_the_same_repository_again() {
    let mut f = fixture();
    f.ide.set_workspace_trust(true).unwrap();
    f.ready();
    let app = f.root.join("app");
    fs::write(app.join("a.txt"), "changed\n").unwrap();
    let target = f.target(&app, "git");
    let commit = OperationRequest::new("git.commit")
        .arg("message", "edit")
        .arg("all", "true");
    // While it is looking, and after it found another one beside it.
    for found in [false, true] {
        let plan = f.ide.vcs_plan_operation(&target, commit.clone()).unwrap();
        f.ide.vcs_refresh();
        if found {
            fs::write(app.join("a.txt"), "again\n").unwrap();
            fs::create_dir_all(f.root.join("new-depot/.synthetic")).unwrap();
            f.ide.vcs_refresh();
            f.settle("rediscovery", |ide| {
                ide.vcs_repositories().len() == 4 && !ide.vcs_discovering()
            });
        }
        let run = f.ide.vcs_run_operation(plan.id, false).unwrap();
        assert!(
            matches!(f.finish(run), RunState::Done(_)),
            "{:?}",
            f.ide.vcs_operation_runs()
        );
        f.ready_again();
    }
    assert_eq!(git(&app, &["rev-list", "--count", "HEAD"]), "3");
}

impl Fixture {
    fn ready_again(&mut self) {
        self.settle("discovery", |ide| !ide.vcs_discovering());
    }
}

#[test]
fn a_project_is_cloned_into_a_picked_folder_with_nothing_open_and_nothing_else_runs_there() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let source = base.join("source");
    repo(&source);
    fs::write(source.join("a.txt"), "a\n").unwrap();
    git(&source, &["add", "."]);
    git(&source, &["commit", "-q", "-m", "first"]);
    let parent = base.join("projects");
    fs::create_dir_all(&parent).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut f = Fixture {
        _dir: dir,
        root: base.clone(),
        ide: Ide::new(options),
    };
    assert!(f.ide.roots().is_empty(), "the welcome page: nothing open");

    // Without picking the folder first, nothing may run there.
    let target = OperationTarget {
        provider: "git".into(),
        path: parent.clone(),
        repository: false,
    };
    let clone = |name: &str| {
        OperationRequest::new("git.clone")
            .arg("url", source.to_str().unwrap())
            .arg("name", name)
    };
    assert!(f.ide.vcs_plan_operation(&target, clone("copy")).is_err());

    let offers = f.ide.vcs_new_project_offers(&parent).unwrap();
    let git_offer = offers.iter().find(|o| o.target.provider == "git").unwrap();
    let ids: Vec<&str> = git_offer.operations.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["git.clone"], "only operations that make a new folder");
    assert!(f.ide.vcs_new_project_offers(Path::new("relative")).is_err());

    // Initialising the picked folder itself is not a new project.
    assert!(
        f.ide
            .vcs_plan_operation(&git_offer.target, OperationRequest::new("git.init"))
            .is_err()
    );
    let plan = f
        .ide
        .vcs_plan_operation(&git_offer.target, clone("copy"))
        .unwrap();
    assert_eq!(plan.plan.creates.as_deref(), Some(&*parent.join("copy")));
    assert!(plan.needs_permission.is_none());
    // An agent may not do it for the person.
    let agent = ide_core::access::CallContext::new(
        ide_core::access::Caller::Agent {
            run: 1,
            provider: "p".into(),
            model: "m".into(),
        },
        ide_core::access::CancelToken::new(),
        ide_core::access::Deadline::NONE,
    );
    assert!(f.ide.vcs_run_operation_as(&agent, plan.id, None).is_err());
    assert!(!parent.join("copy").exists());
    let plan = f
        .ide
        .vcs_plan_operation(&git_offer.target, clone("copy"))
        .unwrap();
    let run = f
        .ide
        .vcs_run_operation(plan.id, plan.needs_confirmation)
        .unwrap();
    assert!(
        matches!(f.finish(run), RunState::Done(_)),
        "{:?}",
        f.ide.vcs_operation_runs()
    );
    assert!(parent.join("copy").join("a.txt").is_file());

    // An existing folder is refused; then the clone opens like any folder.
    assert!(
        f.ide
            .vcs_plan_operation(&git_offer.target, clone("copy"))
            .is_err()
    );
    f.ide.open_workspace(&parent.join("copy")).unwrap();
    assert_eq!(f.ide.recent_projects()[0].entry.name, "copy");
    let _ = &f.root;
}
