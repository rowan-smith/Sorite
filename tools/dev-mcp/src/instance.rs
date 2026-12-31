//! One disposable Sorite instance and its bridge pipes.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Options;
use crate::workspace::{MARKER, Source, trial_folder};

/// Prefix of every bridge line (`apps/desktop/src/agent_bridge.rs`).
pub const PREFIX: &str = "SORITE-BRIDGE/1 ";
/// Longest line taken from Sorite (a tool list or a 32 KiB result).
pub const MAX_IDE_LINE: usize = 1024 * 1024;
/// How long Sorite has to open the copy and list its tools.
pub const READY: Duration = Duration::from_secs(120);
/// How long one call may take before the adapter gives up on it.
pub const CALL: Duration = Duration::from_secs(120);
/// How long Sorite has to exit once its bridge closed.
const EXIT: Duration = Duration::from_secs(15);
/// Most bytes of Sorite's standard error kept in the log file.
const MAX_LOG: u64 = 1024 * 1024;
/// Folders never copied from a fixture.
const SKIPPED: &[&str] = &[".git", "target", "node_modules", ".venv", "bin", "obj"];
/// Most files copied from a fixture.
const MAX_FILES: usize = 5_000;

/// What reaches the adapter's loop.
#[derive(Debug)]
pub enum Event {
    /// A line from the MCP client.
    Client(String),
    /// The client closed its side.
    ClientClosed,
    /// A bridge message from Sorite.
    Ide(Value),
    /// Sorite's output closed (it exited).
    IdeClosed,
}

/// A started instance.
pub struct Instance {
    child: Child,
    stdin: Option<ChildStdin>,
    pub events: Receiver<Event>,
    pub sender: Sender<Event>,
    tools: Option<Vec<Value>>,
    pub ended: bool,
    /// Why Sorite ended the run, once it said.
    pub ended_why: Option<String>,
    /// The adapter's own temporary folder (profile, caches, log, copy).
    folder: PathBuf,
    /// The workspace Sorite opened: in `folder`, or the trial runner's.
    work: PathBuf,
    keep: bool,
    next: u64,
    started: Instant,
}

/// Copy `from` into `to`, skipping build output and VCS folders.
fn copy_tree(from: &Path, to: &Path, count: &mut usize) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            continue;
        }
        let target = to.join(&name);
        if kind.is_dir() {
            if SKIPPED.iter().any(|s| name == *s) {
                continue;
            }
            copy_tree(&entry.path(), &target, count)?;
        } else if kind.is_file() {
            *count += 1;
            if *count > MAX_FILES {
                return Err(format!("the fixture has more than {MAX_FILES} files"));
            }
            std::fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

impl Instance {
    /// Copy the fixture (or check the trial's folder), write an isolated
    /// profile, start Sorite on it.
    pub fn start(options: &Options) -> Result<Self, String> {
        let shared = match &options.source {
            Source::Copy(fixture) if !fixture.is_dir() => {
                return Err(format!("{} is not a folder", fixture.display()));
            }
            Source::Copy(_) => None,
            Source::Trial { folder, name } => {
                let own = std::env::current_exe().map_err(|e| e.to_string())?;
                Some(trial_folder(folder, name, &[&options.sorite, &own])?)
            }
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let folder =
            std::env::temp_dir().join(format!("sorite-dogfood-{}-{stamp}", std::process::id()));
        let work = shared.unwrap_or_else(|| folder.join("work"));
        let caches = match (&options.caches, &options.source) {
            (None, _) => folder.clone(),
            (Some(_), Source::Copy(_)) => {
                return Err("--caches needs --trial: a copy is somewhere else each time".into());
            }
            (Some(kept), Source::Trial { .. }) => {
                let kept = kept
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", kept.display()))?;
                if !kept.is_dir() || kept.starts_with(&work) || work.starts_with(&kept) {
                    return Err("--caches is a folder apart from the trial's".into());
                }
                kept
            }
        };
        // With a configuration folder of its own, Sorite keeps its indexes
        // in `cache` inside it (`ConfigPaths::cache_base`). Only that stays:
        // settings and trust are written new for every instance.
        let config = if options.caches.is_some() {
            let config = caches.join("sorite-instance");
            if let Ok(entries) = std::fs::read_dir(&config) {
                for entry in entries.flatten().filter(|e| e.file_name() != "cache") {
                    let path = entry.path();
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    }
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                }
            }
            config
        } else {
            folder.join("config")
        };
        if let Source::Copy(fixture) = &options.source {
            copy_tree(fixture, &work, &mut 0)?;
            std::fs::write(work.join(MARKER), "disposable copy (sorite-dev-mcp)\n")
                .map_err(|e| e.to_string())?;
        }
        for needed in [&folder, &config] {
            std::fs::create_dir_all(needed).map_err(|e| e.to_string())?;
        }
        // AI on, no model provider: the external agent brings its own
        // model. Budgets stay at the defaults (24 tool calls, 10 minutes a
        // run) unless the operator asked for more for this session: then
        // this private configuration allows it, and Sorite's ceiling for a
        // development session applies (P4-034B).
        let mut settings = String::from("[ai]\n");
        if options.calls.is_some() || options.minutes.is_some() {
            settings.push_str("[ai.budgets]\n");
            if let Some(calls) = options.calls {
                settings.push_str(&format!("agent_tool_calls = {calls}\n"));
            }
            if let Some(minutes) = options.minutes {
                settings.push_str(&format!("agent_minutes = {minutes}\n"));
            }
        }
        std::fs::write(config.join("settings.toml"), settings).map_err(|e| e.to_string())?;
        let log = std::fs::File::create(folder.join("sorite.log")).map_err(|e| e.to_string())?;
        let mut command = Command::new(&options.sorite);
        command.arg("--agent-bridge");
        if options.share {
            command.arg("--bridge-share");
        }
        if options.trust {
            command.arg("--bridge-trust");
        }
        if let Some(calls) = options.calls {
            command.arg("--bridge-calls").arg(calls.to_string());
        }
        if let Some(minutes) = options.minutes {
            command.arg("--bridge-minutes").arg(minutes.to_string());
        }
        command
            .arg(&work)
            // Only what a desktop session needs; no credentials or tokens.
            .env_clear()
            .env("SORITE_CONFIG_DIR", &config)
            .env("XDG_CACHE_HOME", caches.join("cache"))
            .env("XDG_DATA_HOME", folder.join("data"))
            .env("XDG_STATE_HOME", folder.join("state"));
        for name in [
            "PATH",
            "HOME",
            "DISPLAY",
            "XAUTHORITY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "LANG",
            "RUST_LOG",
            "RUSTUP_HOME",
            "CARGO_HOME",
            "SYSTEMROOT",
            "USERPROFILE",
            "TEMP",
            "TMP",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        if matches!(options.source, Source::Trial { .. }) {
            // Build output of Sorite's language servers stays out of the
            // runner's folder.
            command.env("CARGO_TARGET_DIR", caches.join("target"));
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start {}: {e}", options.sorite.display()))?;
        let (sender, events) = mpsc::channel();
        let stdout = child.stdout.take().expect("piped");
        let to_loop = sender.clone();
        std::thread::spawn(move || read_ide(stdout, &to_loop));
        let stderr = child.stderr.take().expect("piped");
        std::thread::spawn(move || {
            let mut log = log;
            let _ = std::io::copy(&mut std::io::Read::take(stderr, MAX_LOG), &mut log);
        });
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            events,
            sender,
            tools: None,
            ended: false,
            ended_why: None,
            folder,
            work,
            keep: options.keep,
            next: 0,
            started: Instant::now(),
        })
    }

    /// The workspace Sorite opened.
    pub fn work(&self) -> &Path {
        &self.work
    }

    /// The temporary folder (workspace copy, profile, log).
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// How long ago the instance started.
    pub fn age(&self) -> Duration {
        self.started.elapsed()
    }

    /// The child's process id (measurements).
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Send one bridge message to Sorite.
    pub fn send(&mut self, message: &Value) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("the bridge is closed")?;
        writeln!(stdin, "{PREFIX}{message}")
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("Sorite is gone: {e}"))
    }

    /// A new bridge request id.
    pub fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Take a bridge message into the instance's state. Returns `true`
    /// when the tool list changed (after the first).
    pub fn absorb(&mut self, message: &Value) -> bool {
        match message.get("t").and_then(Value::as_str) {
            Some("tools") => {
                let tools = message
                    .get("tools")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let changed = self.tools.as_ref().is_some_and(|old| *old != tools);
                self.tools = Some(tools);
                changed
            }
            Some("ended") => {
                self.ended = true;
                if let Some(why) = message.get("why").and_then(Value::as_str) {
                    self.ended_why = Some(why.chars().take(500).collect());
                }
                false
            }
            _ => false,
        }
    }

    /// The current tool list, once Sorite sent it.
    pub fn current_tools(&self) -> Option<&[Value]> {
        self.tools.as_deref()
    }

    /// Wait for the tool list (CLI).
    pub fn tools(&mut self, wait: Duration) -> Result<Vec<Value>, String> {
        let deadline = Instant::now() + wait;
        while self.tools.is_none() {
            match self.next_ide_event(deadline)? {
                Some(message) => {
                    self.absorb(&message);
                }
                None => return Err("Sorite did not list its tools in time".into()),
            }
        }
        Ok(self.tools.clone().unwrap_or_default())
    }

    fn next_ide_event(&mut self, deadline: Instant) -> Result<Option<Value>, String> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Ide(message))
                    if message.get("t").and_then(Value::as_str) == Some("refused") =>
                {
                    return Err(format!(
                        "Sorite refused the bridge: {}",
                        message["error"].as_str().unwrap_or("no reason given")
                    ));
                }
                Ok(Event::Ide(message)) => return Ok(Some(message)),
                Ok(Event::IdeClosed) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!(
                        "Sorite exited; see {}",
                        self.folder.join("sorite.log").display()
                    ));
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Ok(None),
            }
        }
    }

    /// One call, waited for (CLI).
    pub fn call_blocking(
        &mut self,
        tool: &str,
        args: Value,
        wait: Duration,
    ) -> Result<Result<String, String>, String> {
        let id = self.next_id();
        self.send(&json!({"t": "call", "id": id, "tool": tool, "args": args}))?;
        let deadline = Instant::now() + wait;
        loop {
            let Some(message) = self.next_ide_event(deadline)? else {
                let _ = self.send(&json!({"t": "cancel", "id": id}));
                return Err("the call took too long and was cancelled".into());
            };
            self.absorb(&message);
            if message.get("t").and_then(Value::as_str) == Some("result")
                && message.get("id").and_then(Value::as_u64) == Some(id)
            {
                return Ok(result_of(&message));
            }
        }
    }

    /// Close the bridge, wait for Sorite to exit (kill it past the
    /// bound), and remove the temporary folder unless kept. A trial's
    /// folder is its runner's and stays as it is.
    pub fn stop(&mut self) {
        self.stdin = None;
        let deadline = Instant::now() + EXIT;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    eprintln!("sorite-dev-mcp: Sorite did not exit in time; stopping it");
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.stop();
        }
    }
}

/// A bridge result as the call's outcome.
pub fn result_of(message: &Value) -> Result<String, String> {
    match (message.get("ok"), message.get("error")) {
        (Some(ok), _) => Ok(ok.as_str().unwrap_or_default().to_owned()),
        (_, Some(err)) => Err(err.as_str().unwrap_or("refused").to_owned()),
        _ => Err("malformed result".into()),
    }
}

/// Read Sorite's bridge lines; other output is ignored.
fn read_ide(stdout: impl std::io::Read, events: &Sender<Event>) {
    let mut reader = std::io::BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match std::io::Read::take(&mut reader, MAX_IDE_LINE as u64 + 1).read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(_) if line.len() > MAX_IDE_LINE => {
                let mut rest = Vec::new();
                let _ = reader.read_until(b'\n', &mut rest);
            }
            Ok(_) => {
                let text = String::from_utf8_lossy(&line);
                if let Some(body) = text.trim_end().strip_prefix(PREFIX)
                    && let Ok(value) = serde_json::from_str::<Value>(body)
                    && events.send(Event::Ide(value)).is_err()
                {
                    return;
                }
            }
        }
    }
    let _ = events.send(Event::IdeClosed);
}
