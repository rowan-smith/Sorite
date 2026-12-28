//! The command line before any window: `--version` tells a tester what
//! they unpacked without a display, a session or a configuration folder
//! (Phase 3 038).

use std::process::Command;

#[test]
fn version_prints_the_build_summary_without_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sorite"))
        .arg("--version")
        // No display and an empty configuration folder: nothing may need them.
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("SORITE_CONFIG_DIR", dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let summary = ide_core::startup::build_info().summary();
    assert_eq!(text.trim_end(), format!("Sorite {summary}"));
    assert!(text.starts_with(&format!("Sorite {}", env!("CARGO_PKG_VERSION"))));
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "nothing written to the configuration folder"
    );
}

/// jemalloc with the settings of ADR 0119, compiled in: nothing has to be
/// set to start Sorite, and there is nothing that other programs inherit.
/// The variable here only asks for a report at the end.
#[cfg(all(target_os = "linux", feature = "jemalloc"))]
#[test]
fn the_allocator_has_the_settings_of_the_decision() {
    let out = Command::new(env!("CARGO_BIN_EXE_sorite"))
        .arg("--version")
        .env("MALLOC_CONF", "stats_print:true")
        .output()
        .unwrap();
    assert!(out.status.success());
    let report = String::from_utf8_lossy(&out.stderr);
    for setting in [
        "opt.background_thread: true",
        "opt.dirty_decay_ms: 1000",
        "opt.muzzy_decay_ms: 0",
    ] {
        assert!(report.contains(setting), "{setting} is missing: {report}");
    }
}
