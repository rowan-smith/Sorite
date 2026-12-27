//! Run configurations backed by a language provider (Phase 3 018):
//! suggestions from discovery, Run through the provider's tasks, Debug
//! of a target (build, then debug the artifact it reported), Debug of a
//! source program, switching between languages, and (019) Run and Debug
//! given the same arguments, variables and folder, several debug sessions
//! at once, attach, and options a debugger cannot take refused clearly.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    BuildArtifact, CancelToken, DebugConfig, DebugRequest, Invocation, LanguageProvider,
    LaunchPlan, LaunchProfile, OutputParser, OutputStream, ParsedItem, ProjectDescriptor,
    ProjectTarget, ProviderError, ProviderId, ProviderRole, TargetKind, TaskAction, TaskDescriptor,
    TaskOptions, TaskPlan, WorkspaceSnapshot,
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
                model: Default::default(),
                toolchain: None,
                targets: vec![ProjectTarget {
                    name: "app".into(),
                    kind: TargetKind::Package,
                    package: None,
                    ..Default::default()
                }],
            })
            .map(|mut project| {
                project.model.configurations = vec!["Debug".into(), "Release".into()];
                project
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
            prepare: Vec::new(),
            invocation: Invocation {
                program: self.proc.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(Artifacts(project.root.join("app.txt"))),
        })
    }
    fn builds_configurations(&self, _: &ProjectDescriptor) -> bool {
        self.lang == "apia"
    }
    fn resolve_task_with(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
        options: &TaskOptions,
    ) -> Result<TaskPlan, ProviderError> {
        let mut plan = self.resolve_task(project, task)?;
        if let Some(c) = &options.configuration {
            plan.invocation.args.push(format!("out:as {c}"));
        }
        Ok(plan)
    }
    fn debug_adapters(&self) -> &'static [&'static str] {
        if self.lang == "apia" {
            &["one", "two"]
        } else {
            &[]
        }
    }
    fn contract(&self) -> ide_contracts::ContractVersion {
        if self.lang == "olda" {
            // Written before 3.1: no debug variables or working folder.
            ide_contracts::ContractVersion::new(3, 0)
        } else {
            ide_core::languages::provider::PROVIDER_CONTRACT
        }
    }
    fn launch_profile(
        &self,
        _: &ProjectDescriptor,
        target: Option<&str>,
        profile: &str,
    ) -> Result<LaunchProfile, ProviderError> {
        if profile != "local" {
            return Err(ProviderError::Invalid(format!("no profile `{profile}`")));
        }
        Ok(LaunchProfile {
            run_args: vec!["--plain".into()],
            args: vec![format!("--for={}", target.unwrap_or("none"))],
            env: vec![
                ("MODE".into(), "profile".into()),
                ("PORT".into(), "5080".into()),
            ],
        })
    }
    fn thread_waits(&self) -> &[ide_core::languages::concurrency::WaitRule] {
        ide_core::languages::concurrency::NATIVE_WAITS
    }
    fn stacks_on_request(&self) -> Option<&'static str> {
        Some("It can end.")
    }
    fn task_query(&self) -> Option<ide_core::languages::concurrency::TaskQuery> {
        Some(ide_core::languages::concurrency::TaskQuery {
            expression: "tasks()".into(),
            runs: "Runs tasks().",
        })
    }
    fn read_tasks(&self, answer: &str) -> Result<ide_core::languages::concurrency::Tasks, String> {
        use ide_core::languages::concurrency::{Task, Tasks};
        let task = Task {
            name: answer.to_owned(),
            current: true,
            chain: Vec::new(),
            awaits: None,
            waits_for: Vec::new(),
        };
        Ok(Tasks {
            tasks: vec![task],
            dropped: 0,
        })
    }
    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        config.check_attach_options()?;
        let (program, cwd, arguments) = match &config.request {
            DebugRequest::Launch { program, args } => {
                let cwd = config
                    .cwd
                    .clone()
                    .unwrap_or_else(|| program.parent().unwrap().to_path_buf());
                let arguments = serde_json::json!({
                    "program": program, "args": args, "cwd": cwd, "env": config.env,
                });
                (program.clone(), cwd, arguments)
            }
            DebugRequest::Attach { process_id } => (
                PathBuf::new(),
                std::env::temp_dir(),
                serde_json::json!({ "processId": process_id }),
            ),
            DebugRequest::Module { .. } => return Err(DebugRequest::module_refused("Fake")),
            DebugRequest::Connect { .. } => return Err(DebugRequest::connect_refused("Fake")),
            DebugRequest::Page { url, root, profile } => {
                // As a browser would: its profile is in use.
                fs::write(profile.join("Cookies"), "in use").unwrap();
                (
                    PathBuf::new(),
                    root.clone(),
                    serde_json::json!({ "args": [url, profile], "cwd": root }),
                )
            }
        };
        let _ = program;
        let mut flags = vec!["--echo-launch", "--threads", "--blocked"];
        if matches!(config.request, DebugRequest::Page { .. }) {
            flags.push("--stays");
        }
        let mut arguments = arguments;
        if let Some(adapter) = &config.adapter {
            arguments["env"]["ADAPTER"] = serde_json::json!(adapter);
        }
        Ok(LaunchPlan {
            adapter: Invocation {
                program: self.dap.clone(),
                args: flags.into_iter().map(String::from).collect(),
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "fake".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            locals_without_side_effects: false,
            transport: ide_core::languages::provider::AdapterTransport::Stdio,
        })
    }
}

#[derive(Debug)]
struct Artifacts(PathBuf);

impl OutputParser for Artifacts {
    fn line(&mut self, _: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if let Some(target) = line.strip_prefix("BUILT ") {
            out.push(ParsedItem::Artifact(BuildArtifact {
                fresh: false,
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
    fixture_with(&["apia", "webb"])
}

/// Projects of the given languages (of `apia`, `webb` and `olda`, whose
/// provider predates contract 3.1).
fn fixture_with(langs: &[&'static str]) -> Fixture {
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
        ("old/olda.proj", ""),
        ("old/app.txt", "o\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let proc = built("ide-process", "ide-fake-proc");
    let dap = built("ide-debug", "ide-fake-dap");
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    // Tests never write to the person's own credential store.
    options.credentials = ide_core::credentials::CredentialChoice::Store(std::sync::Arc::new(
        ide_core::credentials::MemoryStore::default(),
    ));
    options.extra_extensions = langs.iter().map(|l| manifest(l)).collect();
    options.providers = langs
        .iter()
        .copied()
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

fn project_root(ide: &Ide, lang: &str) -> PathBuf {
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    report
        .projects
        .iter()
        .find(|p| p.language.as_str() == lang)
        .unwrap()
        .root
        .clone()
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

/// The focused debug session's console text.
fn console(ide: &Ide, id: u64) -> String {
    ide.debug_session_by_id(id)
        .unwrap()
        .console()
        .map(|l| l.text.as_str())
        .collect()
}

fn debug_id(ide: &Ide, session: &ide_core::run_sessions::RunSessionId, index: usize) -> u64 {
    ide.run_session(session).unwrap().components[index]
        .debug
        .unwrap_or_else(|| panic!("{:?}", ide.run_session(session).unwrap().components[index]))
}

fn wait_console(ide: &mut Ide, id: u64, text: &str) -> String {
    wait(ide, text, |ide| console(ide, id).contains(text));
    console(ide, id)
}

#[test]
fn a_source_program_is_debugged_with_its_arguments_and_attach_needs_a_running_process_of_yours() {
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
    let id = debug_id(&f.ide, &session, 0);
    assert_eq!(f.ide.debug_label().unwrap().1, "script.apia");
    let out = wait_console(&mut f.ide, id, "ARGS --verbose");
    assert!(out.contains("REQUEST launch"), "{out}");
    f.ide.stop_run_session(&session).unwrap();

    let mut attach = RunConfiguration::new("attach", "Attach", RunKind::Attach);
    attach.project = Some(project);
    attach.process = Some(0);
    f.ide
        .save_run_configuration(attach, Scope::Private, None)
        .unwrap();
    assert!(
        f.ide
            .start_run_configuration("attach", RunMode::Run)
            .is_err(),
        "attach only debugs"
    );
    // Process 0 is never attachable: refused, saying why.
    let err = f
        .ide
        .start_run_configuration("attach", RunMode::Debug)
        .unwrap_err();
    assert!(err.contains("cannot attach"), "{err}");
    assert!(f.ide.debug_sessions().iter().all(|s| !s.attached));
}

#[test]
fn attach_joins_a_running_process_and_detaching_leaves_it_running() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    // A process of ours that keeps running.
    let mut sleeper = std::process::Command::new(built("ide-debug", "ide-fake-dap"))
        .arg("--sleeper")
        .spawn()
        .unwrap();
    let mut attach = RunConfiguration::new("attach", "Attach", RunKind::Attach);
    attach.project = Some(project);
    attach.process = Some(sleeper.id());
    f.ide
        .save_run_configuration(attach, Scope::Private, None)
        .unwrap();
    let preview = f
        .ide
        .run_configuration_preview("attach", RunMode::Debug)
        .unwrap();
    assert!(
        preview.components[0].program.contains("attach to process"),
        "{preview:?}"
    );
    let session = f
        .ide
        .start_run_configuration("attach", RunMode::Debug)
        .unwrap();
    let id = debug_id(&f.ide, &session, 0);
    let out = wait_console(&mut f.ide, id, &format!("PROCESS {}", sleeper.id()));
    assert!(out.contains("REQUEST attach"), "{out}");
    let info = f.ide.debug_sessions();
    assert!(info.iter().any(|s| s.id == id && s.attached), "{info:?}");
    f.ide.stop_run_session(&session).unwrap();
    wait(&mut f.ide, "the detach", |ide| {
        ide.debug_session_by_id(id)
            .is_none_or(|s| !s.state().is_live())
    });
    // Detaching never terminates the process it joined.
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        sleeper.try_wait().unwrap().is_none(),
        "the process still runs"
    );

    // A picker shows the process; attaching to what it showed works, and
    // a process whose number was reused since is refused.
    let project = project_of(&f.ide, "apia");
    let target = f.ide.debug_attach_target(sleeper.id()).unwrap();
    assert!(target.name.contains("ide-fake-dap"), "{target:?}");
    let reused = ide_core::attach::AttachTarget {
        name: "something-else".into(),
        ..target.clone()
    };
    let err = f.ide.debug_attach_to(&project, &reused).unwrap_err();
    assert!(err.contains("reused"), "{err}");
    let id = f.ide.debug_attach_to(&project, &target).unwrap();
    f.ide.debug_stop_session(id);
    wait(&mut f.ide, "the detach", |ide| {
        ide.debug_session_by_id(id)
            .is_none_or(|s| !s.state().is_live())
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        sleeper.try_wait().unwrap().is_none(),
        "the process still runs"
    );
    sleeper.kill().unwrap();
    let _ = sleeper.wait();
    // Once it ended, it is not there to attach to.
    let err = f.ide.debug_attach_target(target.pid).unwrap_err();
    assert!(
        err.contains("no process") || err.contains("cannot"),
        "{err}"
    );
}

#[test]
fn run_and_debug_pass_the_same_arguments_variables_and_folder_with_secrets_masked() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    f.ide
        .set_run_secret("api-key", Some("k3y-value".into()))
        .unwrap();
    fs::create_dir_all(project_root(&f.ide, "apia").join("sub")).unwrap();
    let mut config = RunConfiguration::new("script", "Script", RunKind::Launch);
    config.project = Some(project);
    config.program = Some("api/script.apia".into());
    config.args = vec!["--port".into(), "5000".into()];
    config.cwd = Some("sub".into());
    config.env = vec![
        ide_core::runconfig::EnvEntry {
            name: "MODE".into(),
            value: ide_core::runconfig::EnvEntryValue::Value("dev".into()),
        },
        ide_core::runconfig::EnvEntry {
            name: "API_KEY".into(),
            value: ide_core::runconfig::EnvEntryValue::Secret("api-key".into()),
        },
    ];
    f.ide
        .save_run_configuration(config, Scope::Private, None)
        .unwrap();
    // The preview shows the secret masked and no note: this debugger
    // takes everything.
    let preview = f
        .ide
        .run_configuration_preview("script", RunMode::Debug)
        .unwrap();
    let text = format!("{preview:?}");
    assert!(!text.contains("k3y-value"), "{text}");
    assert!(
        preview.components[0].notes.is_empty(),
        "{:?}",
        preview.components[0].notes
    );
    let session = f
        .ide
        .start_run_configuration("script", RunMode::Debug)
        .unwrap();
    let id = debug_id(&f.ide, &session, 0);
    let out = wait_console(&mut f.ide, id, "ENV MODE=dev");
    assert!(out.contains("ARGS --port 5000"), "{out}");
    let root = project_root(&f.ide, "apia");
    assert!(
        out.contains(&format!("CWD {}", root.join("sub").display())),
        "the folder is relative to the project, as for Run: {out}"
    );
    assert!(out.contains("ENV API_KEY=******"), "{out}");
    assert!(
        !out.contains("k3y-value"),
        "the secret never reaches the console: {out}"
    );
    f.ide.stop_run_session(&session).unwrap();
    // Windows keeps a folder in use while a process runs in it: wait for
    // the adapter to end first.
    wait(&mut f.ide, "the end", |ide| {
        ide.debug_session_by_id(id)
            .is_none_or(|s| !s.state().is_live())
    });
    // A working folder that does not exist is named, not a vague failure.
    let sub = project_root(&f.ide, "apia").join("sub");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while let Err(e) = fs::remove_dir(&sub) {
        assert!(std::time::Instant::now() < deadline, "{e}");
        std::thread::sleep(Duration::from_millis(50));
    }
    let err = f
        .ide
        .start_run_configuration("script", RunMode::Debug)
        .unwrap_err();
    assert!(
        err.contains("working folder") && err.contains("sub"),
        "{err}"
    );
}

#[test]
fn a_debugger_written_before_contract_3_1_refuses_variables_and_says_so() {
    let mut f = fixture_with(&["apia", "olda"]);
    let project = project_of(&f.ide, "olda");
    let mut config = RunConfiguration::new("old", "Old", RunKind::Launch);
    config.project = Some(project);
    config.program = Some("old/app.txt".into());
    config.env = vec![ide_core::runconfig::EnvEntry {
        name: "MODE".into(),
        value: ide_core::runconfig::EnvEntryValue::Value("dev".into()),
    }];
    f.ide
        .save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let preview = f
        .ide
        .run_configuration_preview("old", RunMode::Debug)
        .unwrap();
    assert!(
        preview.components[0]
            .notes
            .iter()
            .any(|n| n.contains("cannot take environment variables")),
        "{:?}",
        preview.components[0].notes
    );
    let err = f
        .ide
        .start_run_configuration("old", RunMode::Debug)
        .unwrap_err();
    assert!(err.contains("contract 3.0"), "{err}");
    assert!(f.ide.debug_sessions().is_empty(), "nothing started");
    // Without variables the same debugger starts.
    let mut plain = f.ide.run_configuration("old").unwrap().config.clone();
    plain.env.clear();
    f.ide
        .save_run_configuration(plain, Scope::Private, None)
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("old", RunMode::Debug)
        .unwrap();
    debug_id(&f.ide, &session, 0);
    f.ide.stop_run_session(&session).unwrap();
}

/// Why a run configuration's debug start failed: refused at once, or
/// its component failed.
fn debug_refusal(ide: &mut Ide, id: &str) -> String {
    match ide.start_run_configuration(id, RunMode::Debug) {
        Err(e) => e,
        Ok(session) => {
            wait(ide, "the refusal", |ide| {
                ide.run_session(&session).is_some_and(|s| s.is_finished())
            });
            match &ide.run_session(&session).unwrap().components[0].state {
                ide_core::run_sessions::ComponentState::Failed(why) => why.clone(),
                other => panic!("not refused: {other:?}"),
            }
        }
    }
}

#[test]
fn a_module_launch_is_refused_by_debuggers_without_one_and_starts_nothing_else() {
    let mut f = fixture_with(&["apia", "olda"]);
    for (lang, expected) in [("olda", "contract 3.0"), ("apia", "not started as modules")] {
        let mut config = RunConfiguration::new(lang, lang, RunKind::Launch);
        config.project = Some(project_of(&f.ide, lang));
        config.module = Some("app.main".into());
        f.ide
            .save_run_configuration(config, Scope::Private, None)
            .unwrap();
        let why = debug_refusal(&mut f.ide, lang);
        assert!(why.contains(expected), "{lang}: {why}");
        assert!(f.ide.debug_sessions().is_empty(), "{lang}: nothing started");
    }
    // A module name is checked before anything is saved.
    let mut bad = RunConfiguration::new("bad", "bad", RunKind::Launch);
    bad.project = Some(project_of(&f.ide, "apia"));
    bad.module = Some("-c".into());
    assert!(
        f.ide
            .save_run_configuration(bad.clone(), Scope::Private, None)
            .is_err()
    );
    bad.module = Some("app".into());
    bad.program = Some("old/app.txt".into());
    assert!(
        f.ide
            .save_run_configuration(bad, Scope::Private, None)
            .is_err()
    );
}

#[test]
fn an_endpoint_from_a_shared_file_waits_for_confirmation_and_never_leaves_this_computer() {
    let mut f = fixture_with(&["apia"]);
    let project = project_of(&f.ide, "apia");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let mut config = RunConfiguration::new("remote", "Remote", RunKind::Attach);
    config.project = Some(project.clone());
    config.endpoint = Some(endpoint.clone());
    let issues = f
        .ide
        .save_run_configuration(config.clone(), Scope::Shared, None)
        .unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("after you confirm")),
        "{issues:?}"
    );
    // The preview says what attaching means and asks for confirmation.
    let preview = f
        .ide
        .run_configuration_preview("remote", RunMode::Debug)
        .unwrap();
    let c = &preview.components[0];
    assert_eq!(c.program, format!("attach to {endpoint}"));
    assert_eq!(c.confirm_endpoint.as_deref(), Some(endpoint.as_str()));
    assert!(c.notes.iter().any(|n| n.contains("can run code in it")));
    let why = f
        .ide
        .start_run_configuration("remote", RunMode::Debug)
        .unwrap_err();
    assert!(why.contains("confirm the endpoint"), "{why}");
    assert!(f.ide.debug_sessions().is_empty());
    // Confirmed, the provider is asked (this one has no endpoint attach).
    assert_eq!(f.ide.confirm_attach_endpoint("remote").unwrap(), endpoint);
    assert_eq!(
        f.ide
            .run_configuration_preview("remote", RunMode::Debug)
            .unwrap()
            .components[0]
            .confirm_endpoint,
        None
    );
    let why = debug_refusal(&mut f.ide, "remote");
    assert!(
        why.contains("does not attach to a network endpoint"),
        "{why}"
    );
    assert!(f.ide.debug_sessions().is_empty());
    // A changed endpoint needs confirming again.
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut moved = config.clone();
    moved.endpoint = Some(format!("localhost:{}", other.local_addr().unwrap().port()));
    f.ide
        .save_run_configuration(moved, Scope::Shared, Some("remote"))
        .unwrap();
    let why = f
        .ide
        .start_run_configuration("remote", RunMode::Debug)
        .unwrap_err();
    assert!(why.contains("confirm the endpoint"), "{why}");
    // The person's own configuration needs no confirmation.
    let mut own = config.clone();
    own.id = "own".into();
    f.ide
        .save_run_configuration(own, Scope::Private, None)
        .unwrap();
    assert_eq!(
        f.ide
            .run_configuration_preview("own", RunMode::Debug)
            .unwrap()
            .components[0]
            .confirm_endpoint,
        None
    );
    // Other computers, and both a process and an endpoint, are refused
    // before anything is saved; so is attaching from the core API.
    for bad in ["10.1.2.3:5678", "example.com:5678", "0.0.0.0:5678"] {
        let mut far = config.clone();
        far.id = "far".into();
        far.endpoint = Some(bad.into());
        assert!(
            f.ide
                .save_run_configuration(far, Scope::Private, None)
                .is_err(),
            "{bad}"
        );
        assert!(f.ide.debug_attach_endpoint(&project, bad).is_err(), "{bad}");
    }
    let mut both = config.clone();
    both.id = "both".into();
    both.process = Some(std::process::id());
    assert!(
        f.ide
            .save_run_configuration(both, Scope::Private, None)
            .is_err()
    );
    drop(listener);
}

#[test]
fn attach_settings_a_process_cannot_take_are_refused_before_anything_starts() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    let mut attach = RunConfiguration::new("attach", "Attach", RunKind::Attach);
    attach.project = Some(project);
    attach.process = Some(std::process::id() + 1);
    attach.args = vec!["--x".into()];
    attach.cwd = Some("sub".into());
    f.ide
        .save_run_configuration(attach, Scope::Private, None)
        .unwrap();
    let err = f
        .ide
        .start_run_configuration("attach", RunMode::Debug)
        .unwrap_err();
    assert!(
        err.contains("cannot take arguments, a working folder"),
        "{err}"
    );
    assert!(f.ide.debug_sessions().is_empty());
}

#[test]
fn a_compound_debugs_two_components_at_once_and_stop_ends_only_its_own_sessions() {
    let mut f = fixture();
    let api = project_of(&f.ide, "apia");
    let web = project_of(&f.ide, "webb");
    // Each program stops at a breakpoint, so both sessions stay live.
    let api_root = project_root(&f.ide, "apia");
    let web_root = project_root(&f.ide, "webb");
    f.ide
        .toggle_breakpoint(&api_root.join("app.txt"), 2)
        .unwrap();
    f.ide
        .toggle_breakpoint(&web_root.join("app.txt"), 2)
        .unwrap();
    for (id, project, program) in [("api", &api, "api/app.txt"), ("web", &web, "web/app.txt")] {
        let mut config = RunConfiguration::new(id, id, RunKind::Launch);
        config.project = Some(project.clone());
        config.program = Some(program.into());
        f.ide
            .save_run_configuration(config, Scope::Private, None)
            .unwrap();
    }
    // A session outside the compound, which its Stop must leave alone.
    let mut other = RunConfiguration::new("other", "Other", RunKind::Launch);
    other.project = Some(api.clone());
    other.program = Some("api/script.apia".into());
    f.ide
        .toggle_breakpoint(&api_root.join("script.apia"), 2)
        .unwrap();
    f.ide
        .save_run_configuration(other, Scope::Private, None)
        .unwrap();
    let outside = f
        .ide
        .start_run_configuration("other", RunMode::Debug)
        .unwrap();
    let outside_id = debug_id(&f.ide, &outside, 0);

    let mut both = RunConfiguration::new("both", "Both", RunKind::Compound);
    both.components = vec![
        ide_core::runconfig::Component {
            configuration: "api".into(),
            after: Vec::new(),
            ready: ide_core::runconfig::Readiness::Started,
            timeout: None,
        },
        ide_core::runconfig::Component {
            configuration: "web".into(),
            after: vec!["api".into()],
            ready: ide_core::runconfig::Readiness::Started,
            timeout: None,
        },
    ];
    f.ide
        .save_run_configuration(both, Scope::Private, None)
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("both", RunMode::Debug)
        .unwrap();
    wait(&mut f.ide, "both debugged", |ide| {
        ide.run_session(&session)
            .unwrap()
            .components
            .iter()
            .all(|c| c.debug.is_some())
    });
    let (a, b) = (debug_id(&f.ide, &session, 0), debug_id(&f.ide, &session, 1));
    assert_ne!(a, b);
    wait(&mut f.ide, "all three paused", |ide| {
        [a, b, outside_id].iter().all(|id| {
            ide.debug_session_by_id(*id)
                .is_some_and(|s| matches!(s.state(), ide_core::debug::SessionState::Stopped))
        })
    });
    let listed = f.ide.debug_sessions();
    assert_eq!(listed.len(), 3, "{listed:?}");
    assert_eq!(listed.iter().filter(|s| s.focused).count(), 1);

    // Focus picks which session the debugger commands act on.
    f.ide.debug_focus(a).unwrap();
    assert_eq!(f.ide.debug_label().unwrap().0, a);
    f.ide.debug_focus(b).unwrap();
    assert_eq!(f.ide.debug_label().unwrap().0, b);
    assert!(f.ide.debug_focus(9_999).is_err());

    f.ide.stop_run_session(&session).unwrap();
    wait(&mut f.ide, "the compound's sessions end", |ide| {
        [a, b].iter().all(|id| {
            ide.debug_session_by_id(*id)
                .is_none_or(|s| !s.state().is_live())
        })
    });
    assert!(
        f.ide
            .debug_session_by_id(outside_id)
            .is_some_and(|s| !!s.state().is_live()),
        "the other session keeps going"
    );
    f.ide.stop_run_session(&outside).unwrap();
}

#[test]
fn more_live_sessions_than_the_limit_are_refused_and_ended_ones_make_room() {
    let mut f = fixture();
    let api = project_of(&f.ide, "apia");
    let root = project_root(&f.ide, "apia");
    f.ide.toggle_breakpoint(&root.join("app.txt"), 2).unwrap();
    let mut config = RunConfiguration::new("app", "App", RunKind::Launch);
    config.project = Some(api);
    config.program = Some("api/app.txt".into());
    f.ide
        .save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let mut sessions = Vec::new();
    for _ in 0..ide_core::debug::MAX_LIVE_SESSIONS {
        sessions.push(
            f.ide
                .start_run_configuration("app", RunMode::Debug)
                .unwrap(),
        );
    }
    let err = f
        .ide
        .start_run_configuration("app", RunMode::Debug)
        .unwrap_err();
    assert!(err.contains("debug sessions are running"), "{err}");
    assert_eq!(
        f.ide.debug_sessions().len(),
        ide_core::debug::MAX_LIVE_SESSIONS
    );
    // Ending one makes room for another.
    f.ide.stop_run_session(&sessions[0]).unwrap();
    let first = debug_id(&f.ide, &sessions[0], 0);
    wait(&mut f.ide, "the first ends", |ide| {
        ide.debug_session_by_id(first)
            .is_none_or(|s| !s.state().is_live())
    });
    let again = f
        .ide
        .start_run_configuration("app", RunMode::Debug)
        .unwrap();
    assert!(
        f.ide.run_session(&again).unwrap().components[0]
            .debug
            .is_some()
    );
    for s in sessions.iter().skip(1).chain([&again]) {
        f.ide.stop_run_session(s).unwrap();
    }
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

#[test]
fn a_build_configuration_reaches_run_and_the_build_before_debug() {
    let mut f = fixture();
    let mut config = RunConfiguration::new("release", "Release", RunKind::Launch);
    config.project = Some(project_of(&f.ide, "apia"));
    config.target = Some("app".into());
    config.build_configuration = Some("Release".into());
    f.ide
        .save_run_configuration(config.clone(), Scope::Private, None)
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("release", RunMode::Run)
        .unwrap();
    wait(&mut f.ide, "the run", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    let out = stdout(&f.ide, &session);
    assert!(out.contains("arg:out:as Release"), "{out}");

    let session = f
        .ide
        .start_run_configuration("release", RunMode::Debug)
        .unwrap();
    wait(&mut f.ide, "the debugger", |ide| {
        ide.run_session(&session).unwrap().components[0]
            .debug
            .is_some()
    });
    let out = stdout(&f.ide, &session);
    assert!(out.contains("as Release"), "the build before: {out}");
    f.ide.stop_run_session(&session).unwrap();

    // One the project does not have, and a project that has none to
    // choose, are refused with what there is; nothing starts.
    config.build_configuration = Some("Profile".into());
    f.ide
        .save_run_configuration(config.clone(), Scope::Private, Some("release"))
        .unwrap();
    for mode in [RunMode::Run, RunMode::Debug] {
        let err = f.ide.start_run_configuration("release", mode).unwrap_err();
        assert!(err.contains("it has Debug, Release"), "{err}");
        let preview = f.ide.run_configuration_preview("release", mode).unwrap();
        assert!(
            preview.components[0].notes.iter().any(|n| err.contains(n)),
            "{preview:?}"
        );
    }
    config.project = Some(project_of(&f.ide, "webb"));
    f.ide
        .save_run_configuration(config, Scope::Private, Some("release"))
        .unwrap();
    let err = f
        .ide
        .start_run_configuration("release", RunMode::Run)
        .unwrap_err();
    assert!(err.contains("offers no build configuration"), "{err}");
}

#[test]
fn a_named_debug_adapter_is_used_or_refused() {
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    assert_eq!(f.ide.run_debug_adapters(&project), ["one", "two"]);
    let mut config = RunConfiguration::new("api", "API", RunKind::Launch);
    config.project = Some(project);
    config.target = Some("app".into());
    config.adapter = Some("two".into());
    f.ide
        .save_run_configuration(config.clone(), Scope::Private, None)
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("api", RunMode::Debug)
        .unwrap();
    wait(&mut f.ide, "the debugger", |ide| {
        ide.run_session(&session).unwrap().components[0]
            .debug
            .is_some()
    });
    let id = debug_id(&f.ide, &session, 0);
    wait_console(&mut f.ide, id, "ENV ADAPTER=two");
    f.ide.stop_run_session(&session).unwrap();

    config.adapter = Some("three".into());
    f.ide
        .save_run_configuration(config, Scope::Private, Some("api"))
        .unwrap();
    let err = f
        .ide
        .start_run_configuration("api", RunMode::Debug)
        .unwrap_err();
    assert!(err.contains("it has one, two"), "{err}");
    // Run uses no debugger.
    let session = f.ide.start_run_configuration("api", RunMode::Run).unwrap();
    wait(&mut f.ide, "the run", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
}

/// A launch profile used to be kept in the form and ignored. Run and
/// Debug both start with its values; the configuration's own win.
#[test]
fn a_launch_profile_reaches_run_and_debug_alike() {
    let mut f = fixture();
    let mut config = RunConfiguration::new("local", "Local", RunKind::Launch);
    config.project = Some(project_of(&f.ide, "apia"));
    config.target = Some("app".into());
    config.launch_profile = Some("local".into());
    config.env = vec![ide_core::runconfig::EnvEntry::text("MODE", "mine")];
    f.ide
        .save_run_configuration(config.clone(), Scope::Private, None)
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("local", RunMode::Debug)
        .unwrap();
    wait(&mut f.ide, "the debugger", |ide| {
        ide.run_session(&session).unwrap().components[0]
            .debug
            .is_some()
    });
    let id = debug_id(&f.ide, &session, 0);
    let out = wait_console(&mut f.ide, id, "ENV PORT=5080");
    assert!(out.contains("ENV MODE=mine"), "{out}");
    // The debugger starts the program itself: nothing for a run tool.
    assert!(out.contains("ARGS --for=app"), "{out}");
    f.ide.stop_run_session(&session).unwrap();

    let session = f
        .ide
        .start_run_configuration("local", RunMode::Run)
        .unwrap();
    let run = f.ide.run_session(&session).unwrap().components[0].runs[0];
    wait(&mut f.ide, "the program", |ide| {
        ide.task_run(run).unwrap().state.is_finished()
    });
    let out = stdout(&f.ide, &session);
    assert!(out.contains("arg:--plain\narg:--for=app"), "{out}");

    // The saved configuration keeps only the profile's name.
    let kept = &f.ide.run_configuration("local").unwrap().config;
    assert_eq!(*kept, config);
}

/// P4-037: the variables a person sets for a project reach its tasks,
/// runs and debug launches, a configuration's own win, a secret is masked
/// and kept out of the file, and another project gets none of them.
#[test]
fn a_projects_own_variables_reach_what_is_started_for_it() {
    use ide_core::launch_record::VariableSource;
    use ide_core::project_env::EnvSource;
    use ide_core::runconfig::EnvEntry;
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    let other = project_of(&f.ide, "webb");
    f.ide
        .set_run_secret("shop.token", Some("t0ken-value".into()))
        .unwrap();
    f.ide
        .set_project_environment(
            &project,
            vec![
                EnvEntry::text("MODE", "project"),
                EnvEntry::text("REGION", "north"),
                EnvEntry::secret("TOKEN", "shop.token"),
            ],
        )
        .unwrap();
    // The file names the secret and never holds it.
    let file = ConfigPaths::at(f._dir.path().join("config")).run_configurations();
    let kept = fs::read_to_string(&file).unwrap();
    assert!(kept.contains("shop.token") && !kept.contains("t0ken-value"));

    // Shown before anything runs, the secret masked.
    let shown: Vec<(String, String, EnvSource)> = (f.ide.project_environment_preview(&project))
        .into_iter()
        .filter(|v| v.source == EnvSource::Project)
        .map(|v| (v.name, v.shown, v.source))
        .collect();
    assert_eq!(shown[0].1, "project");
    assert_eq!(
        (shown[2].0.as_str(), shown[2].1.as_str()),
        ("TOKEN", "••••••")
    );

    let build = |ide: &mut Ide, id: &str, project: &str, env: Vec<EnvEntry>| {
        let mut config = RunConfiguration::new(id, id, RunKind::Build);
        config.project = Some(project.to_owned());
        config.target = Some("app".into());
        config.args = ["MODE", "REGION", "TOKEN"]
            .map(|n| format!("env:{n}"))
            .into();
        config.env = env;
        ide.save_run_configuration(config, Scope::Private, None)
            .unwrap();
        let session = ide.start_run_configuration(id, RunMode::Run).unwrap();
        wait(ide, id, |ide| {
            ide.run_session(&session).unwrap().is_finished()
        });
        stdout(ide, &session)
    };
    let out = build(&mut f.ide, "plain", &project, Vec::new());
    assert!(out.contains("project") && out.contains("north"), "{out}");
    assert!(out.contains("******") && !out.contains("t0ken"), "{out}");
    // The configuration's own variable wins, in the preview as well.
    let own = vec![EnvEntry::text("MODE", "own")];
    let out = build(&mut f.ide, "own", &project, own);
    assert!(out.contains("own") && out.contains("north"), "{out}");
    let preview = (f.ide)
        .run_configuration_preview("own", RunMode::Run)
        .unwrap();
    let env = &preview.components[0].env;
    assert_eq!(env.len(), 3, "{env:?}");
    assert_eq!(env[0], ("MODE".to_owned(), "own".to_owned()));
    let run = f.ide.task_runs().last().unwrap().id;
    let launch = f.ide.task_launch(run).unwrap();
    let from = |name: &str| launch.env.iter().find(|v| v.name == name).unwrap().source;
    assert_eq!(from("MODE"), VariableSource::Run);
    assert_eq!(from("REGION"), VariableSource::Project);
    // The other project has none.
    let out = build(&mut f.ide, "other", &other, Vec::new());
    assert!(!out.contains("north") && !out.contains("******"), "{out}");

    // The debugger launches with them, also without a configuration.
    let script = project_root(&f.ide, "apia").join("script.apia");
    let id = f.ide.debug_program(&project, &script).unwrap();
    let out = wait_console(&mut f.ide, id, "ENV TOKEN=");
    assert!(out.contains("ENV REGION=north"), "{out}");
    assert!(out.contains("ENV TOKEN=******"), "{out}");
    assert!(!out.contains("t0ken-value"), "{out}");
    // The record says which variables are the project's (P4-037A).
    let debugged = f.ide.debug_launch(id).unwrap();
    assert_eq!(debugged.program, script);
    let of = |name: &str| debugged.env.iter().find(|v| v.name == name).unwrap();
    assert_eq!(of("REGION").value.as_deref(), Some("north"));
    assert_eq!(of("REGION").source, VariableSource::Project);
    assert_eq!(of("TOKEN").value, None);
    f.ide.debug_stop();

    let approved = f.ide.effective_configuration_fingerprint("plain");
    assert!(approved.is_some());

    // A secret without a value stops the start and says whose it is.
    f.ide.set_run_secret("shop.token", None).unwrap();
    assert!(
        (f.ide.project_environment_preview(&project))
            .iter()
            .any(|v| v.name == "TOKEN" && v.missing)
    );
    let why = (f.ide)
        .start_run_configuration("plain", RunMode::Run)
        .unwrap_err();
    assert!(why.contains("TOKEN of this project"), "{why}");

    // What cannot be a project's variables, and forgetting them.
    for (env, words) in [
        (vec![EnvEntry::text("Path", "/x")], "tools chosen"),
        (vec![EnvEntry::text("A=B", "x")], "not a valid"),
        (
            vec![EnvEntry::text("A", "1"), EnvEntry::text("A", "2")],
            "set twice",
        ),
    ] {
        let why = f.ide.set_project_environment(&project, env).unwrap_err();
        assert!(why.contains(words), "{why}");
        assert_eq!(f.ide.project_environment(&project).len(), 3);
    }
    f.ide.set_project_environment(&project, Vec::new()).unwrap();
    assert!(f.ide.project_environment(&project).is_empty());
    assert!(!fs::read_to_string(&file).unwrap().contains("north"));
    // An agent's approval of a configuration covers them: it changed.
    assert_ne!(f.ide.effective_configuration_fingerprint("plain"), approved);
}

/// P4-037 (contract 3.42): the project's provider names what a blocked
/// thread waits for and reads the program's tasks, which are asked for only
/// by the person's own action.
#[test]
fn a_provider_says_what_threads_wait_for_and_reads_the_tasks() {
    use ide_core::debug::StackState;
    use ide_core::languages::concurrency::{Wait, wait_of};
    let mut f = fixture();
    let project = project_of(&f.ide, "apia");
    let script = project_root(&f.ide, "apia").join("script.apia");
    f.ide.toggle_breakpoint(&script, 1).unwrap();
    assert!(f.ide.debug_request_tasks().is_err(), "nothing runs");
    f.ide.debug_program(&project, &script).unwrap();
    wait(&mut f.ide, "the stop", |ide| {
        ide.debug_session()
            .is_some_and(|s| s.selected_frame().is_some() && s.threads().len() == 2)
    });
    f.ide.debug_request_thread_stack(2).unwrap();
    assert!(f.ide.debug_request_thread_stack(9).is_err());
    wait(&mut f.ide, "the call stack", |ide| {
        ide.debug_session().unwrap().thread_stack(2) != Some(&StackState::Loading)
    });
    let rules = f.ide.debug_thread_waits();
    let Some(StackState::Loaded(frames)) = f.ide.debug_session().unwrap().thread_stack(2) else {
        panic!("no call stack");
    };
    assert_eq!(wait_of(&rules, &frames[1].name), Some(Wait::Lock));

    assert_eq!(f.ide.debug_stacks_on_request(), Some("It can end."));
    assert_eq!(f.ide.debug_task_query(), Some("Runs tasks()."));
    assert_eq!(f.ide.debug_tasks(), None, "nobody asked yet");
    f.ide.debug_request_tasks().unwrap();
    assert_eq!(f.ide.debug_tasks(), Some(Ok(None)));
    wait(&mut f.ide, "the tasks", |ide| {
        ide.debug_tasks() != Some(Ok(None))
    });
    let tasks = f.ide.debug_tasks().unwrap().unwrap().unwrap();
    assert_eq!(tasks.tasks[0].name, "value of tasks()");
    f.ide.debug_stop();
}

/// P4-037 (contract 3.43): a page of this computer opens under the debugger
/// with an empty profile that is gone once the session ends; nothing else
/// is ever opened, and only the person opens it.
#[test]
fn a_page_is_debugged_with_a_profile_that_is_deleted_afterwards() {
    let mut f = fixture_with(&["apia", "olda"]);
    let mut page = RunConfiguration::new("page", "Shop page", RunKind::Page);
    page.project = Some(project_of(&f.ide, "apia"));
    page.browser = Some("http://localhost:5173/shop".into());
    f.ide
        .save_run_configuration(page.clone(), Scope::Private, None)
        .unwrap();

    let preview = f
        .ide
        .run_configuration_preview("page", RunMode::Debug)
        .unwrap();
    let c = &preview.components[0];
    assert_eq!(c.program, "open http://localhost:5173/shop in a browser");
    assert!(
        c.notes
            .iter()
            .any(|n| n.contains("empty temporary profile")),
        "{:?}",
        c.notes
    );
    let why = f
        .ide
        .start_run_configuration("page", RunMode::Run)
        .unwrap_err();
    assert!(why.contains("debug"), "{why}");

    let session = f
        .ide
        .start_run_configuration("page", RunMode::Debug)
        .unwrap();
    wait(&mut f.ide, "the browser", |ide| {
        ide.debug_sessions().len() == 1
    });
    let id = debug_id(&f.ide, &session, 0);
    let root = project_root(&f.ide, "apia");
    let console = wait_console(&mut f.ide, id, "CWD ");
    assert!(console.contains("REQUEST launch"), "{console}");
    assert!(
        console.contains(&format!("CWD {}", root.display())),
        "{console}"
    );
    let profile = console
        .split("ARGS http://localhost:5173/shop ")
        .nth(1)
        .and_then(|rest| rest.split("CWD ").next())
        .map(|p| PathBuf::from(p.trim()))
        .unwrap_or_else(|| panic!("{console}"));
    assert!(profile.join("Cookies").is_file(), "{}", profile.display());
    assert!(
        f.ide.take_run_pages().is_empty(),
        "never opened in the person's own browser too"
    );
    f.ide.debug_stop_session(id);
    wait(
        &mut f.ide,
        "the end of the browser and its profile",
        |ide| ide.debug_sessions().iter().all(|s| !s.state.is_live()) && !profile.exists(),
    );

    // The folder its files are served from can be another one.
    fs::create_dir_all(f.ide.workspace().unwrap().root().join("public")).unwrap();
    let mut served = page.clone();
    served.cwd = Some("public".into());
    f.ide
        .save_run_configuration(served, Scope::Private, Some("page"))
        .unwrap();
    let session = f
        .ide
        .start_run_configuration("page", RunMode::Debug)
        .unwrap();
    wait(&mut f.ide, "the browser again", |ide| {
        ide.debug_sessions().iter().any(|s| s.state.is_live())
    });
    let id = debug_id(&f.ide, &session, 0);
    wait_console(&mut f.ide, id, "public");
    f.ide.debug_stop();

    // Another computer's page, no page and arguments are refused.
    for bad in [
        None,
        Some("https://example.com/"),
        Some("file:///etc/passwd"),
    ] {
        let mut far = page.clone();
        far.id = "far".into();
        far.browser = bad.map(str::to_owned);
        assert!(
            f.ide
                .save_run_configuration(far, Scope::Private, None)
                .is_err(),
            "{bad:?}"
        );
    }
    let project = page.project.clone().unwrap();
    let why = f
        .ide
        .debug_page(&project, "http://192.168.1.2:5173/", &root)
        .unwrap_err();
    assert!(why.contains("not on this computer"), "{why}");
    let mut args = page.clone();
    args.id = "args".into();
    args.args = vec!["--load-extension=x".into()];
    f.ide
        .save_run_configuration(args, Scope::Private, None)
        .unwrap();
    let why = f
        .ide
        .start_run_configuration("args", RunMode::Debug)
        .unwrap_err();
    assert!(why.contains("cannot take arguments"), "{why}");
    // A debugger written before pages existed says so.
    let mut old = page;
    old.id = "old".into();
    old.project = Some(project_of(&f.ide, "olda"));
    f.ide
        .save_run_configuration(old, Scope::Private, None)
        .unwrap();
    let why = debug_refusal(&mut f.ide, "old");
    assert!(why.contains("cannot debug a page"), "{why}");
}
