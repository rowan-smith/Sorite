//! `PreviewHost`: one isolated preview host process (ADR 0044 section 5).
//!
//! The arrangement is hidden here. On every platform the preview runs in
//! a separate host process (`sorite-preview-host`) that owns the WebView;
//! the workbench never loads a browser engine. On X11 the host's window is
//! placed inside the workbench window; elsewhere it is a window of its own
//! beside the workbench (the accepted fallback).
//!
//! Life: started when a preview is first shown; ended when it closes or
//! has been hidden for [`Timing::HIDDEN`]; never kept warm. A host must
//! start, greet and show its first page within [`Timing::HELLO`] plus
//! [`Timing::READY`]; until then it cannot answer pings (its engine is
//! still being created on the thread that would answer). Once it has
//! shown a page, while shown, it is pinged every [`Timing::PING_EVERY`]
//! and is ended as hung if it does not answer within [`Timing::PONG`]. A host that exits unasked,
//! or breaks the channel's rules, is ended and reported; the view offers a
//! reload. Nothing runs while the preview is hidden except one timer
//! waiting for the hidden limit; nothing runs at all without a preview.

use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ide_preview_channel::{
    FromHost, Limits, Outbox, RateLimit, Sandbox, Timing, ToHost, Violation, accept_hello,
    read_line,
};
use ide_process::{
    EnvPolicy, ExitReport, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor,
};

/// The host program's name, beside the workbench's own executable.
pub(crate) const HOST_PROGRAM: &str = "sorite-preview-host";

/// Overrides where the host program is (tests use a fake host).
/// Display variables the host needs that the secrets filter drops.
const DISPLAY_ACCESS: &[&str] = &["XAUTHORITY"];

/// The [`DISPLAY_ACCESS`] variables that are set, to pass on explicitly.
fn display_access(
    get: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    DISPLAY_ACCESS
        .iter()
        .filter_map(|name| get(name).map(|v| ((*name).into(), v)))
        .collect()
}

pub(crate) const HOST_ENV: &str = "SORITE_PREVIEW_HOST";

/// What happened to a host, delivered to the view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HostEvent {
    Greeted(Sandbox),
    Message(FromHost),
    /// The host ended without being asked: why, in words.
    Ended(String),
}

/// The host's timers ([`Timing`]); tests shorten them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HostTiming {
    /// From start to the first page shown ([`FromHost::Ready`]).
    pub(crate) start: Duration,
    pub(crate) ping_every: Duration,
    pub(crate) pong: Duration,
    pub(crate) hidden: Duration,
}

impl Default for HostTiming {
    fn default() -> Self {
        Self {
            start: Timing::HELLO.saturating_add(Timing::READY),
            ping_every: Timing::PING_EVERY,
            pong: Timing::PONG,
            hidden: Timing::HIDDEN,
        }
    }
}

/// What the supervising thread shares with the workbench.
struct Shared {
    /// When the host was started.
    started: Instant,
    /// Whether it has shown a page: its engine exists and its event loop
    /// runs, so it can answer pings.
    serving: bool,
    outbox: Outbox,
    /// The workbench asked the host to end.
    ending: bool,
    /// The last ping sent and not yet answered.
    ping: Option<(u64, Instant)>,
    /// Whether the preview is shown (pings run only then).
    shown: bool,
    /// When the preview was hidden.
    hidden_since: Option<Instant>,
}

pub(crate) struct PreviewHost {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    events: Receiver<HostEvent>,
    handle: Arc<ProcessHandle>,
}

impl Shared {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            serving: false,
            outbox: Outbox::default(),
            ending: false,
            ping: None,
            shown: false,
            hidden_since: None,
        }
    }
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Where the host program is: the override, else beside this executable.
pub(crate) fn host_program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(HOST_ENV) {
        return Some(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok()?;
    let name = format!("{HOST_PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    let path = exe.with_file_name(name);
    path.exists().then_some(path)
}

impl PreviewHost {
    /// Start a host. Never blocks on it: the greeting arrives as an event.
    /// `wake` is called from a background thread whenever an event waits.
    pub(crate) fn start(
        supervisor: &Supervisor,
        program: &Path,
        args: &[String],
        timing: HostTiming,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let owner = Owner {
            workspace: PathBuf::new(),
            provider: "sorite.preview-host".into(),
            operation: 0,
        };
        let mut spec = ProcessSpec::new(program, ide_process::neutral_folder(), owner).args(args);
        // A window needs the display variables; secrets never reach it.
        spec.env_policy = EnvPolicy::InheritWithoutSecrets;
        // The X authority file's path is named like a secret and so is
        // dropped by that policy, but without it the host cannot open the
        // display on most desktops. It is a path to the user's own
        // display cookie, which the host needs to draw at all.
        spec.env
            .extend(display_access(|name| std::env::var_os(name)));
        spec.stdin = Input::Piped;
        spec.stdout = OutputMode::Piped;
        let waker = wake.clone();
        let mut handle = supervisor
            .spawn(spec, Some(waker))
            .map_err(|e| e.to_string())?;
        let stdin = handle.take_stdin().ok_or("the preview host has no input")?;
        let stdout = handle
            .take_stdout()
            .ok_or("the preview host has no output")?;
        let handle = Arc::new(handle);
        let shared = Arc::new((Mutex::new(Shared::new()), Condvar::new()));
        let (tx, events) = channel();
        {
            let (shared, handle, tx, wake) =
                (shared.clone(), handle.clone(), tx.clone(), wake.clone());
            std::thread::Builder::new()
                .name("preview-host-out".into())
                .spawn(move || read_host(stdout, &shared, &handle, &tx, &*wake))
                .map_err(|e| e.to_string())?;
        }
        {
            let (shared, handle) = (shared.clone(), handle.clone());
            std::thread::Builder::new()
                .name("preview-host-in".into())
                .spawn(move || supervise(stdin, &shared, &handle, &tx, &*wake, timing))
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            shared,
            events,
            handle,
        })
    }

    /// Queue a message. Never blocks; a waiting message of the same kind
    /// is replaced ([`Outbox`]).
    pub(crate) fn send(&self, message: ToHost) {
        if message.encode().is_err() {
            // The workbench's own mistake (an oversized page): never sent.
            return;
        }
        let (m, cv) = &*self.shared;
        let mut s = lock(m);
        if let ToHost::Visible { shown } = message {
            s.shown = shown;
            s.hidden_since = (!shown).then(Instant::now);
        }
        s.outbox.push(message);
        cv.notify_all();
    }

    /// Events since the last call.
    pub(crate) fn events(&self) -> Vec<HostEvent> {
        self.events.try_iter().collect()
    }

    /// End the host: its input closes (it quits), and it is killed after
    /// [`Timing::END`] if it has not. Does not wait.
    pub(crate) fn end(&self) {
        let (m, cv) = &*self.shared;
        lock(m).ending = true;
        cv.notify_all();
        self.handle.terminate(Timing::END);
    }
}

impl Drop for PreviewHost {
    fn drop(&mut self) {
        self.end();
    }
}

/// Read the host's messages: the greeting first, then only listed
/// messages, within the rate limit. Anything else ends the host.
fn read_host(
    stdout: std::process::ChildStdout,
    shared: &(Mutex<Shared>, Condvar),
    handle: &ProcessHandle,
    tx: &Sender<HostEvent>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let mut input = BufReader::new(stdout);
    let mut greeted = false;
    let mut limit = RateLimit::new(Instant::now());
    let ended = loop {
        let message = match read_line(&mut input, Limits::MAX_FROM_HOST_LINE) {
            Ok(Some(line)) => FromHost::decode(&line),
            Ok(None) => break None,
            Err(e) => Err(e),
        };
        let checked = message.and_then(|m| {
            limit.take(Instant::now())?;
            if greeted {
                Ok(HostEvent::Message(m))
            } else {
                greeted = true;
                accept_hello(&m).map(|s| HostEvent::Greeted(s.clone()))
            }
        });
        match checked {
            Ok(HostEvent::Message(FromHost::Pong { n })) => {
                let (m, _) = shared;
                let mut s = lock(m);
                if s.ping.is_some_and(|(sent, _)| sent == n) {
                    s.ping = None;
                }
            }
            Ok(event) => {
                if matches!(event, HostEvent::Message(FromHost::Ready { .. })) {
                    let (m, cv) = shared;
                    let mut s = lock(m);
                    if !s.serving {
                        s.serving = true;
                        log::info!(
                            "preview host showed its first page after {} ms",
                            s.started.elapsed().as_millis()
                        );
                        cv.notify_all();
                    }
                }
                if tx.send(event).is_err() {
                    return;
                }
                wake();
            }
            Err(violation) => break Some(violation),
        }
    };
    let (m, cv) = shared;
    let asked = lock(m).ending;
    if asked {
        return;
    }
    let why = match ended {
        Some(violation) => {
            handle.kill();
            broke(&violation)
        }
        None => {
            let report = handle.wait_timeout(Duration::from_secs(2));
            match report {
                Some(r) if r.success => "the preview host quit".to_owned(),
                Some(r) => missing_library(greeted, &r)
                    .unwrap_or_else(|| format!("the preview host crashed ({})", r.status)),
                None => "the preview host closed its channel".to_owned(),
            }
        }
    };
    lock(m).ending = true;
    cv.notify_all();
    let _ = tx.send(HostEvent::Ended(why));
    wake();
}

/// What to say when the system could not load the program: it lacks a
/// library, as RHEL 9 does, whose WebKitGTK has no 4.1 interface.
fn missing_library(greeted: bool, report: &ExitReport) -> Option<String> {
    if !cfg!(target_os = "linux") || greeted || report.code != Some(127) {
        return None;
    }
    let library = report.stderr_tail.iter().find_map(|line| {
        let rest = line.split_once("error while loading shared libraries: ")?.1;
        rest.split_once(':').map(|(name, _)| name)
    })?;
    Some(format!(
        "previews need WebKitGTK 4.1 and GTK 3, and this system has no {library}. \
         Everything else works without them"
    ))
}

fn broke(violation: &Violation) -> String {
    format!("the preview host broke the channel's rules: {violation}")
}

/// Write queued messages, ping while shown, and end the host when it
/// hangs or stays hidden too long. Waits on a condition variable: no work
/// while nothing is queued, except the timers that are due.
fn supervise(
    mut stdin: std::process::ChildStdin,
    shared: &(Mutex<Shared>, Condvar),
    handle: &ProcessHandle,
    tx: &Sender<HostEvent>,
    wake: &(dyn Fn() + Send + Sync),
    timing: HostTiming,
) {
    let (m, cv) = shared;
    let mut next_ping = Instant::now() + timing.ping_every;
    let mut pings = 0;
    loop {
        let mut s = lock(m);
        if s.ending {
            return;
        }
        let now = Instant::now();
        // Timers that are due.
        let hung = s
            .ping
            .is_some_and(|(_, at)| now.duration_since(at) > timing.pong);
        let start_by = s.started + timing.start;
        let never_started = !s.serving && s.shown && now > start_by;
        let hidden_too_long = s
            .hidden_since
            .is_some_and(|at| now.duration_since(at) > timing.hidden);
        if hung || hidden_too_long || never_started {
            s.ending = true;
            drop(s);
            if never_started {
                handle.kill();
                let _ = tx.send(HostEvent::Ended(format!(
                    "the preview host did not show a page within {} s",
                    timing.start.as_secs_f32()
                )));
            } else if hung {
                handle.kill();
                let _ = tx.send(HostEvent::Ended(
                    "the preview host stopped responding".into(),
                ));
            } else {
                handle.terminate(Timing::END);
                let _ = tx.send(HostEvent::Ended(HIDDEN_END.into()));
            }
            wake();
            return;
        }
        if s.shown && s.serving && s.ping.is_none() && now >= next_ping {
            pings += 1;
            s.ping = Some((pings, now));
            s.outbox.push(ToHost::Ping { n: pings });
            next_ping = now + timing.ping_every;
        }
        let Some(message) = s.outbox.pop() else {
            // Sleep until the next timer, or until woken.
            let until = [
                (s.shown && !s.serving).then_some(start_by),
                (s.shown && s.serving).then_some(if s.ping.is_some() {
                    now + timing.pong
                } else {
                    next_ping
                }),
                s.ping.map(|(_, at)| at + timing.pong),
                s.hidden_since.map(|at| at + timing.hidden),
            ]
            .into_iter()
            .flatten()
            .min();
            match until {
                Some(at) => drop(cv.wait_timeout(
                    s,
                    at.saturating_duration_since(now) + Duration::from_millis(1),
                )),
                None => drop(cv.wait(s)),
            }
            continue;
        };
        drop(s);
        let Ok(line) = message.encode() else { continue };
        if stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .is_err()
        {
            // The reader reports why the host is gone.
            return;
        }
    }
}

/// Why a host ended after being hidden: not a failure, the view starts a
/// new one when shown again.
pub(crate) const HIDDEN_END: &str = "hidden";

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression (NF-021 measurement run): `XAUTHORITY` looks like a
    /// secret to the environment filter, and without it the host could
    /// not open an X display that needs a cookie, so no preview showed.
    #[test]
    fn the_display_cookie_path_reaches_the_host_and_nothing_else_is_added() {
        let set = display_access(|name| {
            matches!(name, "XAUTHORITY" | "API_TOKEN").then(|| "/run/user/1/xauth".into())
        });
        assert_eq!(set, vec![("XAUTHORITY".into(), "/run/user/1/xauth".into())]);
        assert!(display_access(|_| None).is_empty());
    }

    /// RHEL 9 has no WebKitGTK 4.1 (P4H-019): the tab said "crashed".
    #[cfg(target_os = "linux")]
    #[test]
    fn a_host_whose_libraries_are_missing_says_which() {
        let supervisor = Supervisor::new();
        let ended = |script: &str| {
            let args = ["-c".to_owned(), script.to_owned()];
            let host = PreviewHost::start(
                &supervisor,
                Path::new("/bin/sh"),
                &args,
                HostTiming::default(),
                Arc::new(|| ()),
            )
            .unwrap();
            match host.events.recv_timeout(Duration::from_secs(20)).unwrap() {
                HostEvent::Ended(why) => why,
                _ => panic!("a host that never greeted"),
            }
        };
        let why = ended(
            "echo '/p/sorite-preview-host: error while loading shared libraries: \
             libwebkit2gtk-4.1.so.0: cannot open shared object file: No such file or directory' >&2; \
             exit 127",
        );
        assert!(why.contains("no libwebkit2gtk-4.1.so.0."), "{why}");
        assert!(ended("exit 127").contains("crashed (exit code 127)"));
    }
}
