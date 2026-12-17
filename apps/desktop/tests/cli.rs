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
