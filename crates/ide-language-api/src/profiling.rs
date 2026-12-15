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
