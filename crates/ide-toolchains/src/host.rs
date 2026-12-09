//! The machine discovery runs on: system, architecture, home folder,
//! environment, `PATH`; and the two ways discovery may ask the system
//! something: running a fixed program ([`Runner`]) and reading the
//! Windows registry ([`Registry`]). Tests replace all of them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::model::{Arch, Os};

/// The machine, as discovery sees it. Environment values are kept in
/// memory only and never shown: `Debug` prints their number.
#[derive(Clone)]
pub struct Host {
    pub os: Os,
    pub arch: Option<Arch>,
    pub home: Option<PathBuf>,
    env: BTreeMap<String, String>,
    /// This process's `PATH`.
    pub path: Vec<PathBuf>,
    /// `PATH` of the imported login shell, when the user enabled it.
    pub login_path: Vec<PathBuf>,
    /// Where the system's own folders (`/usr/bin`, `/opt/homebrew/bin`,
    /// a probe's literal `/usr/lib/jvm/*`…) are looked for instead of `/`
    /// (tests describe a machine there). Paths reached through `~` or a
    /// variable are not moved.
    pub system_root: Option<PathBuf>,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("os", &self.os)
            .field("arch", &self.arch)
            .field("home", &self.home)
            .field("variables", &self.env.len())
            .field("path", &self.path)
            .field("login_path", &self.login_path)
            .field("system_root", &self.system_root)
            .finish()
    }
}

impl Host {
    /// This process.
    pub fn current() -> Self {
        let env: BTreeMap<String, String> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        let home = home_of(Os::current(), &env);
        Self::new(Os::current(), Arch::current(), home, env)
    }

    /// A described machine (tests, or another environment).
    pub fn new(
        os: Os,
        arch: Option<Arch>,
        home: Option<PathBuf>,
        env: BTreeMap<String, String>,
    ) -> Self {
        let mut host = Self {
            os,
            arch,
            home,
            env,
            path: Vec::new(),
            login_path: Vec::new(),
            system_root: None,
        };
        host.path = host
            .var("PATH")
            .map(|p| host.split_path(p))
            .unwrap_or_default();
        host
    }

    /// Set a variable probes may use (`SORITE_TOOLCHAINS`, the managed
    /// installations' folder).
    pub fn set_var(&mut self, name: &str, value: &str) {
        self.env.insert(name.to_owned(), value.to_owned());
    }

    /// An environment variable (names ignore case on Windows).
    pub fn var(&self, name: &str) -> Option<&str> {
        let found = if self.os == Os::Windows {
            self.env
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        } else {
            self.env.get(name)
        };
        found.map(String::as_str).filter(|v| !v.is_empty())
    }

    /// Absolute folders of a `PATH`-style list.
    pub fn split_path(&self, value: &str) -> Vec<PathBuf> {
        let separator = if self.os == Os::Windows { ';' } else { ':' };
        let mut out: Vec<PathBuf> = Vec::new();
        for part in value.split(separator).filter(|p| !p.is_empty()) {
            let dir = PathBuf::from(part);
            if is_absolute(self.os, &dir) && !out.contains(&dir) {
                out.push(dir);
            }
        }
        out
    }

    /// Executable file names for `name` on this system.
    pub fn executable_names(&self, name: &str) -> Vec<(String, bool)> {
        if self.os == Os::Windows {
            vec![
                (format!("{name}.exe"), false),
                (format!("{name}.cmd"), true),
                (format!("{name}.bat"), true),
            ]
        } else {
            vec![(name.to_owned(), false)]
        }
    }
}

fn home_of(os: Os, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let key = if os == Os::Windows {
        "USERPROFILE"
    } else {
        "HOME"
    };
    env.get(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| is_absolute(os, p))
}

/// `Path::is_absolute` for `os` (a Windows path checked on Linux, in
/// tests, must still count).
pub fn is_absolute(os: Os, path: &Path) -> bool {
    if os == Os::Windows {
        let s = path.to_string_lossy();
        let b = s.as_bytes();
        (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
            || s.starts_with("\\\\")
            || path.is_absolute()
    } else {
        // `/usr/bin` is absolute on a described Unix machine even when
        // this process runs on Windows (tests), as is this process's own
        // absolute path.
        path.to_string_lossy().starts_with('/') || path.is_absolute()
    }
}

/// Bounds of one program run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunLimits {
    pub timeout: Duration,
    pub max_bytes: usize,
}

/// What a run gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    Done { success: bool, stdout: Vec<u8> },
    TimedOut,
    TooLarge,
    Failed(String),
}

/// Runs a program with fixed arguments, supervised.
pub trait Runner: Send + Sync {
    fn run(&self, program: &Path, args: &[String], limits: RunLimits) -> RunOutcome;
}

/// The real runner: `ide-process` supervision (process tree owned and
/// killed at the deadline, minimal environment, null input, output
/// captured up to the limit), started in the temporary folder.
#[derive(Debug, Clone)]
pub struct SupervisedRunner {
    supervisor: Arc<ide_process::Supervisor>,
}

impl SupervisedRunner {
    pub fn new(supervisor: Arc<ide_process::Supervisor>) -> Self {
        Self { supervisor }
    }
}

impl Runner for SupervisedRunner {
    fn run(&self, program: &Path, args: &[String], limits: RunLimits) -> RunOutcome {
        let mut spec = ide_process::ProcessSpec::new(
            program,
            std::env::temp_dir(),
            ide_process::Owner {
                workspace: PathBuf::new(),
                provider: "toolchains".into(),
                operation: 0,
            },
        )
        .args(args);
        spec.stdout = ide_process::OutputMode::Capture {
            limit: limits.max_bytes,
        };
        spec.deadline = Some(limits.timeout);
        let handle = match self.supervisor.spawn(spec, None) {
            Ok(handle) => handle,
            Err(e) => return RunOutcome::Failed(e.to_string()),
        };
        let Some(report) = handle.wait_timeout(limits.timeout + Duration::from_secs(2)) else {
            handle.kill();
            return RunOutcome::TimedOut;
        };
        // Output past the limit is drained, so a program that never
        // stops printing runs to the deadline: report the size first.
        match report.reason {
            _ if report.stdout_truncated => RunOutcome::TooLarge,
            ide_process::ExitReason::DeadlineExceeded => RunOutcome::TimedOut,
            _ => RunOutcome::Done {
                success: report.success,
                stdout: report.stdout,
            },
        }
    }
}

/// The Windows registry, read-only.
pub trait Registry: Send + Sync {
    /// Names of the subkeys of `key`.
    fn subkeys(&self, key: &str) -> Vec<String>;
    /// A value of `key` (empty `name`: the default value).
    fn value(&self, key: &str, name: &str) -> Option<String>;
}

/// The registry through `reg.exe query` (fixed system program, run with
/// a runner, so it is supervised and bounded).
pub struct RegQuery<'a> {
    pub runner: &'a dyn Runner,
    pub reg: PathBuf,
}

impl std::fmt::Debug for RegQuery<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegQuery").field("reg", &self.reg).finish()
    }
}

const REG_LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_secs(3),
    max_bytes: 256 * 1024,
};

impl RegQuery<'_> {
    fn query(&self, args: Vec<String>) -> Option<String> {
        match self.runner.run(&self.reg, &args, REG_LIMITS) {
            RunOutcome::Done {
                success: true,
                stdout,
            } => Some(String::from_utf8_lossy(&stdout).into_owned()),
            _ => None,
        }
    }
}

impl Registry for RegQuery<'_> {
    fn subkeys(&self, key: &str) -> Vec<String> {
        let Some(out) = self.query(vec!["query".into(), key.into()]) else {
            return Vec::new();
        };
        parse_subkeys(key, &out)
    }

    fn value(&self, key: &str, name: &str) -> Option<String> {
        let args = if name.is_empty() {
            vec!["query".into(), key.into(), "/ve".into()]
        } else {
            vec!["query".into(), key.into(), "/v".into(), name.into()]
        };
        parse_value(&self.query(args)?)
    }
}

/// Subkey names from `reg query KEY` output: lines that are full key
/// paths below `key`.
pub fn parse_subkeys(key: &str, out: &str) -> Vec<String> {
    let tail = key.rsplit('\\').next().unwrap_or(key).to_ascii_lowercase();
    out.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("HKEY_"))
        .filter_map(|l| {
            let (parent, name) = l.rsplit_once('\\')?;
            (parent.to_ascii_lowercase().ends_with(&tail) && !name.is_empty())
                .then(|| name.to_owned())
        })
        .take(256)
        .collect()
}

/// The data of the first `NAME    REG_SZ    DATA` line.
pub fn parse_value(out: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let l = l.trim();
        let at = l.find("REG_SZ").or_else(|| l.find("REG_EXPAND_SZ"))?;
        let rest = l[at..].split_once(char::is_whitespace)?.1.trim();
        (!rest.is_empty()).then(|| rest.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_hide_values_and_split_their_path() {
        let env = BTreeMap::from([
            (
                "PATH".to_owned(),
                "/usr/bin::relative:/bin:/usr/bin".to_owned(),
            ),
            ("SECRET_TOKEN".to_owned(), "hunter2".to_owned()),
        ]);
        let host = Host::new(Os::Linux, Some(Arch::X86_64), Some("/home/u".into()), env);
        assert_eq!(
            host.path,
            vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")]
        );
        assert!(!format!("{host:?}").contains("hunter2"));
        let win = Host::new(
            Os::Windows,
            None,
            None,
            BTreeMap::from([("Path".to_owned(), r"C:\Windows;C:\Tools;rel".to_owned())]),
        );
        assert_eq!(win.var("PATH"), Some(r"C:\Windows;C:\Tools;rel"));
        assert_eq!(win.path.len(), 2);
    }

    #[test]
    fn reg_query_output_is_parsed() {
        let key = r"HKEY_CURRENT_USER\Software\Python\PythonCore";
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Python\\PythonCore\\3.12\r\nHKEY_CURRENT_USER\\Software\\Python\\PythonCore\\3.11\r\n";
        assert_eq!(parse_subkeys(key, out), vec!["3.12", "3.11"]);
        let value = "\r\nHKEY_CURRENT_USER\\...\\InstallPath\r\n    (Default)    REG_SZ    C:\\Users\\u\\Python312\\\r\n";
        assert_eq!(
            parse_value(value).as_deref(),
            Some("C:\\Users\\u\\Python312\\")
        );
    }
}
