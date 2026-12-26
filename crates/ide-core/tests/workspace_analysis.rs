//! Explicit workspace-wide analysis (P4-016): each project's analysis
//! task runs through the task runner with its permission checks; findings
//! carry the tool and rule, take the inspection settings of their file
//! when read, are paged, cancel with the run, and only changed projects
//! run again when asked.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::Severity;
use ide_core::inspections::Level;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem,
    ProjectDescriptor, ProviderError, ProviderId, ProviderRole, TaskAction, TaskDescriptor,
    TaskDiagnostic, TaskPlan, TaskSeverity, WorkspaceSnapshot,
};
use ide_core::workspace_analysis::{AnalysisScope, UnitState};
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

#[derive(Debug)]
struct Checker {
    id: ProviderId,
    program: PathBuf,
}

impl LanguageProvider for Checker {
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
                language: LanguageId::new("fakelang"),
                model: Default::default(),
                toolchain: None,
                targets: Vec::new(),
            })
            .collect())
    }
    fn tasks(&self, project: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        Ok([("build", TaskAction::Build), ("check", TaskAction::Check)]
            .into_iter()
            .map(|(id, action)| TaskDescriptor {
                id: id.into(),
                label: format!("fake {id}"),
                provider: self.id.clone(),
                project: project.id.clone(),
                target: None,
                action,
            })
            .collect())
    }
    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        _task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let mut args = vec!["script".to_string()];
        if project.root.join("slow").exists() {
            args.push("sleep:60000".into());
        }
        // One finding per `.fk` file: `W <file>:1:1 <source>|<code> text`.
        let mut files: Vec<_> = fs::read_dir(project.root.join("src"))
            .map(|d| d.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_else(|_| Vec::new());
        files.sort();
        // Everything twice, as a build does that checks a file for two
        // targets: each is listed once (P4-040).
        for (i, file) in files.iter().enumerate().chain(files.iter().enumerate()) {
            let file = file.to_string_lossy();
            args.push(format!(
                "out:W src/{file}:1:1 fakelint|R{i} finding in {file}"
            ));
            args.push(format!("out:E src/{file}:2:1 fakecc|E{i} error in {file}"));
        }
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: self.program.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(Parser),
        })
    }
}

#[derive(Debug)]
struct Parser;

impl OutputParser for Parser {
    fn line(&mut self, _: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        let severity = match line.get(..2) {
            Some("W ") => TaskSeverity::Warning,
            Some("E ") => TaskSeverity::Error,
            _ => return,
        };
        let mut parts = line[2..].splitn(3, ' ');
        let (Some(location), Some(rule), Some(message)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let mut loc = location.splitn(3, ':');
        let (Some(path), Some(l)) = (loc.next(), loc.next()) else {
            return;
        };
        let (source, code) = rule.split_once('|').unwrap();
        out.push(ParsedItem::Diagnostic(TaskDiagnostic {
            path: path.into(),
            line: l.parse().unwrap(),
            column: Some(1),
            severity,
            message: message.into(),
            source: Some(source.into()),
            code: Some(code.into()),
        }));
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)], trusted: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let manifest = "manifest_version = 2\nid = \"test.fake\"\nname = \"fake\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
        [[contributes.languages]]\nid = \"fakelang\"\nname = \"Fake\"\nextensions = [\"fk\"]\n\
        providers = { project = \"test.fake/check\", tasks = \"test.fake/check\" }\n"
        .to_string();
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.extra_extensions = vec![manifest];
    options.providers = vec![Arc::new(Checker {
        id: ProviderId::parse("test.fake/check").unwrap(),
        program: fake_proc(),
    }) as Arc<dyn LanguageProvider>];
    options.watch.native = false;
    options.watch.poll_interval = Duration::from_millis(50);
    options.watch.debounce = Duration::from_millis(10);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(trusted).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_)) && !ide.task_configs().is_empty()
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

const FILES: &[(&str, &str)] = &[
    ("a/fake.proj", ""),
    ("a/src/one.fk", "x\ny\n"),
    ("a/src/two.fk", "x\ny\n"),
    ("b/fake.proj", ""),
    ("b/src/three.fk", "x\ny\n"),
];

#[test]
fn an_untrusted_folder_runs_nothing() {
    let mut f = fixture(FILES, false);
    assert!(f.ide.start_workspace_analysis(AnalysisScope::All).is_err());
    assert!(!f.ide.workspace_analysis_running());
    assert!(f.ide.task_runs().is_empty(), "no task was started");
}

#[test]
fn projects_are_analysed_with_the_current_settings_and_paged() {
    let mut f = fixture(FILES, true);
    let tasks = f.ide.workspace_analysis_tasks();
    assert_eq!(tasks.len(), 2, "one task per project");
    assert!(
        tasks.iter().all(|(_, t)| t.action == TaskAction::Check),
        "the action the module names, not build"
    );
    assert_eq!(
        f.ide.start_workspace_analysis(AnalysisScope::All).unwrap(),
        2
    );
    assert!(
        f.ide.start_workspace_analysis(AnalysisScope::All).is_err(),
        "one run at a time"
    );
    wait(&mut f.ide, "the run", |ide| {
        !ide.workspace_analysis_running()
    });
    let status = f.ide.workspace_analysis_status();
    assert!(
        status
            .iter()
            .all(|u| matches!(u.state, UnitState::Done { success: true, .. })),
        "{status:?}"
    );
    let page = f.ide.workspace_analysis_page(None, 0, 100);
    assert_eq!(page.total, 6);
    assert_eq!(page.findings[0].severity, Severity::Error, "errors first");
    let one = page
        .findings
        .iter()
        .find(|x| x.code.as_deref() == Some("R0") && x.project.ends_with("#a"))
        .unwrap();
    assert_eq!(one.source.as_deref(), Some("fakelint"));
    assert_eq!(
        one.path.as_deref(),
        Some(f.root.join("a/src/one.fk").as_path())
    );

    // Pages.
    let first = f.ide.workspace_analysis_page(None, 0, 4);
    let rest = f.ide.workspace_analysis_page(None, 4, 4);
    assert_eq!((first.findings.len(), rest.findings.len()), (4, 2));
    let b_only = f.ide.workspace_analysis_page(
        tasks
            .iter()
            .map(|(p, _)| p.as_str())
            .find(|p| p.ends_with("#b")),
        0,
        100,
    );
    assert_eq!(b_only.total, 2);

    // A settings change applies at once, as in the editor.
    f.ide
        .set_inspection_level("fakelint", Some(Level::Error))
        .unwrap();
    let page = f.ide.workspace_analysis_page(None, 0, 100);
    assert!(page.findings.iter().all(|x| x.severity == Severity::Error));
    f.ide
        .set_inspection_level("fakecc", Some(Level::Off))
        .unwrap();
    assert_eq!(f.ide.workspace_analysis_page(None, 0, 100).total, 3);
    // A folder rule for one project folder.
    fs::create_dir_all(f.root.join(".sorite")).unwrap();
    fs::write(
        f.root.join(".sorite/inspections.toml"),
        "[projects.\"b\"]\n\"fakelint\" = \"off\"\n",
    )
    .unwrap();
    wait(&mut f.ide, "the folder rule", |ide| {
        ide.workspace_analysis_page(None, 0, 100).total == 2
    });
}

#[test]
fn changed_projects_run_again_and_others_keep_their_results() {
    let mut f = fixture(FILES, true);
    f.ide.start_workspace_analysis(AnalysisScope::All).unwrap();
    wait(&mut f.ide, "the run", |ide| {
        !ide.workspace_analysis_running()
    });
    let runs = f.ide.task_runs().len();
    // The watcher follows open files' folders (and expanded ones).
    f.ide.open_file(&f.root.join("a/src/one.fk")).unwrap();
    wait(&mut f.ide, "the folder to be watched", |ide| {
        let (native, polled) = ide.watch_subscriptions();
        let dir = ide.roots()[0].root().join("a/src");
        native.contains(&dir) || polled.contains(&dir)
    });
    // A new file in project a.
    fs::write(f.root.join("a/src/four.fk"), "x\n").unwrap();
    wait(&mut f.ide, "project a to be stale", |ide| {
        ide.workspace_analysis_status()
            .iter()
            .any(|u| u.project.ends_with("#a") && u.stale)
    });
    assert!(
        f.ide
            .workspace_analysis_status()
            .iter()
            .all(|u| !(u.project.ends_with("#b") && u.stale))
    );
    assert_eq!(
        f.ide
            .start_workspace_analysis(AnalysisScope::Changed)
            .unwrap(),
        1
    );
    wait(&mut f.ide, "the second run", |ide| {
        !ide.workspace_analysis_running()
    });
    assert_eq!(f.ide.task_runs().len(), runs + 1, "only project a ran");
    assert_eq!(f.ide.workspace_analysis_page(None, 0, 100).total, 8);
}

#[test]
fn cancelling_stops_every_running_task() {
    let mut files = FILES.to_vec();
    files.push(("a/slow", ""));
    let mut f = fixture(&files, true);
    f.ide.start_workspace_analysis(AnalysisScope::All).unwrap();
    // Project b finishes; a sleeps.
    wait(&mut f.ide, "project b", |ide| {
        ide.workspace_analysis_status()
            .iter()
            .any(|u| u.project.ends_with("#b") && matches!(u.state, UnitState::Done { .. }))
    });
    assert!(f.ide.workspace_analysis_running());
    f.ide.cancel_workspace_analysis();
    assert!(!f.ide.workspace_analysis_running());
    wait(&mut f.ide, "the task to stop", |ide| {
        ide.task_runs().iter().all(|r| r.state.is_finished())
    });
    let a = f
        .ide
        .workspace_analysis_status()
        .into_iter()
        .find(|u| u.project.ends_with("#a"))
        .unwrap();
    assert_eq!(a.state, UnitState::Cancelled);
    assert_eq!(
        f.ide.workspace_analysis_page(None, 0, 100).total,
        2,
        "b's kept"
    );
}
