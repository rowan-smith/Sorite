//! The login-shell import with real processes (Unix): fake shells are
//! small scripts; the last test runs the system's own `/bin/sh`.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_toolchains::host::RunLimits;
use ide_toolchains::launch::{ImportError, import_with_limits};
use ide_toolchains::{Host, SupervisedRunner};

const LIMITS: RunLimits = RunLimits {
    timeout: Duration::from_millis(800),
    max_bytes: 64 * 1024,
};

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn runner() -> SupervisedRunner {
    SupervisedRunner::new(Arc::new(ide_process::Supervisor::new()))
}

#[test]
fn slow_large_failing_and_interactive_shells_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let host = Host::current();
    let r = runner();
    let started = Instant::now();
    let slow = script(dir.path(), "slow", "sleep 30");
    assert_eq!(
        import_with_limits(&slow, &host, &r, LIMITS),
        Err(ImportError::TimedOut)
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "killed at the deadline"
    );

    let big = script(
        dir.path(),
        "big",
        "while :; do printf 'A=%01000d\\0' 0; done",
    );
    assert_eq!(
        import_with_limits(&big, &host, &r, LIMITS),
        Err(ImportError::TooLarge)
    );

    let failing = script(dir.path(), "failing", "exit 3");
    assert!(matches!(
        import_with_limits(&failing, &host, &r, LIMITS),
        Err(ImportError::Failed(_))
    ));

    // A shell that waits for input gets none: it reads end of file.
    let reads = script(dir.path(), "reads", "read line; printf 'PATH=/x/bin\\0'");
    let imported = import_with_limits(&reads, &host, &r, LIMITS).unwrap();
    assert_eq!(imported.path, vec![PathBuf::from("/x/bin")]);
}

#[test]
fn the_system_shell_gives_its_environment() {
    let sh = Path::new("/bin/sh");
    if !sh.exists() || !Path::new("/usr/bin/env").exists() {
        eprintln!("no /bin/sh or /usr/bin/env: skipped");
        return;
    }
    let host = Host::current();
    let imported = import_with_limits(
        sh,
        &host,
        &runner(),
        RunLimits {
            timeout: Duration::from_secs(10),
            max_bytes: 1024 * 1024,
        },
    )
    .unwrap();
    assert!(imported.variables.contains_key("PATH"), "{imported:?}");
    assert!(!imported.path.is_empty());
}
