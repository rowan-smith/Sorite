//! Profiling a program under the ecosystem's profiler (Phase 3 031,
//! contract 3.8), the [`crate::provider::ProviderRole::Profiling`] role.
//!
//! The provider describes; the host runs. Given what a run configuration
//! of kind `profile` names, the provider returns the command that starts
//! the program under its ecosystem's own profiler, writing a capture in
//! an established format into the host's private folder. The host runs it
//! as a supervised task (trust, output, cancellation), finds the capture,
//! and reads it with its shared readers, so no language knowledge enters
//! the host and no capture leaves the machine.
//!
//! Contract 3.9 (Phase 3 032) added captures that need the ecosystem's
//! own tool to become readable ([`ProfilePlan::convert`], such as Java
//! Flight Recorder's `jfr print --json`) and source locations for frames
//! that carry none ([`crate::provider::LanguageProvider::locate_profile_frames`],
//! such as .NET frames resolved through portable PDBs).
//!
//! Contract 3.23 (P4-025) added what a profile measures
//! ([`ProfileRequest::kind`]: CPU or allocations), Massif captures
//! ([`CaptureFormat::Massif`], [`massif_plan`]) and conversions that write
//! a file instead of standard output ([`ProfileConversion::output`]).

use std::path::PathBuf;

/// What to profile, as the host resolved it from a run configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRequest {
    /// The configuration's target or program (a script, a binary, a main
    /// class), as written; `None` when it names none.
    pub target: Option<String>,
    pub args: Vec<String>,
    /// The folder the program runs in, absolute.
    pub cwd: PathBuf,
    /// The host's empty, private folder for this capture, absolute.
    pub folder: PathBuf,
    /// What to measure (contract 3.23). A provider whose ecosystem cannot
    /// record it refuses with the reason.
    pub kind: ProfileKind,
}

/// What a profile measures (contract 3.23, P4-025).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ProfileKind {
    /// Where CPU time goes (samples or time).
    #[default]
    Cpu,
    /// Where memory is allocated (bytes by allocation stack).
    Allocations,
}

impl ProfileKind {
    pub fn label(self) -> &'static str {
        match self {
            ProfileKind::Cpu => "CPU",
            ProfileKind::Allocations => "Allocations",
        }
    }
}

/// A capture format the host reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptureFormat {
    /// `frame;frame count` lines.
    Folded,
    /// Chrome / V8 `.cpuprofile` JSON.
    ChromeCpuProfile,
    /// speedscope JSON.
    Speedscope,
    /// Java Flight Recorder samples as `jfr print`, or `jfr print --json`,
    /// writes them (contract 3.9).
    JfrJson,
    /// Linux `perf` samples as `perf script -F comm,tid,ip,sym,srcline`
    /// prints them (contract 3.10).
    PerfScript,
    /// V8 sampling heap profile (Node `--heap-prof`, contract 3.23).
    V8HeapProfile,
    /// Valgrind Massif heap snapshots (contract 3.23).
    Massif,
}

/// Most environment variables a plan sets.
pub const MAX_PROFILE_ENV: usize = 16;
/// Most arguments a plan passes.
pub const MAX_PROFILE_ARGS: usize = 256;

/// How to start the program under a profiler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePlan {
    /// The profiler, as shown (`Node --cpu-prof`).
    pub profiler: String,
    pub program: String,
    /// At most [`MAX_PROFILE_ARGS`].
    pub args: Vec<String>,
    /// At most [`MAX_PROFILE_ENV`].
    pub env: Vec<(String, String)>,
    /// Where the capture appears: a file, or a folder whose newest file
    /// written after the start is the capture. Inside
    /// [`ProfileRequest::folder`].
    pub capture: PathBuf,
    pub format: CaptureFormat,
    /// Whether a capture is still written when the host stops the
    /// program early (some profilers write only on a normal exit).
    pub capture_on_stop: bool,
    /// What must be installed, shown when no capture appears.
    pub requires: String,
    /// A step that turns the capture into [`ProfilePlan::format`] when the
    /// profiler writes a format only its own tools read (contract 3.9).
    /// `None` when the capture is read as written.
    pub convert: Option<ProfileConversion>,
}

/// A conversion the host runs, supervised and bounded, after the capture
/// appears: the converted capture is what the program writes to standard
/// output. `{capture}` in an argument stands for the capture's path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileConversion {
    pub program: String,
    /// At most [`MAX_PROFILE_ARGS`].
    pub args: Vec<String>,
    /// What must be installed, shown when the conversion cannot start.
    pub requires: String,
    /// Where the conversion writes its result, when it writes a file
    /// rather than standard output (contract 3.23): inside
    /// [`ProfileRequest::folder`]. `None` reads standard output.
    pub output: Option<PathBuf>,
}

/// What to record of a program that runs already (contract 3.44).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachRequest {
    /// A process of a program Sorite started for the person.
    pub process: u32,
    pub kind: ProfileKind,
    /// The host's private folder for the capture.
    pub folder: PathBuf,
}

/// A short command of a profiler that attaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachCommand {
    pub program: String,
    /// At most [`MAX_PROFILE_ARGS`].
    pub args: Vec<String>,
}

/// How to record a running program (contract 3.44). Both commands end by
/// themselves; the recording is the program's own work, or that of a
/// service in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachPlan {
    /// The profiler, as shown.
    pub profiler: String,
    pub start: AttachCommand,
    /// What `start` prints once the recording runs. Some tools report a
    /// refusal with a successful exit.
    pub started: String,
    /// Ends the recording and writes [`AttachPlan::capture`]. It must leave
    /// the program running.
    pub stop: AttachCommand,
    /// Inside [`AttachRequest::folder`]. A program that ends while it is
    /// recorded may write it too.
    pub capture: PathBuf,
    pub format: CaptureFormat,
    /// What must be installed, shown when a command cannot start.
    pub requires: String,
    pub convert: Option<ProfileConversion>,
}

/// The placeholder in [`ProfileConversion::args`] for the capture's path.
pub const CAPTURE_PLACEHOLDER: &str = "{capture}";

/// Most frames the host asks a provider to locate at once.
pub const MAX_LOCATED_FRAMES: usize = 4096;

/// A frame without a source location, as the capture names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameQuery {
    /// The frame's name as read (`assembly!Namespace.Type.Method(args)`,
    /// `package.Class.method`).
    pub name: String,
    /// The line the capture gives, if any.
    pub line: Option<u32>,
}

/// Where a frame's code is: an absolute path, and a 1-based line when
/// known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameSource {
    pub path: PathBuf,
    pub line: Option<u32>,
}

/// The capture `perf record` writes inside the host's folder.
pub const PERF_CAPTURE: &str = "perf.data";
/// Largest `perf.data` written (perf stops recording there).
pub const PERF_MAX_SIZE: &str = "256M";

/// How to profile a native program (Rust, C, C++) with Linux `perf`
/// (contract 3.10): sampled at 499 Hz with DWARF unwinding (stacks are
/// whole without frame pointers), then printed with source lines by
/// `perf script`. Shared by the native language providers; it only
/// describes the command and runs nothing.
///
/// Refused with the reason on other platforms, and when the kernel does
/// not let a program profile its own children
/// (`kernel.perf_event_paranoid` above 2): Sorite never changes that
/// setting or asks for more privilege.
pub fn perf_plan(
    program: &std::path::Path,
    args: &[String],
    folder: &std::path::Path,
) -> Result<ProfilePlan, String> {
    if !cfg!(target_os = "linux") {
        return Err(
            "native CPU profiling uses Linux perf; it is not available on this platform yet".into(),
        );
    }
    if let Some(level) = std::fs::read_to_string("/proc/sys/kernel/perf_event_paranoid")
        .ok()
        .and_then(|t| t.trim().parse::<i32>().ok())
        .filter(|&l| l > 2)
    {
        return Err(format!(
            "this system does not let programs profile what they start (kernel.perf_event_paranoid is {level}; perf needs 2 or lower). Sorite does not change it; an administrator can, with `sysctl kernel.perf_event_paranoid=2`"
        ));
    }
    let capture = folder.join(PERF_CAPTURE);
    let mut plan_args = vec![
        "record".to_owned(),
        // The kernel's CPU clock: a software event, available in virtual
        // machines that expose no hardware counters (where the default
        // `cycles` event leaves an empty recording).
        "--event".into(),
        "cpu-clock".into(),
        "--freq".into(),
        "499".into(),
        "--call-graph".into(),
        "dwarf,16384".into(),
        "--max-size".into(),
        PERF_MAX_SIZE.into(),
        "--output".into(),
        capture.display().to_string(),
        "--".into(),
        program.display().to_string(),
    ];
    plan_args.extend(args.iter().cloned());
    Ok(ProfilePlan {
        profiler: "perf".into(),
        program: "perf".into(),
        args: plan_args,
        env: Vec::new(),
        capture,
        format: CaptureFormat::PerfScript,
        capture_on_stop: false,
        requires: "Linux perf on the PATH (the linux-tools package for the running kernel)".into(),
        convert: Some(ProfileConversion {
            program: "perf".into(),
            args: vec![
                "script".into(),
                "--input".into(),
                CAPTURE_PLACEHOLDER.into(),
                "--fields".into(),
                "comm,tid,ip,sym,srcline".into(),
                "--full-source-path".into(),
            ],
            requires: "Linux perf on the PATH".into(),
            output: None,
        }),
    })
}

/// The capture Valgrind Massif writes inside the host's folder.
pub const MASSIF_CAPTURE: &str = "massif.out";

/// How to record the heap of a native program (Rust, C, C++) with
/// Valgrind Massif (contract 3.23, P4-025): the program runs under
/// Massif, which writes heap snapshots with allocation stacks when it
/// exits; the host reads the peak. Shared by the native language
/// providers; it only describes the command and runs nothing.
///
/// Massif runs the program many times slower. Refused on platforms other
/// than Linux, where Valgrind is not maintained.
pub fn massif_plan(
    program: &std::path::Path,
    args: &[String],
    folder: &std::path::Path,
) -> Result<ProfilePlan, String> {
    if !cfg!(target_os = "linux") {
        return Err(
            "native allocation profiles use Valgrind Massif, which Sorite supports on Linux only"
                .into(),
        );
    }
    let capture = folder.join(MASSIF_CAPTURE);
    let mut plan_args = vec![
        "--tool=massif".to_owned(),
        format!("--massif-out-file={}", capture.display()),
        // Sites under 0.1% of the heap are folded into one line.
        "--threshold=0.1".into(),
        // Every snapshot keeps its tree, so the largest one read is the
        // largest Massif took (by default only every tenth has one).
        "--detailed-freq=1".into(),
        "--".into(),
        program.display().to_string(),
    ];
    plan_args.extend(args.iter().cloned());
    Ok(ProfilePlan {
        profiler: "Valgrind Massif".into(),
        program: "valgrind".into(),
        args: plan_args,
        env: Vec::new(),
        capture,
        format: CaptureFormat::Massif,
        // Massif writes its file when the program ends, also when it is
        // stopped with a signal it can catch.
        capture_on_stop: false,
        requires: "Valgrind on the PATH (the valgrind package)".into(),
        convert: None,
    })
}
