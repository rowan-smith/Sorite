//! How Sorite was started, and the opt-in import of the login shell's
//! environment. A desktop launch inherits a short `PATH`; tools that a
//! terminal finds through shell profiles are missing. Discovery probes
//! known locations first, so most tools are found without any shell.
//! When the user enables it, the user's own login shell runs once with a
//! fixed command, no input, a timeout and bounded output; nothing from a
//! workspace runs, and the result is kept for the session only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::host::{Host, RunLimits, RunOutcome, Runner};
use crate::model::Os;

/// How the process was started, judged from its environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LaunchKind {
    /// From a terminal: `PATH` is the shell's.
    Terminal,
    /// From the desktop (launcher, dock, file manager).
    Desktop,
    Unknown,
}

/// What diagnostics show about the launch.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LaunchEnvironment {
    pub kind: LaunchKind,
    /// The login shell (Unix `SHELL`).
    pub shell: Option<PathBuf>,
    pub path: Vec<PathBuf>,
}

impl LaunchEnvironment {
    pub fn of(host: &Host) -> Self {
        let kind = if host.os == Os::Windows {
            // Windows desktop and terminal launches share the user's PATH.
            LaunchKind::Unknown
        } else if host.var("TERM").is_some_and(|t| t != "dumb")
            || host.var("TERM_PROGRAM").is_some()
        {
            LaunchKind::Terminal
        } else if host.var("XDG_CURRENT_DESKTOP").is_some()
            || host.var("DESKTOP_STARTUP_ID").is_some()
            || host
                .var("XPC_SERVICE_NAME")
                .is_some_and(|s| s.starts_with("application."))
        {
            LaunchKind::Desktop
        } else {
            LaunchKind::Unknown
        };
        Self {
            kind,
            shell: host
                .var("SHELL")
                .map(PathBuf::from)
                .filter(|p| crate::host::is_absolute(host.os, p)),
            path: host.path.clone(),
        }
    }

    /// `program` in this launch environment's `PATH` (absolute entries
    /// only), for a program no probe describes, such as a language server
    /// an extension declares. The service built this `PATH`, so callers
    /// outside this crate never search the process environment.
    pub fn find(&self, program: &str) -> Option<PathBuf> {
        let path = std::env::join_paths(&self.path).ok()?;
        crate::path_search::find_on_path(program, Some(&path))
    }
}

/// Bounds of the shell import.
pub const SHELL_LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(5),
    max_bytes: 1024 * 1024,
};

/// Why the import gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImportError {
    /// Windows, or no `SHELL`.
    Unsupported(String),
    TimedOut,
    TooLarge,
    Failed(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(why) => write!(f, "not available: {why}"),
            Self::TimedOut => write!(
                f,
                "the login shell did not finish within {} s",
                SHELL_LIMITS.timeout.as_secs()
            ),
            Self::TooLarge => write!(
                f,
                "the login shell printed more than {} KiB",
                SHELL_LIMITS.max_bytes / 1024
            ),
            Self::Failed(why) => write!(f, "the login shell failed: {why}"),
        }
    }
}

/// The imported environment. Values stay in memory; `Debug` shows names.
#[derive(Clone, PartialEq, Eq)]
pub struct Imported {
    pub shell: PathBuf,
    pub variables: BTreeMap<String, String>,
    pub path: Vec<PathBuf>,
    pub took: Duration,
}

impl std::fmt::Debug for Imported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Imported")
            .field("shell", &self.shell)
            .field("variables", &self.variables.len())
            .field("path", &self.path)
            .field("took", &self.took)
            .finish()
    }
}

/// The fixed command run in the login shell: a non-interactive login
/// shell printing its environment NUL-separated.
pub fn shell_arguments() -> Vec<String> {
    vec!["-l".into(), "-c".into(), "/usr/bin/env -0".into()]
}

/// Run the user's login shell once and read its environment.
pub fn import_login_shell(host: &Host, runner: &dyn Runner) -> Result<Imported, ImportError> {
    if host.os == Os::Windows {
        return Err(ImportError::Unsupported(
            "Windows has no login shell; PATH comes from the user's settings".into(),
        ));
    }
    let shell = LaunchEnvironment::of(host)
        .shell
        .ok_or_else(|| ImportError::Unsupported("SHELL is not set".into()))?;
    import_from(&shell, host, runner)
}

/// [`import_login_shell`] with a given shell.
pub fn import_from(
    shell: &Path,
    host: &Host,
    runner: &dyn Runner,
) -> Result<Imported, ImportError> {
    import_with_limits(shell, host, runner, SHELL_LIMITS)
}

/// [`import_from`] with other bounds (tests).
pub fn import_with_limits(
    shell: &Path,
    host: &Host,
    runner: &dyn Runner,
    limits: RunLimits,
) -> Result<Imported, ImportError> {
    let started = std::time::Instant::now();
    let stdout = match runner.run(shell, &shell_arguments(), limits) {
        RunOutcome::Done {
            success: true,
            stdout,
        } => stdout,
        RunOutcome::Done { success: false, .. } => {
            return Err(ImportError::Failed("it exited with an error".into()));
        }
        RunOutcome::TimedOut => return Err(ImportError::TimedOut),
        RunOutcome::TooLarge => return Err(ImportError::TooLarge),
        RunOutcome::Failed(why) => return Err(ImportError::Failed(why)),
    };
    let variables = parse_env(&stdout);
    if variables.is_empty() {
        return Err(ImportError::Failed("it printed no environment".into()));
    }
    let path = variables
        .get("PATH")
        .map(|p| host.split_path(p))
        .unwrap_or_default();
    Ok(Imported {
        shell: shell.to_path_buf(),
        variables,
        path,
        took: started.elapsed(),
    })
}

/// `NAME=value` entries separated by NUL. Profile noise printed before
/// the environment (banners) ends up before the first entry's name, on
/// earlier lines, and is dropped.
pub fn parse_env(bytes: &[u8]) -> BTreeMap<String, String> {
    bytes
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let entry = String::from_utf8_lossy(entry);
            let (name, value) = entry.split_once('=')?;
            let name = name
                .rsplit('\n')
                .next()
                .unwrap_or(name)
                .trim_end_matches('\r');
            let valid = !name.is_empty()
                && name.len() <= 256
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            valid.then(|| (name.to_owned(), value.to_owned()))
        })
        .take(4096)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Arch;

    struct Fake(RunOutcome);
    impl Runner for Fake {
        fn run(&self, _: &Path, args: &[String], limits: RunLimits) -> RunOutcome {
            assert_eq!(args, shell_arguments().as_slice());
            assert_eq!(limits, SHELL_LIMITS);
            self.0.clone()
        }
    }

    fn host(env: &[(&str, &str)]) -> Host {
        Host::new(
            Os::Linux,
            Some(Arch::X86_64),
            Some("/home/u".into()),
            env.iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn find_searches_only_absolute_entries_of_the_launch_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = format!("my-server{}", std::env::consts::EXE_SUFFIX);
        std::fs::write(dir.path().join(&file), "").unwrap();
        let mut env = LaunchEnvironment::of(&host(&[]));
        env.path = vec![PathBuf::from("relative"), dir.path().to_path_buf()];
        assert_eq!(env.find("my-server"), Some(dir.path().join(&file)));
        assert_eq!(env.find("other"), None);
        env.path = vec![PathBuf::from("relative")];
        assert_eq!(env.find("my-server"), None);
    }

    #[test]
    fn launch_kind_from_the_environment() {
        assert_eq!(
            LaunchEnvironment::of(&host(&[("TERM", "xterm")])).kind,
            LaunchKind::Terminal
        );
        assert_eq!(
            LaunchEnvironment::of(&host(&[("XDG_CURRENT_DESKTOP", "GNOME")])).kind,
            LaunchKind::Desktop
        );
        assert_eq!(
            LaunchEnvironment::of(&host(&[("TERM", "dumb")])).kind,
            LaunchKind::Unknown
        );
    }

    #[test]
    fn shell_import_reads_nul_separated_output_and_reports_failures() {
        let h = host(&[("SHELL", "/bin/zsh")]);
        let out =
            b"Welcome banner\nPATH=/home/u/.nvm/bin:/usr/bin\0HOME=/home/u\0MULTI=a\nb\0".to_vec();
        let imported = import_login_shell(
            &h,
            &Fake(RunOutcome::Done {
                success: true,
                stdout: out,
            }),
        )
        .unwrap();
        assert_eq!(
            imported.path,
            vec![PathBuf::from("/home/u/.nvm/bin"), PathBuf::from("/usr/bin")]
        );
        assert_eq!(
            imported.variables.get("MULTI").map(String::as_str),
            Some("a\nb")
        );
        assert!(!imported.variables.keys().any(|k| k.contains("banner")));
        assert_eq!(imported.variables.len(), 3);
        assert!(
            !format!("{imported:?}").contains("/home/u\""),
            "values are not shown"
        );

        let fails = |o| import_login_shell(&h, &Fake(o)).unwrap_err();
        assert_eq!(fails(RunOutcome::TimedOut), ImportError::TimedOut);
        assert_eq!(fails(RunOutcome::TooLarge), ImportError::TooLarge);
        assert!(matches!(
            fails(RunOutcome::Done {
                success: false,
                stdout: vec![]
            }),
            ImportError::Failed(_)
        ));
        assert!(matches!(
            fails(RunOutcome::Done {
                success: true,
                stdout: b"no env here".to_vec()
            }),
            ImportError::Failed(_)
        ));
        assert!(matches!(
            import_login_shell(&host(&[]), &Fake(RunOutcome::TimedOut)),
            Err(ImportError::Unsupported(_))
        ));
    }
}
