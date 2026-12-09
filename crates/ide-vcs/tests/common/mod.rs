#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ide_vcs::{Cancel, StatusContext};

/// Run the fixture Git (not the provider): no system or user
/// configuration, a fixed identity, local file transport allowed.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "protocol.file.allow=always",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join(".xdg"))
        .output()
        .expect("these tests need git on PATH");
    assert!(
        out.status.success(),
        "git {args:?} in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A canonical temporary folder.
pub fn temp() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_vcs::git::canonicalize(dir.path()).unwrap();
    (dir, base)
}

/// A repository with one commit.
pub fn repo(path: &Path) {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-q"]);
    write(&path.join("README.md"), "hello\n");
    git(path, &["add", "."]);
    git(path, &["commit", "-q", "-m", "init"]);
}

pub fn ctx(workspace: &Path) -> StatusContext {
    StatusContext {
        supervisor: ide_process::Supervisor::new(),
        workspace: workspace.to_path_buf(),
        max_files: 10_000,
        cancel: Cancel::new(),
    }
}
