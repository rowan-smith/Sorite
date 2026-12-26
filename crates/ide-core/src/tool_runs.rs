//! Supervised runs of provider-named tools, shared by several subsystems
//! (ADR 0054 review correction RC-4). Dependency resolutions, package
//! operations, profilers and project generators all run a provider's
//! command the same way; tasks look programs up on the same PATH. These
//! helpers hold no state, so they live here rather than in one
//! subsystem that the others would then import.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ide_languages::provider::CancelToken;

/// `program` on `path`, the PATH the toolchain service built for a task or
/// a provider's command ([`crate::Ide::task_environment`]). Every lookup of a
/// provider-named command goes through here.
pub(crate) fn on_service_path(
    program: &str,
    path: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    ide_toolchains::find_on_path(program, path)
}

/// One supervised command of a provider (a resolution or a package
/// operation).
pub(crate) struct ToolRun<'a> {
    pub invocation: &'a ide_languages::provider::Invocation,
    /// The project root: the command's folder must be inside `cwd_base`.
    pub root: &'a Path,
    /// Where a relative `cwd` starts (the project, or a copy of it).
    pub cwd_base: &'a Path,
    pub path: &'a [PathBuf],
    pub homes: &'a [(String, PathBuf)],
    pub supervisor: &'a ide_process::Supervisor,
    pub cancel: &'a CancelToken,
    pub owner: String,
    /// The owner's operation (a package run's id; 0 for a resolution).
    pub operation: u64,
    /// Who answers for the process: an agent session's runs under that
    /// session's limits (ADR 0102).
    pub holder: ide_process::Holder,
    pub deadline: Duration,
    pub limit: usize,
    pub stderr_lines: usize,
}

pub(crate) enum ToolError {
    Cancelled,
    /// The command may not run as given (outside the project).
    Refused(String),
    /// The program is not on the PATH.
    Missing(String),
    /// It could not start, or ran out of time.
    Failed(String),
}

/// Run `run.invocation` under supervision: the provider's environment, the
/// toolchain service's PATH and homes, secrets kept out of the
/// environment, no input, captured output, a deadline, cancellation.
pub(crate) fn run_tool(run: &ToolRun<'_>) -> Result<ide_process::ExitReport, ToolError> {
    let invocation = run.invocation;
    let cwd = if invocation.cwd.as_os_str().is_empty() {
        run.cwd_base.to_path_buf()
    } else if invocation.cwd.is_absolute() {
        invocation.cwd.clone()
    } else {
        run.cwd_base.join(&invocation.cwd)
    };
    if !(cwd.starts_with(run.cwd_base) && cwd.is_dir()) {
        return Err(ToolError::Refused(
            "the tool's folder is not in the project".into(),
        ));
    }
    let mut env: Vec<(String, String)> = invocation
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for (name, home) in run.homes {
        if !env.iter().any(|(n, _)| n == name)
            && let Some(value) = home.to_str()
        {
            env.push((name.clone(), value.to_owned()));
        }
    }
    let path_var = std::env::join_paths(run.path).ok();
    if !env.iter().any(|(n, _)| n == "PATH")
        && let Some(value) = path_var.as_ref().and_then(|p| p.to_str())
    {
        env.push(("PATH".into(), value.to_owned()));
    }
    let program = Path::new(&invocation.program);
    let program = if program.is_absolute() {
        program.to_path_buf()
    } else {
        let own = env
            .iter()
            .find(|(n, _)| n == "PATH")
            .map(|(_, v)| std::ffi::OsString::from(v));
        on_service_path(&invocation.program.to_string_lossy(), own.as_deref()).ok_or_else(|| {
            ToolError::Missing(format!(
                "`{}` was not found on PATH",
                invocation.program.display()
            ))
        })?
    };
    let owner = ide_process::Owner {
        workspace: run.root.to_path_buf(),
        provider: run.owner.clone(),
        operation: run.operation,
    };
    let mut spec = ide_process::ProcessSpec::new(&program, &cwd, owner)
        .args(&invocation.args)
        .held_by(run.holder);
    spec.env = env.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
    spec.env_policy = ide_process::EnvPolicy::InheritWithoutSecrets;
    spec.stdin = ide_process::Input::Null;
    spec.stdout = ide_process::OutputMode::Capture { limit: run.limit };
    spec.stderr_lines = run.stderr_lines;
    spec.deadline = Some(run.deadline);
    let handle = run
        .supervisor
        .spawn(spec, None)
        .map_err(|e| ToolError::Failed(format!("could not run {}: {e}", program.display())))?;
    let report = loop {
        if let Some(report) = handle.wait_timeout(Duration::from_millis(50)) {
            break report;
        }
        if run.cancel.is_cancelled() {
            handle.kill();
            return Err(ToolError::Cancelled);
        }
    };
    match report.reason {
        ide_process::ExitReason::DeadlineExceeded => Err(ToolError::Failed(format!(
            "the tool did not finish within {} s",
            run.deadline.as_secs()
        ))),
        ide_process::ExitReason::Killed => Err(ToolError::Cancelled),
        ide_process::ExitReason::LimitExceeded => Err(ToolError::Failed(report.status)),
        ide_process::ExitReason::Exited => Ok(report),
    }
}
