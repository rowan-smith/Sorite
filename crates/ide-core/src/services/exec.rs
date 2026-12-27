//! The one way a service provider runs a program (DS-005, ADR 0069): it
//! names a command its kind declares, and the host does the rest. The
//! host finds the program through the toolchain service, puts the place
//! the person allowed in front, gives it a clean environment, checks that
//! the call was allowed for what the command does, and stops it with the
//! call. There is never a shell.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use ide_contracts::runtime::CancelToken;
use ide_contracts::services::{
    CallProgram, CallSecrets, ExecBody, ExecEnd, ExecOutput, ExecRequest, LineSink, MAX_EXEC_INPUT,
    MAX_EXEC_OUTPUT,
};
use ide_contracts::{
    ContractError, LineLevel, ProgramCall, ServiceClass, ServiceConnectionId,
    ServiceKindDescriptor, ServiceProgram,
};
use ide_process::{
    ErrorMode, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, SpawnError, Supervisor,
};

use crate::Ide;

/// Programs one call may have running at once.
const MAX_AT_ONCE: usize = 4;
/// Programs of all connections together that answer a question. More wait.
pub(super) const MAX_READING: usize = 12;
/// Those that change something. Apart, so that long work never keeps the
/// lists from being read. More wait.
pub(super) const MAX_CHANGING: usize = 8;
/// Those that go on while somebody looks: one for each connection's
/// changes and measurements, and one for each stream. More are refused.
pub(super) const MAX_FOLLOWING: usize = 48;
/// How often a waiting program looks whether it is still wanted.
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// Between asking a program to stop and stopping it.
pub(super) const GRACE: Duration = Duration::from_secs(5);
/// Longest line read from a stream; the rest of it is not read.
const MAX_READ_LINE: u64 = 64 * 1024;
/// How long output may still arrive when the program has ended.
const LAST_OUTPUT: Duration = Duration::from_millis(500);

/// A kind's program, as the toolchain service found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tool {
    pub program: PathBuf,
    /// What its installation needs, besides the clean environment.
    pub env: Vec<(String, String)>,
    /// The empty folder it reads its settings from, when it takes one.
    pub settings: Option<Arc<SettingsFolder>>,
}

/// A folder only the person can open, made for this session and deleted
/// with it: what a program would read of the person's own settings could
/// name plugins to run and other places to go.
#[derive(Debug)]
pub(crate) struct SettingsFolder(tempfile::TempDir);

impl PartialEq for SettingsFolder {
    fn eq(&self, other: &Self) -> bool {
        self.0.path() == other.0.path()
    }
}

impl Eq for SettingsFolder {}

impl SettingsFolder {
    fn new() -> std::io::Result<Self> {
        crate::tool_runs::owner_only(tempfile::Builder::new().prefix("sorite-service-"))
            .tempdir()
            .map(Self)
    }
}

/// What a program is run for, for the limits over all connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Reading,
    Changing,
    Following,
}

/// The programs of all connections that are running.
#[derive(Debug, Default)]
pub(super) struct Slots {
    /// By [`Purpose`].
    taken: Mutex<[usize; 3]>,
    free: Condvar,
}

/// One running program's place, given back when dropped.
struct Slot<'a>(&'a Slots, Purpose);

impl Slots {
    fn limit(purpose: Purpose) -> usize {
        match purpose {
            Purpose::Reading => MAX_READING,
            Purpose::Changing => MAX_CHANGING,
            Purpose::Following => MAX_FOLLOWING,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, [usize; 3]> {
        self.taken.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Wait for a place, as long as the call is wanted.
    fn take(
        &self,
        purpose: Purpose,
        cancel: &CancelToken,
        deadline: Option<Instant>,
    ) -> Result<Slot<'_>, ContractError> {
        let mut taken = self.lock();
        loop {
            if cancel.is_cancelled() {
                return Err(ContractError::Cancelled);
            }
            if taken[purpose as usize] < Self::limit(purpose) {
                taken[purpose as usize] += 1;
                return Ok(Slot(self, purpose));
            }
            if purpose == Purpose::Following {
                return Err(ContractError::limit("programs that follow services"));
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(ContractError::TimedOut);
            }
            taken = self
                .free
                .wait_timeout(taken, LOOK_AGAIN)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.lock()[self.1 as usize] -= 1;
        self.0.free.notify_all();
    }
}

impl Tool {
    /// Where it runs when no workspace folder is involved: beside itself,
    /// where nothing of a workspace or a shared folder can influence it.
    pub fn folder(&self) -> PathBuf {
        self.program
            .parent()
            .map_or_else(|| PathBuf::from("/"), PathBuf::from)
    }
}

/// When a program was looked for, and what came of it.
type Looked = (u64, Result<Arc<Tool>, String>);

/// The programs of the kinds that have one, looked up again when the
/// installed tools change.
#[derive(Default)]
pub(super) struct Tools {
    /// Which discovery each was found in, by the kind and the tool.
    found: BTreeMap<(String, String), Looked>,
    /// Made when the first program that takes one is found.
    settings: BTreeMap<String, Arc<SettingsFolder>>,
    #[cfg(any(test, feature = "testing"))]
    pub for_test: BTreeMap<String, PathBuf>,
}

impl Tools {
    /// The settings folder of a kind, made when it is first needed.
    fn settings_of(&mut self, kind: &str) -> Option<Arc<SettingsFolder>> {
        if let Some(folder) = self.settings.get(kind) {
            return Some(Arc::clone(folder));
        }
        match SettingsFolder::new() {
            Ok(folder) => {
                let folder = Arc::new(folder);
                self.settings.insert(kind.to_owned(), Arc::clone(&folder));
                Some(folder)
            }
            // Its commands are refused then.
            Err(err) => {
                log::warn!("no settings folder for the service {kind}: {err}");
                None
            }
        }
    }

    /// The session ended and its programs with it. A thread that is still
    /// ending may hold a folder, and the process may be gone before it.
    pub fn remove_settings(&mut self) {
        for folder in std::mem::take(&mut self.settings).into_values() {
            let _ = std::fs::remove_dir_all(folder.0.path());
        }
    }

    /// Every program of a kind, as it was found.
    pub fn get(&self, kind: &str, declared: Option<&ServiceProgram>) -> Toolset {
        let Some(declared) = declared else {
            return Toolset {
                main: Err("it has no program".into()),
                others: BTreeMap::new(),
            };
        };
        Toolset {
            main: self.one(kind, &declared.tool),
            others: declared
                .tools
                .iter()
                .map(|t| (t.tool.clone(), self.one(kind, &t.tool)))
                .collect(),
        }
    }

    fn one(&self, kind: &str, tool: &str) -> Result<Arc<Tool>, String> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(program) = self
            .for_test
            .get(&format!("{kind} {tool}"))
            .or_else(|| self.for_test.get(kind))
        {
            return Ok(Arc::new(Tool {
                program: program.clone(),
                env: Vec::new(),
                settings: self.settings.get(kind).cloned(),
            }));
        }
        self.found
            .get(&(kind.to_owned(), tool.to_owned()))
            .map_or_else(
                || Err("its program has not been looked for yet".into()),
                |(_, tool)| tool.clone(),
            )
    }
}

/// The programs of one kind.
#[derive(Debug, Clone)]
pub(super) struct Toolset {
    pub main: Result<Arc<Tool>, String>,
    /// By the name of the tool.
    pub others: BTreeMap<String, Result<Arc<Tool>, String>>,
}

impl Toolset {
    /// The program that carries out `command`.
    fn of(&self, declared: &ServiceProgram, command: &str) -> Result<Arc<Tool>, String> {
        match declared.command(command).and_then(|c| c.tool.as_ref()) {
            None => self.main.clone(),
            Some(tool) => self
                .others
                .get(tool)
                .cloned()
                .unwrap_or_else(|| Err(format!("{tool} has not been looked for yet"))),
        }
    }
}

/// What a kind's program is given, for one call.
pub(super) struct Broker {
    pub supervisor: Supervisor,
    pub kind: Arc<ServiceKindDescriptor>,
    pub tools: Toolset,
    pub connection: ServiceConnectionId,
    pub endpoint: Arc<str>,
    /// What the call was allowed for.
    pub classes: Vec<ServiceClass>,
    pub secrets: CallSecrets,
    pub cancel: CancelToken,
    pub deadline: Option<Instant>,
    pub purpose: Purpose,
    pub slots: Arc<Slots>,
}

/// A command, ready to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub tool: Arc<Tool>,
    pub args: Vec<String>,
    /// What Sorite sets to say where it goes.
    pub env: Vec<(String, String)>,
}

/// `call` as it would be run, after every check that needs no process.
pub(super) fn line(
    kind: &ServiceKindDescriptor,
    tools: &Toolset,
    endpoint: &str,
    call: &ProgramCall,
    classes: &[ServiceClass],
) -> Result<Line, ContractError> {
    let declared = kind.program.as_ref().ok_or(ContractError::Unsupported)?;
    // What is not allowed is said before what is not installed.
    let tool = tools.of(declared, &call.command);
    let settings = tool.as_ref().ok().and_then(|t| t.settings.as_ref());
    let settings = settings.map(|s| s.0.path().to_string_lossy());
    let args = declared.arguments(endpoint, settings.as_deref(), call, classes);
    let env = declared.variables(&call.command, endpoint, settings.as_deref());
    let tool = match (&tool, &args) {
        (Err(reason), Ok(_) | Err(ContractError::Unavailable { .. })) => {
            return Err(ContractError::Unavailable {
                reason: reason.clone(),
            });
        }
        (Err(_), Err(refused)) => return Err(refused.clone()),
        (Ok(tool), _) => Arc::clone(tool),
    };
    let args = args?;
    Ok(Line {
        tool,
        args,
        env: env?,
    })
}

pub(super) fn owner(
    kind: &ServiceKindDescriptor,
    id: ServiceConnectionId,
    folder: PathBuf,
) -> Owner {
    Owner {
        workspace: folder,
        provider: format!("service:{}", kind.id),
        operation: id.0,
    }
}

impl Broker {
    pub fn into_program(self) -> CallProgram {
        if self.kind.program.is_none() {
            return CallProgram::default();
        }
        let running = AtomicUsize::new(0);
        CallProgram::new(move |request| {
            if running.fetch_add(1, Ordering::SeqCst) >= MAX_AT_ONCE {
                running.fetch_sub(1, Ordering::SeqCst);
                return Err(ContractError::limit("programs of one call"));
            }
            let end = self.run(request);
            running.fetch_sub(1, Ordering::SeqCst);
            end
        })
    }

    fn run(&self, request: ExecRequest) -> Result<ExecEnd, ContractError> {
        let Line { tool, args, env } = line(
            &self.kind,
            &self.tools,
            &self.endpoint,
            &request.call,
            &self.classes,
        )?;
        let input = match (&request.input, request.body) {
            (None, None) => None,
            (None, Some(body)) if body.bytes().len() <= MAX_EXEC_INPUT => Some(body),
            (None, Some(_)) => return Err(ContractError::limit("the input of a program")),
            (Some(_), Some(_)) => {
                return Err(ContractError::invalid(
                    "input",
                    "a secret or a text, not both",
                ));
            }
            (Some(field), None) => {
                let secret = self
                    .secrets
                    .get(field)
                    .ok_or_else(|| ContractError::Unavailable {
                        reason: "a secret it needs has no value".into(),
                    })?;
                Some(ExecBody::new(secret.into_bytes()))
            }
        };
        let folder = tool.folder();
        let mut spec = ProcessSpec::new(
            &tool.program,
            &folder,
            owner(&self.kind, self.connection, folder.clone()),
        )
        .args(&args);
        spec.env = tool
            .env
            .iter()
            .chain(&env)
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        if input.is_some() {
            spec.stdin = Input::Piped;
        }
        let lines = match request.output {
            ExecOutput::Collect => {
                spec.stdout = OutputMode::Capture {
                    limit: MAX_EXEC_OUTPUT,
                };
                None
            }
            ExecOutput::Lines(sink) => {
                spec.stdout = OutputMode::Piped;
                spec.stderr = ErrorMode::Piped;
                Some(sink)
            }
        };
        let _slot = self.slots.take(self.purpose, &self.cancel, self.deadline)?;
        spec.deadline = self
            .deadline
            .map(|d| d.saturating_duration_since(Instant::now()));
        // The last look before a process exists.
        if self.cancel.is_cancelled() {
            return Err(ContractError::Cancelled);
        }
        let mut handle = self.supervisor.spawn(spec, None).map_err(|e| failed(&e))?;
        let writer = handle.take_stdin().zip(input);
        let outputs = lines.map(|sink| {
            let out: Option<Box<dyn Read + Send>> = handle.take_stdout().map(|s| Box::new(s) as _);
            let err: Option<Box<dyn Read + Send>> = handle.take_stderr().map(|s| Box::new(s) as _);
            (sink, [(LineLevel::Normal, out), (LineLevel::Error, err)])
        });
        let watcher = handle.watcher();
        let handle = Arc::new(Mutex::new(handle));
        let stop: Weak<Mutex<ProcessHandle>> = Arc::downgrade(&handle);
        self.cancel.on_cancel(move || {
            if let Some(handle) = stop.upgrade() {
                handle
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .terminate(GRACE);
            }
        });
        if let Some((mut pipe, value)) = writer {
            // On its own: a program that does not read must not hold the
            // call past its cancellation.
            let _ = std::thread::Builder::new()
                .name("services-input".into())
                .spawn(move || pipe.write_all(value.bytes()));
        }
        let (done, ended) = std::sync::mpsc::channel::<()>();
        if let Some((sink, outputs)) = outputs {
            for (level, output) in outputs {
                let Some(output) = output else { continue };
                let (sink, done) = (sink.clone(), done.clone());
                let _ = std::thread::Builder::new()
                    .name("services-output".into())
                    .spawn(move || {
                        read_lines(output, level, &sink);
                        drop(done);
                    });
            }
        }
        drop(done);
        let report = loop {
            if let Some(report) = watcher.wait_timeout(Duration::from_secs(3600)) {
                break report;
            }
        };
        // Everything it wrote, unless something it left behind holds on.
        let _ = ended.recv_timeout(LAST_OUTPUT);
        if self.cancel.is_cancelled() {
            return Err(ContractError::Cancelled);
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(ContractError::TimedOut);
        }
        if report.stdout_truncated {
            return Err(ContractError::limit("the output of a program"));
        }
        Ok(ExecEnd {
            code: report.code,
            output: report.stdout,
            errors: report.stderr_tail,
        })
    }
}

fn failed(err: &SpawnError) -> ContractError {
    ContractError::Failed {
        reason: ide_process::redaction::redact_log_line(&err.to_string()),
    }
}

fn read_lines(from: Box<dyn Read + Send>, level: LineLevel, sink: &LineSink) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    loop {
        line.clear();
        match from
            .by_ref()
            .take(MAX_READ_LINE)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.last() != Some(&b'\n') {
            // Too long: the rest of the line is passed over.
            let _ = from.skip_until(b'\n');
        }
        sink.push(level, None, &String::from_utf8_lossy(&line));
    }
}

impl Ide {
    /// Find the programs of the kinds that have one, when the installed
    /// tools changed since. Nothing is looked for while no kind has one.
    pub(super) fn services_follow_tools(&mut self) {
        let wanted: Vec<(String, String)> = self
            .service_connections
            .kinds
            .iter()
            .filter(|(id, _)| {
                self.service_connections
                    .connections
                    .values()
                    .any(|c| c.kind == **id)
            })
            .filter_map(|(id, k)| Some((id, k.descriptor.program.as_ref()?)))
            .flat_map(|(id, p)| {
                std::iter::once(&p.tool)
                    .chain(p.tools.iter().map(|t| &t.tool))
                    .map(|tool| (id.clone(), tool.clone()))
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        let now = self.toolchains_version();
        for (kind, tool) in wanted {
            let takes_settings = self
                .service_connections
                .kinds
                .get(&kind)
                .and_then(|k| k.descriptor.program.as_ref())
                .is_some_and(ServiceProgram::takes_settings);
            let settings = takes_settings
                .then(|| self.service_connections.tools.settings_of(&kind))
                .flatten();
            let tools = &self.service_connections.tools;
            let key = (kind, tool);
            if tools.found.get(&key).is_some_and(|(at, _)| *at == now) {
                continue;
            }
            let found =
                self.resolve_tool_outside_folders(&key.1, "a service")
                    .map(|(chosen, env)| {
                        Arc::new(Tool {
                            program: chosen.executable,
                            env,
                            settings: settings.clone(),
                        })
                    });
            if let Err(why) = &found {
                log::info!("no program for the service {}: {why}", key.0);
            }
            self.service_connections
                .tools
                .found
                .insert(key, (now, found));
        }
    }

    /// Use `program` for a service instead of what is installed.
    #[cfg(any(test, feature = "testing"))]
    pub fn service_program_for_test(&mut self, kind: &str, program: PathBuf) {
        self.service_connections
            .tools
            .for_test
            .insert(kind.to_owned(), program);
    }

    /// How many programs services are running, terminals and runs aside.
    #[cfg(any(test, feature = "testing"))]
    pub fn service_programs_for_test(&self) -> usize {
        self.service_supervisor().live().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_beyond_the_limit_wait_and_following_is_refused() {
        let slots = Arc::new(Slots::default());
        let never = CancelToken::new();
        let take = |purpose| slots.take(purpose, &never, Some(Instant::now()));
        let mut reading: Vec<_> = (0..MAX_READING)
            .map(|_| take(Purpose::Reading).unwrap())
            .collect();
        assert!(matches!(
            take(Purpose::Reading),
            Err(ContractError::TimedOut)
        ));
        // Changes and streams have places of their own.
        let _changing = take(Purpose::Changing).unwrap();
        let following: Vec<_> = (0..MAX_FOLLOWING)
            .map(|_| take(Purpose::Following).unwrap())
            .collect();
        assert!(slots.take(Purpose::Following, &never, None).is_err());
        drop(following);
        assert!(take(Purpose::Following).is_ok());
        // One that waits gets the next free place.
        let waiting = {
            let slots = Arc::clone(&slots);
            std::thread::spawn(move || {
                slots
                    .take(Purpose::Reading, &CancelToken::new(), None)
                    .is_ok()
            })
        };
        reading.pop();
        assert!(waiting.join().unwrap());
    }

    #[test]
    fn a_waiting_program_ends_with_its_call() {
        let slots = Slots::default();
        let never = CancelToken::new();
        let _all: Vec<_> = (0..MAX_CHANGING)
            .map(|_| slots.take(Purpose::Changing, &never, None).unwrap())
            .collect();
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let ended = std::thread::spawn(move || stop.cancel());
        assert!(matches!(
            slots.take(Purpose::Changing, &cancel, None),
            Err(ContractError::Cancelled)
        ));
        ended.join().unwrap();
    }

    #[test]
    fn a_settings_folder_is_empty_private_and_goes_with_the_session() {
        let mut tools = Tools::default();
        let folder = tools.settings_of("example").unwrap();
        assert_eq!(tools.settings_of("example"), Some(Arc::clone(&folder)));
        let path = folder.0.path().to_path_buf();
        assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
        drop((folder, tools));
        assert!(!path.exists());
    }
}
