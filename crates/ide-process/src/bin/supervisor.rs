//! The agent process supervisor as a standalone binary, for tests (the
//! application runs the same code as `sorite --process-supervisor`).

fn main() {
    #[cfg(unix)]
    std::process::exit(ide_process::contained::supervisor::main());
    #[cfg(not(unix))]
    std::process::exit(1);
}
