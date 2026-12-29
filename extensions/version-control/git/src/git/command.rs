//! Running Git for read-only requests without running anything the
//! repository controls.
//!
//! Threat model: a repository is data an attacker may have written,
//! including its `.git/config`, `.gitattributes`, hooks and `.gitmodules`.
//! Reading status must not run code from any of them. Git would otherwise
//! run: a file system monitor (`core.fsmonitor`), clean/smudge filters and
//! long-running filter processes (`filter.<name>.*` named by
//! attributes), hooks (`core.hooksPath`, `post-index-change` when the index
//! is refreshed), submodule summaries (`status.submoduleSummary`, which
//! runs Git in submodules), external diff and text conversion, pagers,
//! credential and remote helpers, signing programs, and hooks named in the
//! configuration (`hook.<name>.command`, Git 2.54). A missing object is
//! fetched from the "promised" remote, whose address can be a command
//! (`ext::…`), or that names one (`core.sshCommand`, `uploadpack`); the
//! repository's `protocol.<name>.allow` wins over a general
//! `protocol.allow`, so only the environment can forbid it. Every
//! invocation:
//!
//! - uses an absolute Git from `PATH` (never one from the workspace),
//! - takes no optional locks (`--no-optional-locks`: the index is not
//!   rewritten, so no index hooks),
//! - points `core.hooksPath` at an empty location and turns the monitor,
//!   untracked cache, submodule summaries, pager and external diff off,
//! - overrides every filter driver configured anywhere with an empty,
//!   non-required one and turns every configured hook off (names listed
//!   first with `git config`, which reads configuration and runs nothing),
//! - allows no transport at all and no fetching of missing objects,
//! - shows no signatures, which would run the program that checks them,
//! - never recurses into submodules (`--ignore-submodules=dirty`; each
//!   submodule is a repository of its own),
//! - runs supervised with a minimal environment, no terminal prompts, a
//!   deadline, bounded output and cancellation.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ide_process::{EnvPolicy, ErrorMode, Input, OutputMode, Owner, ProcessSpec};

use crate::model::VcsError;
use crate::provider::StatusContext;

/// Output kept from one Git run.
pub const MAX_OUTPUT_BYTES: usize = 32 * 1024 * 1024;
/// A read-only Git run is killed after this long.
pub const DEADLINE: Duration = Duration::from_secs(30);
/// How often a run checks for cancellation.
const POLL: Duration = Duration::from_millis(25);

/// The options that keep repository-controlled code from running. `named`:
/// see [`named_programs`].
pub fn hardening_args(named: &[String]) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["--no-optional-locks".into()];
    let mut set = |kv: String| {
        args.push("-c".into());
        args.push(kv.into());
    };
    set("core.fsmonitor=false".into());
    set("core.untrackedCache=false".into());
    set(format!("core.hooksPath={}", empty_hooks_path()));
    set("core.pager=cat".into());
    set("core.askPass=".into());
    set("credential.helper=".into());
    set("diff.external=".into());
    set("status.submoduleSummary=false".into());
    set("submodule.recurse=false".into());
    set("protocol.allow=never".into());
    set("log.showSignature=false".into());
    // The two events a hardened run can cause; the names below are only
    // those that were there a moment ago.
    set("hook.post-index-change.enabled=false".into());
    set("hook.reference-transaction.enabled=false".into());
    for name in named {
        if name.starts_with("hook.") {
            set(format!("{name}.enabled=false"));
            continue;
        }
        set(format!("{name}.clean="));
        set(format!("{name}.smudge="));
        set(format!("{name}.process="));
        set(format!("{name}.required=false"));
    }
    args
}

/// Variables of a hardened run, which stand above every configuration
/// file: no transport (`none` is not the name of one) and no fetching of
/// objects that are missing (Git 2.45 and the corrected older ones).
const NO_TRANSPORT: [(&str, &str); 2] =
    [("GIT_ALLOW_PROTOCOL", "none"), ("GIT_NO_LAZY_FETCH", "1")];

/// Toolchain variables hooks keep (they often run a build tool): the
/// ecosystems' own, which the generic allowlist no longer carries.
const HOOK_TOOLCHAIN_PREFIXES: &[&str] = &[
    "CARGO_",
    "RUSTUP_",
    "RUST",
    "DOTNET_",
    "NUGET_",
    "JAVA_HOME",
    "VIRTUAL_ENV",
    "CONDA_PREFIX",
    "GOPATH",
    "GOROOT",
];

/// A location that holds no hooks.
fn empty_hooks_path() -> String {
    if cfg!(windows) {
        // Not a folder: no hook can be found under it.
        "NUL".into()
    } else {
        "/dev/null".into()
    }
}

/// Variables that keep Git from prompting or reaching beyond the
/// repository.
fn env() -> Vec<(OsString, OsString)> {
    [
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_ASKPASS", ""),
        ("SSH_ASKPASS", ""),
        ("GIT_PAGER", "cat"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        // Paths are paths, never pathspec magic (`*`, `:(glob)`).
        ("GIT_LITERAL_PATHSPECS", "1"),
        ("LC_ALL", "C"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect()
}

/// Run Git with the hardening options and `args` in `repo_root`, using
/// `git_dir` as the repository. Returns stdout.
pub fn run(
    git: &Path,
    repo_root: &Path,
    git_dir: &Path,
    filters: &[String],
    args: &[&str],
    ctx: &StatusContext,
    operation: u64,
) -> Result<Vec<u8>, VcsError> {
    run_with_input(git, repo_root, git_dir, filters, args, None, ctx, operation)
}

/// [`run`] with bytes written to Git's standard input.
#[allow(clippy::too_many_arguments)]
pub fn run_with_input(
    git: &Path,
    repo_root: &Path,
    git_dir: &Path,
    filters: &[String],
    args: &[&str],
    input: Option<Vec<u8>>,
    ctx: &StatusContext,
    operation: u64,
) -> Result<Vec<u8>, VcsError> {
    let mut spec = ProcessSpec::new(
        git,
        repo_root,
        Owner {
            workspace: ctx.workspace.clone(),
            provider: "vcs.git".into(),
            operation,
        },
    )
    .args(hardening_args(filters))
    .args(args);
    spec.env_policy = EnvPolicy::Minimal;
    spec.env = env();
    spec.env
        .extend(NO_TRANSPORT.map(|(k, v)| (k.into(), v.into())));
    spec.env.push(("GIT_DIR".into(), git_dir.into()));
    spec.env.push(("GIT_WORK_TREE".into(), repo_root.into()));
    spec.stdin = if input.is_some() {
        Input::Piped
    } else {
        Input::Null
    };
    spec.stdout = OutputMode::Capture {
        limit: MAX_OUTPUT_BYTES,
    };
    spec.stderr = ErrorMode::Tail;
    spec.stderr_lines = 8;
    spec.deadline = Some(DEADLINE);
    let mut handle = ctx.supervisor.spawn(spec, None).map_err(|e| match e {
        ide_process::SpawnError::NotFound { .. } => VcsError::ToolMissing("Git".into()),
        other => VcsError::Failed(other.to_string()),
    })?;
    if let (Some(bytes), Some(mut stdin)) = (input, handle.take_stdin()) {
        // On a thread: Git may write output before it reads everything.
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&bytes);
        });
    }
    let report = loop {
        if ctx.cancel.is_cancelled() {
            handle.kill();
            let _ = handle.wait_timeout(Duration::from_secs(5));
            return Err(VcsError::Cancelled);
        }
        if let Some(report) = handle.wait_timeout(POLL) {
            break report;
        }
    };
    match report.reason {
        ide_process::ExitReason::DeadlineExceeded => return Err(VcsError::TimedOut),
        // Git never runs agent-held, so never under the agent budget.
        ide_process::ExitReason::Killed | ide_process::ExitReason::LimitExceeded => {
            return Err(VcsError::Cancelled);
        }
        ide_process::ExitReason::Exited => {}
    }
    if !report.success {
        if report.code == Some(1) && report.stderr_tail.iter().all(|l| l.trim().is_empty()) {
            return Err(VcsError::Failed(QUIET_EXIT_ONE.into()));
        }
        let message = report
            .stderr_tail
            .iter()
            .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
            .or_else(|| report.stderr_tail.first())
            .cloned()
            .unwrap_or_else(|| format!("Git failed ({})", report.status));
        return Err(if let Some(lock) = held_lock(&report.stderr_tail) {
            // Another Git process (a terminal, another tool) is writing.
            // Its lock is never removed here: that could corrupt its write.
            VcsError::Refused(format!(
                "{LOCKED} ({lock} exists); try again when it finishes"
            ))
        } else if message.contains("dubious ownership") {
            VcsError::Refused(
                "Git refuses this repository: it belongs to another user (safe.directory)".into(),
            )
        } else {
            VcsError::Failed(message)
        });
    }
    if report.stdout_truncated {
        return Err(VcsError::Failed(format!(
            "Git wrote more than {MAX_OUTPUT_BYTES} bytes"
        )));
    }
    Ok(report.stdout)
}

/// How the refusal begins when another Git process holds a lock. Nothing was
/// changed then.
pub const LOCKED: &str = "another Git process is using the repository";

/// The lock file named by Git's "Unable to create '…/x.lock': File exists".
pub fn held_lock(stderr: &[String]) -> Option<String> {
    stderr.iter().find_map(|l| {
        let rest = l.split("Unable to create '").nth(1)?;
        let path = rest.split("': File exists").next()?;
        (path.ends_with(".lock") && rest.contains("': File exists")).then(|| {
            Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned())
        })
    })
}

/// What a silent exit with status 1 is reported as. `git config
/// --get-regexp` exits so when nothing matched; anything else is an error.
pub const QUIET_EXIT_ONE: &str = "Git exited with status 1 and no message";

/// `filter.<name>` of every configured filter driver and `hook.<name>` of
/// every configured hook, from every configuration file Git reads for this
/// repository. `git config` reads files and runs nothing.
pub fn named_programs(
    git: &Path,
    repo_root: &Path,
    git_dir: &Path,
    ctx: &StatusContext,
    operation: u64,
) -> Result<Vec<String>, VcsError> {
    let out = match run(
        git,
        repo_root,
        git_dir,
        &[],
        &[
            "config",
            "-z",
            "--name-only",
            "--get-regexp",
            r"^(filter|hook)\.",
        ],
        ctx,
        operation,
    ) {
        Ok(out) => out,
        // A silent exit 1: nothing matched. Any other failure (an unreadable
        // or malformed configuration file, a timeout, too much output) is
        // not "no filters": the read is refused rather than run unprotected.
        Err(VcsError::Failed(message)) if message == QUIET_EXIT_ONE => Vec::new(),
        Err(VcsError::Failed(message)) => {
            return Err(VcsError::Refused(format!(
                "could not list the repository's filters and hooks, so Git was not run: {message}"
            )));
        }
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for key in out.split(|b| *b == 0).filter(|key| !key.is_empty()) {
        // A name that is not text cannot be given to `-c` as it is.
        let Ok(key) = std::str::from_utf8(key) else {
            return Err(VcsError::Refused(
                "the repository configures a filter or hook whose name is not text, which cannot be turned off safely".into(),
            ));
        };
        // `hook.jobs` has no name.
        if let Some((name, _)) = key.rsplit_once('.')
            && name.contains('.')
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    names.dedup();
    // A name Git would not accept in `-c` is refused rather than skipped.
    if let Some(bad) = names.iter().find(|n| n.contains('=') || n.contains('\n')) {
        let (kind, name) = bad.split_once('.').unwrap_or(("filter", bad));
        return Err(VcsError::Refused(format!(
            "the repository configures a {kind} named `{name}`, which cannot be turned off safely"
        )));
    }
    Ok(names)
}

/// Re-reads the filter drivers and hooks after a hardened read and refuses its result
/// when one appeared that the read did not turn off: the configuration (or
/// a file it includes, which may be tracked) changed between inspection and
/// execution, so the output may come from a filter. The caller retries on
/// the next refresh with the new list.
pub fn confirm_filters(
    git: &Path,
    repo_root: &Path,
    git_dir: &Path,
    before: &[String],
    ctx: &StatusContext,
    operation: u64,
) -> Result<(), VcsError> {
    let after = named_programs(git, repo_root, git_dir, ctx, operation)?;
    match after.iter().find(|n| !before.contains(n)) {
        None => Ok(()),
        Some(name) => Err(VcsError::Stale(format!(
            "the Git configuration changed while reading (`{name}` appeared)"
        ))),
    }
}

/// Git, found through the shared toolchain service's probes for Git
/// (overrides, then package-manager and system folders, then `PATH`).
pub fn find_git(
    host: &ide_toolchains::Host,
    overrides: &[ide_toolchains::Override],
) -> Option<PathBuf> {
    let probes = ide_toolchains::Probes::parse(super::TOOLCHAIN_PROBES).ok()?;
    ide_toolchains::find_tool(&probes, "git", host, overrides)
}

/// How an operation runs Git.
#[derive(Debug, Clone)]
pub enum Mode {
    /// With [`hardening_args`]: nothing the repository controls runs.
    Hardened(Vec<String>),
    /// With the repository's own configuration (hooks, filters, signing,
    /// credential helpers): only with the folder's execution permission.
    /// Still never prompts on a terminal and never opens an editor.
    Consented,
}

/// What an operation's Git run left behind.
#[derive(Debug, Clone)]
pub struct OperationRun {
    pub success: bool,
    pub stdout: Vec<u8>,
    /// Redacted, bounded standard error (progress lines included).
    pub stderr: Vec<String>,
}

/// Variables an operation with consent forwards so the user's SSH agent
/// and SSH command work. Nothing else of the environment is passed.
const FORWARDED: &[&str] = &[
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_SSH_VARIANT",
];

/// Run one step of an operation. Unlike [`run`], a failing exit is not an
/// error: the caller looks at the repository to tell conflicts from
/// failures. Progress (the latest standard error line) is reported as it
/// changes.
#[allow(clippy::too_many_arguments)]
pub fn run_operation(
    git: &Path,
    cwd: &Path,
    repo: Option<(&Path, &Path)>,
    mode: &Mode,
    args: &[&str],
    extra_env: &[(&str, &str)],
    input: Option<Vec<u8>>,
    ctx: &crate::operation::OperationContext,
    deadline: Duration,
    operation: u64,
) -> Result<OperationRun, VcsError> {
    let status = &ctx.status;
    let mut spec = ProcessSpec::new(
        git,
        cwd,
        Owner {
            workspace: status.workspace.clone(),
            provider: "vcs.git".into(),
            operation,
        },
    );
    if let Mode::Hardened(filters) = mode {
        spec = spec.args(hardening_args(filters));
    } else {
        spec = spec.args(["-c", "core.pager=cat", "-c", "advice.detachedHead=false"]);
    }
    spec = spec.args(args);
    spec.env_policy = EnvPolicy::Minimal;
    if !matches!(mode, Mode::Hardened(_)) {
        // Consented operations run the repository's hooks, which often run
        // a toolchain; they keep the toolchain variables they always had.
        spec.inherit_prefixes = HOOK_TOOLCHAIN_PREFIXES
            .iter()
            .map(|p| (*p).to_owned())
            .collect();
    }
    // Operations pass no paths; literal pathspecs would break Git's own
    // internal ones (`stash --include-untracked` stashes nothing).
    spec.env = env()
        .into_iter()
        .filter(|(k, _)| k != "GIT_LITERAL_PATHSPECS")
        .collect();
    spec.env.push(("GIT_EDITOR".into(), ":".into()));
    // Never prompt on the terminal Sorite may have been started from (the
    // process would stop there until its deadline): `ssh` (OpenSSH 8.4+)
    // asks a program that always declines instead, so a key that needs a
    // passphrase or an unknown host key fails at once with SSH's message.
    // Credentials come from helpers and agents.
    #[cfg(unix)]
    if let Some(decline) = ["/usr/bin/false", "/bin/false"]
        .iter()
        .find(|p| Path::new(p).exists())
    {
        spec.env.retain(|(k, _)| k != "SSH_ASKPASS");
        spec.env.push(("SSH_ASKPASS".into(), (*decline).into()));
        spec.env
            .push(("SSH_ASKPASS_REQUIRE".into(), "force".into()));
    }
    spec.env.push(("GIT_MERGE_AUTOEDIT".into(), "no".into()));
    if let Some((root, git_dir)) = repo {
        spec.env.push(("GIT_DIR".into(), git_dir.into()));
        spec.env.push(("GIT_WORK_TREE".into(), root.into()));
    }
    if matches!(mode, Mode::Hardened(_)) {
        spec.env
            .extend(NO_TRANSPORT.map(|(k, v)| (k.into(), v.into())));
    }
    if matches!(mode, Mode::Consented) {
        for name in FORWARDED {
            if let Some(value) = std::env::var_os(name) {
                spec.env.push(((*name).into(), value));
            }
        }
    }
    for (k, v) in extra_env {
        spec.env.push(((*k).into(), (*v).into()));
    }
    spec.stdin = if input.is_some() {
        Input::Piped
    } else {
        Input::Null
    };
    spec.stdout = OutputMode::Capture {
        limit: MAX_OUTPUT_BYTES,
    };
    spec.stderr = ErrorMode::Tail;
    spec.stderr_lines = crate::operation::MAX_OUTPUT_LINES;
    spec.deadline = Some(deadline);
    let mut handle = status.supervisor.spawn(spec, None).map_err(|e| match e {
        ide_process::SpawnError::NotFound { .. } => VcsError::ToolMissing("Git".into()),
        other => VcsError::Failed(other.to_string()),
    })?;
    if let (Some(bytes), Some(mut stdin)) = (input, handle.take_stdin()) {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&bytes);
        });
    }
    let mut last = String::new();
    let report = loop {
        if status.cancel.is_cancelled() {
            handle.kill();
            let _ = handle.wait_timeout(Duration::from_secs(5));
            return Err(VcsError::Cancelled);
        }
        if let Some(report) = handle.wait_timeout(Duration::from_millis(100)) {
            break report;
        }
        if let Some(line) = handle.stderr_tail().pop()
            && line != last
        {
            (ctx.progress)(&line);
            last = line;
        }
    };
    match report.reason {
        ide_process::ExitReason::DeadlineExceeded => return Err(VcsError::TimedOut),
        // Git never runs agent-held, so never under the agent budget.
        ide_process::ExitReason::Killed | ide_process::ExitReason::LimitExceeded => {
            return Err(VcsError::Cancelled);
        }
        ide_process::ExitReason::Exited => {}
    }
    Ok(OperationRun {
        success: report.success,
        stdout: report.stdout,
        stderr: report.stderr_tail,
    })
}

impl OperationRun {
    /// The line that says why Git failed, redacted.
    pub fn failure(&self) -> String {
        let pick = |prefix: &str| self.stderr.iter().rev().find(|l| l.starts_with(prefix));
        pick("fatal:")
            .or_else(|| pick("error:"))
            .or_else(|| self.stderr.iter().rev().find(|l| !l.trim().is_empty()))
            .map(|l| ide_process::redact(l))
            .unwrap_or_else(|| "Git failed".into())
    }

    /// Standard output and error, as lines for people.
    pub fn lines(&self) -> Vec<String> {
        let out = String::from_utf8_lossy(&self.stdout);
        crate::operation::bounded_output(self.stderr.iter().map(String::as_str).chain(out.lines()))
    }
}
