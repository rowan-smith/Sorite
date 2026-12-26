//! Phases 3 031 and 032: profiles taken with real profilers, Node's
//! built-in V8 sampler (`node --cpu-prof`), Java Flight Recorder
//! (`java -XX:StartFlightRecording`, converted with `jfr print`) and
//! `dotnet-trace` (frames located through the assembly's PDB), through a
//! run configuration of kind `profile`. Checks that the hot function is found and opens in the
//! workspace, that a stopped run says why it has no capture, and that a
//! cancelled one leaves nothing behind.
//!
//! P4-025 adds allocation profiles with known allocations: Node
//! `--heap-prof`, Flight Recorder allocation samples (with GC pauses and
//! lock waits), Valgrind Massif for C, and memray for Python.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test profiling_real --
//! --ignored --test-threads=1`. Without Node (a JDK, or the .NET SDK with
//! dotnet-trace) a slice says so and stops,
//! unless `PROFILING_REAL_REQUIRED` is set, as the real-toolchains CI job
//! does.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::profiling::{ProfileId, ProfileSource, ProfileState};
use ide_core::runconfig::{ProfileMeasure, RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};

const PACKAGE: &str = r#"{ "name": "busy", "version": "1.0.0", "private": true }"#;

/// `spin` takes nearly all the time; `idle` almost none.
const MAIN: &str = "function spin(n) {
  let x = 0;
  for (let i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
  return x;
}
function idle() { return 1; }
const end = Date.now() + Number(process.argv[2] || 600);
let total = 0;
while (Date.now() < end) { total += spin(200000) + idle(); }
if (process.argv[3] === 'wait') { setInterval(() => {}, 1000); }
console.log('done', total > 0);
";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn have_node() -> bool {
    let ok = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none(),
            "`node` is needed here"
        );
        eprintln!("`node` not available; skipped");
    }
    ok
}

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            ide.performance_profiles()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A trusted workspace with one JavaScript project and the profile
/// configuration `busy` (`main.js <args>`).
fn open(args: &[&str]) -> (Fixture, Ide) {
    open_project(
        &[("package.json", PACKAGE), ("main.js", MAIN)],
        "javascript",
        "main.js",
        args,
    )
}

/// A trusted workspace with `files`, and the profile configuration `busy`
/// running `target <args>` in its `language` project.
fn open_project(
    files: &[(&str, &str)],
    language: &str,
    target: &str,
    args: &[&str],
) -> (Fixture, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("busy");
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    };
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "project discovery", 60, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let project = report
        .projects
        .iter()
        .find(|p| p.language.as_str() == language)
        .unwrap_or_else(|| panic!("no {language} project: {:?}", report.projects))
        .id
        .clone();
    let mut config = RunConfiguration::new("busy", "Busy loop", RunKind::Profile);
    config.project = Some(project);
    config.target = (!target.is_empty()).then(|| target.into());
    config.args = args.iter().map(|a| (*a).to_owned()).collect();
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    (f, ide)
}

fn state(ide: &Ide, id: ProfileId) -> ProfileState {
    ide.performance_profiles()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
        .state
}

fn capture_folder(ide: &Ide, id: ProfileId) -> PathBuf {
    ide.profile_capture_folder(id)
        .expect("a profiled run has a private folder")
}

#[test]
#[ignore = "needs Node.js; run with --ignored"]
fn a_node_script_is_profiled_and_its_hot_function_opens_in_the_workspace() {
    if !have_node() {
        return;
    }
    let (f, mut ide) = open(&["600"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    assert_eq!(state(&ide, id), ProfileState::Running);
    let folder = capture_folder(&ide, id);
    assert!(folder.is_dir());
    wait(&mut ide, "the profile", 60, |ide| {
        state(ide, id).is_finished()
    });
    assert_eq!(
        state(&ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "Node --cpu-prof");
    let summary = entry.summary.unwrap();
    assert!(summary.stacks > 50, "{summary:?}");
    assert_eq!(summary.dropped, 0);
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(10);
    let spin = top
        .iter()
        .find(|h| profile.frame(h.frame).name == "spin")
        .unwrap_or_else(|| panic!("spin is not hot: {top:?}"));
    // spin holds most of the self time.
    assert!(spin.self_weight * 2 > profile.total(), "{top:?}");
    let (path, line) = ide.profile_frame_location(id, spin.frame).unwrap();
    assert_eq!(path, f.root.join("main.js"));
    assert_eq!(line, Some(1));
    // Node's own frames are never opened as workspace files.
    if let Some(internal) = (0..profile.frames.len() as u32).find(|&i| {
        profile.frame(i).known
            && profile
                .frame(i)
                .file
                .as_deref()
                .is_some_and(|u| u.starts_with("node:"))
    }) {
        assert!(ide.profile_frame_location(id, internal).is_err());
    }
    // Deleting the profile deletes its private capture.
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

#[test]
#[ignore = "needs Node.js; run with --ignored"]
fn a_stopped_node_profile_says_why_it_has_no_capture_and_a_cancelled_one_leaves_nothing() {
    if !have_node() {
        return;
    }
    let (_f, mut ide) = open(&["100", "wait"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    std::thread::sleep(Duration::from_millis(500));
    ide.stop_profile(id).unwrap();
    wait(&mut ide, "the stopped run", 30, |ide| {
        state(ide, id).is_finished()
    });
    let ProfileState::Failed(why) = state(&ide, id) else {
        panic!("a stopped Node run had a capture: {:?}", state(&ide, id));
    };
    assert!(why.contains("exits by itself"), "{why}");
    assert!(!folder.exists());

    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    ide.cancel_profile(id).unwrap();
    assert_eq!(state(&ide, id), ProfileState::Cancelled);
    assert!(!folder.exists());
    assert!(ide.performance_profile(id).is_none());
    // The run itself ends.
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
}

// ---- Java Flight Recorder (032) ------------------------------------------------

/// `Hot.spin` takes nearly all the time.
const HOT_JAVA: &str = "public class Hot {
    static long spin(long n) {
        long x = 0;
        for (long i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
        return x;
    }
    public static void main(String[] args) throws Exception {
        long end = System.currentTimeMillis() + Long.parseLong(args[0]);
        long total = 0;
        while (System.currentTimeMillis() < end) { total += spin(200000); }
        if (args.length > 1) { Thread.sleep(600000); }
        System.out.println(\"done \" + (total > 0));
    }
}
";

fn have_jdk() -> bool {
    let ok = ["java", "jfr"].iter().all(|tool| {
        std::process::Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none(),
            "`java` and `jfr` are needed here"
        );
        eprintln!("a JDK with `jfr` is not available; skipped");
    }
    ok
}

#[test]
#[ignore = "needs a JDK; run with --ignored"]
fn a_java_program_is_recorded_converted_and_its_hot_method_opens_at_its_line() {
    if !have_jdk() {
        return;
    }
    let (f, mut ide) = open_project(&[("Hot.java", HOT_JAVA)], "java", "Hot.java", &["2000"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    wait(&mut ide, "the profile", 120, |ide| {
        state(ide, id).is_finished()
    });
    assert_eq!(
        state(&ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "Java Flight Recorder");
    let summary = entry.summary.unwrap();
    assert_eq!(summary.format, ide_profiling::Format::JfrJson);
    assert!(summary.stacks > 20, "{summary:?}");
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(10);
    let spin = top
        .iter()
        .find(|h| profile.frame(h.frame).name == "Hot.spin")
        .unwrap_or_else(|| panic!("Hot.spin is not hot: {top:?}"));
    assert!(spin.self_weight * 2 > profile.total(), "{top:?}");
    // Located by the provider: the file, at a line inside `spin`.
    let (path, line) = ide.profile_frame_location(id, spin.frame).unwrap();
    assert_eq!(path, f.root.join("Hot.java"));
    assert!(matches!(line, Some(2..=6)), "{line:?}");
    // The runtime's own frames are never opened.
    if let Some(runtime) =
        (0..profile.frames.len() as u32).find(|&i| profile.frame(i).name.starts_with("java."))
    {
        assert!(ide.profile_frame_location(id, runtime).is_err());
    }
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

/// Works sixty calls deep until it is stopped.
const DEEP_JAVA: &str = "public class Deep {
  static double sink;
  static double down(int n) {
    if (n > 0) return down(n - 1) + 1;
    double x = 0;
    for (int i = 0; i < 200000; i++) x += Math.sqrt(i);
    return x;
  }
  static Object[] keep = new Object[64];
  public static void main(String[] args) {
    for (int i = 0; ; i++) {
      sink += down(40);
      keep[i % 64] = new byte[100000];
    }
  }
}
";

#[test]
#[ignore = "needs a JDK; run with --ignored"]
fn a_running_java_program_is_recorded_with_whole_stacks_and_goes_on() {
    use ide_core::program_history::ProgramId;
    use ide_core::tasks::{TaskCommand, TaskConfig};
    use ide_languages::profiling::ProfileKind;
    if !have_jdk() {
        return;
    }
    // Run in the project's folder, which is not one of its source folders.
    let pom = "<project><modelVersion>4.0.0</modelVersion><groupId>x</groupId>\
               <artifactId>deep</artifactId><version>1</version></project>";
    let source = "src/main/java/Deep.java";
    let files = [("pom.xml", pom), (source, DEEP_JAVA)];
    let (f, mut ide) = open_project(&files, "java", "", &[]);
    let action = ide_languages::provider::TaskAction::Run;
    let mut config = TaskConfig::custom("deep", action, "java");
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = vec![source.into()];
    }
    let task = ide.add_custom_task(config).unwrap();
    let run = ide.run_task(&task).unwrap();
    let program = ProgramId::Task(run);
    ide.set_resource_monitor_visible(true);
    wait(&mut ide, "the program", 60, |ide| {
        !ide.recordable_processes(program).is_empty()
    });
    for kind in [ProfileKind::Cpu, ProfileKind::Allocations] {
        let (pid, _) = ide.recordable_processes(program)[0].clone();
        let id = ide.record_process(program, pid, kind).unwrap();
        wait(&mut ide, "the recording", 60, |ide| {
            ide.profile_records(id) || state(ide, id).is_finished()
        });
        // What is recorded is work over time, so some has to pass.
        let until = Instant::now() + Duration::from_secs(4);
        wait(&mut ide, "some work", 10, |_| Instant::now() > until);
        ide.stop_profile(id).unwrap();
        wait(&mut ide, "the profile", 120, |ide| {
            state(ide, id).is_finished()
        });
        let entries = ide.performance_profiles();
        assert_eq!(state(&ide, id), ProfileState::Ready, "{entries:?}");
        assert!(ide.task_run(run).unwrap().state.is_active(), "it goes on");
        let profile = ide.performance_profile(id).unwrap();
        let top = profile.hotspots(20);
        let main = (top.iter())
            .find(|h| profile.frame(h.frame).name == "Deep.main")
            .unwrap_or_else(|| panic!("no Deep.main: {top:?}"));
        assert!(main.total_weight * 2 > profile.total(), "{top:?}");
        if kind == ProfileKind::Cpu {
            // `main` is forty calls above the work: `jfr print` alone
            // would have cut it off.
            let (rects, _) = profile.flame(0.01);
            let deepest = rects.iter().map(|r| r.depth).max();
            assert!(deepest > Some(40), "{deepest:?}");
            let (path, _) = ide.profile_frame_location(id, main.frame).unwrap();
            assert_eq!(path, f.root.join(source));
        }
    }
    ide.cancel_task(run);
}

#[test]
#[ignore = "needs a JDK; run with --ignored"]
fn an_unbuilt_java_class_is_refused_and_a_cancelled_recording_leaves_nothing() {
    if !have_jdk() {
        return;
    }
    let (_f, mut ide) = open_project(
        &[("Hot.java", HOT_JAVA)],
        "java",
        "Hot.java",
        &["100", "wait"],
    );
    let mut config = ide.run_configuration("busy").unwrap().config.clone();
    config.id = "class".into();
    config.target = Some("shop.Main".into());
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let why = ide.profile_run_configuration("class").unwrap_err();
    assert!(why.contains("has not been built"), "{why}");

    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    std::thread::sleep(Duration::from_millis(1500));
    ide.cancel_profile(id).unwrap();
    assert_eq!(state(&ide, id), ProfileState::Cancelled);
    assert!(!folder.exists());
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
}

// ---- dotnet-trace (032) ----------------------------------------------------------

const HOT_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
</Project>
"#;

/// `Hot.Busy.Spin` takes nearly all the time.
const HOT_CS: &str = "namespace Hot;

static class Busy {
    static long Spin(int n) {
        long x = 0;
        for (int i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
        return x;
    }
    static void Main(string[] args) {
        var end = System.DateTime.UtcNow.AddMilliseconds(int.Parse(args[0]));
        long total = 0;
        while (System.DateTime.UtcNow < end) { total += Spin(200000); }
        if (args.Length > 1) { System.Threading.Thread.Sleep(600000); }
        System.Console.WriteLine(\"done \" + (total > 0));
    }
}
";

fn have_dotnet_trace() -> bool {
    let ok = ["dotnet", "dotnet-trace"].iter().all(|tool| {
        std::process::Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none(),
            "`dotnet` and `dotnet-trace` are needed here"
        );
        eprintln!("the .NET SDK or dotnet-trace is not available; skipped");
    }
    ok
}

/// The .NET project, built (the profiler never builds).
fn open_dotnet(args: &[&str]) -> (Fixture, Ide) {
    let (f, ide) = open_project(
        &[("Hot.csproj", HOT_CSPROJ), ("Program.cs", HOT_CS)],
        "csharp",
        "",
        args,
    );
    let out = std::process::Command::new("dotnet")
        .args(["build", "--nologo", "-v", "q"])
        .current_dir(&f.root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "dotnet build: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    (f, ide)
}

#[test]
#[ignore = "needs the .NET SDK and dotnet-trace; run with --ignored"]
fn a_dotnet_program_is_traced_and_its_hot_method_opens_through_its_pdb() {
    if !have_dotnet_trace() {
        return;
    }
    let (f, mut ide) = open_dotnet(&["2000"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    wait(&mut ide, "the profile", 180, |ide| {
        state(ide, id).is_finished()
    });
    assert_eq!(
        state(&ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "dotnet-trace");
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(usize::MAX);
    let spin = top
        .iter()
        .find(|h| {
            profile
                .frame(h.frame)
                .name
                .starts_with("Hot!Hot.Busy.Spin(")
        })
        .unwrap_or_else(|| panic!("Spin is not hot: {top:?}"));
    let names: Vec<_> = top
        .iter()
        .map(|h| (&profile.frame(h.frame).name, h.self_weight, h.total_weight))
        .collect();
    // dotnet-trace puts the time itself under pseudo-frames (`CPU_TIME`,
    // `UNMANAGED_CODE_TIME`, `BLOCKED_TIME`), so Spin's own time is its
    // total, not its self time.
    assert!(
        spin.total_weight * 2 > profile.total(),
        "{} {names:?}",
        profile.total()
    );
    // Located through the PDB: Program.cs, at Spin's first line.
    let (path, line) = ide.profile_frame_location(id, spin.frame).unwrap();
    assert_eq!(path, f.root.join("Program.cs"));
    assert!(matches!(line, Some(4..=6)), "{line:?}");
    // The runtime's frames have no file in the project.
    if let Some(runtime) =
        (0..profile.frames.len() as u32).find(|&i| profile.frame(i).name.starts_with("System."))
    {
        assert!(ide.profile_frame_location(id, runtime).is_err());
    }
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

#[test]
#[ignore = "needs the .NET SDK and dotnet-trace; run with --ignored"]
fn a_cancelled_dotnet_trace_leaves_nothing() {
    if !have_dotnet_trace() {
        return;
    }
    let (_f, mut ide) = open_dotnet(&["100", "wait"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    std::thread::sleep(Duration::from_millis(1500));
    ide.cancel_profile(id).unwrap();
    assert_eq!(state(&ide, id), ProfileState::Cancelled);
    // Windows deletes no file a program has open: there it goes with the run.
    assert!(cfg!(windows) || !folder.exists());
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
    wait(&mut ide, "the capture to go", 10, |_| !folder.exists());
}

// ---- py-spy (033) ----------------------------------------------------------------

const PYPROJECT: &str = "[project]\nname = \"busy\"\nversion = \"0.1.0\"\n";

/// `spin` takes nearly all the time.
const HOT_PY: &str = "import sys, time

def spin(n):
    x = 0
    for i in range(n):
        x = (x * 31 + i) % 1000003
    return x

def main():
    end = time.time() + float(sys.argv[1]) / 1000
    total = 0
    while time.time() < end:
        total += spin(20000)
    if len(sys.argv) > 2:
        time.sleep(600)
    print('done', total > 0)

main()
";

fn have_py_spy() -> bool {
    let ok = std::process::Command::new("py-spy")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none(),
            "`py-spy` is needed here"
        );
        eprintln!("`py-spy` not available; skipped");
    }
    ok
}

#[test]
#[ignore = "needs py-spy; run with --ignored"]
fn a_python_script_is_sampled_by_py_spy_and_its_hot_function_opens_at_its_line() {
    if !have_py_spy() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("pyproject.toml", PYPROJECT), ("hot.py", HOT_PY)],
        "python",
        "hot.py",
        &["1500"],
    );
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    wait(&mut ide, "the profile", 120, |ide| {
        state(ide, id).is_finished()
    });
    assert_eq!(
        state(&ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "py-spy");
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(usize::MAX);
    // py-spy names a frame per line; the lines of `spin` together hold
    // most of the samples.
    let spin: Vec<_> = top
        .iter()
        .filter(|h| profile.frame(h.frame).name == "spin")
        .collect();
    let spin_self: u64 = spin.iter().map(|h| h.self_weight).sum();
    assert!(spin_self * 2 > profile.total(), "{top:?}");
    let (path, line) = ide.profile_frame_location(id, spin[0].frame).unwrap();
    assert_eq!(path, f.root.join("hot.py"));
    assert!(matches!(line, Some(3..=7)), "{line:?}");
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

#[test]
#[ignore = "needs py-spy; run with --ignored"]
fn a_cancelled_py_spy_profile_leaves_nothing() {
    if !have_py_spy() {
        return;
    }
    let (_f, mut ide) = open_project(
        &[("pyproject.toml", PYPROJECT), ("hot.py", HOT_PY)],
        "python",
        "hot.py",
        &["100", "wait"],
    );
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    std::thread::sleep(Duration::from_millis(1000));
    ide.cancel_profile(id).unwrap();
    assert_eq!(state(&ide, id), ProfileState::Cancelled);
    assert!(!folder.exists());
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
}

// ---- TypeScript through Node's type stripping (033) ------------------------------

/// Runs for much longer than Node takes to load TypeScript: more than a
/// second on a busy Windows runner, which is in the profile too.
const HOT_TS: &str = "function spin(n: number): number {
  let x: number = 0;
  for (let i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
  return x;
}
const end: number = Date.now() + 4000;
let total: number = 0;
while (Date.now() < end) { total += spin(200000); }
console.log('done', total > 0);
";

#[test]
#[ignore = "needs Node.js 22.6 or later; run with --ignored"]
fn a_typescript_file_is_profiled_without_compiling_and_opens_at_its_line() {
    if !have_node() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("package.json", PACKAGE), ("main.ts", HOT_TS)],
        // A package's project is a JavaScript one, TypeScript files included.
        "javascript",
        "main.ts",
        &[],
    );
    let id = ide.profile_run_configuration("busy").unwrap();
    wait(&mut ide, "the profile", 60, |ide| {
        state(ide, id).is_finished()
    });
    assert_eq!(
        state(&ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(usize::MAX);
    let spin = top
        .iter()
        .find(|h| profile.frame(h.frame).name == "spin")
        .unwrap_or_else(|| panic!("spin is not hot: {top:?}"));
    assert!(spin.self_weight * 2 > profile.total(), "{top:?}");
    let (path, line) = ide.profile_frame_location(id, spin.frame).unwrap();
    assert_eq!(path, f.root.join("main.ts"));
    assert_eq!(line, Some(1));
}

// ---- Linux perf for Rust and C (033) ---------------------------------------------

/// Linux `perf` is installed and the kernel allows unprivileged sampling
/// (`kernel.perf_event_paranoid` at most 2); missing either fails under
/// `PROFILING_REAL_REQUIRED`. Then a capability probe records a minimal
/// software event (`cpu-clock`): some kernels (hosted runners among them)
/// refuse every perf event even so. That environment is reported as
/// unavailable with perf's own reason, on stderr and appended to the file
/// named by `SORITE_UNAVAILABLE_REPORT`, and the slice stops; with
/// `PERF_CAPABLE_REQUIRED` (a runner known to be capable) it fails instead.
/// When the probe records, the slice must pass.
fn have_perf() -> bool {
    let permitted = std::fs::read_to_string("/proc/sys/kernel/perf_event_paranoid")
        .ok()
        .and_then(|t| t.trim().parse::<i32>().ok())
        .is_some_and(|l| l <= 2);
    let ok = cfg!(target_os = "linux")
        && permitted
        && std::process::Command::new("perf")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none(),
            "`perf` with kernel.perf_event_paranoid <= 2 is needed here"
        );
        eprintln!("`perf` not usable here; skipped");
        return false;
    }
    match perf_probe() {
        Ok(()) => true,
        Err(reason) => {
            assert!(
                std::env::var_os("PERF_CAPABLE_REQUIRED").is_none(),
                "this runner must be able to record perf events: {reason}"
            );
            let line = format!("perf: environment unavailable: {reason}");
            eprintln!("{line}");
            if let Some(report) = std::env::var_os("SORITE_UNAVAILABLE_REPORT") {
                use std::io::Write;
                let mut file = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(report)
                    .expect("the unavailable report can be written");
                writeln!(file, "{line}").expect("the unavailable report can be written");
            }
            false
        }
    }
}

/// Record the smallest software event Sorite's plan uses: `Err` with
/// perf's last line when the kernel refuses.
fn perf_probe() -> Result<(), String> {
    // Two steps, so the reason is exact: a minimal software event, then
    // exactly what the provider's plan records (event, frequency and
    // call-graph mode), each of a short `sleep`.
    let dir = tempfile::tempdir().expect("a temporary folder");
    let minimal = dir.path().join("minimal.data");
    let mut args: Vec<String> = ["record", "--quiet", "--event", "cpu-clock", "--output"]
        .map(str::to_owned)
        .to_vec();
    args.push(minimal.display().to_string());
    perf_record(&args, &minimal, "a minimal software event (cpu-clock)")?;
    let plan = ide_languages::profiling::perf_plan(
        std::path::Path::new("sleep"),
        &["0.05".to_owned()],
        dir.path(),
    )?;
    let shown = plan.args[..plan.args.len().saturating_sub(5)].join(" ");
    perf_record(
        &plan.args[..plan.args.len() - 3],
        &plan.capture,
        &format!("the provider's recording (`perf {shown}`); a minimal software event works"),
    )
}

/// `perf <args> -- sleep 0.05` must leave a non-empty `capture`.
fn perf_record(args: &[String], capture: &std::path::Path, what: &str) -> Result<(), String> {
    let out = std::process::Command::new("perf")
        .args(args)
        .args(["--", "sleep", "0.05"])
        .output()
        .map_err(|e| format!("perf could not start: {e}"))?;
    if out.status.success() && fs::metadata(capture).is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let reason = stderr
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("no output");
    Err(format!(
        "the kernel refused {what} ({}): {reason}",
        out.status
    ))
}

const HOT_CARGO: &str =
    "[package]\nname = \"hot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n";

/// `hot::spin` takes nearly all the time.
const HOT_RS: &str = "use std::time::{Duration, Instant};

#[inline(never)]
fn spin(n: u64) -> u64 {
    let mut x = 0u64;
    for i in 0..n {
        x = (x.wrapping_mul(31) + i) % 1_000_003;
    }
    std::hint::black_box(x)
}

fn main() {
    let ms: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1000);
    let end = Instant::now() + Duration::from_millis(ms);
    let mut total = 0u64;
    while Instant::now() < end {
        total = total.wrapping_add(spin(200_000));
    }
    if std::env::args().nth(2).is_some() {
        std::thread::sleep(Duration::from_secs(600));
    }
    println!(\"done {}\", total > 0);
}
";

/// `spin` takes nearly all the time.
const HOT_C: &str = "#include <stdio.h>
#include <stdlib.h>
#include <time.h>

__attribute__((noinline)) static unsigned long spin(unsigned long n) {
    volatile unsigned long x = 0;
    for (unsigned long i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
    return x;
}

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

int main(int argc, char **argv) {
    double end = now() + atof(argv[1]) / 1000;
    unsigned long total = 0;
    while (now() < end) { total += spin(200000); }
    printf(\"done %d\\n\", total > 0);
    return 0;
}
";

const HOT_CMAKE: &str =
    "cmake_minimum_required(VERSION 3.16)\nproject(hot C)\nadd_executable(hot hot.c)\n";

fn build(root: &std::path::Path, program: &str, args: &[&str]) {
    // The project's own target folder, whatever the test run uses.
    let out = std::process::Command::new(program)
        .args(args)
        .current_dir(root)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Profile `busy`, and check `name` holds most samples and opens in
/// `file` within `lines`.
fn check_native(
    ide: &mut Ide,
    f: &Fixture,
    name: &str,
    file: &str,
    lines: std::ops::RangeInclusive<u32>,
) {
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(ide, id);
    wait(ide, "the profile", 180, |ide| state(ide, id).is_finished());
    assert_eq!(
        state(ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "perf");
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(usize::MAX);
    let hot: Vec<_> = top
        .iter()
        .filter(|h| profile.frame(h.frame).name == name)
        .collect();
    assert!(!hot.is_empty(), "{name} is not in {top:?}");
    // Several lines of the function are separate frames; its own samples
    // (the deepest frame of its name in each stack) dominate.
    let total: u64 = hot.iter().map(|h| h.total_weight).max().unwrap();
    assert!(total * 2 > profile.total(), "{top:?}");
    let busiest = hot.iter().max_by_key(|h| h.self_weight).unwrap();
    let (path, line) = ide.profile_frame_location(id, busiest.frame).unwrap();
    assert_eq!(path, f.root.join(file));
    assert!(line.is_some_and(|l| lines.contains(&l)), "{line:?}");
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

#[test]
#[ignore = "needs Linux perf and Cargo; run with --ignored"]
fn a_rust_binary_is_sampled_by_perf_and_its_hot_function_opens_at_its_line() {
    if !have_perf() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("Cargo.toml", HOT_CARGO), ("src/main.rs", HOT_RS)],
        "rust",
        "hot",
        &["1000"],
    );
    let why = ide.profile_run_configuration("busy").unwrap_err();
    assert!(why.contains("has not been built"), "{why}");
    build(&f.root, env!("CARGO"), &["build", "--quiet", "--offline"]);
    check_native(&mut ide, &f, "hot::spin", "src/main.rs", 4..=9);
}

#[test]
#[ignore = "needs Linux perf, CMake and a C compiler; run with --ignored"]
fn a_c_program_is_sampled_by_perf_and_its_hot_function_opens_at_its_line() {
    if !have_perf() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("CMakeLists.txt", HOT_CMAKE), ("hot.c", HOT_C)],
        "c",
        "hot",
        &["1000"],
    );
    build(
        &f.root,
        "cmake",
        &["-S", ".", "-B", "build", "-DCMAKE_BUILD_TYPE=Debug"],
    );
    build(&f.root, "cmake", &["--build", "build"]);
    check_native(&mut ide, &f, "spin", "hot.c", 5..=8);
}

#[test]
#[ignore = "needs Linux perf and Cargo; run with --ignored"]
fn a_cancelled_perf_recording_leaves_nothing() {
    if !have_perf() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("Cargo.toml", HOT_CARGO), ("src/main.rs", HOT_RS)],
        "rust",
        "hot",
        &["100", "wait"],
    );
    build(&f.root, env!("CARGO"), &["build", "--quiet", "--offline"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    std::thread::sleep(Duration::from_millis(1000));
    ide.cancel_profile(id).unwrap();
    assert_eq!(state(&ide, id), ProfileState::Cancelled);
    assert!(!folder.exists());
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
}

// ---- allocation profiles (P4-025) ------------------------------------------

/// Make `busy` record allocations instead of CPU time.
fn measure_allocations(ide: &mut Ide) {
    let mut config = ide.run_configuration("busy").unwrap().config.clone();
    config.profile_kind = ProfileMeasure::Allocations;
    ide.save_run_configuration(config, Scope::Private, Some("busy"))
        .unwrap();
}

/// Profile `busy` to the end and return the ready profile.
fn allocation_profile(ide: &mut Ide, seconds: u64) -> (ProfileId, PathBuf) {
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(ide, id);
    wait(ide, "the allocation profile", seconds, |ide| {
        state(ide, id).is_finished()
    });
    let entry = ide.performance_profiles().pop().unwrap();
    let output = match entry.source {
        ProfileSource::Run { run, .. } => {
            ide.task_output(run, ide_languages::provider::OutputStream::Stderr)
        }
        ProfileSource::Attached { .. }
        | ProfileSource::Imported { .. }
        | ProfileSource::Kept { .. } => None,
    };
    assert_eq!(
        state(ide, id),
        ProfileState::Ready,
        "{:?}\n{output:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(
        entry.kind,
        Some(ide_languages::profiling::ProfileKind::Allocations)
    );
    assert_eq!(entry.summary.unwrap().unit, ide_profiling::Unit::Bytes);
    (id, folder)
}

/// The bytes of frames named `name` (the most any one has in total).
fn bytes_of(profile: &ide_profiling::Profile, name: &str) -> u64 {
    profile
        .hotspots(usize::MAX)
        .iter()
        .filter(|h| profile.frame(h.frame).name == name)
        .map(|h| h.total_weight)
        .max()
        .unwrap_or_else(|| panic!("{name} allocated nothing: {:?}", profile.hotspots(20)))
}

/// `makeBuffers` keeps 200 arrays of 10,000 numbers (about 16 MB on the
/// V8 heap); `small` keeps a little. Node's heap profile holds what is
/// still live when the program exits, so they are kept globally.
const ALLOC_JS: &str = "globalThis.keep = [];
function makeBuffers() {
  for (let i = 0; i < 200; i++) { keep.push(new Array(10000).fill(i)); }
}
function small() { for (let i = 0; i < 100; i++) { keep.push({ i }); } }
makeBuffers();
small();
console.log(keep.length);
";

#[test]
#[ignore = "needs Node.js; run with --ignored"]
fn a_node_heap_profile_finds_the_known_allocations_at_their_line() {
    if !have_node() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("package.json", PACKAGE), ("alloc.js", ALLOC_JS)],
        "javascript",
        "alloc.js",
        &[],
    );
    measure_allocations(&mut ide);
    let (id, folder) = allocation_profile(&mut ide, 60);
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "Node --heap-prof");
    let profile = ide.performance_profile(id).unwrap();
    let make = bytes_of(&profile, "makeBuffers");
    assert!(make >= 10_000_000, "{make}");
    assert!(make * 2 > profile.total(), "{:?}", profile.hotspots(10));
    let frame = profile
        .hotspots(usize::MAX)
        .into_iter()
        .find(|h| profile.frame(h.frame).name == "makeBuffers")
        .unwrap()
        .frame;
    let (path, line) = ide.profile_frame_location(id, frame).unwrap();
    assert_eq!(path, f.root.join("alloc.js"));
    assert_eq!(line, Some(2));
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

/// `allocateBuffers` allocates about 20 GB in 1 KiB arrays, for some
/// seconds: the recorder takes its samples early in each short window, so
/// of 1 GB, allocated in less than one, it saw between 64 and 737 MB. Two threads
/// take turns on one lock.
const ALLOC_JAVA: &str = "import java.util.*;
public class Alloc {
    static final Object lock = new Object();
    static List<byte[]> keep = new ArrayList<>();
    static void allocateBuffers() {
        for (int i = 0; i < 20_000_000; i++) { keep.add(new byte[1024]); if (keep.size() > 2000) keep.clear(); }
    }
    static void contend() throws Exception {
        Thread t = new Thread(() -> { for (int i = 0; i < 100; i++) synchronized (lock) { try { Thread.sleep(2); } catch (Exception e) {} } }, \"worker\");
        t.start();
        for (int i = 0; i < 100; i++) synchronized (lock) { Thread.sleep(1); }
        t.join();
    }
    public static void main(String[] a) throws Exception {
        allocateBuffers();
        contend();
        System.out.println(keep.size());
    }
}
";

#[test]
#[ignore = "needs a JDK; run with --ignored"]
fn flight_recorder_allocations_name_the_allocating_method_and_keep_gc_pauses() {
    if !have_jdk() {
        return;
    }
    let (f, mut ide) = open_project(&[("Alloc.java", ALLOC_JAVA)], "java", "Alloc.java", &[]);
    measure_allocations(&mut ide);
    let (id, folder) = allocation_profile(&mut ide, 120);
    let profile = ide.performance_profile(id).unwrap();
    let buffers = bytes_of(&profile, "Alloc.allocateBuffers");
    assert!(buffers * 2 > profile.total(), "{:?}", profile.hotspots(10));
    // The allocated class is the innermost frame.
    assert!(bytes_of(&profile, "new byte[]") * 2 > profile.total());
    let frame = profile
        .hotspots(usize::MAX)
        .into_iter()
        .find(|h| profile.frame(h.frame).name == "Alloc.allocateBuffers")
        .unwrap()
        .frame;
    let (path, line) = ide.profile_frame_location(id, frame).unwrap();
    assert_eq!(path, f.root.join("Alloc.java"));
    assert_eq!(line, Some(6));
    assert!(profile.threads.iter().any(|t| t.name == "main"));
    // Gigabytes of short-lived arrays makes the collector run.
    assert!(
        profile
            .timeline
            .iter()
            .any(|e| e.kind == ide_profiling::EventKind::GcPause),
        "no GC pauses: {:?}",
        profile.timeline
    );
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

fn have_valgrind() -> bool {
    let ok = cfg!(target_os = "linux")
        && ["valgrind", "cc"].iter().all(|tool| {
            std::process::Command::new(tool)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        });
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none() || !cfg!(target_os = "linux"),
            "`valgrind` and `cc` are needed here"
        );
        eprintln!("Valgrind or a C compiler is not available; skipped");
    }
    ok
}

/// `make_buffers` keeps 100 blocks of 100,000 bytes; `small` 10 of 1,000.
const ALLOC_C: &str = "#include <stdlib.h>
#include <string.h>
static char *keep[110];
static void make_buffers(void) {
    for (int i = 0; i < 100; i++) { keep[i] = malloc(100000); memset(keep[i], 1, 100000); }
}
static void small(void) { for (int i = 0; i < 10; i++) { keep[100 + i] = malloc(1000); } }
int main(void) { make_buffers(); small(); return keep[3][5] - 1; }
";

#[test]
#[ignore = "needs Valgrind and a C compiler on Linux; run with --ignored"]
fn massif_finds_the_known_native_allocations_at_their_line() {
    if !have_valgrind() {
        return;
    }
    let (f, mut ide) = open_project(
        &[("CMakeLists.txt", HOT_CMAKE), ("alloc.c", ALLOC_C)],
        "c",
        "build/alloc",
        &[],
    );
    fs::create_dir_all(f.root.join("build")).unwrap();
    build(
        &f.root,
        "cc",
        &["-g", "-O0", "alloc.c", "-o", "build/alloc"],
    );
    measure_allocations(&mut ide);
    let (id, folder) = allocation_profile(&mut ide, 180);
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "Valgrind Massif");
    let profile = ide.performance_profile(id).unwrap();
    // Massif's peak or largest tree: all of make_buffers' blocks are
    // live in it.
    assert_eq!(bytes_of(&profile, "make_buffers"), 10_000_000);
    let frame = profile
        .hotspots(usize::MAX)
        .into_iter()
        .find(|h| profile.frame(h.frame).name == "make_buffers")
        .unwrap()
        .frame;
    let (path, line) = ide.profile_frame_location(id, frame).unwrap();
    assert_eq!(path, f.root.join("alloc.c"));
    assert_eq!(line, Some(5));
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

/// A Python with memray: `SORITE_MEMRAY_PYTHON`.
#[cfg(unix)]
fn memray_python() -> Option<PathBuf> {
    let python = std::env::var_os("SORITE_MEMRAY_PYTHON").map(PathBuf::from);
    let ok = python.as_ref().is_some_and(|p| {
        std::process::Command::new(p)
            .args(["-m", "memray", "--version"])
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none() || cfg!(windows),
            "SORITE_MEMRAY_PYTHON (a Python with memray) is needed here"
        );
        eprintln!("no Python with memray (SORITE_MEMRAY_PYTHON); skipped");
        return None;
    }
    python
}

/// `make_buffers` keeps 100 buffers of 100,000 bytes.
#[cfg(unix)]
const ALLOC_PY: &str = "keep = []
def make_buffers():
    for _ in range(100):
        keep.append(bytearray(100_000))
def main():
    make_buffers()
    print(len(keep))
main()
";

#[test]
#[ignore = "needs a Python with memray (SORITE_MEMRAY_PYTHON); run with --ignored"]
#[cfg(unix)]
fn memray_finds_the_known_python_allocations_at_their_line() {
    let Some(python) = memray_python() else {
        return;
    };
    let site = std::process::Command::new(&python)
        .args([
            "-c",
            "import memray, os; print(os.path.dirname(os.path.dirname(memray.__file__)))",
        ])
        .output()
        .unwrap();
    let site = String::from_utf8(site.stdout).unwrap().trim().to_owned();
    let (f, mut ide) = open_project(
        &[("pyproject.toml", PYPROJECT), ("alloc.py", ALLOC_PY)],
        "python",
        "alloc.py",
        &[],
    );
    // The project's own environment, seeing memray's packages through a
    // path file (a venv's interpreter is a link to the base one, so a
    // linked venv would not be found as one).
    build(
        &f.root,
        &python.display().to_string(),
        &["-m", "venv", ".venv"],
    );
    let lib = f.root.join(".venv/lib");
    let version = fs::read_dir(&lib).unwrap().next().unwrap().unwrap().path();
    fs::write(
        version.join("site-packages/memray-site.pth"),
        format!("{site}\n"),
    )
    .unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "project discovery", 60, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    measure_allocations(&mut ide);
    let (id, folder) = allocation_profile(&mut ide, 120);
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "memray");
    let profile = ide.performance_profile(id).unwrap();
    let make = bytes_of(&profile, "make_buffers");
    assert!(make >= 10_000_000, "{make}");
    assert!(make * 2 > profile.total(), "{:?}", profile.hotspots(10));
    let frame = profile
        .hotspots(usize::MAX)
        .into_iter()
        .filter(|h| profile.frame(h.frame).name == "make_buffers")
        .max_by_key(|h| h.total_weight)
        .unwrap()
        .frame;
    let (path, line) = ide.profile_frame_location(id, frame).unwrap();
    assert_eq!(path, f.root.join("alloc.py"));
    assert_eq!(line, Some(4));
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}
