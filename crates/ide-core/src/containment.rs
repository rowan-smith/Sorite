//! Process containment for agent-held trees (ADR 0102): the supervisor
//! program the application configures at start. Agent-held processes are
//! refused while none is configured.

/// The supervisor's entry point (the application's `--process-supervisor`).
#[cfg(unix)]
pub use ide_process::contained::supervisor::main as supervisor_main;
#[cfg(unix)]
pub use ide_process::contained::{SupervisorProgram, set_supervisor_program, supervisor_program};

/// Tests: use the `ide-process-supervisor` binary of this build (built on
/// first use), unless a supervisor is configured already.
#[cfg(any(test, feature = "testing"))]
pub fn use_test_supervisor() {
    #[cfg(unix)]
    {
        if supervisor_program().is_some() {
            return;
        }
        let exe = std::env::current_exe().expect("test executable");
        let dir = exe
            .parent()
            .and_then(std::path::Path::parent)
            .expect("target folder");
        let path = dir.join("ide-process-supervisor");
        if !path.exists() {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let status = std::process::Command::new(cargo)
                .args([
                    "build",
                    "-p",
                    "ide-process",
                    "--bin",
                    "ide-process-supervisor",
                ])
                .status()
                .expect("cargo");
            assert!(status.success(), "could not build the test supervisor");
        }
        set_supervisor_program(Some(SupervisorProgram {
            program: path,
            args: Vec::new(),
        }));
    }
}
