//! Test helper: a parent without a console, as the released application is
//! on Windows (GUI subsystem). It starts one supervised program and writes
//! what happened to a file, because it has no console to print to.
//!
//! `ide-gui-parent <report-file> [--kill-after-ms N] <program> [args...]`
//!
//! Report lines: `started`, `code=<n>`, `reason=<ExitReason>`,
//! `stdout=<text>`, or `error=<SpawnError>`, then
//! `launches=<n> failed_to_start=<n>` from the process-wide counters.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::fmt::Write as _;
use std::time::Duration;

use ide_process::{EnvPolicy, OutputMode, Owner, ProcessSpec, Supervisor};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(report) = args.next() else {
        std::process::exit(2);
    };
    let mut rest: Vec<_> = args.collect();
    let mut kill_after = None;
    if rest.first().is_some_and(|a| a == "--kill-after-ms") && rest.len() > 2 {
        kill_after = rest[1]
            .to_str()
            .and_then(|n| n.parse().ok())
            .map(Duration::from_millis);
        rest.drain(..2);
    }
    let mut out = String::new();
    if rest.is_empty() {
        out.push_str("error=no program\n");
    } else {
        let program = rest.remove(0);
        let mut spec = ProcessSpec::new(
            program,
            std::env::temp_dir(),
            Owner {
                workspace: std::env::temp_dir(),
                provider: "gui-parent-test".into(),
                operation: 1,
            },
        )
        .args(rest);
        // PowerShell needs more than the toolchain allowlist; the console
        // policy does not depend on the environment.
        spec.env_policy = EnvPolicy::InheritWithoutSecrets;
        spec.stdout = OutputMode::Capture { limit: 64 * 1024 };
        spec.deadline = Some(Duration::from_secs(60));
        let supervisor = Supervisor::new();
        match supervisor.spawn(spec, None) {
            Ok(handle) => {
                out.push_str("started\n");
                if let Some(wait) = kill_after {
                    std::thread::sleep(wait);
                    handle.kill();
                }
                match handle.wait_timeout(Duration::from_secs(90)) {
                    Some(r) => {
                        let _ = writeln!(out, "code={:?}", r.code);
                        let _ = writeln!(out, "reason={:?}", r.reason);
                        let _ =
                            writeln!(out, "stdout={}", String::from_utf8_lossy(&r.stdout).trim());
                    }
                    None => out.push_str("error=did not finish\n"),
                }
            }
            Err(e) => {
                let _ = writeln!(out, "error={e}");
            }
        }
        let live = supervisor.shutdown(Duration::from_secs(5));
        let _ = writeln!(out, "left_running={live}");
    }
    let stats = ide_process::launch_stats();
    let _ = writeln!(
        out,
        "launches={} failed_to_start={}",
        stats.launched, stats.failed_to_start
    );
    let _ = std::fs::write(report, out);
}
