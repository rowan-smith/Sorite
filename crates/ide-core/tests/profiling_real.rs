//! Phases 3 031 and 032: profiles taken with real profilers, Node's
//! built-in V8 sampler (`node --cpu-prof`), Java Flight Recorder
//! (`java -XX:StartFlightRecording`, converted with `jfr print`) and
//! `dotnet-trace` (frames located through the assembly's PDB), through a
//! run configuration of kind `profile`. Checks that the hot function is found and opens in the
//! workspace, that a stopped run says why it has no capture, and that a
//! cancelled one leaves nothing behind.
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
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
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
    assert!(!folder.exists());
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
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

const HOT_TS: &str = "function spin(n: number): number {
  let x: number = 0;
  for (let i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
  return x;
}
const end: number = Date.now() + 600;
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
