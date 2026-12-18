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
    /// Java Flight Recorder execution samples as `jfr print --json`
    /// writes them (contract 3.9).
    JfrJson,
    /// Linux `perf` samples as `perf script -F comm,tid,ip,sym,srcline`
    /// prints them (contract 3.10).
    PerfScript,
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
        }),
    })
}
