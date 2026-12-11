//! Run configurations backed by a language provider (Phase 3 018):
//! suggestions from discovery, Run through the provider's tasks, Debug
//! of a target (build, then debug the artifact it reported), Debug of a
//! source program, switching between languages, and attach refused
//! clearly until the debugger supports it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    BuildArtifact, CancelToken, DebugConfig, DebugRequest, Invocation, LanguageProvider,
    LaunchPlan, OutputParser, OutputStream, ParsedItem, ProjectDescriptor, ProjectTarget,
    ProviderError, ProviderId, ProviderRole, TargetKind, TaskAction, TaskDescriptor, TaskPlan,
    WorkspaceSnapshot,
};
use ide_core::run_sessions::{ComponentState, RunMode};
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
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

/// Language `lang` for projects marked by `<lang>.proj`: tasks build,
/// run (target `app`) and test; the build reports `app.txt` as the `app`
/// executable, which the fake adapter "runs".
#[derive(Debug)]
struct FakeLang {
    id: ProviderId,
    lang: &'static str,
    proc: PathBuf,
    dap: PathBuf,
}

impl LanguageProvider for FakeLang {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[
            ProviderRole::Project,
            ProviderRole::Tasks,
            ProviderRole::Debug,
        ]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let marker = format!("{}.proj", self.lang);
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == marker)
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new(self.lang),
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
        Ok([
            ("build", TaskAction::Build),
            ("run", TaskAction::Run),
            ("test", TaskAction::Test),
        ]
        .into_iter()
        .map(|(id, action)| TaskDescriptor {
            id: id.into(),
            label: format!("{} {id}", self.lang),
            provider: self.id.clone(),
            project: project.id.clone(),
            target: Some("app".into()),
            action,
        })
        .collect())
    }
    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let args: Vec<String> = match task.action {
            TaskAction::Build => vec!["script".into(), "out:BUILT app".into()],
            TaskAction::Run => vec!["args".into(), format!("{}-run", self.lang)],
            _ => vec!["args".into(), format!("{}-test", self.lang)],
        };
        Ok(TaskPlan {
            invocation: Invocation {
                program: self.proc.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(Artifacts(project.root.join("app.txt"))),
        })
    }
    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        let (program, cwd) = match &config.request {
            DebugRequest::Launch { program, .. } => {
                (program.clone(), program.parent().unwrap().to_path_buf())
            }
            DebugRequest::Attach { .. } => (PathBuf::new(), std::env::temp_dir()),
        };
        Ok(LaunchPlan {
            adapter: Invocation {
                program: self.dap.clone(),
                args: Vec::new(),
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "fake".into(),
            request: config.request.clone(),
            arguments: serde_json::json!({ "program": program }),
            cwd,
            locals_without_side_effects: false,
        })
    }
}

#[derive(Debug)]
struct Artifacts(PathBuf);

impl OutputParser for Artifacts {
    fn line(&mut self, _: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if let Some(target) = line.strip_prefix("BUILT ") {
            out.push(ParsedItem::Artifact(BuildArtifact {
                target: target.into(),
                kind: "bin".into(),
                executable: self.0.clone(),
                test: false,
            }));
        }
    }
}

fn manifest(lang: &str) -> String {
    format!(
        "manifest_version = 2\nid = \"test.{lang}\"\nname = \"{lang}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"{lang}\"\nname = \"{lang}\"\nextensions = [\"{lang}\"]\n\
         providers = {{ project = \"test.{lang}/p\", tasks = \"test.{lang}/p\", debug = \"test.{lang}/p\" }}\n"
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in [
        ("api/apia.proj", ""),
        ("api/app.txt", "one\ntwo\nthree\n"),
        ("api/script.apia", "a\nb\n"),
        ("web/webb.proj", ""),
        ("web/app.txt", "x\ny\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let proc = built("ide-process", "ide-fake-proc");
    let dap = built("ide-debug", "ide-fake-dap");
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.extra_extensions = vec![manifest("apia"), manifest("webb")];
    options.providers = ["apia", "webb"]
        .into_iter()
        .map(|lang| {
            Arc::new(FakeLang {
                id: ProviderId::parse(&format!("test.{lang}/p")).unwrap(),
                lang,
                proc: proc.clone(),
                dap: dap.clone(),
            }) as Arc<dyn LanguageProvider>
        })
        .collect();
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Fixture { _dir: dir, ide }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn stdout(ide: &Ide, session: &ide_core::run_sessions::RunSessionId) -> String {
    let run = *ide.run_session(session).unwrap().components[0]
        .runs
        .last()
        .unwrap();
    ide.task_output(run, OutputStream::Stdout).unwrap()
}

fn project_of(ide: &Ide, lang: &str) -> String {
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    report
        .projects
        .iter()
        .find(|p| p.language.as_str() == lang)
        .unwrap()
        .id
        .clone()
}

#[test]
fn suggestions_come_from_discovery_and_run_through_the_providers_tasks() {
    let mut f = fixture();
    let suggestions = f.ide.run_configuration_suggestions();
    let kinds: Vec<_> = suggestions
        .iter()
        .map(|s| (s.kind.clone(), s.target.clone().unwrap()))
        .collect();
    assert_eq!(kinds.len(), 4, "{suggestions:?}");
    assert!(kinds.contains(&(RunKind::Launch, "app".into())));
    assert!(kinds.contains(&(RunKind::Test, "app".into())));
    // Saving them all, then switching between the two languages.
    for s in suggestions {
        f.ide
            .save_run_configuration(s, Scope::Private, None)
            .unwrap();
    }
    assert!(
        f.ide.run_configuration_suggestions().is_empty(),
        "nothing left to suggest"
    );
    let launches: Vec<_> = f
        .ide
        .run_configurations()
        .iter()
        .filter(|e| e.config.kind == RunKind::Launch)
        .map(|e| (e.config.id.clone(), e.config.project.clone().unwrap()))
        .collect();
    for (id, project) in &launches {
        let mut config = f.ide.run_configuration(id).unwrap().config.clone();
        config.args = vec!["--port".into(), "5000".into()];
        f.ide
            .save_run_configuration(config, Scope::Private, Some(id))
            .unwrap();
        f.ide.select_run_configuration(id).unwrap();
        let preview = f.ide.run_configuration_preview(id, RunMode::Run).unwrap();
        assert!(
            preview.components[0].program.contains("task `run`"),
            "{preview:?}"
        );
        let session = f.ide.start_run_configuration(id, RunMode::Run).unwrap();
        wait(&mut f.ide, "the run", |ide| {
            ide.run_session(&session).unwrap().is_finished()
        });
        let out = stdout(&f.ide, &session);
        let lang = if project.contains("apia") {
            "apia"
        } else {
            "webb"
        };
        assert!(out.contains(&format!("arg:{lang}-run")), "{out}");
        assert!(out.contains("arg:--port\narg:5000"), "{out}");
    }
}

#[test]
fn debugging_a_target_builds_first_then_debugs_what_the_build_reported() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    let mut config = RunConfiguration::new("api", "API", RunKind::Launch);
    config.project = Some(project.clone());
    config.target = Some("app".into());
    f.ide
        .save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let preview = f
        .ide
        .run_configuration_preview("api", RunMode::Debug)
        .unwrap();
    assert!(preview.components[0].debugger);
    assert!(preview.components[0].program.contains("build, then debug"));

    let session = f
        .ide
        .start_run_configuration("api", RunMode::Debug)
        .unwrap();
    assert_eq!(
        f.ide.run_session(&session).unwrap().components[0].state,
        ComponentState::Building
    );
    wait(&mut f.ide, "the debug session", |ide| {
        ide.run_session(&session).unwrap().components[0]
            .debug
            .is_some()
    });
    let label = f.ide.debug_label().map(|(_, l)| l.to_owned());
    assert_eq!(label.as_deref(), Some("app"));
    // Stop ends the debug session the run session owns.
    f.ide.stop_run_session(&session).unwrap();
    wait(&mut f.ide, "the debugger to end", |ide| {
        ide.debug_session().is_none_or(|s| {
            matches!(
                s.state(),
                ide_debug::SessionState::Ended | ide_debug::SessionState::Terminating
            )
        })
    });
}

#[test]
fn a_source_program_is_debugged_with_its_arguments_and_attach_waits_for_the_debugger() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    let mut script = RunConfiguration::new("script", "Script", RunKind::Launch);
    script.project = Some(project.clone());
    script.program = Some("api/script.apia".into());
    script.args = vec!["--verbose".into()];
    f.ide
        .save_run_configuration(script, Scope::Private, None)
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("script", RunMode::Debug)
        .unwrap();
    let component = &f.ide.run_session(&session).unwrap().components[0];
    assert!(component.debug.is_some(), "{component:?}");
    assert_eq!(f.ide.debug_label().unwrap().1, "script.apia");
    f.ide.stop_run_session(&session).unwrap();

    let mut attach = RunConfiguration::new("attach", "Attach", RunKind::Attach);
    attach.project = Some(project);
    attach.process = Some(4242);
    f.ide
        .save_run_configuration(attach, Scope::Private, None)
        .unwrap();
    assert!(
        f.ide
            .start_run_configuration("attach", RunMode::Run)
            .is_err()
    );
    let err = f
        .ide
        .start_run_configuration("attach", RunMode::Debug)
        .unwrap_err();
    assert!(err.contains("not supported"), "{err}");
}

#[test]
fn two_variants_of_one_target_keep_their_own_arguments() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    for (id, port) in [("dev", "5000"), ("staging", "6000")] {
        let mut config = RunConfiguration::new(id, id, RunKind::Launch);
        config.project = Some(project.clone());
        config.target = Some("app".into());
        config.args = vec!["--port".into(), port.into()];
        f.ide
            .save_run_configuration(config, Scope::Private, None)
            .unwrap();
    }
    for (id, port) in [("staging", "6000"), ("dev", "5000")] {
        f.ide.select_run_configuration(id).unwrap();
        let session = f.ide.start_run_configuration(id, RunMode::Run).unwrap();
        wait(&mut f.ide, "the run", |ide| {
            ide.run_session(&session).unwrap().is_finished()
        });
        let out = stdout(&f.ide, &session);
        assert!(out.contains(&format!("arg:--port\narg:{port}")), "{out}");
        assert_eq!(
            f.ide
                .selected_run_configuration()
                .map(|e| e.config.id.as_str()),
            Some(id)
        );
    }
}
