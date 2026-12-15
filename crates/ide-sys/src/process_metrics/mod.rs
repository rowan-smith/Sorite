//! Read-only CPU and memory of one process (register entry E-06).
//!
//! What the resource monitor needs on macOS and Windows, where no safe API
//! gives it. Every figure is read; nothing here changes, signals, stops or
//! reads the memory of a process.
//!
//! Each platform reports its own measures, named for what they are:
//!
//! | Measure | Platform | Meaning |
//! |---|---|---|
//! | [`Memory::resident_kib`] | macOS | Resident set: pages in memory, shared ones counted in every process that maps them |
//! | [`Memory::phys_footprint_kib`] | macOS | Physical footprint: the memory charged to the process (what Activity Monitor shows as "Memory") |
//! | [`Memory::working_set_kib`] | Windows | Working set: resident pages, shared ones included |
//! | [`Memory::private_commit_kib`] | Windows | Private commit: memory only this process can use, resident or paged out |
//!
//! None of them is Linux's proportional set size (PSS), and none sums over
//! processes without counting shared pages more than once (working set,
//! resident set) or mixing in memory that is not resident (private
//! commit); summing them is left to callers that say what the sum means.
//!
//! **Identity.** A process is named by its pid *and* its start time
//! ([`ProcessUsage::start`]). On macOS the start time is read before and
//! after the other figures; if it changed, the pid was reused in between
//! and the read reports [`Unavailable::Exited`]. On Windows the figures are
//! read through a handle ([`Process`]), which keeps the pid from being
//! reused while it is open; the caller confirms the pid still belongs to
//! the process it expects (for example through its job's process list)
//! after opening.
//!
//! **Bounds.** [`children`] lists at most the number asked for. No call
//! keeps state between calls except the macOS timebase, read once.

use std::fmt;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Memory of one process. Each measure is `None` where the platform does
/// not report it; never zero in its place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Memory {
    /// macOS resident set size.
    pub resident_kib: Option<u64>,
    /// macOS physical footprint.
    pub phys_footprint_kib: Option<u64>,
    /// Windows working set.
    pub working_set_kib: Option<u64>,
    /// Windows private commit (`PrivateUsage`).
    pub private_commit_kib: Option<u64>,
}

/// One reading of a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessUsage {
    pub pid: u32,
    /// The parent process (macOS); `None` where not reported.
    pub parent: Option<u32>,
    /// The short name (macOS); empty where not reported.
    pub name: String,
    /// When the process started, in the platform's own units (macOS:
    /// microseconds since 1970; Windows: 100-nanosecond intervals since
    /// 1601). Only compared with readings of the same platform.
    pub start: u64,
    /// User and kernel CPU time used so far, in nanoseconds.
    pub cpu_ns: Option<u64>,
    /// Threads (macOS).
    pub threads: Option<u32>,
    pub memory: Memory,
}

/// Why a process could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// No such process (it ended, or its pid was reused during the read).
    Exited,
    /// The system refused access (another user's process, a protected
    /// process).
    AccessDenied,
    /// This platform has no implementation here.
    Unsupported,
    /// Another failure, with the system's error code.
    Failed(i32),
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exited => f.write_str("the process has ended"),
            Self::AccessDenied => f.write_str("access denied"),
            Self::Unsupported => f.write_str("not supported on this platform"),
            Self::Failed(code) => write!(f, "system error {code}"),
        }
    }
}

impl std::error::Error for Unavailable {}

/// Read `pid` (macOS). Elsewhere [`Unavailable::Unsupported`]; on Windows
/// use [`Process::open`], which keeps the process identified while read.
pub fn read(pid: u32) -> Result<ProcessUsage, Unavailable> {
    #[cfg(target_os = "macos")]
    {
        macos::read(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        Err(Unavailable::Unsupported)
    }
}

/// The direct children of `pid`, at most `limit` (macOS); the flag says
/// whether more may exist. Elsewhere [`Unavailable::Unsupported`].
pub fn children(pid: u32, limit: usize) -> Result<(Vec<u32>, bool), Unavailable> {
    #[cfg(target_os = "macos")]
    {
        macos::children(pid, limit)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, limit);
        Err(Unavailable::Unsupported)
    }
}

/// An open, read-only reference to a process (Windows): the handle has
/// only the rights to query limited information and to see whether
/// the process has ended (`SYNCHRONIZE`, polled with a zero timeout), and is closed when this
/// is dropped. While it is open the process's pid cannot be reused.
#[derive(Debug)]
pub struct Process {
    #[cfg(windows)]
    inner: windows::Handle,
    #[cfg(not(windows))]
    _none: (),
}

impl Process {
    /// Open `pid` for reading (Windows). Elsewhere
    /// [`Unavailable::Unsupported`].
    pub fn open(pid: u32) -> Result<Self, Unavailable> {
        #[cfg(windows)]
        {
            windows::Handle::open(pid).map(|inner| Self { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            Err(Unavailable::Unsupported)
        }
    }

    /// This process (Windows); nothing is opened.
    pub fn current() -> Result<Self, Unavailable> {
        #[cfg(windows)]
        {
            Ok(Self {
                inner: windows::Handle::current(),
            })
        }
        #[cfg(not(windows))]
        {
            Err(Unavailable::Unsupported)
        }
    }

    /// Read the process. A process that has ended reports
    /// [`Unavailable::Exited`].
    pub fn read(&self) -> Result<ProcessUsage, Unavailable> {
        #[cfg(windows)]
        {
            self.inner.read()
        }
        #[cfg(not(windows))]
        {
            Err(Unavailable::Unsupported)
        }
    }
}

/// Kibibytes in `bytes`, rounded down.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn kib(bytes: u64) -> u64 {
    bytes / 1024
}
