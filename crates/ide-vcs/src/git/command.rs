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
//! credential and remote helpers, and signing programs. Every invocation:
//!
//! - uses an absolute Git from `PATH` (never one from the workspace),
//! - takes no optional locks (`--no-optional-locks`: the index is not
//!   rewritten, so no index hooks),
//! - points `core.hooksPath` at an empty location and turns the monitor,
//!   untracked cache, submodule summaries, pager and external diff off,
//! - overrides every filter driver configured anywhere with an empty,
//!   non-required one (names listed first with `git config`, which reads
//!   configuration and runs nothing),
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

/// The options that keep repository-controlled code from running.
pub fn hardening_args(filters: &[String]) -> Vec<OsString> {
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
    for name in filters {
        set(format!("filter.{name}.clean="));
        set(format!("filter.{name}.smudge="));
        set(format!("filter.{name}.process="));
        set(format!("filter.{name}.required=false"));
    }
    args
}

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
        ide_process::ExitReason::Killed => return Err(VcsError::Cancelled),
        ide_process::ExitReason::Exited => {}
    }
    if !report.success {
        let message = report
            .stderr_tail
            .iter()
            .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
            .or_else(|| report.stderr_tail.first())
            .cloned()
            .unwrap_or_else(|| format!("Git failed ({})", report.status));
        return Err(if message.contains("dubious ownership") {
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

/// Names of every configured filter driver (`filter.<name>.<key>`), from
/// every configuration file Git reads for this repository. `git config`
/// reads files and runs nothing.
pub fn filter_names(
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
        &["config", "-z", "--name-only", "--get-regexp", r"^filter\."],
        ctx,
        operation,
    ) {
        Ok(out) => out,
        // Exit code 1: nothing matched.
        Err(VcsError::Failed(message)) if !message.starts_with("fatal") => Vec::new(),
        Err(e) => return Err(e),
    };
    let mut names: Vec<String> = out
        .split(|b| *b == 0)
        .filter_map(|key| {
            let key = String::from_utf8_lossy(key);
            let rest = key.strip_prefix("filter.")?;
            let (name, _) = rest.rsplit_once('.')?;
            Some(name.to_owned())
        })
        .collect();
    names.sort();
    names.dedup();
    // A name Git would not accept in `-c` is refused rather than skipped.
    if let Some(bad) = names.iter().find(|n| n.contains('=') || n.contains('\n')) {
        return Err(VcsError::Refused(format!(
            "the repository configures a filter named `{bad}`, which cannot be turned off safely"
        )));
    }
    Ok(names)
}

/// Git on `PATH` (absolute entries only).
pub fn find_git(path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    crate::provider::find_on_path("git", path_var)
}
