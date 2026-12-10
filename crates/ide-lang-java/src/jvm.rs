//! JVM launch and attach plans: what Sorite would start or connect to,
//! as data. No debugger runs here: the Java debug adapter is task 019,
//! which turns these plans into a debug session. Until then they are
//! checked and shown, never claimed as debugging.
//!
//! A debug launch listens with JDWP on the loopback interface only, on a
//! port the JVM picks, and an attach plan refuses any host but loopback:
//! JDWP has no authentication, so a JDWP port reachable from the network
//! is remote code execution.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProviderError};

/// How a JVM is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JvmLaunch {
    /// `<JDK>/bin/java` of the project's JDK.
    pub java: PathBuf,
    pub main_class: String,
    pub class_path: Vec<PathBuf>,
    pub vm_args: Vec<String>,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Suspend at start and listen for a debugger (019).
    pub debug: bool,
}

/// Where a debugger would attach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JvmAttach {
    pub host: String,
    pub port: u16,
}

/// The JDWP agent option for a debug launch: loopback, port chosen by
/// the JVM (it prints it), suspended until a debugger attaches.
pub const JDWP_AGENT: &str =
    "-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:0";

fn is_identifier(part: &str) -> bool {
    let mut chars = part.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

/// A fully qualified class name (`shop.app.Main`).
pub fn is_class_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 512 && name.split('.').all(is_identifier)
}

/// A launch plan for `main_class` with the JDK at `jdk_home`.
pub fn launch(
    jdk_home: &Path,
    main_class: &str,
    class_path: Vec<PathBuf>,
    args: Vec<String>,
    cwd: &Path,
    debug: bool,
) -> Result<JvmLaunch, ProviderError> {
    if !is_class_name(main_class) {
        return Err(ProviderError::Invalid(format!(
            "`{main_class}` is not a Java class name"
        )));
    }
    if let Some(bad) = class_path.iter().find(|p| !p.is_absolute()) {
        return Err(ProviderError::Invalid(format!(
            "class path entry {} is not absolute",
            bad.display()
        )));
    }
    let java = jdk_home
        .join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" });
    if !java.is_file() {
        return Err(ProviderError::Failed(format!(
            "{} has no java program",
            jdk_home.display()
        )));
    }
    Ok(JvmLaunch {
        java,
        main_class: main_class.to_owned(),
        class_path,
        vm_args: Vec::new(),
        args,
        cwd: cwd.to_path_buf(),
        debug,
    })
}

impl JvmLaunch {
    /// The command line: options, class path, main class, then the
    /// program's arguments (never parsed by the JVM).
    pub fn invocation(&self) -> Invocation {
        let mut args = Vec::new();
        if self.debug {
            args.push(JDWP_AGENT.to_owned());
        }
        args.extend(self.vm_args.iter().cloned());
        if !self.class_path.is_empty()
            && let Ok(joined) = std::env::join_paths(&self.class_path)
        {
            args.push("-cp".into());
            args.push(joined.to_string_lossy().into_owned());
        }
        args.push(self.main_class.clone());
        args.extend(self.args.iter().cloned());
        Invocation {
            program: self.java.clone(),
            args,
            cwd: self.cwd.clone(),
            env: BTreeMap::new(),
        }
    }
}

/// An attach plan; only loopback hosts are accepted.
pub fn attach(host: &str, port: u16) -> Result<JvmAttach, ProviderError> {
    let loopback = matches!(host, "localhost" | "::1") || host.starts_with("127.");
    if !loopback {
        return Err(ProviderError::Invalid(format!(
            "attaching to {host} is refused: JDWP has no authentication, so only this computer (127.0.0.1) is allowed"
        )));
    }
    if port == 0 {
        return Err(ProviderError::Invalid("a JDWP port is needed".into()));
    }
    Ok(JvmAttach {
        host: host.to_owned(),
        port,
    })
}

/// The port a JVM started with [`JDWP_AGENT`] prints:
/// `Listening for transport dt_socket at address: 40123`.
pub fn listening_port(line: &str) -> Option<u16> {
    line.strip_prefix("Listening for transport dt_socket at address:")?
        .trim()
        .rsplit(':')
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_jdk() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(
            bin.join(if cfg!(windows) { "java.exe" } else { "java" }),
            "",
        )
        .unwrap();
        dir
    }

    #[test]
    fn a_debug_launch_listens_on_loopback_and_keeps_program_arguments_last() {
        let jdk = fake_jdk();
        let classes = jdk.path().join("classes");
        let plan = launch(
            jdk.path(),
            "shop.app.Main",
            vec![classes.clone()],
            vec!["-cp".into(), "--x".into()],
            jdk.path(),
            true,
        )
        .unwrap();
        let inv = plan.invocation();
        assert_eq!(inv.args[0], JDWP_AGENT);
        assert!(JDWP_AGENT.contains("address=127.0.0.1:0"));
        assert_eq!(inv.args[1], "-cp");
        assert_eq!(inv.args[2], classes.to_string_lossy());
        assert_eq!(&inv.args[3..], ["shop.app.Main", "-cp", "--x"]);
        let run = launch(
            jdk.path(),
            "Main",
            Vec::new(),
            Vec::new(),
            jdk.path(),
            false,
        )
        .unwrap();
        assert_eq!(run.invocation().args, ["Main"]);
    }

    #[test]
    fn bad_class_names_relative_paths_and_missing_java_are_refused() {
        let jdk = fake_jdk();
        for name in ["", "a b", "-version", "shop..Main", "1x.Main"] {
            assert!(
                launch(jdk.path(), name, Vec::new(), Vec::new(), jdk.path(), false).is_err(),
                "{name}"
            );
        }
        assert!(
            launch(
                jdk.path(),
                "A",
                vec!["rel".into()],
                Vec::new(),
                jdk.path(),
                false
            )
            .is_err()
        );
        let empty = tempfile::tempdir().unwrap();
        assert!(
            launch(
                empty.path(),
                "A",
                Vec::new(),
                Vec::new(),
                empty.path(),
                false
            )
            .is_err()
        );
    }

    #[test]
    fn attach_is_loopback_only() {
        assert!(attach("127.0.0.1", 5005).is_ok());
        assert!(attach("localhost", 5005).is_ok());
        assert!(attach("10.0.0.2", 5005).is_err());
        assert!(attach("example.com", 5005).is_err());
        assert!(attach("127.0.0.1", 0).is_err());
        assert_eq!(
            listening_port("Listening for transport dt_socket at address: 40123"),
            Some(40123)
        );
        assert_eq!(
            listening_port("Listening for transport dt_socket at address: 127.0.0.1:5005"),
            Some(5005)
        );
    }
}
