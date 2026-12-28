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

/// How long a folder of [`private_folder`] can be there before it counts as
/// left behind by a Sorite that was ended.
const LEFT_BEHIND: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// A new folder, deleted when dropped, for a tool to run in: a copy of a
/// project, a copy of a file, a capture to convert.
///
/// It is in Sorite's own cache folder (`cache`), not in the system's
/// temporary folder. Many tools look for their settings in every folder
/// above the one they run in (`rust-toolchain.toml`, `.cargo/config.toml`,
/// `.yarnrc.yml`, `Directory.Build.props`), and those settings can name
/// programs to run. On Linux every user of a machine can put such a file in
/// `/tmp`.
pub(crate) fn private_folder(cache: &Path, prefix: &str) -> std::io::Result<tempfile::TempDir> {
    let base = cache.join("runs");
    crate::recovery::create_private_dir(&base)?;
    for entry in std::fs::read_dir(&base)?.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > LEFT_BEHIND));
        if old
            && entry.file_name().to_string_lossy().starts_with("sorite-")
            && lock_of(&entry.path()) != Some(true)
        {
            let _ = remove_folder(&entry.path());
        }
    }
    owner_only(tempfile::Builder::new().prefix(prefix)).tempdir_in(&base)
}

/// Remove `folder`, a private one or something in one, with all in it. A
/// tool can leave folders that nothing can be removed from; Sorite's own
/// place is not kept by that.
pub(crate) fn remove_folder(folder: &Path) -> std::io::Result<()> {
    let Err(why) = std::fs::remove_dir_all(folder) else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut waiting = vec![folder.to_path_buf()];
        while let Some(folder) = waiting.pop() {
            // Never through a link: what is behind it is not in here.
            if std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
                let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
                let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
                waiting.extend(entries.map(|e| e.path()));
            }
        }
        std::fs::remove_dir_all(folder).map_err(|_| why)
    }
    #[cfg(not(unix))]
    Err(why)
}

/// The file that a Sorite holds locked in a folder it keeps for longer than
/// one run.
pub(crate) const LOCK: &str = "in-use";

/// Whether the lock file of `folder` is held; `None` when it has none.
pub(crate) fn lock_of(folder: &Path) -> Option<bool> {
    let file = std::fs::File::open(folder.join(LOCK)).ok()?;
    Some(file.try_lock().is_err())
}

/// Folders of `builder` can be opened by this user only: without this,
/// everybody on the machine can read what is in one.
pub(crate) fn owner_only<'b, 'p, 's>(
    builder: &'b mut tempfile::Builder<'p, 's>,
) -> &'b mut tempfile::Builder<'p, 's> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_for_a_tool_is_in_the_cache_and_old_ones_go() {
        let cache = tempfile::tempdir().unwrap();
        let runs = cache.path().join("runs");
        let (old, other) = (runs.join("sorite-old-1"), runs.join("notes"));
        for dir in [&old, &other] {
            std::fs::create_dir_all(dir).unwrap();
            let when = std::time::SystemTime::now() - LEFT_BEHIND - Duration::from_secs(60);
            // A folder is opened as a file only on Unix.
            #[cfg(unix)]
            std::fs::File::open(dir)
                .unwrap()
                .set_modified(when)
                .unwrap();
            let _ = when;
        }
        let one = private_folder(cache.path(), "sorite-packages-").unwrap();
        let two = private_folder(cache.path(), "sorite-packages-").unwrap();
        assert!(one.path().starts_with(&runs) && two.path().starts_with(&runs));
        assert_ne!(one.path(), two.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            for dir in [&runs, one.path()] {
                assert_eq!(std::fs::metadata(dir).unwrap().mode() & 0o077, 0);
            }
            assert!(!old.exists());
        }
        // Only Sorite's own folders are deleted.
        assert!(other.exists());
        let path = one.path().to_owned();
        drop(one);
        assert!(!path.exists());
    }

    /// Only where the test does not run as the administrator, who can
    /// remove everything, does this say something.
    #[cfg(unix)]
    #[test]
    fn a_folder_nothing_can_be_removed_from_goes_too() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        let made = dir.path().join("made");
        for folder in [&elsewhere, &made.join("a/b")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("file"), "x").unwrap();
        }
        std::os::unix::fs::symlink(&elsewhere, made.join("a/link")).unwrap();
        let locked = std::fs::Permissions::from_mode(0o500);
        for folder in [made.join("a/b"), made.join("a"), elsewhere.clone()] {
            std::fs::set_permissions(folder, locked.clone()).unwrap();
        }
        remove_folder(&made).unwrap();
        assert!(!made.exists());
        // What a link leads to is as it was.
        let mode = std::fs::metadata(&elsewhere).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o500);
        assert!(elsewhere.join("file").is_file());
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}
