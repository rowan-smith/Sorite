//! Process-wide launch counters and rate-limited launch diagnostics.
//!
//! Every [`crate::Supervisor`] in the process counts here, so one call
//! ([`launch_stats`]) tells how many programs the IDE started, how many
//! run now, the most that ran at once, how many could not start and how
//! many ended badly, in total and per provider (`git`, `toolchains`, a
//! language server id...). Diagnostics name the executable by file name
//! only: arguments can carry secrets and are never logged.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::lock;

/// Counts for one provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProviderCounts {
    pub launched: u64,
    pub failed_to_start: u64,
    /// Ended with a failure status or were killed (deadline, cancellation).
    pub failed: u64,
}

/// A snapshot of the counters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchStats {
    pub launched: u64,
    pub failed_to_start: u64,
    pub failed: u64,
    pub running: u64,
    pub peak_running: u64,
    pub by_provider: BTreeMap<String, ProviderCounts>,
}

static LAUNCHED: AtomicU64 = AtomicU64::new(0);
static FAILED_TO_START: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static PROVIDERS: Mutex<BTreeMap<String, ProviderCounts>> = Mutex::new(BTreeMap::new());

/// The counters now.
pub fn launch_stats() -> LaunchStats {
    LaunchStats {
        launched: LAUNCHED.load(Ordering::Relaxed),
        failed_to_start: FAILED_TO_START.load(Ordering::Relaxed),
        failed: FAILED.load(Ordering::Relaxed),
        running: RUNNING.load(Ordering::Relaxed),
        peak_running: PEAK.load(Ordering::Relaxed),
        by_provider: lock(&PROVIDERS).clone(),
    }
}

/// Bounded: provider names come from code and settings, but a runaway
/// set of names must not grow the map without end.
const MAX_PROVIDERS: usize = 256;

fn with_provider(provider: &str, f: impl FnOnce(&mut ProviderCounts)) {
    let mut map = lock(&PROVIDERS);
    if let Some(counts) = map.get_mut(provider) {
        f(counts);
    } else if map.len() < MAX_PROVIDERS {
        f(map.entry(provider.to_owned()).or_default());
    } else {
        f(map.entry("(other)".to_owned()).or_default());
    }
}

pub(crate) fn started(provider: &str, executable: &str) {
    LAUNCHED.fetch_add(1, Ordering::Relaxed);
    let now = RUNNING.fetch_add(1, Ordering::Relaxed) + 1;
    PEAK.fetch_max(now, Ordering::Relaxed);
    with_provider(provider, |c| c.launched += 1);
    log::debug!(target: "ide_process", "started exe={executable} owner={provider}");
}

pub(crate) fn could_not_start(provider: &str, executable: &str, error: &std::io::Error) {
    FAILED_TO_START.fetch_add(1, Ordering::Relaxed);
    with_provider(provider, |c| c.failed_to_start += 1);
    warn_limited(format_args!(
        "could not start exe={executable} owner={provider} kind={:?} os_error={}",
        error.kind(),
        error
            .raw_os_error()
            .map_or_else(|| "none".into(), |c| c.to_string()),
    ));
}

pub(crate) fn ended(
    provider: &str,
    operation: u64,
    executable: &str,
    elapsed: Duration,
    success: bool,
    status: &str,
    reason: crate::ExitReason,
) {
    RUNNING.fetch_sub(1, Ordering::Relaxed);
    if success {
        log::debug!(
            target: "ide_process",
            "ended exe={executable} owner={provider}/{operation} elapsed_ms={} status={status}",
            elapsed.as_millis()
        );
        return;
    }
    FAILED.fetch_add(1, Ordering::Relaxed);
    with_provider(provider, |c| c.failed += 1);
    // A caller's own stop is not a failure worth a warning.
    if reason == crate::ExitReason::Killed {
        log::debug!(
            target: "ide_process",
            "stopped exe={executable} owner={provider}/{operation} elapsed_ms={}",
            elapsed.as_millis()
        );
        return;
    }
    warn_limited(format_args!(
        "ended exe={executable} owner={provider}/{operation} elapsed_ms={} status={status} reason={reason:?}",
        elapsed.as_millis()
    ));
}

/// Warnings per window; the rest are counted and summarised.
const WARNINGS_PER_WINDOW: u32 = 20;
const WINDOW: Duration = Duration::from_secs(60);

struct Limiter {
    window_start: Option<Instant>,
    sent: u32,
    suppressed: u64,
}

static LIMITER: Mutex<Limiter> = Mutex::new(Limiter {
    window_start: None,
    sent: 0,
    suppressed: 0,
});

fn warn_limited(message: std::fmt::Arguments<'_>) {
    let now = Instant::now();
    let mut limiter = lock(&LIMITER);
    if limiter
        .window_start
        .is_none_or(|start| now.duration_since(start) >= WINDOW)
    {
        if limiter.suppressed > 0 {
            log::warn!(
                target: "ide_process",
                "{} more process diagnostics were not logged in the last minute",
                limiter.suppressed
            );
        }
        *limiter = Limiter {
            window_start: Some(now),
            sent: 0,
            suppressed: 0,
        };
    }
    if limiter.sent < WARNINGS_PER_WINDOW {
        limiter.sent += 1;
        log::warn!(target: "ide_process", "{message}");
    } else {
        limiter.suppressed += 1;
    }
}

/// The file name of a program, never its folder or arguments.
pub(crate) fn executable_name(program: &std::path::Path) -> String {
    program
        .file_name()
        .map_or_else(|| "?".into(), |n| n.to_string_lossy().into_owned())
}
