//! Phase 3 029: package operations against a synthetic package manager,
//! so nothing depends on one ecosystem.
//!
//! The `pkgx` provider keeps `pkgs.txt` (`name version` per line) and a
//! lockfile `pkgs.lock`. It adds by editing the manifest itself and
//! running a "lock" step that copies the manifest to the lockfile; it
//! removes by a step alone; searches, lists versions and audits by
//! printing lines; restores with a step that writes a sentinel file (its
//! "lifecycle script"). Covered: planning runs nothing; trust, network and
//! code consent; changes run in a copy and come back as a reviewed
//! proposal; a manifest changed after the preview is refused; a failed
//! change leaves the project alone; cancellation; an audit that cannot run
//! is unavailable, distinct from a clean one; bounded runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::dependencies::{
    DependencyFile, DependencyGraph, DependencyKind, DependencySource, Facts, FileRole,
    GraphBuilder, Location, Origin, Place,
};
use ide_core::languages::packages::{
    Advisory, AuditReport, FileEdit, FoundPackage, OutdatedPackage, PackageAnswer, PackageOutput,
    PackagePlan, PackageRequest, Preview, Severity, Unavailable, Unchecked,
};
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId,
    ProviderRole, WorkspaceSnapshot,
};
use ide_core::package_ops::{AuditStatus, DependencyChange, PackageConsent, PackageRunState};
use ide_core::{Ide, IdeOptions, ProjectsState};

fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

#[derive(Debug)]
struct Pkgx {
    id: ProviderId,
    proc: PathBuf,
}

impl Pkgx {
    fn step(&self, steps: &[String]) -> Invocation {
        let mut args = vec!["script".to_owned()];
        args.extend(steps.iter().cloned());
        Invocation {
            program: self.proc.clone(),
            args,
            cwd: PathBuf::new(),
            env: Default::default(),
        }
    }

    fn plan(&self, label: &str, steps: Vec<Invocation>) -> PackagePlan {
        PackagePlan {
            label: label.into(),
            edits: Vec::new(),
            steps,
            network: true,
            hooks: None,
            preview: Preview::Files,
            output_file: None,
            project_output: None,
            unavailable: Vec::new(),
            answer_on_stderr: false,
            requires: "the pkgx tool".into(),
            notes: Vec::new(),
        }
    }
}

impl LanguageProvider for Pkgx {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Dependencies]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == "pkgs.txt")
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new("pkgx"),
                model: Default::default(),
                toolchain: None,
                targets: Vec::new(),
            })
            .collect())
    }
    fn dependency_files(
        &self,
        _: &ProjectDescriptor,
        snapshot: &WorkspaceSnapshot,
    ) -> Vec<DependencyFile> {
        snapshot
            .files()
            .filter_map(|e| match e.path.as_str() {
                "pkgs.txt" => Some(DependencyFile {
                    path: e.path.clone(),
                    role: FileRole::Manifest,
                }),
                "pkgs.lock" => Some(DependencyFile {
                    path: e.path.clone(),
                    role: FileRole::Lockfile,
                }),
                _ => None,
            })
            .collect()
    }
    fn read_dependencies(
        &self,
        _: &ProjectDescriptor,
        files: &[DependencySource<'_>],
    ) -> Result<DependencyGraph, ProviderError> {
        // `pkgs.txt` requires, `pkgs.lock` pins; `right` brings
        // `right-core` along (a transitive package).
        let text = |p: &str| files.iter().find(|f| f.path == p).map(|f| f.text);
        let lock = text("pkgs.lock");
        let mut b = GraphBuilder::new(if lock.is_some() {
            Facts::Locked
        } else {
            Facts::Declared
        });
        let app = b.package("app", "app", None, Origin::Member).unwrap();
        let pinned: Vec<(&str, &str)> = lock
            .unwrap_or("")
            .lines()
            .filter_map(|l| l.split_once(' '))
            .collect();
        for (name, version) in &pinned {
            b.package(name, name, Some(version), Origin::Registry(None));
            if *name == "right" {
                let core = b
                    .package(
                        "right-core",
                        "right-core",
                        Some(version),
                        Origin::Registry(None),
                    )
                    .unwrap();
                let right = b.get("right").unwrap();
                b.edge(right, core, DependencyKind::Normal, None, None);
            }
        }
        let manifest = text("pkgs.txt").unwrap_or("");
        for line in manifest.lines() {
            let Some((name, requested)) = line.trim().split_once(' ') else {
                continue;
            };
            // Where it is written, without the spaces before it.
            let start = line.trim().as_ptr() as usize - manifest.as_ptr() as usize;
            let location = Some(Location {
                file: "pkgs.txt".into(),
                place: Place::Bytes(start..start + line.trim().len()),
            });
            let normal = DependencyKind::Normal;
            if name == "gone" {
                b.missing(
                    app,
                    name,
                    Some(requested),
                    normal,
                    "not in pkgs.lock",
                    location,
                );
                continue;
            }
            let to = b.package(name, name, None, Origin::Registry(None)).unwrap();
            b.edge(app, to, normal, Some(requested), location);
        }
        Ok(b.finish())
    }
    fn plan_package(
        &self,
        _: &ProjectDescriptor,
        request: &PackageRequest,
        files: &[DependencySource<'_>],
        _: &Path,
    ) -> Result<PackagePlan, ProviderError> {
        let manifest = files
            .iter()
            .find(|f| f.path == "pkgs.txt")
            .map_or("", |f| f.text);
        let lock = self.step(&["copy:pkgs.txt=>pkgs.lock".into()]);
        Ok(match request {
            PackageRequest::Search { query } => {
                let mut p = self.plan(
                    "Search",
                    vec![self.step(&[
                        format!("out:{query}-core 2.0"),
                        format!("out:{query}-extra 0.3"),
                    ])],
                );
                p.preview = Preview::None("a query".into());
                p
            }
            PackageRequest::Audit => {
                // `offline` in the lockfile makes the advisory source
                // unreachable; `tokenless` in the manifest leaves the tool
                // without credentials; `notool` names a program that is not
                // installed; `report` writes the answer into the project.
                let step = if manifest.contains("tokenless") {
                    self.step(&[
                        "err:error: no token for the advisory source".into(),
                        "exit:2".into(),
                    ])
                } else if manifest.contains("report") {
                    self.step(&["copy:pkgs.lock=>report.txt".into()])
                } else if manifest.contains("stale") {
                    self.step(&["out:".into()])
                } else {
                    self.step(&["out:AUDIT".into(), "exit:1".into()])
                };
                let mut p = self.plan("Audit", vec![step]);
                if manifest.contains("notool") {
                    p.steps[0].program = "sorite-no-such-audit-tool".into();
                }
                if manifest.contains("report") || manifest.contains("stale") {
                    p.project_output = Some("report.txt".into());
                }
                p.unavailable.push(Unavailable {
                    marker: "no token for the advisory source".into(),
                    reason: "pkgx has no token; set one up with pkgx itself".into(),
                });
                p.preview = Preview::None("a query".into());
                p
            }
            PackageRequest::Outdated => {
                let mut p = self.plan("Outdated", vec![self.step(&["out:left 1 1 3".into()])]);
                p.preview = Preview::None("a query".into());
                p
            }
            PackageRequest::Add { name, version, .. } => {
                if name == "broken" {
                    // The tool fails after changing the copy.
                    let mut p = self.plan(
                        "Add broken",
                        vec![self.step(&[
                            "copy:pkgs.txt=>pkgs.lock".into(),
                            "err:no such package: broken".into(),
                            "exit:3".into(),
                        ])],
                    );
                    p.edits.push(FileEdit {
                        path: "pkgs.txt".into(),
                        text: format!("{manifest}broken 1\n"),
                    });
                    return Ok(p);
                }
                let mut p = self.plan(&format!("Add {name}"), vec![lock]);
                p.edits.push(FileEdit {
                    path: "pkgs.txt".into(),
                    text: format!("{manifest}{name} {}\n", version.as_deref().unwrap_or("1")),
                });
                p
            }
            PackageRequest::Remove { name, .. } => {
                if name == "slow" {
                    return Ok(self.plan("Remove slow", vec![self.step(&["sleep:20000".into()])]));
                }
                return Err(ProviderError::Invalid(format!(
                    "pkgx cannot remove {name}: it has no remove command"
                )));
            }
            PackageRequest::Restore => {
                let mut p = self.plan(
                    "Restore",
                    vec![self.step(&["copy:pkgs.txt=>restored.sentinel".into()])],
                );
                p.network = false;
                p.hooks = Some("each package's install script".into());
                p.preview = Preview::None("a restore installs packages, not files".into());
                p
            }
            _ => {
                return Err(ProviderError::Invalid(
                    "pkgx cannot do that: no command".into(),
                ));
            }
        })
    }
    fn read_package_output(
        &self,
        _: &ProjectDescriptor,
        request: &PackageRequest,
        output: &PackageOutput<'_>,
    ) -> Result<PackageAnswer, ProviderError> {
        match request {
            PackageRequest::Search { .. } => Ok(PackageAnswer::Found(
                output
                    .text
                    .lines()
                    .filter_map(|l| l.split_once(' '))
                    .map(|(n, v)| FoundPackage {
                        name: n.into(),
                        version: Some(v.into()),
                        description: None,
                    })
                    .collect(),
            )),
            PackageRequest::Outdated => Ok(PackageAnswer::Outdated(
                output
                    .text
                    .lines()
                    .filter_map(|l| {
                        let mut words = l.split(' ').map(str::to_owned);
                        Some(OutdatedPackage {
                            name: words.next()?,
                            current: words.next(),
                            wanted: words.next(),
                            latest: words.next(),
                            dependent: None,
                        })
                    })
                    .collect(),
            )),
            PackageRequest::Audit => {
                let lock = output.files.iter().find(|f| f.path == "pkgs.lock");
                if output.files.iter().any(|f| f.text.contains("offline")) {
                    return Err(ProviderError::Failed(
                        "the advisory database could not be fetched".into(),
                    ));
                }
                // A report file the tool wrote holds the lockfile's lines.
                let read = if output.text.starts_with("left") {
                    output.text
                } else {
                    lock.map_or("", |l| l.text)
                };
                let findings = read
                    .lines()
                    .filter(|l| l.starts_with("leaky "))
                    .map(|l| Advisory {
                        package: "leaky".into(),
                        version: l.split(' ').nth(1).map(str::to_owned),
                        id: "PKGX-2026-0001".into(),
                        severity: Severity::High,
                        title: "leaks".into(),
                        affected: Some("<2".into()),
                        fixed: Some("2".into()),
                        url: None,
                    })
                    .collect();
                // Private packages are not in the advisory source.
                let unchecked = lock
                    .map(|l| l.text)
                    .unwrap_or("")
                    .lines()
                    .filter(|l| l.starts_with("private-"))
                    .map(|l| Unchecked {
                        package: l.split(' ').next().unwrap_or(l).into(),
                        reason: "not in the advisory source".into(),
                    })
                    .collect();
                Ok(PackageAnswer::Audit(AuditReport {
                    source: "pkgx advisories".into(),
                    findings,
                    unchecked,
                }))
            }
            _ => Ok(PackageAnswer::Done),
        }
    }
}

fn manifest() -> String {
    "manifest_version = 2\nid = \"test.pkgx\"\nname = \"pkgx\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
     [[contributes.languages]]\nid = \"pkgx\"\nname = \"pkgx\"\nextensions = [\"pkgx\"]\n\
     providers = { project = \"test.pkgx/p\", dependencies = \"test.pkgx/p\" }\n"
        .into()
}

const PROJECT: &str = "test.pkgx/p#app";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(trusted: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    fs::create_dir_all(root.join("app/node_modules/big")).unwrap();
    fs::write(root.join("app/pkgs.txt"), "left 1\n").unwrap();
    fs::write(root.join("app/pkgs.lock"), "left 1\n").unwrap();
    fs::write(root.join("app/node_modules/big/x.js"), "installed").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.extra_extensions = vec![manifest()];
    options.providers = vec![Arc::new(Pkgx {
        id: ProviderId::parse("test.pkgx/p").unwrap(),
        proc: built("ide-process", "ide-fake-proc"),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_)) && ide.dependency_projects().len() == 1
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

const ALL: PackageConsent = PackageConsent {
    network: true,
    code: true,
};

/// Run `request` with `consent` and wait for the outcome.
fn run(f: &mut Fixture, request: PackageRequest, consent: PackageConsent) -> PackageRunState {
    let plan = f.ide.plan_package_operation(PROJECT, request).unwrap();
    let run = f.ide.run_package_operation(plan.id, consent).unwrap();
    finished(f, run)
}

fn finished(f: &mut Fixture, run: u64) -> PackageRunState {
    let mut state = PackageRunState::Running;
    wait(&mut f.ide, "the operation", |ide| {
        state = ide
            .package_runs()
            .into_iter()
            .find(|r| r.id == run)
            .unwrap()
            .state;
        state != PackageRunState::Running
    });
    state
}

fn add(name: &str) -> PackageRequest {
    PackageRequest::Add {
        name: name.into(),
        version: Some("2".into()),
        kind: DependencyKind::Normal,
        member: None,
    }
}

#[test]
fn planning_runs_nothing_and_running_needs_trust_and_consent() {
    let mut f = fixture(false);
    let plan = f.ide.plan_package_operation(PROJECT, add("right")).unwrap();
    assert_eq!(plan.label, "Add right");
    assert!(plan.network);
    assert_eq!(plan.edits, ["pkgs.txt"]);
    assert_eq!(plan.commands.len(), 1);
    assert!(f.ide.package_runs().is_empty());
    let refused = f.ide.run_package_operation(plan.id, ALL).unwrap_err();
    assert!(refused.contains("trust the folder"), "{refused}");

    let mut f = fixture(true);
    let plan = f.ide.plan_package_operation(PROJECT, add("right")).unwrap();
    let refused = f
        .ide
        .run_package_operation(plan.id, PackageConsent::default())
        .unwrap_err();
    assert!(refused.contains("reaches the network"), "{refused}");
    // A refusal keeps the plan for another try; consent runs it.
    assert_eq!(f.ide.package_plans().len(), 1);
    let run = f.ide.run_package_operation(plan.id, ALL).unwrap();
    assert!(matches!(
        finished(&mut f, run),
        PackageRunState::Proposed(_)
    ));
    assert!(f.ide.package_plans().is_empty());

    // A request the ecosystem has no tool for is refused with the reason.
    let refused = f
        .ide
        .plan_package_operation(
            PROJECT,
            PackageRequest::Remove {
                name: "left".into(),
                member: None,
            },
        )
        .unwrap_err();
    assert!(refused.contains("no remove command"), "{refused}");
}

#[test]
fn a_change_runs_in_a_copy_and_comes_back_for_review() {
    let mut f = fixture(true);
    let manifest = f.root.join("app/pkgs.txt");
    let lock = f.root.join("app/pkgs.lock");
    let PackageRunState::Proposed(proposal) = run(&mut f, add("right"), ALL) else {
        panic!("a proposal")
    };
    // Nothing in the project changed; the copy skipped installed packages.
    assert_eq!(fs::read_to_string(&manifest).unwrap(), "left 1\n");
    assert_eq!(fs::read_to_string(&lock).unwrap(), "left 1\n");
    let previews = f.ide.preview_proposal(&proposal).unwrap();
    let mut changed: Vec<String> = previews
        .iter()
        .map(|p| p.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    changed.sort();
    assert_eq!(changed, ["pkgs.lock", "pkgs.txt"]);
    assert!(proposal.resources.is_empty());

    // What it does to the dependencies, direct and transitive, read by
    // the provider before and after, and shown with the change.
    let summary = f
        .ide
        .package_runs()
        .last()
        .unwrap()
        .summary
        .clone()
        .unwrap();
    assert_eq!(summary.facts, Some(Facts::Locked));
    assert_eq!(summary.files, ["pkgs.lock", "pkgs.txt"]);
    assert_eq!(
        summary.changes,
        [
            DependencyChange {
                name: "right".into(),
                before: None,
                after: Some("2".into()),
                direct: true
            },
            DependencyChange {
                name: "right-core".into(),
                before: None,
                after: Some("2".into()),
                direct: false
            },
        ]
    );
    assert!(
        proposal
            .evidence
            .contains(&"Direct: adds right 2".to_owned())
    );
    assert!(
        proposal
            .evidence
            .contains(&"Transitive: adds right-core 2".to_owned())
    );
    // Every change says the copy is not a sandbox; a query copies nothing.
    assert!(
        proposal
            .evidence
            .contains(&ide_core::package_ops::COPY_IS_NOT_A_SANDBOX.to_owned())
    );
    let plan = f.ide.plan_package_operation(PROJECT, add("again")).unwrap();
    assert!(plan.notes.iter().any(|n| n.contains("it is not a sandbox")));
    let query = f
        .ide
        .plan_package_operation(PROJECT, PackageRequest::Search { query: "x".into() })
        .unwrap();
    assert!(query.notes.is_empty());

    // Applying the reviewed change edits the files as unsaved buffers.
    f.ide
        .apply_reviewed(&proposal, &|_, _| true, &previews)
        .unwrap();
    let doc = f
        .ide
        .documents()
        .find(|d| d.path == manifest)
        .map(|d| d.id)
        .unwrap();
    assert_eq!(
        f.ide.document(doc).unwrap().text.text(),
        "left 1\nright 2\n"
    );
    assert_eq!(fs::read_to_string(&manifest).unwrap(), "left 1\n");
}

/// Windows CI 51934386120: tools write lock files with the system's line
/// endings there, and every change to one was refused.
#[test]
fn a_change_keeps_a_files_line_endings_and_byte_order_mark() {
    let mut f = fixture(true);
    let lock = f.root.join("app/pkgs.lock");
    fs::write(f.root.join("app/pkgs.txt"), "left 1\r\n").unwrap();
    fs::write(&lock, "\u{feff}left 1\r\nold 1\r\n").unwrap();
    let PackageRunState::Proposed(proposal) = run(&mut f, add("right"), ALL) else {
        panic!("a proposal")
    };
    let previews = f.ide.preview_proposal(&proposal).unwrap();
    f.ide
        .apply_reviewed(&proposal, &|_, _| true, &previews)
        .unwrap();
    let doc = f.ide.documents().find(|d| d.path == lock).unwrap().id;
    let text = f.ide.document(doc).unwrap().text.text();
    assert_eq!(text, "left 1\nright 2\n");
    f.ide.save(doc).unwrap();
    wait(&mut f.ide, "the save", |ide| {
        !ide.document(doc).unwrap().text.is_dirty()
    });
    assert_eq!(
        fs::read_to_string(&lock).unwrap(),
        "\u{feff}left 1\r\nright 2\r\n"
    );
}

#[test]
fn a_file_changed_after_the_preview_is_not_overwritten() {
    let mut f = fixture(true);
    let PackageRunState::Proposed(proposal) = run(&mut f, add("right"), ALL) else {
        panic!("a proposal")
    };
    let previews = f.ide.preview_proposal(&proposal).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(f.root.join("app/pkgs.txt"), "left 1\nother 5\n").unwrap();
    assert!(
        f.ide
            .apply_reviewed(&proposal, &|_, _| true, &previews)
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(f.root.join("app/pkgs.txt")).unwrap(),
        "left 1\nother 5\n"
    );
}

#[test]
fn a_failed_change_leaves_the_project_alone() {
    let mut f = fixture(true);
    let PackageRunState::Failed(why) = run(&mut f, add("broken"), ALL) else {
        panic!("a failure")
    };
    assert!(why.contains("no such package: broken"), "{why}");
    assert_eq!(
        fs::read_to_string(f.root.join("app/pkgs.txt")).unwrap(),
        "left 1\n"
    );
    let runs = f.ide.package_runs();
    assert!(
        runs[0].output.iter().any(|l| l.contains("no such package")),
        "{:?}",
        runs[0].output
    );
}

#[test]
fn code_runs_only_with_consent_and_a_run_can_be_cancelled() {
    let mut f = fixture(true);
    let sentinel = f.root.join("app/restored.sentinel");
    let plan = f
        .ide
        .plan_package_operation(PROJECT, PackageRequest::Restore)
        .unwrap();
    assert_eq!(plan.hooks.as_deref(), Some("each package's install script"));
    assert!(matches!(plan.preview, Preview::None(_)));
    let refused = f
        .ide
        .run_package_operation(
            plan.id,
            PackageConsent {
                network: true,
                code: false,
            },
        )
        .unwrap_err();
    assert!(refused.contains("may run code"), "{refused}");
    assert!(!sentinel.exists(), "the hook did not run");
    let run = f.ide.run_package_operation(plan.id, ALL).unwrap();
    assert_eq!(finished(&mut f, run), PackageRunState::Done);
    assert!(sentinel.exists(), "a restore runs in place");

    let plan = f
        .ide
        .plan_package_operation(
            PROJECT,
            PackageRequest::Remove {
                name: "slow".into(),
                member: None,
            },
        )
        .unwrap();
    let run = f.ide.run_package_operation(plan.id, ALL).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    f.ide.cancel_package_operation(run);
    assert_eq!(finished(&mut f, run), PackageRunState::Cancelled);
}

#[test]
fn queries_answer_and_an_audit_that_cannot_run_is_not_clean() {
    let mut f = fixture(true);
    let found = run(
        &mut f,
        PackageRequest::Search {
            query: "left".into(),
        },
        ALL,
    );
    assert_eq!(
        found,
        PackageRunState::Answered(PackageAnswer::Found(vec![
            FoundPackage {
                name: "left-core".into(),
                version: Some("2.0".into()),
                description: None
            },
            FoundPackage {
                name: "left-extra".into(),
                version: Some("0.3".into()),
                description: None
            },
        ]))
    );
    // A clean audit: the source answered, with nothing found. The tool
    // exiting non-zero with output does not make it a failure.
    let PackageRunState::Answered(PackageAnswer::Audit(clean)) =
        run(&mut f, PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert_eq!(clean.source, "pkgx advisories");
    assert!(clean.findings.is_empty());
    // A finding.
    fs::write(f.root.join("app/pkgs.lock"), "left 1\nleaky 1\n").unwrap();
    let PackageRunState::Answered(PackageAnswer::Audit(found)) =
        run(&mut f, PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert_eq!(found.findings.len(), 1);
    assert_eq!(found.findings[0].fixed.as_deref(), Some("2"));
    assert_eq!(last_audit(&mut f), Some(AuditStatus::Successful));
    // The AI's dependency context carries the audit as its source said.
    let audit_context = |f: &mut Fixture| {
        use ide_core::ai::host::{AiHost, ContextRequest};
        f.ide.request_dependencies(PROJECT).unwrap();
        wait(&mut f.ide, "the graph", |ide| {
            ide.dependency_projects().iter().any(|d| {
                d.id == PROJECT
                    && matches!(
                        d.state,
                        ide_core::dependencies::ReadState::Ready
                            | ide_core::dependencies::ReadState::Failed(_)
                    )
            })
        });
        f.ide
            .ai_context(&ContextRequest::Dependencies {
                project: PROJECT.into(),
            })
            .unwrap()
            .text
    };
    let text = audit_context(&mut f);
    assert!(text.contains("vulnerability audit (complete):"), "{text}");
    assert!(text.contains("source: pkgx advisories"), "{text}");
    assert!(
        text.contains("leaky 1 PKGX-2026-0001: High leaks (fixed in 2)"),
        "{text}"
    );
    // Incomplete: some packages were not checked; never clean.
    fs::write(f.root.join("app/pkgs.lock"), "left 1\nprivate-a 1\n").unwrap();
    let PackageRunState::Answered(PackageAnswer::Audit(partial)) =
        run(&mut f, PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert!(partial.findings.is_empty());
    assert_eq!(partial.unchecked.len(), 1);
    assert_eq!(partial.unchecked[0].package, "private-a");
    assert_eq!(last_audit(&mut f), Some(AuditStatus::Incomplete));
    let text = audit_context(&mut f);
    assert!(
        text.contains("vulnerability audit (incomplete (some packages were not checked)):"),
        "{text}"
    );
    assert!(
        text.contains("not checked: private-a: not in the advisory source"),
        "{text}"
    );
    // Failed: the tool ran and broke; not an empty report.
    fs::write(f.root.join("app/pkgs.lock"), "offline\n").unwrap();
    let PackageRunState::Failed(why) = run(&mut f, PackageRequest::Audit, ALL) else {
        panic!("failed")
    };
    assert!(why.contains("could not be fetched"), "{why}");
    assert_eq!(last_audit(&mut f), Some(AuditStatus::Failed));
    // Unavailable: the tool says it has no credentials (Sorite holds
    // none), or the tool is not installed.
    fs::write(f.root.join("app/pkgs.lock"), "left 1\n").unwrap();
    fs::write(f.root.join("app/pkgs.txt"), "left 1\ntokenless 1\n").unwrap();
    let PackageRunState::Unavailable(why) = run(&mut f, PackageRequest::Audit, ALL) else {
        panic!("unavailable")
    };
    assert_eq!(why, "pkgx has no token; set one up with pkgx itself");
    assert_eq!(last_audit(&mut f), Some(AuditStatus::Unavailable));
    fs::write(f.root.join("app/pkgs.txt"), "left 1\nnotool 1\n").unwrap();
    let PackageRunState::Unavailable(why) = run(&mut f, PackageRequest::Audit, ALL) else {
        panic!("unavailable")
    };
    assert!(why.contains("sorite-no-such-audit-tool"), "{why}");
    assert!(why.contains("This needs the pkgx tool"), "{why}");
    // The runs keep the commands that ran, with the report's source.
    let commands = f.ide.package_runs().last().unwrap().commands.clone();
    assert!(
        commands[0].starts_with("sorite-no-such-audit-tool"),
        "{commands:?}"
    );
}

#[test]
fn an_answer_written_into_the_project_is_read_only_when_this_run_wrote_it() {
    let mut f = fixture(true);
    fs::write(f.root.join("app/pkgs.lock"), "left 1\nleaky 1\n").unwrap();
    fs::write(f.root.join("app/pkgs.txt"), "left 1\nreport 1\n").unwrap();
    let PackageRunState::Answered(PackageAnswer::Audit(found)) =
        run(&mut f, PackageRequest::Audit, ALL)
    else {
        panic!("an audit")
    };
    assert_eq!(found.findings.len(), 1);
    assert!(f.root.join("app/report.txt").is_file());
    // The report from the run before is not this run's answer.
    fs::write(f.root.join("app/pkgs.txt"), "left 1\nstale 1\n").unwrap();
    let PackageRunState::Failed(why) = run(&mut f, PackageRequest::Audit, ALL) else {
        panic!("failed")
    };
    assert_eq!(why, "the tool wrote no new answer");
}

fn last_audit(f: &mut Fixture) -> Option<AuditStatus> {
    f.ide.package_runs().last().unwrap().audit_status()
}

#[test]
fn runs_are_bounded_and_stop_when_trust_is_withdrawn() {
    let mut f = fixture(true);
    for _ in 0..ide_core::package_ops::MAX_RUNS + 2 {
        run(&mut f, PackageRequest::Search { query: "x".into() }, ALL);
    }
    assert_eq!(f.ide.package_runs().len(), ide_core::package_ops::MAX_RUNS);

    let plan = f
        .ide
        .plan_package_operation(
            PROJECT,
            PackageRequest::Remove {
                name: "slow".into(),
                member: None,
            },
        )
        .unwrap();
    let run = f.ide.run_package_operation(plan.id, ALL).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    f.ide.set_workspace_trust(false).unwrap();
    assert_eq!(finished(&mut f, run), PackageRunState::Cancelled);
}

#[test]
fn commands_plan_for_each_project_and_cancel_runs() {
    let mut f = fixture(true);
    f.ide.execute_command("packages.restore", None).unwrap();
    let plans = f.ide.package_plans();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].project, PROJECT);
    assert!(f.ide.package_runs().is_empty(), "planning runs nothing");
    // pkgx finds no unused packages: the reason is the error.
    let refused = f
        .ide
        .execute_command("packages.findUnused", None)
        .unwrap_err();
    assert!(refused.contains("pkgx cannot do that"), "{refused}");
    assert!(f.ide.execute_command("packages.cancel", None).is_err());
    let plan = f
        .ide
        .plan_package_operation(
            PROJECT,
            PackageRequest::Remove {
                name: "slow".into(),
                member: None,
            },
        )
        .unwrap();
    let run = f.ide.run_package_operation(plan.id, ALL).unwrap();
    f.ide.execute_command("packages.cancel", None).unwrap();
    assert_eq!(finished(&mut f, run), PackageRunState::Cancelled);
}

#[test]
fn runs_report_through_notifications_and_cancel_from_them() {
    let mut f = fixture(true);
    let state = run(&mut f, PackageRequest::Audit, ALL);
    assert!(matches!(state, PackageRunState::Answered(_)));
    f.ide.poll(Instant::now());
    let done = f
        .ide
        .notifications_since(0)
        .changed
        .iter()
        .find(|n| n.title == "Audit")
        .cloned()
        .expect("a notification for the run");
    assert!(done.finished);
    assert_eq!(done.text, "0 advisories (pkgx advisories)");

    let plan = f
        .ide
        .plan_package_operation(
            PROJECT,
            PackageRequest::Remove {
                name: "slow".into(),
                member: None,
            },
        )
        .unwrap();
    let run = f.ide.run_package_operation(plan.id, ALL).unwrap();
    let id = f
        .ide
        .notifications_since(0)
        .changed
        .iter()
        .find(|n| n.title == "Remove slow" && !n.finished)
        .map(|n| n.id)
        .unwrap();
    f.ide.cancel_notification(id).unwrap();
    assert_eq!(finished(&mut f, run), PackageRunState::Cancelled);
}

// ---- P4E-041: what is known at the lines of a manifest ----------------------

const LENS: &str = "sorite.dependency-version-lens";

/// The notes of `doc`, which has the focus.
fn lens(ide: &mut Ide, doc: ide_core::documents::DocumentId) -> Vec<(usize, String)> {
    use ide_core::contracts::decorations::LineForm;
    ide.follow_requirements(doc);
    ide.line_decorations(doc, 0..100)
        .into_iter()
        .filter_map(|d| match d.form {
            LineForm::Note { text, .. } => Some((d.line, text)),
            _ => None,
        })
        .collect()
}

fn say(notes: &[(usize, &str)]) -> Vec<(usize, String)> {
    notes.iter().map(|(l, t)| (*l, (*t).to_owned())).collect()
}

/// Off, a manifest is read by nobody; on, only a manifest starts a read;
/// off again, what was read for it goes.
#[test]
fn the_version_lens_reads_a_manifest_only_while_it_is_on() {
    use ide_core::dependencies::ReadState;
    let mut f = fixture(false);
    fs::write(f.root.join("app/other.txt"), "left 1\n").unwrap();
    let doc = f.ide.open_file(&f.root.join("app/pkgs.txt")).unwrap();
    let other = f.ide.open_file(&f.root.join("app/other.txt")).unwrap();
    let state = |ide: &Ide| ide.dependency_projects()[0].state.clone();
    assert!(lens(&mut f.ide, doc).is_empty());
    assert_eq!(state(&f.ide), ReadState::NotRead);

    f.ide.set_extension_enabled(LENS, true).unwrap();
    assert!(lens(&mut f.ide, other).is_empty());
    assert_eq!(state(&f.ide), ReadState::NotRead);
    f.ide.follow_requirements(doc);
    wait(&mut f.ide, "the graph", |ide| {
        state(ide) == ReadState::Ready
    });
    // `left 1` is pinned to 1: the line says it all.
    assert!(lens(&mut f.ide, doc).is_empty());
    assert_eq!(f.ide.requirements_on(doc, 0..5).len(), 1);

    f.ide.set_extension_enabled(LENS, false).unwrap();
    assert_eq!(state(&f.ide), ReadState::NotRead);
    assert!(f.ide.requirements_on(doc, 0..5).is_empty());
    // The Dependencies window asks for itself: that stays.
    f.ide.set_extension_enabled(LENS, true).unwrap();
    f.ide.request_dependencies(PROJECT).unwrap();
    f.ide.follow_requirements(doc);
    wait(&mut f.ide, "the graph", |ide| {
        state(ide) == ReadState::Ready
    });
    f.ide.set_extension_enabled(LENS, false).unwrap();
    assert_eq!(state(&f.ide), ReadState::Ready);
    assert!(f.ide.package_runs().is_empty(), "no program ran");
}

/// The chosen version, a package that is not there, what the person asked
/// for, and lines that move while the file is edited.
#[test]
fn the_version_lens_says_what_was_asked_and_follows_the_lines() {
    let mut f = fixture(true);
    let manifest = f.root.join("app/pkgs.txt");
    fs::write(&manifest, "left ^1\n  leaky >0\ngone 1\n").unwrap();
    fs::write(f.root.join("app/pkgs.lock"), "left 1\nleaky 1\n").unwrap();
    f.ide.set_extension_enabled(LENS, true).unwrap();
    let doc = f.ide.open_file(&manifest).unwrap();
    f.ide.follow_requirements(doc);
    wait(&mut f.ide, "the graph", |ide| {
        !ide.requirements_on(doc, 0..1).is_empty()
    });
    let plain = say(&[(0, "1"), (1, "1"), (2, "not in pkgs.lock")]);
    assert_eq!(lens(&mut f.ide, doc), plain);

    // Nothing is asked by itself. What the person asks stays known.
    assert!(f.ide.package_runs().is_empty());
    run(&mut f, PackageRequest::Outdated, ALL);
    run(&mut f, PackageRequest::Audit, ALL);
    let asked = say(&[
        (0, "1 · 3 is the newest, outside ^1"),
        (1, "1 advisory, high · 1"),
        (2, "not in pkgs.lock"),
    ]);
    assert_eq!(lens(&mut f.ide, doc), asked);
    let known = f.ide.requirements_on(doc, 1..2);
    assert_eq!(known[0].at, "left ^1\n  ".len());
    assert_eq!(known[0].advisories[0].fixed.as_deref(), Some("2"));
    assert!(known[0].audited.unwrap().1, "everything was checked");

    // A new first line moves the others; the edited line has no note until
    // it is saved.
    use ide_core::text::{EditCommand, Selection};
    f.ide.set_selection(doc, Selection::caret(0));
    f.ide.edit(doc, EditCommand::Type("new 1\n".into()));
    let moved: Vec<_> = asked.iter().map(|(l, t)| (l + 1, t.clone())).collect();
    assert_eq!(lens(&mut f.ide, doc), moved);
    f.ide
        .set_selection(doc, Selection::caret("new 1\nleft ^1".len()));
    f.ide.edit(doc, EditCommand::Type(".0".into()));
    assert_eq!(lens(&mut f.ide, doc), moved[1..]);

    // The package is another version now: the answer was about the old one.
    fs::write(f.root.join("app/pkgs.lock"), "left 3\nleaky 2\n").unwrap();
    f.ide.save(doc).unwrap();
    f.ide.dependency_projects();
    f.ide.request_dependencies(PROJECT).unwrap();
    wait(&mut f.ide, "the new graph", |ide| {
        (ide.requirements_on(doc, 2..3).first()).is_some_and(|k| k.versions == ["2"])
    });
    let now = say(&[(1, "3"), (2, "2"), (3, "not in pkgs.lock")]);
    assert_eq!(lens(&mut f.ide, doc), now);
}

/// The readers of each ecosystem say where a requirement is written, from
/// its own files alone. Without a place there is no note.
#[test]
fn every_ecosystem_places_its_requirements() {
    let files = [
        (
            "rust/Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\nrand = { version = \"0.8\" }\n\n[dependencies.log]\nversion = \"0.4\"\n",
        ),
        ("rust/src/lib.rs", ""),
        (
            "rust/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\n \"log\",\n \"rand\",\n \"serde\",\n]\n\n[[package]]\nname = \"log\"\nversion = \"0.4.22\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"rand\"\nversion = \"0.8.5\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.203\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        ),
        (
            "js/package.json",
            "{\n  \"name\": \"b\",\n  \"dependencies\": {\n    \"left-pad\": \"^1.1.0\"\n  },\n  \"devDependencies\": {\n    \"vite\": \"^5.0.0\"\n  }\n}\n",
        ),
        (
            "js/package-lock.json",
            "{\n  \"name\": \"b\",\n  \"lockfileVersion\": 3,\n  \"packages\": {\n    \"\": { \"name\": \"b\", \"dependencies\": { \"left-pad\": \"^1.1.0\" }, \"devDependencies\": { \"vite\": \"^5.0.0\" } },\n    \"node_modules/left-pad\": { \"version\": \"1.3.0\" },\n    \"node_modules/vite\": { \"version\": \"5.4.1\", \"dev\": true }\n  }\n}\n",
        ),
        (
            "py/pyproject.toml",
            "[project]\nname = \"c\"\nversion = \"0.1.0\"\ndependencies = [\n  \"requests>=2\",\n  \"rich\",\n]\n",
        ),
        (
            "py/uv.lock",
            "version = 1\n\n[[package]]\nname = \"c\"\nversion = \"0.1.0\"\nsource = { virtual = \".\" }\ndependencies = [\n  { name = \"requests\" },\n  { name = \"rich\" },\n]\n\n[[package]]\nname = \"requests\"\nversion = \"2.32.3\"\nsource = { registry = \"https://pypi.org/simple\" }\n\n[[package]]\nname = \"rich\"\nversion = \"13.9.4\"\nsource = { registry = \"https://pypi.org/simple\" }\n",
        ),
        (
            "cs/d.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    <TargetFramework>net8.0</TargetFramework>\n  </PropertyGroup>\n  <ItemGroup>\n    <PackageReference Include=\"Serilog\" Version=\"[3.0,)\" />\n  </ItemGroup>\n</Project>\n",
        ),
        (
            "cs/packages.lock.json",
            "{\n  \"version\": 1,\n  \"dependencies\": {\n    \"net8.0\": {\n      \"Serilog\": { \"type\": \"Direct\", \"requested\": \"[3.0, )\", \"resolved\": \"3.1.1\" }\n    }\n  }\n}\n",
        ),
        (
            "java/pom.xml",
            "<project>\n  <modelVersion>4.0.0</modelVersion>\n  <groupId>x</groupId>\n  <artifactId>e</artifactId>\n  <version>1</version>\n  <dependencies>\n    <dependency>\n      <groupId>org.slf4j</groupId>\n      <artifactId>slf4j-api</artifactId>\n      <version>2.0.9</version>\n    </dependency>\n  </dependencies>\n</project>\n",
        ),
        (
            "cpp/CMakeLists.txt",
            "project(f)\nadd_executable(f main.cpp)\n",
        ),
        ("cpp/conanfile.txt", "[requires]\nzlib/1.3.1\nfmt/[>=10]\n"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(LENS, true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_)) && !ide.dependency_projects().is_empty()
    });
    let mut said = Vec::new();
    for (path, _) in files {
        let doc = ide.open_file(&root.join(path)).unwrap();
        ide.follow_requirements(doc);
        wait(&mut ide, path, |ide| {
            use ide_core::dependencies::ReadState;
            (ide.dependency_projects().iter()).all(|p| p.state != ReadState::Reading)
        });
        for k in ide.requirements_on(doc, 0..100) {
            if path.ends_with("pom.xml") {
                // Maven's own name, which a change needs; the artifact's
                // name alone is refused.
                assert_eq!(k.managed, "org.slf4j:slf4j-api");
                let remove = |name: &str| PackageRequest::Remove {
                    name: name.into(),
                    member: None,
                };
                assert!(
                    ide.plan_package_operation(&k.project, remove(&k.name))
                        .is_err()
                );
                let plan = ide
                    .plan_package_operation(&k.project, remove(&k.managed))
                    .unwrap();
                ide.discard_package_plan(plan.id);
            }
            let versions = k.versions.join(",");
            said.push(format!(
                "{path}:{} {} {:?} {versions}",
                k.line + 1,
                k.name,
                k.written
            ));
        }
    }
    assert_eq!(
        said,
        [
            r#"rust/Cargo.toml:6 serde Some("1") 1.0.203"#,
            r#"rust/Cargo.toml:7 rand Some("0.8") 0.8.5"#,
            r#"rust/Cargo.toml:9 log Some("0.4") 0.4.22"#,
            r#"js/package.json:4 left-pad Some("^1.1.0") 1.3.0"#,
            r#"js/package.json:7 vite Some("^5.0.0") 5.4.1"#,
            r#"py/pyproject.toml:5 requests Some(">=2") 2.32.3"#,
            r#"py/pyproject.toml:6 rich None 13.9.4"#,
            r#"cs/d.csproj:6 Serilog Some("[3.0, )") 3.1.1"#,
            r#"java/pom.xml:7 slf4j-api Some("2.0.9") 2.0.9"#,
            r#"cpp/conanfile.txt:2 zlib Some("1.3.1") "#,
            r#"cpp/conanfile.txt:3 fmt Some("[>=10]") "#,
        ]
    );
}

/// What the version lens costs: `cargo test --release ... what_the_version
/// -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_the_version_lens_costs() {
    for count in [50usize, 1000] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut toml =
            String::from("[package]\nname = \"a\"\nversion = \"0.1.0\"\n\n[dependencies]\n");
        let mut lock = String::from(
            "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\n",
        );
        for i in 0..count {
            toml += &format!("pkg-{i:04} = \"1\"\n");
            lock += &format!(" \"pkg-{i:04}\",\n");
        }
        lock += "]\n";
        for i in 0..count {
            lock += &format!(
                "\n[[package]]\nname = \"pkg-{i:04}\"\nversion = \"1.2.{i}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
            );
        }
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "").unwrap();
        std::fs::write(root.join("Cargo.toml"), toml).unwrap();
        std::fs::write(root.join("Cargo.lock"), lock).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(root.join(".config"))));
        ide.open_workspace(&root).unwrap();
        ide.request_projects().unwrap();
        wait(&mut ide, "discovery", |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
                && !ide.dependency_projects().is_empty()
        });
        let doc = ide.open_file(&root.join("Cargo.toml")).unwrap();
        let each = |ide: &mut Ide, n: u32| {
            let t = std::time::Instant::now();
            for _ in 0..n {
                ide.follow_requirements(doc);
                std::hint::black_box(ide.line_decorations(doc, 5..45));
            }
            t.elapsed() / n
        };
        let off = each(&mut ide, 200);
        ide.set_extension_enabled(LENS, true).unwrap();
        let t = std::time::Instant::now();
        ide.follow_requirements(doc);
        wait(&mut ide, "the notes", |ide| {
            ide.follow_requirements(doc);
            !ide.requirements_on(doc, 5..45).is_empty()
        });
        let first = t.elapsed();
        let on = each(&mut ide, 200);
        let mut edited = std::time::Duration::ZERO;
        for _ in 0..50 {
            ide.edit(doc, ide_core::text::EditCommand::Type("#".into()));
            edited += each(&mut ide, 1);
        }
        println!(
            "COST {count} packages: off {off:?}, first {first:?}, a frame {on:?}, after an edit {:?}",
            edited / 50
        );
    }
}
