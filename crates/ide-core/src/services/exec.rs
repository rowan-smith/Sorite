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
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use ide_contracts::runtime::CancelToken;
use ide_contracts::services::{
    CallProgram, CallSecrets, ExecEnd, ExecOutput, ExecRequest, LineSink, MAX_EXEC_OUTPUT,
};
use ide_contracts::{
    ContractError, LineLevel, ProgramCall, ServiceClass, ServiceConnectionId, ServiceKindDescriptor,
};
use ide_process::{
    ErrorMode, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, SpawnError, Supervisor,
};

use crate::Ide;

/// Programs one call may have running at once.
const MAX_AT_ONCE: usize = 4;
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

/// The programs of the kinds that have one, looked up again when the
/// installed tools change.
#[derive(Default)]
pub(super) struct Tools {
    /// Which discovery each was found in.
    found: BTreeMap<String, (u64, Result<Arc<Tool>, String>)>,
    #[cfg(any(test, feature = "testing"))]
    pub for_test: BTreeMap<String, PathBuf>,
}

impl Tools {
    pub fn get(&self, kind: &str) -> Result<Arc<Tool>, String> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(program) = self.for_test.get(kind) {
            return Ok(Arc::new(Tool {
                program: program.clone(),
                env: Vec::new(),
            }));
        }
        self.found.get(kind).map_or_else(
            || Err("its program has not been looked for yet".into()),
            |(_, tool)| tool.clone(),
        )
    }
}

/// What a kind's program is given, for one call.
pub(super) struct Broker {
    pub supervisor: Supervisor,
    pub kind: Arc<ServiceKindDescriptor>,
    pub tool: Result<Arc<Tool>, String>,
    pub connection: ServiceConnectionId,
    pub endpoint: Arc<str>,
    /// What the call was allowed for.
    pub classes: Vec<ServiceClass>,
    pub secrets: CallSecrets,
    pub cancel: CancelToken,
    pub deadline: Option<Instant>,
}

/// A command, ready to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub tool: Arc<Tool>,
    pub args: Vec<String>,
}

/// `call` as it would be run, after every check that needs no process.
pub(super) fn line(
    kind: &ServiceKindDescriptor,
    tool: &Result<Arc<Tool>, String>,
    endpoint: &str,
    call: &ProgramCall,
    classes: &[ServiceClass],
) -> Result<Line, ContractError> {
    let declared = kind.program.as_ref().ok_or(ContractError::Unsupported)?;
    let args = declared.arguments(endpoint, call, classes)?;
    let tool = tool
        .clone()
        .map_err(|reason| ContractError::Unavailable { reason })?;
    Ok(Line { tool, args })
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
        let Line { tool, args } = line(
            &self.kind,
            &self.tool,
            &self.endpoint,
            &request.call,
            &self.classes,
        )?;
        let input = match &request.input {
            None => None,
            Some(field) => {
                Some(
                    self.secrets
                        .get(field)
                        .ok_or_else(|| ContractError::Unavailable {
                            reason: "a secret it needs has no value".into(),
                        })?,
                )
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
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        spec.deadline = self
            .deadline
            .map(|d| d.saturating_duration_since(Instant::now()));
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
                .spawn(move || pipe.write_all(value.as_bytes()));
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
            .filter_map(|(id, k)| Some((id.clone(), k.descriptor.program.as_ref()?.tool.clone())))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let now = self.toolchains_version();
        for (kind, tool) in wanted {
            let tools = &self.service_connections.tools;
            if tools.found.get(&kind).is_some_and(|(at, _)| *at == now) {
                continue;
            }
            let found = self
                .resolve_service_tool(
                    &tool,
                    ide_toolchains::requirements::Constraint::Any,
                    "a service",
                )
                .map(|(chosen, env)| {
                    Arc::new(Tool {
                        program: chosen.executable,
                        env,
                    })
                });
            if let Err(why) = &found {
                log::info!("no program for the service {kind}: {why}");
            }
            self.service_connections
                .tools
                .found
                .insert(kind, (now, found));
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
