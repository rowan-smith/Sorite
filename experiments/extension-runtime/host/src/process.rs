//! An extension as a process of its own, owned by the product's
//! supervisor: its whole tree ends with it.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use ide_process::{Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::{Carrier, Running};

pub struct Process {
    pub supervisor: Supervisor,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Restrict it with `ert-confine` first; folders it may read itself.
    pub confined: Option<Vec<PathBuf>>,
}

impl Carrier for Process {
    fn start(&mut self) -> Result<Box<dyn Running>, String> {
        let folder = self
            .program
            .parent()
            .ok_or("the program has no folder")?
            .to_path_buf();
        let owner = Owner {
            workspace: folder.clone(),
            provider: "extension".into(),
            operation: 0,
        };
        let mut spec = match &self.confined {
            None => ProcessSpec::new(&self.program, &folder, owner),
            Some(read) => {
                let mut spec = ProcessSpec::new(crate::built("ert-confine"), "/", owner);
                for r in read {
                    spec = spec.arg("--read").arg(r);
                }
                spec.arg("--").arg(&self.program)
            }
        }
        .args(&self.args);
        spec.stdin = Input::Piped;
        spec.stdout = OutputMode::Piped;
        let handle = self
            .supervisor
            .spawn(spec, None)
            .map_err(|e| e.to_string())?;
        Ok(Box::new(Started {
            handle,
            system: System::new().map_err(|e| e.to_string())?,
        }))
    }
}

struct Started {
    handle: ProcessHandle,
    system: System,
}

impl Running for Started {
    fn link(&mut self) -> (Box<dyn Write + Send>, Box<dyn Read + Send>) {
        (
            Box::new(self.handle.take_stdin().expect("piped")),
            Box::new(self.handle.take_stdout().expect("piped")),
        )
    }

    fn memory(&mut self) -> Option<u64> {
        let pid = Pid::from_u32(self.handle.pid());
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        Some(self.system.process(pid).map_or(0, sysinfo::Process::memory))
    }

    fn stop(&mut self) {
        self.handle.kill();
        self.handle.wait_timeout(Duration::from_secs(5));
    }

    fn ending(&mut self) -> String {
        match self.handle.wait_timeout(Duration::from_secs(1)) {
            Some(report) => format!("{:?} {}", report.reason, report.stderr_tail.join(" ")),
            None => "it closed its output".into(),
        }
    }
}
