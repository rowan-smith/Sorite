//! Repository refresh benchmark (advisory, no gate): time the Git
//! provider's hardened status read of a generated repository against plain
//! `git status` on the same repository.
//!
//! `cargo run --release -p ide-vcs --example status_bench -- [FILES] [CHANGED] [RUNS]`
//! (defaults 20000, 200, 15). Prints one JSON object.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use ide_vcs::git::{GitProvider, GlobalExcludes};
use ide_vcs::{Cancel, StatusContext, VcsProvider};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=b",
            "-c",
            "user.email=b@b",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git")
        .status
        .success();
    assert!(ok, "git {args:?}");
}

fn percentiles(mut v: Vec<f64>) -> String {
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f64| v[((v.len() as f64 - 1.0) * p).round() as usize];
    format!(
        r#"{{"p50_ms": {:.1}, "p95_ms": {:.1}, "max_ms": {:.1}, "runs": {}}}"#,
        at(0.5),
        at(0.95),
        at(1.0),
        v.len()
    )
}

fn main() {
    let args: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("number"))
        .collect();
    let files = args.first().copied().unwrap_or(20_000);
    let changed = args.get(1).copied().unwrap_or(200);
    let runs = args.get(2).copied().unwrap_or(15);
    let dir = tempfile::tempdir().expect("temp");
    let ws = dir.path().join("ws");
    for i in 0..files {
        let sub = ws.join(format!("d{}", i / 200));
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join(format!("f{i}.txt")), format!("line {i}\n")).unwrap();
    }
    git(&ws, &["init", "-q"]);
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-qm", "files"]);
    for i in 0..changed {
        let p = ws.join(format!("d{}", i / 200)).join(format!("f{i}.txt"));
        std::fs::write(p, format!("changed {i}\n")).unwrap();
    }
    let provider = GitProvider::discovered(GlobalExcludes::None);
    let repo = ide_vcs::git::probe(&ws).remove(0);
    let ctx = StatusContext {
        supervisor: ide_process::Supervisor::new(),
        workspace: ws.clone(),
        max_files: 10_000,
        cancel: Cancel::new(),
    };
    let (mut sorite, mut plain) = (Vec::new(), Vec::new());
    for _ in 0..runs {
        let t = Instant::now();
        let report = provider.status(&repo, &ctx).expect("status");
        sorite.push(t.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(report.files.len(), changed);
        let t = Instant::now();
        git(
            &ws,
            &["status", "--porcelain=v2", "-z", "--untracked-files=normal"],
        );
        plain.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!(
        r#"{{"metric": "repository_refresh", "files": {files}, "changed": {changed}, "provider_status": {}, "plain_git_status": {}}}"#,
        percentiles(sorite),
        percentiles(plain)
    );
}
