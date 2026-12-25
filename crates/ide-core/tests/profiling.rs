//! Phase 3 031: profiles and benchmark runs in the core, without real
//! profilers (`profiling_real` runs Node's). Imports read on a worker
//! thread; malformed, huge and incomplete captures are refused or marked;
//! source navigation never guesses; comparisons are refused when the two
//! sides do not count the same thing; exports never replace a file.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::profiling::{ProfileId, ProfileState};
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    let outside = dir.path().join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        outside: ide_core::workspace::canonicalize(&outside).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn open(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn read(ide: &mut Ide, id: ProfileId) -> ProfileState {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        let state = ide
            .performance_profiles()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap()
            .state;
        if state.is_finished() {
            return state;
        }
        assert!(Instant::now() < deadline, "the profile was not read");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn url(path: &std::path::Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

fn chrome(file_url: &str, hot_line: i64) -> String {
    format!(
        r#"{{"nodes": [
  {{"id": 1, "callFrame": {{"functionName": "(root)", "url": "", "lineNumber": -1}}, "children": [2]}},
  {{"id": 2, "callFrame": {{"functionName": "main", "url": "{file_url}", "lineNumber": 0}}, "children": [3, 4]}},
  {{"id": 3, "callFrame": {{"functionName": "hot", "url": "{file_url}", "lineNumber": {hot_line}}}}},
  {{"id": 4, "callFrame": {{"functionName": "", "url": "", "lineNumber": -1}}}}
], "startTime": 0, "endTime": 400, "samples": [3, 3, 3, 4], "timeDeltas": [0, 100, 100, 100]}}"#
    )
}

#[test]
fn an_imported_capture_is_read_off_the_owner_thread_and_navigates_only_into_the_workspace() {
    let f = fixture();
    let mut ide = open(&f);
    fs::write(
        f.root.join("app.js"),
        "function main() {}\n\nfunction hot() {}\n",
    )
    .unwrap();
    let capture = f.outside.join("CPU.cpuprofile");
    fs::write(&capture, chrome(&url(&f.root.join("app.js")), 2)).unwrap();
    let id = ide.import_profile(&capture).unwrap();
    assert_eq!(read(&mut ide, id), ProfileState::Ready);
    let entry = ide.performance_profiles().pop().unwrap();
    let summary = entry.summary.unwrap();
    assert_eq!(summary.dropped, 0);
    assert_eq!(entry.profiler, "Chrome CPU profile");
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(5);
    let hot = top
        .iter()
        .find(|h| profile.frame(h.frame).name == "hot")
        .unwrap();
    // A known frame inside the workspace opens at its (one-based) line.
    let (path, line) = ide.profile_frame_location(id, hot.frame).unwrap();
    assert_eq!(path, f.root.join("app.js"));
    assert_eq!(line, Some(3));
    // An unknown frame is never guessed.
    let unknown = top.iter().find(|h| !profile.frame(h.frame).known).unwrap();
    let why = ide.profile_frame_location(id, unknown.frame).unwrap_err();
    assert!(why.contains("could not name"), "{why}");
    assert!(ide.profile_frame_location(id, 9_999).is_err());

    // A capture naming a file outside the open folders does not open it.
    fs::write(f.outside.join("lib.js"), "x").unwrap();
    let other = f.outside.join("other.cpuprofile");
    fs::write(&other, chrome(&url(&f.outside.join("lib.js")), 0)).unwrap();
    let id2 = ide.import_profile(&other).unwrap();
    assert_eq!(read(&mut ide, id2), ProfileState::Ready);
    let p2 = ide.performance_profile(id2).unwrap();
    let hot2 = p2
        .hotspots(5)
        .into_iter()
        .find(|h| p2.frame(h.frame).name == "hot")
        .unwrap();
    let why = ide.profile_frame_location(id2, hot2.frame).unwrap_err();
    assert!(why.contains("outside the open folders"), "{why}");
    // ...and one naming a file that is gone says so.
    fs::remove_file(f.outside.join("lib.js")).unwrap();
    assert!(ide.profile_frame_location(id2, hot2.frame).is_err());

    // Folded stacks carry no files at all.
    let folded = f.outside.join("perf.folded");
    fs::write(&folded, "main;hot 8\nmain;cold 2\n").unwrap();
    let id3 = ide.import_profile(&folded).unwrap();
    assert_eq!(read(&mut ide, id3), ProfileState::Ready);
    let p3 = ide.performance_profile(id3).unwrap();
    let f3 = p3.hotspots(1)[0].frame;
    let why = ide.profile_frame_location(id3, f3).unwrap_err();
    assert!(why.contains("no file"), "{why}");

    // Samples and nanoseconds are not compared; two Chrome captures are.
    let why = ide.compare_profiles(id, id3).unwrap_err();
    assert!(why.contains("samples"), "{why}");
    assert!(ide.compare_profiles(id, id2).is_ok());

    // Deleting forgets the profile but not the person's own file.
    ide.delete_profile(id).unwrap();
    assert!(capture.is_file());
    assert!(ide.performance_profile(id).is_none());
}

#[test]
fn malformed_huge_and_truncated_captures_are_refused_with_a_reason() {
    let f = fixture();
    let mut ide = open(&f);
    let bad = f.outside.join("bad.cpuprofile");
    fs::write(&bad, r#"{"nodes": [{"id": 1, "callFrame": {"functionName": "a"}, "children": [1]}], "samples": [1], "timeDeltas": [0]}"#).unwrap();
    let id = ide.import_profile(&bad).unwrap();
    let ProfileState::Failed(why) = read(&mut ide, id) else {
        panic!("a cyclic capture was read");
    };
    assert!(why.contains("cycle"), "{why}");

    let cut = f.outside.join("cut.cpuprofile");
    let text = chrome("file:///x.js", 0);
    fs::write(&cut, &text[..text.len() / 2]).unwrap();
    let id = ide.import_profile(&cut).unwrap();
    assert!(matches!(read(&mut ide, id), ProfileState::Failed(_)));

    // Larger than the bound: refused from its size, never read into memory.
    let huge = f.outside.join("huge.folded");
    let file = fs::File::create(&huge).unwrap();
    file.set_len(ide_profiling_bound() + 1).unwrap();
    drop(file);
    let id = ide.import_profile(&huge).unwrap();
    let ProfileState::Failed(why) = read(&mut ide, id) else {
        panic!("a huge capture was read");
    };
    assert!(why.contains("MiB"), "{why}");

    assert!(ide.import_profile(&f.outside.join("missing")).is_err());
    assert!(ide.import_profile(&f.outside).is_err());
}

fn ide_profiling_bound() -> u64 {
    128 * 1024 * 1024
}

#[test]
fn an_export_is_a_copy_the_person_asked_for_and_never_replaces_a_file() {
    let f = fixture();
    let mut ide = open(&f);
    let folded = f.outside.join("perf.folded");
    fs::write(&folded, "main;hot 8\n").unwrap();
    let id = ide.import_profile(&folded).unwrap();
    assert_eq!(read(&mut ide, id), ProfileState::Ready);
    let dest = f.outside.join("copy.folded");
    ide.export_profile(id, &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), fs::read(&folded).unwrap());
    let why = ide.export_profile(id, &dest).unwrap_err();
    assert!(why.contains("exists"), "{why}");
    assert!(
        ide.export_profile(ProfileId(9_999), &f.outside.join("x"))
            .is_err()
    );
}

#[test]
fn profiles_are_bounded_and_the_oldest_finished_one_goes() {
    let f = fixture();
    let mut ide = open(&f);
    let folded = f.outside.join("perf.folded");
    fs::write(&folded, "main;hot 8\n").unwrap();
    let mut ids = Vec::new();
    for _ in 0..ide_core::profiling::MAX_PROFILES + 3 {
        let id = ide.import_profile(&folded).unwrap();
        read(&mut ide, id);
        ids.push(id);
    }
    let kept: Vec<_> = ide.performance_profiles().iter().map(|p| p.id).collect();
    assert_eq!(kept.len(), ide_core::profiling::MAX_PROFILES);
    assert_eq!(kept, ids[3..]);
}

#[test]
fn a_configuration_is_profiled_only_when_it_is_a_profile_one_with_a_profiler() {
    let f = fixture();
    let mut ide = open(&f);
    let mut launch = RunConfiguration::new("launch", "Launch", RunKind::Launch);
    launch.project = Some("x".into());
    launch.target = Some("a.js".into());
    ide.save_run_configuration(launch, Scope::Private, None)
        .unwrap();
    let mut profile = RunConfiguration::new("profile", "Profile", RunKind::Profile);
    profile.project = Some("x".into());
    ide.save_run_configuration(profile, Scope::Private, None)
        .unwrap();
    // A project that is not open (or not yet discovered) starts nothing.
    let why = ide.profile_run_configuration("profile").unwrap_err();
    assert!(why.contains("project"), "{why}");
    let why = ide.profile_run_configuration("launch").unwrap_err();
    assert!(why.contains("not a profile configuration"), "{why}");
    assert!(ide.profile_run_configuration("missing").is_err());
    assert!(ide.performance_profiles().is_empty());
}

const GOOGLE: &str = r#"{
  "context": {"host_name": "box", "num_cpus": 8, "library_build_type": "release"},
  "benchmarks": [
    {"name": "BM_Parse", "run_name": "BM_Parse", "run_type": "iteration", "iterations": 1000, "real_time": 2.5, "time_unit": "us"}
  ]
}"#;

#[test]
fn benchmark_runs_compare_only_under_the_same_conditions() {
    let f = fixture();
    let mut ide = open(&f);
    let a = f.outside.join("a.json");
    let b = f.outside.join("b.json");
    let c = f.outside.join("c.json");
    fs::write(&a, GOOGLE).unwrap();
    fs::write(&b, GOOGLE.replace("2.5", "2.0")).unwrap();
    fs::write(&c, GOOGLE.replace("release", "debug")).unwrap();
    let a = ide.import_benchmark(&a, "parser").unwrap();
    let b = ide.import_benchmark(&b, "parser").unwrap();
    let c = ide.import_benchmark(&c, "parser").unwrap();
    let d = ide.compare_benchmarks(a, b).unwrap();
    assert!((d[0].change + 0.2).abs() < 1e-9, "{d:?}");
    let why = ide.compare_benchmarks(a, c).unwrap_err();
    assert!(
        why.iter().any(|w| w.contains("library_build_type")),
        "{why:?}"
    );
    // A different workload is refused too.
    let e = f.outside.join("e.json");
    fs::write(&e, GOOGLE).unwrap();
    let e = ide.import_benchmark(&e, "lexer").unwrap();
    assert!(ide.compare_benchmarks(a, e).is_err());
    // Not a results file.
    let junk = f.outside.join("junk.json");
    fs::write(&junk, "{}").unwrap();
    assert!(ide.import_benchmark(&junk, "parser").is_err());
    ide.delete_benchmark(c).unwrap();
    assert_eq!(ide.benchmarks().len(), 3);
}

// ---- synthetic profiling providers (contracts 3.8 and 3.9) ----------------------

use std::sync::Arc;

use ide_core::ProjectsState;
use ide_core::languages::LanguageId;
use ide_core::languages::profiling::{
    AttachCommand, AttachPlan, AttachRequest, CAPTURE_PLACEHOLDER, CaptureFormat, FrameQuery,
    FrameSource, ProfileConversion, ProfileKind, ProfilePlan, ProfileRequest,
};
use ide_core::languages::provider::{
    CancelToken, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId, ProviderRole,
    TaskAction, WorkspaceSnapshot,
};
use ide_core::program_history::ProgramId;
use ide_core::tasks::{RunId, TaskCommand, TaskConfig};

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

/// `profa` "profiles" by having the fake process copy the project's
/// `known.folded` into the host's folder after `.sleep` ms; `profb` asks
/// for its capture outside the folder, which the host refuses; `profc`
/// writes a capture that its own converter (the fake process printing
/// it, or failing when the project has `.fail`) turns into folded stacks,
/// and locates its frames (contract 3.9).
#[derive(Debug)]
struct Prof {
    id: ProviderId,
    lang: &'static str,
    proc: PathBuf,
}

impl LanguageProvider for Prof {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Profiling]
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
                targets: Vec::new(),
            })
            .collect())
    }
    fn profile(
        &self,
        project: &ProjectDescriptor,
        request: &ProfileRequest,
    ) -> Result<ProfilePlan, ProviderError> {
        let capture = match self.lang {
            "profa" => request.folder.join("cap.folded"),
            "profc" => request.folder.join("cap.raw"),
            _ => project.root.join("cap.folded"),
        };
        let convert = (self.lang == "profc").then(|| {
            let fail = project.root.join(".fail").exists();
            ProfileConversion {
                program: if project.root.join(".missing").exists() {
                    "no-such-converter-anywhere".into()
                } else {
                    self.proc.display().to_string()
                },
                args: if fail {
                    vec![
                        "script".into(),
                        "err:the recording is damaged".into(),
                        "exit:2".into(),
                    ]
                } else {
                    vec!["script".into(), format!("cat:{CAPTURE_PLACEHOLDER}")]
                },
                requires: "the converter".into(),
                output: None,
            }
        });
        let sleep = fs::read_to_string(project.root.join(".sleep")).unwrap_or_default();
        Ok(ProfilePlan {
            profiler: format!("{} sampler", self.lang),
            program: if project.root.join(".no-profiler").exists() {
                "no-such-profiler-anywhere".into()
            } else {
                self.proc.display().to_string()
            },
            args: vec![
                "script".into(),
                format!("sleep:{}", sleep.trim()),
                format!(
                    "copy:{}=>{}",
                    project
                        .root
                        .join(if self.lang == "profc" {
                            "known.raw"
                        } else {
                            "known.folded"
                        })
                        .display(),
                    capture.display()
                ),
            ],
            env: Vec::new(),
            capture,
            format: CaptureFormat::Folded,
            capture_on_stop: false,
            requires: "nothing".into(),
            convert,
        })
    }
    fn records_running(&self, program: &str) -> bool {
        self.lang != "profc" && program.starts_with("ide-fake-proc")
    }
    fn attach_profile(
        &self,
        project: &ProjectDescriptor,
        request: &AttachRequest,
    ) -> Result<AttachPlan, ProviderError> {
        let folder = if self.lang == "profb" {
            &project.root
        } else {
            &request.folder
        };
        let capture = folder.join("live.folded");
        let command = |steps: &[String]| AttachCommand {
            program: self.proc.display().to_string(),
            args: std::iter::once("script".to_owned())
                .chain(steps.iter().cloned())
                .collect(),
        };
        let said = fs::read_to_string(project.root.join(".refuse"));
        let write = format!(
            "copy:{}=>{}",
            project.root.join("known.folded").display(),
            capture.display()
        );
        let log = project.root.join("stopped");
        let stopped = format!(
            "copy:{}=>{}",
            project.root.join("known.folded").display(),
            log.display()
        );
        Ok(AttachPlan {
            profiler: "live sampler".into(),
            start: command(&[
                format!(
                    "sleep:{}",
                    if project.root.join(".slow").exists() {
                        1000
                    } else {
                        0
                    }
                ),
                format!("out:{}", said.as_deref().unwrap_or("Recording on")),
            ]),
            started: "Recording on".into(),
            stop: command(&[write, stopped]),
            capture,
            format: CaptureFormat::Folded,
            requires: "nothing".into(),
            convert: None,
        })
    }
    fn locate_profile_frames(
        &self,
        project: &ProjectDescriptor,
        _request: &ProfileRequest,
        frames: &[FrameQuery],
    ) -> Vec<Option<FrameSource>> {
        frames
            .iter()
            .map(|f| match f.name.as_str() {
                "hot" => Some(FrameSource {
                    path: project.root.join("hot.src"),
                    line: Some(2),
                }),
                // Outside the project, relative, or escaping it: dropped.
                "cold" => Some(FrameSource {
                    path: project.root.parent().unwrap().join("a/known.folded"),
                    line: Some(1),
                }),
                "leaf" => Some(FrameSource {
                    path: "hot.src".into(),
                    line: None,
                }),
                "main" => Some(FrameSource {
                    path: project.root.join("../c/hot.src"),
                    line: None,
                }),
                _ => None,
            })
            .collect()
    }
}

fn prof_manifest(lang: &str) -> String {
    format!(
        "manifest_version = 2\nid = \"test.{lang}\"\nname = \"{lang}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"{lang}\"\nname = \"{lang}\"\nextensions = [\"{lang}x\"]\n\
         providers = {{ project = \"test.{lang}/p\", profiling = \"test.{lang}/p\" }}\n"
    )
}

/// Known weights: main 10 = hot 7 (+ leaf 3 of it) + cold 3.
const KNOWN: &str = "main;hot;leaf 3\nmain;hot 4\nmain;cold 3\n";

fn synthetic(trusted: bool) -> (Fixture, Ide) {
    let f = fixture();
    for (path, text) in [
        ("a/profa.proj", ""),
        ("a/known.folded", KNOWN),
        ("b/profb.proj", ""),
        ("b/known.folded", KNOWN),
        ("c/profc.proj", ""),
        ("c/known.raw", KNOWN),
        ("c/hot.src", "one\ntwo\n"),
    ] {
        let path = f.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let proc = built("ide-process", "ide-fake-proc");
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.extra_extensions = ["profa", "profb", "profc"]
        .iter()
        .map(|l| prof_manifest(l))
        .collect();
    options.providers = ["profa", "profb", "profc"]
        .into_iter()
        .map(|lang| {
            Arc::new(Prof {
                id: ProviderId::parse(&format!("test.{lang}/p")).unwrap(),
                lang,
                proc: proc.clone(),
            }) as Arc<dyn LanguageProvider>
        })
        .collect();
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide.request_projects().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !matches!(ide.projects(), ProjectsState::Ready(r) if r.projects.len() == 3) {
        assert!(Instant::now() < deadline, "no projects");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    for lang in ["profa", "profb", "profc"] {
        let mut c = RunConfiguration::new(lang, lang, RunKind::Profile);
        c.project = Some(format!("test.{lang}/p#{}", &lang[4..]));
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    (f, ide)
}

#[test]
fn a_synthetic_profiler_runs_supervised_and_its_capture_has_the_known_weights() {
    let (f, mut ide) = synthetic(true);
    let id = ide.profile_run_configuration("profa").unwrap();
    let folder = ide.profile_capture_folder(id).unwrap();
    assert!(folder.is_dir());
    assert_eq!(read(&mut ide, id), ProfileState::Ready);
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "profa sampler");
    let p = ide.performance_profile(id).unwrap();
    assert_eq!(p.total(), 10);
    let weight = |name: &str| {
        p.hotspots(10)
            .into_iter()
            .find(|h| p.frame(h.frame).name == name)
            .map(|h| (h.self_weight, h.total_weight))
            .unwrap()
    };
    assert_eq!(weight("main"), (0, 10));
    assert_eq!(weight("hot"), (4, 7));
    assert_eq!(weight("leaf"), (3, 3));
    assert_eq!(weight("cold"), (3, 3));
    // The flame graph: under the root (depth 0) main spans everything;
    // hot, at depth 2, is 7 of 10 wide.
    let (rects, cut) = p.flame(0.0);
    assert!(!cut);
    let hot = rects
        .iter()
        .find(|r| p.frame(p.nodes[r.node as usize].frame).name == "hot")
        .unwrap();
    assert_eq!((hot.depth, hot.width), (2, 7));
    // Progress and the outcome went through the notification service.
    let page = ide.notifications_since(0);
    let note = page
        .changed
        .iter()
        .find(|n| {
            n.title == "Profile profa"
                && n.source == ide_core::notifications::NotificationSource::Subsystem("profiling")
        })
        .expect("a profile notification");
    assert!(note.finished, "{note:?}");
    assert_eq!(note.text, "Ready");
    // Export copies the capture; delete removes the private folder.
    let out = f.outside.join("known-copy.folded");
    ide.export_profile(id, &out).unwrap();
    assert_eq!(fs::read_to_string(&out).unwrap(), KNOWN);
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

#[test]
fn a_second_profiler_that_writes_outside_its_folder_is_refused_before_running() {
    let (f, mut ide) = synthetic(true);
    let why = ide.profile_run_configuration("profb").unwrap_err();
    assert!(why.contains("outside the private folder"), "{why}");
    assert!(ide.performance_profiles().is_empty());
    assert!(!f.root.join("b/cap.folded").exists());
}

#[test]
fn profiling_needs_trust_and_a_cancelled_profile_leaves_nothing() {
    let (f, mut ide) = synthetic(false);
    // Restricted: the task subsystem refuses to run the program.
    match ide.profile_run_configuration("profa") {
        Err(why) => assert!(why.contains("trust") || why.contains("restricted"), "{why}"),
        Ok(id) => {
            let ProfileState::Failed(why) = read(&mut ide, id) else {
                panic!("a restricted workspace ran a profiler");
            };
            assert!(why.contains("trust") || why.contains("restricted"), "{why}");
        }
    }
    ide.set_workspace_trust(true).unwrap();
    fs::write(f.root.join("a/.sleep"), "5000").unwrap();
    let id = ide.profile_run_configuration("profa").unwrap();
    let folder = ide.profile_capture_folder(id).unwrap();
    ide.poll(Instant::now());
    ide.cancel_profile(id).unwrap();
    assert_eq!(
        ide.performance_profiles().pop().unwrap().state,
        ProfileState::Cancelled
    );
    assert!(!folder.exists());
    assert!(ide.cancel_profile(id).is_err());
    // Stopping when nothing runs is refused through the command too.
    let why = ide
        .execute_command(ide_core::commands::ids::PROFILE_STOP, None)
        .unwrap_err();
    assert!(why.contains("nothing is being profiled"), "{why}");
}

#[test]
fn a_capture_is_converted_by_its_providers_tool_and_frames_are_located_only_in_the_project() {
    let (f, mut ide) = synthetic(true);
    let id = ide.profile_run_configuration("profc").unwrap();
    assert_eq!(read(&mut ide, id), ProfileState::Ready);
    let p = ide.performance_profile(id).unwrap();
    assert_eq!(p.total(), 10);
    let frame = |name: &str| {
        p.hotspots(10)
            .into_iter()
            .find(|h| p.frame(h.frame).name == name)
            .unwrap()
            .frame
    };
    // Located inside the project: navigable, at the provider's line.
    let (path, line) = ide.profile_frame_location(id, frame("hot")).unwrap();
    assert_eq!(path, f.root.join("c/hot.src"));
    assert_eq!(line, Some(2));
    // Outside the project, relative or escaping it: never kept.
    for name in ["cold", "leaf", "main"] {
        let why = ide.profile_frame_location(id, frame(name)).unwrap_err();
        assert!(why.contains("gave no file"), "{name}: {why}");
    }

    // Kept (P4-025): the converted capture and the provider's locations
    // are kept, so another session opens it with no tool and no provider.
    ide.keep_profile(id, "Converted").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ide
        .performance_profiles()
        .iter()
        .any(|p| p.id == id && p.kept.as_ref().is_some_and(|k| k.saved))
    {
        ide.poll(Instant::now());
        assert!(Instant::now() < deadline, "the copy was not written");
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut later = open(&f);
    later.restore_kept_profiles();
    let deadline = Instant::now() + Duration::from_secs(30);
    let kept = loop {
        later.poll(Instant::now());
        if let Some(p) = later.performance_profiles().into_iter().next() {
            break p.id;
        }
        assert!(Instant::now() < deadline, "not listed");
        std::thread::sleep(Duration::from_millis(10));
    };
    later.open_kept_profile(kept).unwrap();
    assert_eq!(read(&mut later, kept), ProfileState::Ready);
    let k = later.performance_profile(kept).unwrap();
    assert_eq!(k.total(), 10);
    let hot = k
        .hotspots(10)
        .into_iter()
        .find(|h| k.frame(h.frame).name == "hot")
        .unwrap()
        .frame;
    let (path, line) = later.profile_frame_location(kept, hot).unwrap();
    assert_eq!((path, line), (f.root.join("c/hot.src"), Some(2)));
    later.delete_profile(kept).unwrap();
    drop(later);

    // A conversion that fails says why, and the capture is not kept.
    fs::write(f.root.join("c/.fail"), "").unwrap();
    let id = ide.profile_run_configuration("profc").unwrap();
    let folder = ide.profile_capture_folder(id).unwrap();
    let ProfileState::Failed(why) = read(&mut ide, id) else {
        panic!("a failed conversion was read");
    };
    assert!(
        why.contains("could not be converted") && why.contains("the recording is damaged"),
        "{why}"
    );
    assert!(!folder.exists());

    // A converter that is not installed names what is needed.
    fs::remove_file(f.root.join("c/.fail")).unwrap();
    fs::write(f.root.join("c/.missing"), "").unwrap();
    let id = ide.profile_run_configuration("profc").unwrap();
    let ProfileState::Failed(why) = read(&mut ide, id) else {
        panic!("a missing converter was read");
    };
    assert!(why.contains("needs the converter"), "{why}");

    // A profiler that is not installed: no capture, and what is needed.
    fs::write(f.root.join("c/.no-profiler"), "").unwrap();
    match ide.profile_run_configuration("profc") {
        Err(why) => assert!(why.contains("no-such-profiler-anywhere"), "{why}"),
        Ok(id) => {
            let ProfileState::Failed(why) = read(&mut ide, id) else {
                panic!("a missing profiler produced a profile");
            };
            assert!(why.contains("needs nothing"), "{why}");
        }
    }
}

/// P4-025: a profile kept by name survives a restart, is listed without
/// being read, opens (with its source places) when asked, can be renamed,
/// and deleting it deletes its copy. Nothing is kept unless asked.
#[test]
fn a_kept_profile_survives_a_restart_and_deleting_it_deletes_its_copy() {
    let f = fixture();
    let mut ide = open(&f);
    fs::write(
        f.root.join("app.js"),
        "function main() {}\n\nfunction hot() {}\n",
    )
    .unwrap();
    let capture = f.outside.join("CPU.cpuprofile");
    fs::write(&capture, chrome(&url(&f.root.join("app.js")), 2)).unwrap();
    let id = ide.import_profile(&capture).unwrap();
    assert_eq!(read(&mut ide, id), ProfileState::Ready);
    let store = f.config.join("cache").join("profiles");
    let kept_folders =
        |store: &std::path::Path| fs::read_dir(store).map_or(0, |d| d.flatten().count());
    // An unkept profile leaves nothing behind.
    let other = ide.import_profile(&capture).unwrap();
    assert_eq!(read(&mut ide, other), ProfileState::Ready);
    assert!(ide.keep_profile(id, "  ").is_err(), "a name is needed");
    ide.keep_profile(id, "Baseline").unwrap();
    assert!(ide.keep_profile(id, "Again").is_err(), "kept once");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ide
        .performance_profiles()
        .iter()
        .any(|p| p.id == id && p.kept.as_ref().is_some_and(|k| k.saved))
    {
        ide.poll(Instant::now());
        assert!(Instant::now() < deadline, "the copy was not written");
        std::thread::sleep(Duration::from_millis(10));
    }
    let base = ide.config_paths().cache_base().join("profiles");
    assert_eq!(kept_folders(&base), 1, "{store:?}");
    drop(ide);

    // A new session lists it, unread, and reads it when opened.
    let mut ide = open(&f);
    ide.restore_kept_profiles();
    let deadline = Instant::now() + Duration::from_secs(30);
    let kept = loop {
        ide.poll(Instant::now());
        if let Some(p) = ide.performance_profiles().into_iter().next() {
            break p;
        }
        assert!(Instant::now() < deadline, "the kept profile was not listed");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(ide.performance_profiles().len(), 1, "only the kept one");
    assert_eq!(kept.state, ProfileState::Stored);
    assert_eq!(kept.label, "Baseline");
    assert_eq!(kept.profiler, "Chrome CPU profile");
    assert!(ide.performance_profile(kept.id).is_none(), "not read yet");
    ide.open_kept_profile(kept.id).unwrap();
    assert_eq!(read(&mut ide, kept.id), ProfileState::Ready);
    let profile = ide.performance_profile(kept.id).unwrap();
    let hot = profile
        .hotspots(5)
        .into_iter()
        .find(|h| profile.frame(h.frame).name == "hot")
        .unwrap();
    let (path, line) = ide.profile_frame_location(kept.id, hot.frame).unwrap();
    assert_eq!((path, line), (f.root.join("app.js"), Some(3)));
    // Renamed in place; listed under the new name next time.
    ide.rename_kept_profile(kept.id, "Before the fix").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while ide.performance_profiles()[0].label != "Before the fix" {
        ide.poll(Instant::now());
        assert!(Instant::now() < deadline, "not renamed");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Restoring again in the session adds nothing twice.
    ide.restore_kept_profiles();
    ide.poll(Instant::now());
    assert_eq!(ide.performance_profiles().len(), 1);
    ide.delete_profile(kept.id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while kept_folders(&base) != 0 {
        ide.poll(Instant::now());
        assert!(Instant::now() < deadline, "the kept copy was not deleted");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(capture.is_file(), "the person's own file stays");
}

/// P4-025: bytes of different allocation profilers are not compared, and
/// profiles that can be compared say what differs between them.
#[test]
fn allocation_profiles_compare_only_within_one_format_and_differences_are_noted() {
    let f = fixture();
    let mut ide = open(&f);
    let heap = |name: &str, bytes: u64| {
        let path = f.outside.join(name);
        fs::write(
            &path,
            format!(
                r#"{{"head": {{"callFrame": {{"functionName": "(root)", "url": "", "lineNumber": -1}}, "selfSize": 0, "children": [
                  {{"callFrame": {{"functionName": "make", "url": "", "lineNumber": 1}}, "selfSize": {bytes}, "children": []}}]}}}}"#
            ),
        )
        .unwrap();
        path
    };
    let a = ide.import_profile(&heap("a.heapprofile", 1000)).unwrap();
    let b = ide.import_profile(&heap("b.heapprofile", 3000)).unwrap();
    let massif = f.outside.join("massif.out");
    fs::write(
        &massif,
        "desc: x\ncmd: ./a\nsnapshot=0\nmem_heap_B=10\nheap_tree=detailed\nn1: 10 (heap allocation functions)\n n0: 10 0x1: make (a.c:3)\n",
    )
    .unwrap();
    let c = ide.import_profile(&massif).unwrap();
    let folded = f.outside.join("cpu.folded");
    fs::write(&folded, "main;make 5\n").unwrap();
    let d = ide.import_profile(&folded).unwrap();
    for id in [a, b, c, d] {
        assert_eq!(read(&mut ide, id), ProfileState::Ready);
    }
    assert!(ide.compare_profiles(a, b).is_ok());
    assert!(ide.profile_comparison_notes(a, b).is_empty());
    let why = ide.compare_profiles(a, c).unwrap_err();
    assert!(why.contains("count different bytes"), "{why}");
    let why = ide.compare_profiles(a, d).unwrap_err();
    assert!(why.contains("bytes") || why.contains("samples"), "{why}");
    let notes = ide.profile_comparison_notes(a, d);
    assert!(
        notes.iter().any(|n| n.contains("different profilers")),
        "{notes:?}"
    );
}

// ---- a program that runs already (P4-037A) ----------------------------------------

/// Run the fake process in `folder` until it is stopped, and wait for the
/// monitor to have measured it.
fn running(ide: &mut Ide, folder: &str) -> (RunId, u32) {
    let program = built("ide-process", "ide-fake-proc");
    let mut config = TaskConfig::custom(folder, TaskAction::Run, program.display().to_string());
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = vec!["sleep".into()];
    }
    config.cwd = Some(folder.into());
    let task = ide.add_custom_task(config).unwrap();
    let run = ide.run_task(&task).unwrap();
    ide.set_resource_monitor_visible(true);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        let measured = ide.program_histories();
        let program = measured.iter().find(|h| h.id == ProgramId::Task(run));
        if let Some(root) = program.and_then(|p| p.processes.first()) {
            return (run, root.pid);
        }
        assert!(Instant::now() < deadline, "the program is not measured");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll until the start of a recording is through.
fn recording_started(ide: &mut Ide, id: ProfileId) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ide.profile_records(id) {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            ide.performance_profiles()
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_running_program_is_recorded_and_goes_on() {
    let (_f, mut ide) = synthetic(true);
    let (run, pid) = running(&mut ide, "a");
    let program = ProgramId::Task(run);
    let listed = ide.recordable_processes(program);
    assert_eq!(listed.iter().map(|p| p.0).collect::<Vec<_>>(), [pid]);
    assert!(!ide.profiled_only_from_start(program));
    // Only a process of that program: neither this test nor its parent.
    let own = std::process::id();
    let why = ide.record_process(program, own, ProfileKind::Cpu);
    assert!(why.unwrap_err().contains("not one of the program's"));

    let id = ide.record_process(program, pid, ProfileKind::Cpu).unwrap();
    assert_eq!(ide.recording_of(program), Some(id));
    let again = ide.record_process(program, pid, ProfileKind::Cpu);
    assert!(again.unwrap_err().contains("being recorded already"));
    let folder = ide.profile_capture_folder(id).unwrap();
    // Asked for at once: it waits for the start, then ends the recording.
    ide.stop_profile(id).unwrap();
    assert_eq!(read(&mut ide, id), ProfileState::Ready);
    assert_eq!(ide.performance_profile(id).unwrap().total(), 10);
    assert_eq!(ide.recording_of(program), None);
    assert!(ide.task_run(run).unwrap().state.is_active(), "it goes on");
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());

    // Ended with the program: nothing was written, and it says so.
    let id = ide.record_process(program, pid, ProfileKind::Cpu).unwrap();
    recording_started(&mut ide, id);
    ide.cancel_task(run);
    let ProfileState::Failed(why) = read(&mut ide, id) else {
        panic!("a recording without a file was read");
    };
    assert!(why.contains("ended before the recording"), "{why}");
    let ended = ide.record_process(program, pid, ProfileKind::Cpu);
    assert!(ended.unwrap_err().contains("no longer running"));
}

#[test]
fn a_cancelled_recording_is_ended_in_the_program_and_its_file_deleted() {
    let (f, mut ide) = synthetic(true);
    // Cancelled while the start is still on its way.
    fs::write(f.root.join("a/.slow"), "").unwrap();
    let (run, pid) = running(&mut ide, "a");
    let program = ProgramId::Task(run);
    let id = ide.record_process(program, pid, ProfileKind::Cpu).unwrap();
    let folder = ide.profile_capture_folder(id).unwrap();
    ide.cancel_profile(id).unwrap();
    assert_eq!(ide.recording_of(program), None);
    let deadline = Instant::now() + Duration::from_secs(30);
    while folder.exists() {
        assert!(Instant::now() < deadline, "the capture folder stays");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(f.root.join("a/stopped").exists(), "it was ended first");
    assert!(ide.task_run(run).unwrap().state.is_active(), "it goes on");
}

#[test]
fn a_recording_is_refused_with_the_tools_reason_and_never_leaves_its_folder() {
    let (f, mut ide) = synthetic(true);
    let (run, pid) = running(&mut ide, "a");
    fs::write(f.root.join("a/.refuse"), "Sampling is not possible here").unwrap();
    let id = ide.record_process(ProgramId::Task(run), pid, ProfileKind::Cpu);
    let ProfileState::Failed(why) = read(&mut ide, id.unwrap()) else {
        panic!("a refused recording was read");
    };
    assert_eq!(why, "Sampling is not possible here");

    let (run, pid) = running(&mut ide, "b");
    let why = ide.record_process(ProgramId::Task(run), pid, ProfileKind::Cpu);
    assert!(why.unwrap_err().contains("outside the private folder"));

    // A profiler that only starts programs offers nothing here.
    let (run, _) = running(&mut ide, "c");
    assert!(ide.recordable_processes(ProgramId::Task(run)).is_empty());
    assert!(ide.profiled_only_from_start(ProgramId::Task(run)));

    ide.set_workspace_trust(false).unwrap();
    assert!(
        ide.record_process(ProgramId::Task(run), pid, ProfileKind::Cpu)
            .is_err()
    );
}
