//! The disable contract (EM-008): the plan before anything changes, the
//! ordered apply, late results of cancelled work dropped in the core,
//! "disabled is dead" per subsystem, shared resources kept, unsaved work
//! kept, and rapid enable and disable cycles with no leak.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extension_disable::{DisableChoice, DisableError, DisableOutcome, OperationKind};
use ide_core::extensions::EventKind;
use ide_core::extensions::{Lifecycle, Status};
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem,
    ProjectDescriptor, ProjectTarget, ProviderError, ProviderId, ProviderRole, TargetKind,
    TaskAction, TaskDescriptor, TaskDiagnostic, TaskPlan, TaskSeverity, WorkspaceSnapshot,
};
use ide_core::tasks::RunState;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions, ProjectsState};

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Project marker `fake.proj`; its `build` task prints a line, waits, then
/// reports a problem: the problem arrives after a disable.
#[derive(Debug)]
struct SlowTasks {
    id: ProviderId,
    program: PathBuf,
}

impl LanguageProvider for SlowTasks {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Tasks]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == "fake.proj")
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new(if self.id.as_str().starts_with("test.other") {
                    "otherlang"
                } else {
                    "fakelang"
                }),
                model: Default::default(),
                toolchain: None,
                targets: vec![ProjectTarget {
                    name: "app".into(),
                    kind: TargetKind::Package,
                    package: None,
                    ..Default::default()
                }],
            })
            .collect())
    }
    fn tasks(&self, project: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        Ok(vec![TaskDescriptor {
            id: "build".into(),
            label: "fake build".into(),
            provider: self.id.clone(),
            project: project.id.clone(),
            target: Some("app".into()),
            action: TaskAction::Build,
        }])
    }
    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        _: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        // `ignore` makes the fake process ignore the polite stop, so the
        // run lasts until it is killed after the grace period.
        let args = [
            "script",
            "out:compiling",
            "sleep:4000",
            "err:E main.fk:1:1: late",
            "exit:1",
        ]
        .map(str::to_owned)
        .to_vec();
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: self.program.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(Problems),
        })
    }
}

#[derive(Debug)]
struct Problems;

impl OutputParser for Problems {
    fn line(&mut self, _: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if let Some(message) = line.strip_prefix("E main.fk:1:1: ") {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: "main.fk".into(),
                line: 1,
                column: Some(1),
                severity: TaskSeverity::Error,
                message: message.into(),
            }));
        } else if line == "compiling" {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: "main.fk".into(),
                line: 1,
                column: Some(1),
                severity: TaskSeverity::Warning,
                message: "early".into(),
            }));
        }
    }
}

const FAKE: &str = "manifest_version = 2\nid = \"test.fake\"\nname = \"fake\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
    [[contributes.languages]]\nid = \"fakelang\"\nname = \"Fake\"\nextensions = [\"fk\"]\n\
    providers = { project = \"test.fake/tasks\", tasks = \"test.fake/tasks\" }\n";

const ADDON: &str = "manifest_version = 4\nid = \"test.addon\"\nname = \"Addon\"\nversion = \"1.0.0\"\n\
    requires = [\"test.fake\"]\nactivation = [\"onStartup\"]\n\n[host]\napi = \"^0.1\"\n\n\
    [[contributes.commands]]\nid = \"hello\"\ntitle = \"Hello\"\naction = { insert_text = \"hello\" }\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(&root).unwrap();
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn fake_ide(f: &Fixture) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = vec![FAKE.into(), ADDON.into()];
    options.providers = vec![Arc::new(SlowTasks {
        id: ProviderId::parse("test.fake/tasks").unwrap(),
        program: fake_proc(),
    })];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

fn bundled_ide(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn status(ide: &Ide, id: &str) -> Status {
    ide.extensions().get(id).unwrap().status().status
}

/// The plan lists dependents, running work and unsaved documents, and
/// nothing changes until the person answers. Applied, the run is
/// cancelled, its later problem is dropped, the dependent goes too, the
/// unsaved document stays open as plain text with its edits, and the
/// record is Disabled only once the run has ended.
#[test]
fn the_plan_comes_first_and_the_apply_stops_owned_work_and_drops_its_late_results() {
    let f = fixture(&[("fake.proj", ""), ("main.fk", "one\n")]);
    let mut ide = fake_ide(&f);
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let doc = ide.open_file(&f.root.join("main.fk")).unwrap();
    ide.edit(doc, EditCommand::Insert("edited ".into()));
    let task = ide
        .task_configs()
        .iter()
        .find(|c| c.label == "fake build")
        .expect("the provider's task")
        .id
        .clone();
    let run = ide.run_task(&task).unwrap();
    wait(&mut ide, "the early output", |ide| {
        !ide.task_run(run).unwrap().problems.is_empty()
    });

    // Its diagnostics name the run and its process (EM-014).
    let d = ide.extension_diagnostics("test.fake").unwrap();
    assert_eq!(d.operations, [(OperationKind::Task, 1)]);
    assert_eq!(d.processes_running, 1, "{d:?}");
    assert_eq!(d.processes[0].label, "fake build");
    assert!(d.processes[0].shared_with.is_empty());
    let other = ide.extension_diagnostics("test.addon").unwrap();
    assert!(other.operations.is_empty() && other.processes.is_empty());

    let plan = ide.extension_disable_plan("test.fake").unwrap();
    assert_eq!(plan.dependents, ["test.addon"]);
    assert_eq!(plan.operations.len(), 1, "{:?}", plan.operations);
    assert_eq!(plan.operations[0].kind, OperationKind::Task);
    assert_eq!(plan.operations[0].title, "fake build");
    assert_eq!(plan.unsaved, [f.root.join("main.fk")]);
    assert!(plan.needs_confirmation());

    // Without an answer nothing changes.
    let Err(DisableError::NeedsConfirmation(asked)) =
        ide.disable_extension("test.fake", DisableChoice::default())
    else {
        panic!("the plan needs an answer")
    };
    assert_eq!(*asked, plan);
    assert_eq!(status(&ide, "test.fake"), Status::Active);
    assert!(ide.task_run(run).unwrap().state.is_active());

    let outcome = ide
        .disable_extension(
            "test.fake",
            DisableChoice {
                disable_dependents: true,
                stop_operations: true,
            },
        )
        .unwrap();
    // Either the run already ended, or the record says it is stopping.
    if let DisableOutcome::Stopping(what) = &outcome {
        assert!(what.contains("1 run"), "{what}");
        let shown = ide.extensions().get("test.fake").unwrap().status();
        assert!(shown.transient, "{shown:?}");
        assert!(
            ide.set_extension_enabled("test.fake", true).is_err(),
            "cannot be enabled while its work ends"
        );
    }
    wait(&mut ide, "the run to end", |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    wait(&mut ide, "the teardown", |ide| {
        ide.extensions()
            .get("test.fake")
            .unwrap()
            .teardown
            .is_none()
    });
    assert_eq!(ide.task_run(run).unwrap().state, RunState::Cancelled);
    let problems: Vec<String> = ide
        .task_run(run)
        .unwrap()
        .problems
        .iter()
        .map(|p| p.diagnostic.message.clone())
        .collect();
    assert_eq!(problems, ["early"], "the late problem was dropped");
    assert_eq!(status(&ide, "test.fake"), Status::Disabled);
    assert_eq!(status(&ide, "test.addon"), Status::Disabled);
    let document = ide.document(doc).unwrap();
    assert_eq!(document.language.to_string(), "plaintext");
    assert!(document.is_dirty());
    assert_eq!(document.text.text(), "edited one\n");
    // Settings keep the choice; enabling restores both.
    assert!(ide.settings().disabled_extensions.contains("test.fake"));
    ide.set_extension_enabled("test.fake", true).unwrap();
    ide.set_extension_enabled("test.addon", true).unwrap();
    assert_eq!(ide.document(doc).unwrap().language.to_string(), "fakelang");
    assert_eq!(status(&ide, "test.addon"), Status::Active);
}

/// Disabled is dead, per subsystem, for bundled extensions: languages,
/// project discovery, toolchain probes, artifact inspectors (an open plan
/// becomes inert and says why), embedded-language diagnostics, commands
/// and activation events; re-enabling restores them without a restart.
#[test]
fn a_disabled_extension_leaves_nothing_registered_or_running() {
    let plan = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/languages/sql/tests/fixtures/pg16-analyze-join.json"),
    )
    .unwrap();
    let source = "fn f() {\n    // language=sql dialect=postgresql\n    let q = \"SELECT 'never FROM t\";\n}\n";
    let f = fixture(&[
        ("pyproject.toml", "[project]\nname = \"p\"\n"),
        ("app.py", "x = 1\n"),
        ("plan.json", plan.as_str()),
        ("lib.rs", source),
    ]);
    let mut ide = bundled_ide(&f);
    ide.request_projects().unwrap();
    wait(
        &mut ide,
        "discovery",
        |ide| matches!(ide.projects(), ProjectsState::Ready(r) if !r.projects.is_empty()),
    );
    ide.toolchains_activate_all();
    assert!(ide.toolchains_active().contains(&"python".to_owned()));

    // Python: language, projects and probes go; the document stays open.
    let py = ide.open_file(&f.root.join("app.py")).unwrap();
    ide.set_extension_enabled("sorite.python", false).unwrap();
    assert!(ide.languages().get(&LanguageId::new("python")).is_none());
    assert_eq!(ide.document(py).unwrap().language.to_string(), "plaintext");
    assert!(!ide.toolchains_active().contains(&"python".to_owned()));
    ide.toolchains_activate_all();
    assert!(
        !ide.toolchains_active().contains(&"python".to_owned()),
        "opening the toolchain list does not probe a disabled language"
    );
    wait(
        &mut ide,
        "rediscovery without Python",
        |ide| matches!(ide.projects(), ProjectsState::Ready(r) if r.projects.iter().all(|p| p.language.as_str() != "python")),
    );
    let record = ide.extensions().get("sorite.python").unwrap();
    assert_eq!(record.lifecycle, Lifecycle::Disabled);
    assert!(
        !ide.extensions()
            .active_contributions()
            .mentions("sorite.python")
    );
    ide.open_file(&f.root.join("app.py")).unwrap();
    assert_eq!(
        ide.extensions().get("sorite.python").unwrap().lifecycle,
        Lifecycle::Disabled,
        "no activation event wakes a disabled extension"
    );

    // SQL: its plan inspector goes and an open plan becomes inert; its
    // embedded diagnostics leave host documents.
    let artifact = ide.inspect_artifact(&f.root.join("plan.json")).unwrap();
    wait(&mut ide, "the plan", |ide| {
        ide.artifact(artifact).unwrap().inspection().is_some()
    });
    let rs = ide.open_file(&f.root.join("lib.rs")).unwrap();
    let embedded = |ide: &Ide| {
        ide.document(rs)
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| d.source.as_deref() == Some("sql (embedded)"))
    };
    let settle = |ide: &mut Ide| {
        for _ in 0..4 {
            assert!(ide.wait_for_syntax(Duration::from_secs(10)));
            ide.poll(Instant::now());
            assert!(ide.wait_for_analysis(Duration::from_secs(10)));
        }
    };
    settle(&mut ide);
    assert!(embedded(&ide), "the SQL analyser checks the literal");
    let has_plan = |ide: &Ide| {
        ide.artifact_providers()
            .iter()
            .any(|(id, _)| id == "sorite.sql/plan")
    };
    assert!(has_plan(&ide));

    ide.set_extension_enabled("sorite.sql", false).unwrap();
    settle(&mut ide);
    assert!(!has_plan(&ide));
    let entry = ide.artifact(artifact).unwrap();
    assert!(
        matches!(&entry.view, ide_core::artifacts::ArtifactView::Failed(m) if m.contains("sorite.sql is disabled")),
        "{:?}",
        entry.view
    );
    assert!(!embedded(&ide), "embedded diagnostics removed");
    assert!(ide.languages().get(&LanguageId::new("sql")).is_none());

    // Re-enabling restores everything without a restart.
    ide.set_extension_enabled("sorite.sql", true).unwrap();
    ide.set_extension_enabled("sorite.python", true).unwrap();
    settle(&mut ide);
    assert!(has_plan(&ide));
    assert!(embedded(&ide));
    ide.refresh_artifact(artifact).unwrap();
    wait(&mut ide, "the plan again", |ide| {
        ide.artifact(artifact).unwrap().inspection().is_some()
    });
    ide.toolchains_activate_all();
    assert!(ide.toolchains_active().contains(&"python".to_owned()));
    wait(
        &mut ide,
        "Python projects again",
        |ide| matches!(ide.projects(), ProjectsState::Ready(r) if r.projects.iter().any(|p| p.language.as_str() == "python")),
    );
}

/// A language server two languages use survives disabling the extension
/// of one of them; disabling the last owner stops it.
#[test]
fn a_shared_server_survives_disabling_one_of_its_owners() {
    let server = |id: &str, language: &str, ext: &str| {
        format!(
            "manifest_version = 2\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
             [[contributes.languages]]\nid = \"{language}\"\nname = \"{language}\"\nextensions = [\"{ext}\"]\n\
             providers = {{ semantic = \"test.shared/semantic\" }}\n"
        )
    };
    let f = fixture(&[("a.sa", "a\n"), ("b.sb", "b\n")]);
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = vec![
        server("test.one", "lang-a", "sa"),
        server("test.two", "lang-b", "sb"),
    ];
    options.providers = vec![Arc::new(SharedSemantic(
        ProviderId::parse("test.shared/semantic").unwrap(),
    ))];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.open_file(&f.root.join("a.sa")).unwrap();
    ide.open_file(&f.root.join("b.sb")).unwrap();
    let running = |ide: &Ide| {
        ide.service_statuses().iter().any(|s| {
            s.key.server_id == "shared-lsp"
                && s.state == ide_core::languages::lsp::ServiceState::Running
        })
    };
    wait(&mut ide, "the shared server", running);
    let spawned = ide.services_spawned();
    // Each owner lists the process and names the other (EM-014).
    for (id, other) in [("test.one", "test.two"), ("test.two", "test.one")] {
        let d = ide.extension_diagnostics(id).unwrap();
        assert_eq!(d.processes.len(), 1, "{d:?}");
        assert_eq!(d.processes[0].label, "shared-lsp");
        assert_eq!(d.processes[0].shared_with, [other]);
        assert_eq!(d.launches.len(), 1);
        assert!(d.launches[0].0 == "shared-lsp" && d.launches[0].1.launched >= 1);
    }

    // Measured only once something shows it, for each owner, and counted
    // as neither's own while both use it (EM-015).
    let usage = |ide: &Ide, id: &str| ide.extension_diagnostics(id).unwrap().usage;
    assert!(usage(&ide, "test.one").is_none());
    assert_eq!(ide.resource_samplers_started(), 0);
    ide.set_extension_resources_visible(true);
    wait(&mut ide, "a sample of the shared server", |ide| {
        usage(ide, "test.one").is_some_and(|u| !u.processes.is_empty())
    });
    for (id, other) in [("test.one", "test.two"), ("test.two", "test.one")] {
        let u = usage(&ide, id).unwrap();
        assert_eq!(u.processes[0].shared_with, [other], "{u:?}");
        assert_eq!((u.own_memory, u.own_cpu_percent), (None, None));
        #[cfg(target_os = "linux")]
        assert!(u.processes[0].memory.unwrap().1 > 0);
    }

    ide.set_extension_enabled("test.one", false).unwrap();
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(running(&ide), "still used by lang-b");
    assert_eq!(ide.services_spawned(), spawned, "not restarted either");
    let d = ide.extension_diagnostics("test.two").unwrap();
    assert!(d.processes[0].shared_with.is_empty(), "no longer shared");
    // The next sample counts it as the last user's own, with CPU once
    // there are two to compare.
    wait(&mut ide, "the server measured as its own", |ide| {
        usage(ide, "test.two").is_some_and(|u| u.own_cpu_percent.is_some())
    });
    let own = usage(&ide, "test.two").unwrap();
    assert_eq!(own.own_memory, own.processes[0].memory);
    assert!(own.own_memory.is_some());
    let view = ide.extensions_view("@sort:memory");
    assert!(view.sort_available);
    assert_eq!(view.rows[0].id, "test.two", "the only one measured");
    // Hidden again: the sampler stops and old figures are not shown.
    ide.set_extension_resources_visible(false);
    assert!(!ide.resource_sampler_running());
    assert!(usage(&ide, "test.two").is_none());
    assert!(!ide.extensions_view("@sort:memory").sort_available);

    ide.set_extension_enabled("test.two", false).unwrap();
    wait(&mut ide, "the server to stop", |ide| !running(ide));
}

#[derive(Debug)]
struct SharedSemantic(ProviderId);

impl LanguageProvider for SharedSemantic {
    fn id(&self) -> &ProviderId {
        &self.0
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn semantic(&self) -> Result<ide_core::languages::provider::SemanticConfig, ProviderError> {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().parent().unwrap();
        let command = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
        if !command.exists() {
            let status = Command::new(env!("CARGO"))
                .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
                .status()
                .unwrap();
            assert!(status.success());
        }
        Ok(ide_core::languages::provider::SemanticConfig {
            server: ide_core::languages::lsp::ServerConfig {
                id: "shared-lsp".into(),
                command,
                args: Vec::new(),
                settings: None,
                inherit_env: Vec::new(),
                runtimes: Vec::new(),
                runtime_gap: None,
                env: Vec::new(),
                initialization_options: None,
                approved: None,
                client_commands: Vec::new(),
                startup: None,
                save_check: None,
                readiness: ide_core::languages::lsp::ServerReadiness::Running,
            },
            capabilities: ide_core::languages::CapabilitySet::empty(),
        })
    }
}

#[derive(Debug)]
struct MissingServer(ProviderId);

impl LanguageProvider for MissingServer {
    fn id(&self) -> &ProviderId {
        &self.0
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn semantic(&self) -> Result<ide_core::languages::provider::SemanticConfig, ProviderError> {
        let mut config = SharedSemantic(self.0.clone()).semantic()?;
        config.server.id = "missing-lsp".into();
        config.server.command = config.server.command.with_file_name("no-such-server");
        Ok(config)
    }
}

/// EM-014: the history says why and when an extension activated, how long
/// registering it took, that its server failed, and each enable and
/// disable, newest first.
#[test]
fn the_history_follows_activation_errors_and_toggles() {
    let f = fixture(&[("a.ma", "a\n")]);
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = vec![
        "manifest_version = 5\nid = \"test.missing\"\nname = \"Missing\"\nversion = \"0.1.0\"\n\
         [host]\napi = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"lang-m\"\nname = \"M\"\nextensions = [\"ma\"]\n\
         providers = { semantic = \"test.missing/semantic\" }\n"
            .into(),
    ];
    options.providers = vec![Arc::new(MissingServer(
        ProviderId::parse("test.missing/semantic").unwrap(),
    ))];
    let mut ide = Ide::new(options);
    // Themes start with Sorite, and their time is recorded too.
    let theme = ide.extension_diagnostics("sorite.solarized").unwrap();
    assert_eq!(theme.history.len(), 1, "{theme:?}");
    assert_eq!(theme.history[0].reason, "start-up");
    assert!(theme.history[0].activation.unwrap().together > 1);
    assert!(
        ide.extension_diagnostics("test.missing")
            .unwrap()
            .history
            .is_empty(),
        "nothing happened to a waiting extension"
    );
    assert!(ide.extension_diagnostics("no.such").is_none());

    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.open_file(&f.root.join("a.ma")).unwrap();
    wait(&mut ide, "the server's failure", |ide| {
        ide.extension_diagnostics("test.missing")
            .unwrap()
            .history
            .iter()
            .any(|e| e.kind == EventKind::Error)
    });
    ide.set_extension_enabled("test.missing", false).unwrap();
    ide.set_extension_enabled("test.missing", true).unwrap();
    let d = ide.extension_diagnostics("test.missing").unwrap();
    let kinds: Vec<EventKind> = d.history.iter().map(|e| e.kind).collect();
    let first = d.history.last().unwrap();
    assert_eq!(first.kind, EventKind::Activated, "{d:?}");
    assert_eq!(first.reason, "onLanguage:lang-m");
    assert_eq!(first.activation.unwrap().together, 1);
    let error = d
        .history
        .iter()
        .find(|e| e.kind == EventKind::Error)
        .unwrap();
    assert!(error.reason.starts_with("missing-lsp: "), "{error:?}");
    assert!(kinds.contains(&EventKind::Disabled) && kinds.contains(&EventKind::Enabled));
    assert!(
        kinds.iter().position(|k| *k == EventKind::Enabled)
            < kinds.iter().position(|k| *k == EventKind::Disabled),
        "newest first: {kinds:?}"
    );
    assert!(d.processes.is_empty() && d.operations.is_empty());
}

/// 100 enable and disable cycles of a language with an open document and
/// a running server leave no leaked server, document binding or record
/// state, and each cycle ends a generation.
#[test]
fn rapid_enable_and_disable_cycles_leak_nothing() {
    let f = fixture(&[("main.fk", "x\n"), ("fake.proj", "")]);
    let mut ide = fake_ide(&f);
    let doc = ide.open_file(&f.root.join("main.fk")).unwrap();
    let first = ide.extensions().get("test.fake").unwrap().generation;
    for _ in 0..100 {
        ide.set_extension_enabled("test.fake", false).unwrap();
        ide.set_extension_enabled("test.fake", true).unwrap();
    }
    ide.poll(Instant::now());
    let record = ide.extensions().get("test.fake").unwrap();
    assert_eq!(record.generation, first + 100);
    assert!(record.teardown.is_none());
    assert_eq!(status(&ide, "test.addon"), Status::Active, "dependant back");
    assert_eq!(ide.document(doc).unwrap().language.to_string(), "fakelang");
    assert!(ide.task_runs().is_empty(), "no work started by the cycles");
}

/// A debug session of a language's program is owned by that language's
/// extension: the plan lists it and the apply stops it; another
/// extension's session keeps running.
#[test]
fn disabling_stops_the_debug_sessions_of_its_languages_only() {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let adapter = dir.join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !adapter.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    let f = fixture(&[("main.fk", "a\nb\nc\n"), ("other.py", "a = 1\nb = 2\n")]);
    let mut ide = fake_ide(&f);
    let plan = |program: PathBuf| ide_core::languages::provider::LaunchPlan {
        adapter: Invocation {
            program: adapter.clone(),
            // Neither program ends by itself: what ends was stopped.
            args: vec!["--stays".into()],
            cwd: f.root.clone(),
            env: Default::default(),
        },
        adapter_id: "fake".into(),
        adapter_version: None,
        request: ide_core::languages::provider::DebugRequest::Launch {
            program: program.clone(),
            args: Vec::new(),
        },
        arguments: serde_json::json!({ "program": program }),
        cwd: f.root.clone(),
        locals_without_side_effects: false,
        transport: ide_core::languages::provider::AdapterTransport::Stdio,
    };
    let fake = ide
        .start_debugging(plan(f.root.join("main.fk")), "fake")
        .unwrap();
    let python = ide
        .start_debugging(plan(f.root.join("other.py")), "python")
        .unwrap();
    let live = |ide: &Ide, id: u64| {
        ide.debug_sessions()
            .iter()
            .any(|s| s.id == id && s.state.is_live())
    };
    let plan = ide.extension_disable_plan("test.fake").unwrap();
    let debug: Vec<u64> = plan
        .operations
        .iter()
        .filter(|o| o.kind == OperationKind::Debug)
        .map(|o| o.id)
        .collect();
    assert_eq!(debug, [fake]);
    ide.disable_extension(
        "test.fake",
        DisableChoice {
            disable_dependents: true,
            stop_operations: true,
        },
    )
    .unwrap();
    wait(&mut ide, "the fake language's session to end", |ide| {
        !live(ide, fake)
    });
    wait(&mut ide, "the teardown", |ide| {
        ide.extensions()
            .get("test.fake")
            .unwrap()
            .teardown
            .is_none()
    });
    // Time for a program that ends by itself to do so.
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
    assert!(
        live(&ide, python),
        "another extension's session keeps running"
    );
    ide.debug_stop_session(python);
}

/// Another extension whose provider runs the same kind of task.
const OTHER: &str = "manifest_version = 2\nid = \"test.other\"\nname = \"other\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
    [[contributes.languages]]\nid = \"otherlang\"\nname = \"Other\"\nextensions = [\"ot\"]\n\
    providers = { project = \"test.other/tasks\", tasks = \"test.other/tasks\" }\n";

/// P4-035: a switch between workspaces with different preferences asks
/// nothing and stops only what the extension that goes off owns. Another
/// extension's run, unsaved edits, results that were already there and
/// settings stay; late results are dropped; the reason is told.
#[test]
fn a_workspace_switch_stops_only_the_affected_work_and_says_why() {
    let f = fixture(&[("fake.proj", ""), ("main.fk", "one\n")]);
    let second = f._dir.path().join("second");
    fs::create_dir_all(&second).unwrap();
    let second = ide_core::workspace::canonicalize(&second).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = vec![FAKE.into(), OTHER.into()];
    options.providers = ["test.fake/tasks", "test.other/tasks"]
        .into_iter()
        .map(|id| {
            Arc::new(SlowTasks {
                id: ProviderId::parse(id).unwrap(),
                program: fake_proc(),
            }) as Arc<dyn LanguageProvider>
        })
        .collect();
    let mut ide = Ide::new(options);
    // The second workspace turns the first extension off.
    ide.open_workspace(&second).unwrap();
    ide.set_extension_preference(
        "test.fake",
        ide_core::extension_scopes::EnablementScope::Workspace,
        Some(false),
        DisableChoice::default(),
    )
    .unwrap();
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    assert_eq!(status(&ide, "test.fake"), Status::Active);
    ide.add_roots(vec![second.clone()]).unwrap();
    wait(&mut ide, "the second folder", |ide| ide.roots().len() == 2);
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let doc = ide.open_file(&f.root.join("main.fk")).unwrap();
    ide.edit(doc, EditCommand::Insert("edited ".into()));
    let mut runs = Vec::new();
    for provider in ["test.fake/tasks", "test.other/tasks"] {
        let task = ide
            .task_configs()
            .iter()
            .find(|c| c.id.to_string().contains(provider))
            .unwrap_or_else(|| panic!("no task of {provider}: {:?}", ide.task_configs()))
            .id
            .clone();
        runs.push(ide.run_task(&task).unwrap());
    }
    wait(&mut ide, "the early output", |ide| {
        runs.iter()
            .all(|r| !ide.task_run(*r).unwrap().problems.is_empty())
    });
    ide.take_notices();

    // The second folder becomes the workspace's first: its preferences
    // apply, without a question.
    let id = ide.roots()[1].id();
    ide.move_root(id, 0).unwrap();
    let notices: Vec<String> = ide
        .take_notices()
        .iter()
        .map(|n| n.text().to_owned())
        .collect();
    assert!(
        notices
            .iter()
            .any(|n| n == "Stopped run \"fake build\": fake is off in this workspace."),
        "{notices:?}"
    );
    wait(&mut ide, "the owned run to end", |ide| {
        !ide.task_run(runs[0]).unwrap().state.is_active()
    });
    assert_eq!(ide.task_run(runs[0]).unwrap().state, RunState::Cancelled);
    assert_eq!(status(&ide, "test.fake"), Status::Disabled);
    assert_eq!(status(&ide, "test.other"), Status::Active);
    assert_eq!(
        ide.document(doc).unwrap().text.text(),
        "edited one\n",
        "unsaved edits are kept"
    );
    wait(&mut ide, "the other run to finish by itself", |ide| {
        !ide.task_run(runs[1]).unwrap().state.is_active()
    });
    let messages = |ide: &Ide, run| -> Vec<String> {
        ide.task_run(run)
            .unwrap()
            .problems
            .iter()
            .map(|p| p.diagnostic.message.clone())
            .collect()
    };
    assert_eq!(messages(&ide, runs[0]), ["early"], "no late result");
    // Shown worst first.
    assert_eq!(messages(&ide, runs[1]), ["late", "early"]);
    // Only the second workspace's preference was ever recorded.
    assert!(!ide.settings().disabled_extensions.contains("test.fake"));
    let id = ide.roots()[1].id();
    ide.move_root(id, 0).unwrap();
    assert_eq!(status(&ide, "test.fake"), Status::Active);
}
