//! Interactive terminal sessions, UI-free.
//!
//! A [`Terminal`] runs a shell (or another program) in a platform
//! pseudo-terminal (`portable-pty`: Unix PTYs, Windows ConPTY) and feeds its
//! output to a terminal emulator (`vt100`) with a bounded scrollback. The UI
//! reads a [`ScreenSnapshot`], sends input with [`Terminal::write`] (bounded)
//! and keys encoded by [`key_bytes`], and reports size changes with
//! [`Terminal::resize`].
//!
//! Background threads read output, write input and wait for the exit; none
//! of them block the caller, and a waker is called when there is something
//! new to draw.
//!
//! The shell leads a new session, owned through
//! [`ide_process::session::SessionTree`]: closing (or dropping) a terminal
//! kills the shell's process group at once, and when the shell has exited,
//! for whatever reason, whatever is left of its session is removed (on
//! Linux every process of the session, including background and `nohup`
//! jobs; elsewhere see that module for the limits) before the shell is
//! reaped. Processes that start their own session escape, as daemons do.
//!
//! The caller decides whether a terminal may be opened (workspace trust);
//! this crate never opens one by itself.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ide_process::session::{Reaped, SessionTree};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

/// Bytes parsed under one hold of the parser lock: a frame never waits
/// longer than one slice takes (NF-R18).
const PARSE_SLICE: usize = 4 * 1024;

/// Limits of one terminal.
#[derive(Debug, Clone)]
pub struct TerminalLimits {
    /// Lines kept above the screen.
    pub scrollback: usize,
    /// Largest single input (a paste).
    pub max_input: usize,
    /// Inputs waiting to be written; more are refused until the program
    /// reads.
    pub input_queue: usize,
}

impl Default for TerminalLimits {
    fn default() -> Self {
        Self {
            scrollback: 5_000,
            max_input: 64 * 1024,
            input_queue: 64,
        }
    }
}

/// What to start.
#[derive(Debug, Clone)]
pub struct TerminalSpec {
    /// `None` starts the user's shell ([`default_shell`]).
    pub program: Option<PathBuf>,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Set on top of the inherited environment.
    pub env: Vec<(String, String)>,
    /// Inherit only what every program may have
    /// ([`ide_process::EnvPolicy::Minimal`]).
    pub clean: bool,
    pub rows: u16,
    pub cols: u16,
    pub limits: TerminalLimits,
    /// The program shows a terminal of somewhere else and passes the size
    /// on. A change while it is still connecting can escape it, so the size
    /// is told again for a few seconds.
    pub relays: bool,
}

impl TerminalSpec {
    pub fn shell(cwd: impl Into<PathBuf>) -> Self {
        Self {
            program: None,
            args: Vec::new(),
            cwd: cwd.into(),
            env: Vec::new(),
            clean: false,
            rows: 24,
            cols: 80,
            limits: TerminalLimits::default(),
            relays: false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TerminalError {
    /// This platform (or this system) cannot provide a pseudo-terminal.
    #[error("terminals are not available here: {0}")]
    Unsupported(String),
    #[error("could not start `{program}`: {message}")]
    Spawn { program: String, message: String },
    #[error("the input is too large ({0} bytes)")]
    InputTooLarge(usize),
    #[error("the program is not reading its input; try again shortly")]
    InputFull,
    #[error("the terminal has exited")]
    Exited,
}

/// How the program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalExit {
    pub code: u32,
    pub success: bool,
    /// The terminal was closed (killed) rather than exiting by itself.
    pub killed: bool,
    /// The signal that ended it, by name (Unix). `code` is 1 then.
    pub signal: Option<String>,
    /// Waiting for the program failed, so how it ended is not known.
    /// `code` is 1 then.
    pub wait_error: Option<String>,
    /// How it had ended before Sorite signalled what was left of its group
    /// (Unix), to tell a signal of Sorite's from one of somebody else.
    pub before_cleanup: Option<String>,
}

impl TerminalExit {
    /// The exit code the program itself gave: none when a signal ended it
    /// or nobody could tell.
    pub fn own_code(&self) -> Option<u32> {
        (self.signal.is_none() && self.wait_error.is_none()).then_some(self.code)
    }

    /// How it ended, in a few words: `exit code 3`, `signal: Hangup`.
    pub fn describe(&self) -> String {
        match (&self.wait_error, &self.signal) {
            (Some(error), _) => format!("how it ended is not known: {error}"),
            (None, Some(signal)) => format!("signal: {signal}"),
            (None, None) => format!("exit code {}", self.code),
        }
    }
}

/// What the UI draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenSnapshot {
    /// Visible rows, without trailing newlines.
    pub rows: Vec<String>,
    /// Row and column of the cursor on the visible screen.
    pub cursor: (u16, u16),
    pub cursor_visible: bool,
    pub size: (u16, u16),
    /// Lines scrolled back from the bottom (0 = live).
    pub scrolled_back: usize,
    pub title: String,
    /// Arrow keys should use application mode (`ESC O A`).
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    /// Per visible row, the runs whose style is not the default, in
    /// column order (an all-default row has none). At most one run per
    /// column. vt100 does not report the cursor shape (DECSCUSR).
    pub styles: Vec<Vec<StyleRun>>,
}

/// A colour as the program set it; indexed colours 0-15 are the theme's
/// palette.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TermColor {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl From<vt100::Color> for TermColor {
    fn from(color: vt100::Color) -> Self {
        match color {
            vt100::Color::Default => TermColor::Default,
            vt100::Color::Idx(i) => TermColor::Indexed(i),
            vt100::Color::Rgb(r, g, b) => TermColor::Rgb(r, g, b),
        }
    }
}

/// How a run of cells is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct CellStyle {
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl CellStyle {
    fn of(cell: &vt100::Cell) -> Self {
        CellStyle {
            fg: cell.fgcolor().into(),
            bg: cell.bgcolor().into(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }
}

/// Cells of one style: `bytes` in the row's text (empty for styled blank
/// cells past the end of the text, such as a background fill) and `cols`
/// in cells, so wide characters and fills line up without width tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleRun {
    pub bytes: std::ops::Range<usize>,
    pub cols: std::ops::Range<u16>,
    pub style: CellStyle,
}

/// The visible rows' text (as `vt100::Screen::rows` writes it: blank
/// cells inside the text as spaces, trailing blanks dropped) and their
/// style runs, in one pass.
fn styled_rows(screen: &vt100::Screen) -> (Vec<String>, Vec<Vec<StyleRun>>) {
    let (rows, cols) = screen.size();
    let (rows, cols) = (rows.get(), cols.get());
    let mut texts = Vec::with_capacity(usize::from(rows));
    let mut styles = Vec::with_capacity(usize::from(rows));
    for row in 0..rows {
        let mut text = String::new();
        let mut runs: Vec<StyleRun> = Vec::new();
        // Byte length up to the last cell with contents.
        let mut kept = 0;
        let mut col = 0;
        while col < cols {
            let Some(cell) = screen.cell(row, col) else {
                break;
            };
            let width = if cell.is_wide() { 2 } else { 1 };
            let start = text.len();
            if cell.has_contents() {
                text.push_str(cell.contents());
                kept = text.len();
            } else {
                text.push(' ');
            }
            let end = text.len();
            let style = CellStyle::of(cell);
            if style != CellStyle::default() {
                match runs.last_mut() {
                    Some(run) if run.style == style && run.cols.end == col => {
                        run.bytes.end = end;
                        run.cols.end = col + width;
                    }
                    _ => runs.push(StyleRun {
                        bytes: start..end,
                        cols: col..col + width,
                        style,
                    }),
                }
            }
            col += width;
        }
        text.truncate(kept);
        for run in &mut runs {
            run.bytes.start = run.bytes.start.min(kept);
            run.bytes.end = run.bytes.end.min(kept);
        }
        texts.push(text);
        styles.push(runs);
    }
    (texts, styles)
}

#[derive(Debug, Default)]
struct Callbacks {
    title: String,
}

impl vt100::Callbacks for Callbacks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = String::from_utf8_lossy(&title[..title.len().min(256)]).into_owned();
    }
}

type Waker = Arc<dyn Fn() + Send + Sync>;

struct Shared {
    parser: Mutex<vt100::Parser<Callbacks>>,
    exit: Mutex<Option<TerminalExit>>,
    killed: std::sync::atomic::AtomicBool,
    tree: SessionTree,
    reaped: Reaped,
    /// Inputs queued or being written.
    pending: std::sync::atomic::AtomicUsize,
    /// Moves with every output read (and resize or scroll): what is drawn
    /// may have changed.
    version: std::sync::atomic::AtomicU64,
    /// The pseudo-terminal's slave device (Unix), for draining input
    /// nobody will read once the program has exited.
    #[cfg_attr(not(unix), allow(dead_code))]
    tty: Option<PathBuf>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A running (or ended) terminal session.
pub struct Terminal {
    shared: Arc<Shared>,
    input: SyncSender<Vec<u8>>,
    master: Master,
    /// Ends the thread of [`tell_again`] with the terminal.
    _telling: Option<Sender<()>>,
    program: String,
    limits: TerminalLimits,
    pid: Option<u32>,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("program", &self.program)
            .field("pid", &self.pid)
            .finish()
    }
}

/// The user's shell: `$SHELL` (if it is an absolute path to a file) or
/// `/bin/sh` on Unix; `%ComSpec%` or `cmd.exe` on Windows.
pub fn default_shell() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from("cmd.exe"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
            .unwrap_or_else(|| PathBuf::from("/bin/sh"))
    }
}

fn size(rows: u16, cols: u16) -> (NonZeroU16, NonZeroU16) {
    (
        NonZeroU16::new(rows.clamp(2, 500)).expect("clamped"),
        NonZeroU16::new(cols.clamp(10, 1000)).expect("clamped"),
    )
}

/// A device status query the program sent (`CSI 6 n`, `CSI 5 n`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Query {
    Cursor,
    Status,
}

/// Finds status queries in output, including ones split across reads.
#[derive(Debug, Default)]
struct QueryScanner {
    /// Bytes of a query seen so far (a prefix of `ESC [ 5|6 n`).
    partial: Vec<u8>,
}

impl QueryScanner {
    /// The queries in `chunk`, each with the offset just after it ends.
    fn scan(&mut self, chunk: &[u8]) -> Vec<(usize, Query)> {
        let mut found = Vec::new();
        for (i, &byte) in chunk.iter().enumerate() {
            self.partial.push(byte);
            let query = match self.partial.as_slice() {
                [0x1b] | [0x1b, b'['] | [0x1b, b'[', b'5' | b'6'] => continue,
                [0x1b, b'[', b'6', b'n'] => Some(Query::Cursor),
                [0x1b, b'[', b'5', b'n'] => Some(Query::Status),
                _ => None,
            };
            self.partial.clear();
            if let Some(query) = query {
                found.push((i + 1, query));
            } else if byte == 0x1b {
                self.partial.push(byte);
            }
        }
        found
    }
}

fn spawn_thread(name: &str, f: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .map(|_| ())
}

type Master = Arc<Mutex<Box<dyn MasterPty + Send>>>;

/// When a program that relays is told its size again: it can take this long
/// until it is connected.
#[cfg(unix)]
const TELL_AGAIN: [Duration; 4] = [
    Duration::from_millis(250),
    Duration::from_millis(750),
    Duration::from_secs(2),
    Duration::from_secs(5),
];

/// Tell the program its size a few times more, as a change that only
/// concerns the unused size in pixels: the same size again tells nobody.
/// Windows has no such signal; programs there look for themselves.
#[cfg(unix)]
fn tell_again(master: &Master) -> std::io::Result<Sender<()>> {
    let (keep, ended) = std::sync::mpsc::channel::<()>();
    let master = Arc::downgrade(master);
    spawn_thread("terminal-size", move || {
        for (i, wait) in TELL_AGAIN.into_iter().enumerate() {
            if ended.recv_timeout(wait) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                return;
            }
            let Some(master) = master.upgrade() else {
                return;
            };
            let master = lock(&master);
            if let Ok(now) = master.get_size() {
                let _ = master.resize(PtySize {
                    pixel_width: u16::from(i % 2 == 0),
                    ..now
                });
            }
        }
    })?;
    Ok(keep)
}

impl Terminal {
    /// Start `spec` in a new pseudo-terminal. Never blocks on the program.
    pub fn spawn(spec: TerminalSpec, waker: Waker) -> Result<Self, TerminalError> {
        let (rows, cols) = size(spec.rows, spec.cols);
        let wanted = spec.program.clone().unwrap_or_else(default_shell);
        ide_process::check_folder(&wanted.display().to_string(), &spec.cwd)
            .map_err(|e| TerminalError::Unsupported(e.to_string()))?;
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: rows.get(),
                cols: cols.get(),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| TerminalError::Unsupported(e.to_string()))?;
        let program = wanted;
        let program_text = program.display().to_string();
        let mut command = CommandBuilder::new(&program);
        command.args(&spec.args);
        command.cwd(&spec.cwd);
        if spec.clean {
            command.env_clear();
            for (name, value) in ide_process::clean_environment() {
                command.env(name, value);
            }
        }
        command.env("TERM", "xterm-256color");
        for (name, value) in &spec.env {
            command.env(name, value);
        }
        let mut child = pty
            .slave
            .spawn_command(command)
            .map_err(|e| TerminalError::Spawn {
                program: program_text.clone(),
                message: e.to_string(),
            })?;
        // The child has its own copy; keeping ours would hide the hang-up.
        drop(pty.slave);
        let pid = child.process_id();
        let spawn_error = |e: std::io::Error| TerminalError::Spawn {
            program: program_text.clone(),
            message: e.to_string(),
        };
        // Own the session before anything else can fail; without that the
        // shell is not started (fail closed).
        let tree = match adopt(pid, &*child) {
            Ok(tree) => tree,
            Err(err) => {
                let _ = child.kill();
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Err(spawn_error(err));
            }
        };
        let shared = Arc::new(Shared {
            parser: Mutex::new(vt100::Parser::new_with_callbacks(
                rows,
                cols,
                spec.limits.scrollback,
                Callbacks::default(),
            )),
            exit: Mutex::new(None),
            killed: std::sync::atomic::AtomicBool::new(false),
            tree,
            reaped: Reaped::default(),
            pending: std::sync::atomic::AtomicUsize::new(0),
            version: std::sync::atomic::AtomicU64::new(0),
            tty: tty_name(&*pty.master),
        });
        // From here on, the wait thread owns the child. It is started first,
        // so a later failure only has to kill the session: the wait thread
        // then reaps the shell and clears up.
        {
            let owner = Arc::clone(&shared);
            let waker = Arc::clone(&waker);
            let started = spawn_thread("terminal-wait", move || {
                let (status, before_cleanup) =
                    owner.tree.wait_and_reap(&owner.reaped, || child.wait());
                // Input nobody reads any more would hold the writer thread
                // in a blocked write forever: discard it.
                drain_input(&owner);
                let killed = owner.killed.load(std::sync::atomic::Ordering::SeqCst);
                let exit = match status {
                    Ok(status) => TerminalExit {
                        code: status.exit_code(),
                        success: status.success(),
                        killed,
                        signal: status.signal().map(str::to_owned),
                        wait_error: None,
                        before_cleanup,
                    },
                    Err(err) => TerminalExit {
                        code: 1,
                        success: false,
                        killed,
                        signal: None,
                        wait_error: Some(err.to_string()),
                        before_cleanup,
                    },
                };
                if !killed && exit.own_code().is_none() {
                    log::warn!(
                        "a terminal's program ended, {}; before the clean-up: {}",
                        exit.describe(),
                        exit.before_cleanup.as_deref().unwrap_or("not known")
                    );
                }
                *lock(&owner.exit) = Some(exit);
                waker();
            });
            if let Err(err) = started {
                // No thread to reap it: kill the session; the zombie is
                // reaped when the IDE exits.
                shared.reaped.while_unreaped(|| {
                    shared.tree.kill_all();
                });
                return Err(spawn_error(err));
            }
        }
        let fail = |err: TerminalError| {
            shared
                .killed
                .store(true, std::sync::atomic::Ordering::SeqCst);
            shared.reaped.while_unreaped(|| shared.tree.kill_leader());
            err
        };
        let mut reader = pty
            .master
            .try_clone_reader()
            .map_err(|e| fail(spawn_error(std::io::Error::other(e.to_string()))))?;
        let mut writer = pty
            .master
            .take_writer()
            .map_err(|e| fail(spawn_error(std::io::Error::other(e.to_string()))))?;

        // Input: a bounded queue, written in order.
        let (input, inbox) = std::sync::mpsc::sync_channel::<Vec<u8>>(spec.limits.input_queue);
        let writing = Arc::clone(&shared);
        spawn_thread("terminal-write", move || {
            let done = || {
                writing
                    .pending
                    .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            };
            for bytes in inbox {
                let written = writer.write_all(&bytes).and_then(|()| writer.flush());
                done();
                if written.is_err() {
                    break;
                }
            }
            // Whatever is still queued will never be written.
            writing
                .pending
                .store(0, std::sync::atomic::Ordering::SeqCst);
        })
        .map_err(|e| fail(spawn_error(e)))?;
        // Wakes: at most every 16 ms while output is busy, and always once
        // after the last output (a burst never ends unannounced).
        let (wake, wakes) = std::sync::mpsc::sync_channel::<()>(1);
        {
            let waker = Arc::clone(&waker);
            spawn_thread("terminal-wake", move || {
                for () in wakes {
                    waker();
                    std::thread::sleep(Duration::from_millis(16));
                }
            })
            .map_err(|e| fail(spawn_error(e)))?;
        }
        // Output: parse as it comes.
        {
            let shared = Arc::clone(&shared);
            let replies = input.clone();
            spawn_thread("terminal-read", move || {
                let mut buf = vec![0u8; 16 * 1024];
                let mut queries = QueryScanner::default();
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    // Parse in bounded slices, taking the lock for each, so
                    // a frame's snapshot or resize waits for one slice at
                    // most, never a whole read (NF-R18). Only this thread
                    // parses, so the state between slices is consistent.
                    let process = |bytes: &[u8]| {
                        for slice in bytes.chunks(PARSE_SLICE) {
                            lock(&shared.parser).process(slice);
                        }
                    };
                    // Answer status queries in order, each with the state
                    // at the point it was asked. Windows ConPTY waits for
                    // the cursor report before it shows any output.
                    let mut start = 0;
                    for (end, query) in queries.scan(&buf[..n]) {
                        process(&buf[start..end]);
                        start = end;
                        let reply = match query {
                            Query::Cursor => {
                                let (row, col) = lock(&shared.parser).screen().cursor_position();
                                format!("\x1b[{};{}R", row + 1, col + 1)
                            }
                            Query::Status => "\x1b[0n".to_owned(),
                        };
                        // A full queue drops the reply rather than block output.
                        let _ = replies.try_send(reply.into_bytes());
                    }
                    process(&buf[start..n]);
                    shared
                        .version
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    // A wake already queued covers this output.
                    let _ = wake.try_send(());
                }
                drop(wake);
                waker();
            })
            .map_err(|e| fail(spawn_error(e)))?;
        }
        let master: Master = Arc::new(Mutex::new(pty.master));
        #[cfg(unix)]
        let telling = spec
            .relays
            .then(|| tell_again(&master))
            .transpose()
            .map_err(|e| fail(spawn_error(e)))?;
        #[cfg(not(unix))]
        let telling = None;
        log::info!("terminal started: {program_text}");
        Ok(Self {
            shared,
            input,
            master,
            _telling: telling,
            program: program_text,
            limits: spec.limits,
            pid,
        })
    }

    /// The program that was started.
    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Send input (typed text, encoded keys or a paste). Refused when too
    /// large or when the program has not read earlier input.
    pub fn write(&self, bytes: &[u8]) -> Result<(), TerminalError> {
        if bytes.len() > self.limits.max_input {
            return Err(TerminalError::InputTooLarge(bytes.len()));
        }
        if self.exit().is_some() {
            return Err(TerminalError::Exited);
        }
        let pending = &self.shared.pending;
        pending.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let refused = |err| {
            pending.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            Err(err)
        };
        match self.input.try_send(bytes.to_vec()) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => refused(TerminalError::InputFull),
            Err(TrySendError::Disconnected(_)) => refused(TerminalError::Exited),
        }
    }

    /// Paste text, wrapped in bracketed-paste markers when the program
    /// asked for them.
    pub fn paste(&self, text: &str) -> Result<(), TerminalError> {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if lock(&self.shared.parser).screen().bracketed_paste() {
            let text = without_paste_end(text);
            self.write(format!("\x1b[200~{text}\x1b[201~").as_bytes())
        } else {
            self.write(text.as_bytes())
        }
    }

    /// Change the size (in character cells). Ignored when unchanged.
    pub fn resize(&self, rows: u16, cols: u16) {
        let (rows, cols) = size(rows, cols);
        {
            let mut parser = lock(&self.shared.parser);
            if parser.screen().size() == (rows, cols) {
                return;
            }
            parser.set_size(rows, cols);
            self.shared
                .version
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        if let Err(err) = lock(&self.master).resize(PtySize {
            rows: rows.get(),
            cols: cols.get(),
            pixel_width: 0,
            pixel_height: 0,
        }) {
            log::debug!("terminal resize failed: {err}");
        }
    }

    /// Scroll the view back (positive) or forward (negative) by lines,
    /// within the scrollback.
    pub fn scroll(&self, lines: isize) {
        let mut parser = lock(&self.shared.parser);
        let screen = parser.screen_mut();
        let now = screen.scrollback() as isize;
        screen.set_scrollback((now + lines).max(0) as usize);
        self.shared
            .version
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Moves whenever the screen may have changed (output, resize, scroll).
    pub fn version(&self) -> u64 {
        self.shared
            .version
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn snapshot(&self) -> ScreenSnapshot {
        let parser = lock(&self.shared.parser);
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        let (texts, styles) = styled_rows(screen);
        ScreenSnapshot {
            rows: texts,
            styles,
            cursor: screen.cursor_position(),
            cursor_visible: !screen.hide_cursor() && screen.scrollback() == 0,
            size: (rows.get(), cols.get()),
            scrolled_back: screen.scrollback(),
            title: parser.callbacks().title.clone(),
            application_cursor: screen.application_cursor(),
            bracketed_paste: screen.bracketed_paste(),
        }
    }

    /// Everything on the screen and in the scrollback is plain text here
    /// (for tests and copying).
    pub fn contents(&self) -> String {
        lock(&self.shared.parser).screen().contents()
    }

    pub fn exit(&self) -> Option<TerminalExit> {
        lock(&self.shared.exit).clone()
    }

    /// Kill the program and its process group now; the rest of its
    /// session is removed by the wait thread once the shell has exited.
    /// Sends signals only, never waits.
    pub fn kill(&mut self) {
        let shared = &self.shared;
        shared.reaped.while_unreaped(|| {
            shared
                .killed
                .store(true, std::sync::atomic::Ordering::SeqCst);
            shared.tree.kill_leader();
        });
    }
}

#[cfg(unix)]
fn tty_name(master: &(dyn MasterPty + Send)) -> Option<PathBuf> {
    master.tty_name()
}

#[cfg(not(unix))]
fn tty_name(_master: &(dyn MasterPty + Send)) -> Option<PathBuf> {
    None
}

/// After the program and its session are gone, read and discard input
/// still waiting in the pseudo-terminal so a write blocked on it returns,
/// until nothing is pending (bounded in time). Unix only: on Windows
/// closing the pseudo console ends the write.
#[cfg(unix)]
fn drain_input(shared: &Shared) {
    use rustix::fs::{Mode, OFlags};
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    if shared.pending.load(Ordering::SeqCst) == 0 {
        return;
    }
    let Some(tty) = &shared.tty else { return };
    let Ok(fd) = rustix::fs::open(
        tty,
        OFlags::RDWR | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    ) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut buf = vec![0u8; 16 * 1024];
    while shared.pending.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        let _ = rustix::termios::tcflush(&fd, rustix::termios::QueueSelector::IFlush);
        while matches!(rustix::io::read(&fd, &mut buf), Ok(n) if n > 0) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(not(unix))]
fn drain_input(_shared: &Shared) {}

#[cfg(unix)]
fn adopt(
    pid: Option<u32>,
    _child: &(dyn portable_pty::Child + Send + Sync),
) -> std::io::Result<SessionTree> {
    SessionTree::adopt(pid.ok_or_else(|| std::io::Error::other("no process id"))?)
}

#[cfg(windows)]
fn adopt(
    pid: Option<u32>,
    child: &(dyn portable_pty::Child + Send + Sync),
) -> std::io::Result<SessionTree> {
    let handle = child
        .as_raw_handle()
        .ok_or_else(|| std::io::Error::other("no process handle"))?;
    SessionTree::adopt(pid.unwrap_or(0), handle)
}

#[cfg(not(any(unix, windows)))]
fn adopt(
    pid: Option<u32>,
    _child: &(dyn portable_pty::Child + Send + Sync),
) -> std::io::Result<SessionTree> {
    SessionTree::adopt(pid.unwrap_or(0))
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Keys the terminal encodes (text goes through [`Terminal::write`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// A letter with Ctrl (Ctrl+C is `Char('c')` with `ctrl`).
    Char(char),
    F(u8),
}

/// The bytes a key sends, xterm style. `None` when the key has no
/// encoding (the UI may use it for itself).
pub fn key_bytes(
    key: TermKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let csi = |s: &str| format!("\x1b[{s}").into_bytes();
    let arrow = |c: char| {
        if ctrl || alt || shift {
            let m = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
            format!("\x1b[1;{m}{c}").into_bytes()
        } else if application_cursor {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let mut bytes = match key {
        TermKey::Enter => b"\r".to_vec(),
        TermKey::Backspace => {
            if ctrl {
                vec![0x08]
            } else {
                vec![0x7f]
            }
        }
        TermKey::Tab => {
            if shift {
                csi("Z")
            } else {
                b"\t".to_vec()
            }
        }
        TermKey::Escape => vec![0x1b],
        TermKey::Up => return Some(arrow('A')),
        TermKey::Down => return Some(arrow('B')),
        TermKey::Right => return Some(arrow('C')),
        TermKey::Left => return Some(arrow('D')),
        TermKey::Home => return Some(arrow('H')),
        TermKey::End => return Some(arrow('F')),
        TermKey::PageUp => csi("5~"),
        TermKey::PageDown => csi("6~"),
        TermKey::Insert => csi("2~"),
        TermKey::Delete => csi("3~"),
        TermKey::F(n) => match n {
            1 => b"\x1bOP".to_vec(),
            2 => b"\x1bOQ".to_vec(),
            3 => b"\x1bOR".to_vec(),
            4 => b"\x1bOS".to_vec(),
            5 => csi("15~"),
            6 => csi("17~"),
            7 => csi("18~"),
            8 => csi("19~"),
            9 => csi("20~"),
            10 => csi("21~"),
            11 => csi("23~"),
            12 => csi("24~"),
            _ => return None,
        },
        TermKey::Char(c) => {
            if !ctrl {
                return None; // plain text arrives as text
            }
            let c = c.to_ascii_lowercase();
            match c {
                'a'..='z' => vec![c as u8 - b'a' + 1],
                '@' | ' ' | '2' => vec![0],
                '[' | '3' => vec![0x1b],
                '\\' | '4' => vec![0x1c],
                ']' | '5' => vec![0x1d],
                '6' => vec![0x1e],
                '/' | '7' => vec![0x1f],
                _ => return None,
            }
        }
    };
    if alt && !matches!(key, TermKey::Escape) {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}

/// `text` with every bracketed-paste end marker removed, so a paste cannot
/// end the bracket early. Removed until none is left: one pass would let a
/// nested marker (`ESC[20` + marker + `1~`) join into a new one.
fn without_paste_end(mut text: String) -> String {
    const END: &str = "\x1b[201~";
    while text.contains(END) {
        text = text.replace(END, "");
    }
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_paste_cannot_end_the_bracket_early_even_nested() {
        let nested = "ls\x1b[20\x1b[201~1~; rm -rf ~".to_owned();
        let out = super::without_paste_end(nested);
        assert!(!out.contains("\x1b[201~"), "{out:?}");
        let deep = "\x1b[2\x1b[20\x1b[201~1~01~x".to_owned();
        assert!(!super::without_paste_end(deep).contains("\x1b[201~"));
        assert_eq!(super::without_paste_end("plain".into()), "plain");
    }

    #[test]
    fn styled_rows_match_vt100_text_and_carry_colours_and_attributes() {
        let (rows, cols) = super::size(4, 20);
        let mut parser = vt100::Parser::new(rows, cols, 0);
        parser.process(
            "plain \x1b[31;1mred\x1b[0m \x1b[4;7mul\x1b[0m\r\n\
             \x1b[38;5;208mo\x1b[38;2;1;2;3mt\x1b[0m \x1b[32m\u{4e2d}x\x1b[0m\r\n\
             \x1b[44m\x1b[K\x1b[0m\r\n"
                .as_bytes(),
        );
        let screen = parser.screen();
        let (texts, styles) = super::styled_rows(screen);
        let expected: Vec<String> = screen.rows(0, 20).collect();
        assert_eq!(texts, expected);
        use super::{CellStyle, TermColor};
        let red = CellStyle {
            fg: TermColor::Indexed(1),
            bold: true,
            ..CellStyle::default()
        };
        let ul = CellStyle {
            underline: true,
            inverse: true,
            ..CellStyle::default()
        };
        assert_eq!(styles[0].len(), 2, "{:?}", styles[0]);
        assert_eq!(
            (styles[0][0].bytes.clone(), styles[0][0].cols.clone()),
            (6..9, 6..9)
        );
        assert_eq!(styles[0][0].style, red);
        assert_eq!(&texts[0][styles[0][1].bytes.clone()], "ul");
        assert_eq!(styles[0][1].style, ul);
        // 256-colour, truecolour, and a wide character in a run.
        let row = &styles[1];
        assert_eq!(row[0].style.fg, TermColor::Indexed(208));
        assert_eq!(row[1].style.fg, TermColor::Rgb(1, 2, 3));
        assert_eq!(&texts[1][row[2].bytes.clone()], "\u{4e2d}x");
        assert_eq!(row[2].cols, 3..6, "the wide character takes two cells");
        // An erased line in a background colour: cells, no bytes.
        assert_eq!(texts[2], "");
        assert_eq!(styles[2][0].cols, 0..20);
        assert!(styles[2][0].bytes.is_empty());
        assert_eq!(styles[2][0].style.bg, TermColor::Indexed(4));
        assert!(styles[3].is_empty());
    }

    #[test]
    fn status_queries_are_found_across_reads() {
        let mut scanner = super::QueryScanner::default();
        assert_eq!(
            scanner.scan(b"ab\x1b[6nc\x1b[5n"),
            [(6, super::Query::Cursor), (11, super::Query::Status)]
        );
        assert!(scanner.scan(b"x\x1b[").is_empty());
        assert_eq!(scanner.scan(b"6ny"), [(2, super::Query::Cursor)]);
        assert!(scanner.scan(b"\x1b[31m\x1b\x1b[6").is_empty());
        assert_eq!(scanner.scan(b"n"), [(1, super::Query::Cursor)]);
    }
    use super::*;

    #[test]
    fn keys_are_encoded_like_xterm() {
        assert_eq!(
            key_bytes(TermKey::Char('c'), true, false, false, false),
            Some(vec![3])
        );
        assert_eq!(
            key_bytes(TermKey::Char('c'), false, false, false, false),
            None
        );
        assert_eq!(
            key_bytes(TermKey::Up, false, false, false, false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            key_bytes(TermKey::Up, false, false, false, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_bytes(TermKey::Left, true, false, false, false),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            key_bytes(TermKey::Enter, false, false, false, false),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            key_bytes(TermKey::Backspace, false, true, false, false),
            Some(b"\x1b\x7f".to_vec())
        );
        assert_eq!(
            key_bytes(TermKey::Tab, false, false, true, false),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            key_bytes(TermKey::F(5), false, false, false, false),
            Some(b"\x1b[15~".to_vec())
        );
        assert_eq!(key_bytes(TermKey::F(13), false, false, false, false), None);
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(
            size(0, 0),
            (NonZeroU16::new(2).unwrap(), NonZeroU16::new(10).unwrap())
        );
        assert_eq!(size(9999, 9999).0.get(), 500);
    }
}
