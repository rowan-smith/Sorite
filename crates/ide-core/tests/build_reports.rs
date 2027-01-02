//! P4E-054: a build is asked for a report as an ordinary task, a report file
//! is read when somebody opens it, and nothing stays when the extension is
//! off. Cargo is the one that runs these tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::build_reports::tools::{Level, Tool, Why};
use ide_core::build_reports::{BUILD, EXTENSION, From, MAX_REPORTS, OPEN, VIEW};
use ide_core::config::ConfigPaths;
use ide_core::tasks::TaskId;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    ide: Ide,
    root: PathBuf,
    dir: tempfile::TempDir,
}

fn real(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("../../extensions/build-tools/build-detective/tests/real")
        .join(name)
}

fn open(on: bool, trust: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("shop");
    let file = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    file(
        "Cargo.toml",
        "[workspace]\nmembers = [\"app\", \"price\"]\nresolver = \"3\"\n",
    );
    file(
        "price/Cargo.toml",
        "[package]\nname = \"price\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    file("price/src/lib.rs", "pub fn of() -> u32 {\n    3\n}\n");
    file(
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [dependencies]\nprice = { path = \"../price\" }\n",
    );
    file(
        "app/src/main.rs",
        "fn main() {\n    println!(\"{}\", price::of());\n}\n",
    );
    for name in ["cargo-cold.html", "warm.binlog"] {
        fs::copy(real(name), root.join(name)).unwrap();
    }
    fs::copy(real("warm.binlog"), dir.path().join("outside.binlog")).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(trust).unwrap();
    ide.set_extension_enabled(EXTENSION, on).unwrap();
    Fixture { ide, root, dir }
}

fn settle(ide: &mut Ide) {
    let end = Instant::now() + Duration::from_secs(120);
    while ide.reading_build_report() || ide.build_report_run().is_some() {
        assert!(Instant::now() < end, "there is no report");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

fn whole_build(ide: &mut Ide) -> TaskId {
    ide.request_projects().unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let all = ide.builds_with_report();
        if let Some((id, _)) = all.iter().find(|(id, _)| id.0.ends_with("build")) {
            return id.clone();
        }
        assert!(Instant::now() < end, "no build: {all:?}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

#[test]
fn a_build_of_cargo_says_what_it_did_and_why() {
    let mut f = open(true, true);
    let build = whole_build(&mut f.ide);
    let run = f.ide.build_with_report(&build).unwrap();
    assert_eq!(f.ide.build_report_run(), Some(run));
    let why = f.ide.build_with_report(&build).unwrap_err();
    assert_eq!(why, "A build with a report is running.");
    settle(&mut f.ide);
    assert_eq!(f.ide.build_report_failure(), None);
    let first = f.ide.build_reports()[0].clone();
    assert!(matches!(&first.from, From::Build(_)));
    assert_eq!(first.report.tool, Tool::Cargo);
    assert_eq!((first.report.ok, first.report.fresh), (Some(true), Some(0)));
    assert_eq!(first.report.rows(Level::Package).len(), 2);

    fs::write(
        f.root.join("price/src/lib.rs"),
        "pub fn of() -> u32 {\n    4 + 1\n}\n",
    )
    .unwrap();
    f.ide.build_with_report(&build).unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.build_reports().len(), 2, "the one before stays");
    let second = f.ide.build_reports()[0].clone();
    let reasons = second.report.reasons.as_deref().unwrap();
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(matches!(reasons[0].why, Why::Newer { .. }), "{reasons:?}");
    let file = f
        .ide
        .build_report_file(&second, reasons[0].file.as_deref().unwrap(), None);
    assert_eq!(file, Some(f.root.join("price/src/lib.rs")));
    assert_eq!(reasons[1].why, Why::Needs("price".into()));

    // One that fails has a report too.
    fs::write(
        f.root.join("app/src/main.rs"),
        "fn main() { price::of(1) }\n",
    )
    .unwrap();
    f.ide.build_with_report(&build).unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.build_report_failure(), None);
    assert_eq!(f.ide.build_reports()[0].report.ok, Some(false));
    // The task itself was not changed.
    let config = f.ide.task_config(&build).unwrap();
    assert!(config.extra_args.is_empty());
}

#[test]
fn a_folder_without_trust_builds_nothing() {
    let mut f = open(true, false);
    let build = whole_build(&mut f.ide);
    assert!(f.ide.build_with_report(&build).is_err());
    assert!(f.ide.build_report_run().is_none());
    assert!(!f.root.join("target").exists());
    // A report that is there can be looked at: nothing runs for that.
    f.ide
        .open_build_report(&f.root.join("warm.binlog"))
        .unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.build_reports().len(), 1);
}

#[test]
fn a_report_file_is_read_when_it_is_opened() {
    let mut f = open(true, false);
    assert!(f.ide.build_reports().is_empty());
    let path = f.root.join("warm.binlog");
    f.ide.open_build_report(&path).unwrap();
    settle(&mut f.ide);
    let log = f.ide.build_reports()[0].clone();
    assert_eq!(log.report.tool, Tool::MsBuild);
    assert!(log.at.is_some());
    // The files of another machine are not looked for here.
    assert_eq!(f.ide.build_report_file(&log, "/etc/passwd", None), None);
    assert_eq!(
        f.ide.build_report_file(&log, "../outside.binlog", None),
        None
    );
    let near = f.root.join("app/app.csproj");
    let near = near.to_str();
    let main = f.ide.build_report_file(&log, "src/main.rs", near);
    assert_eq!(main, Some(f.root.join("app/src/main.rs")));

    f.ide
        .open_build_report(&f.root.join("cargo-cold.html"))
        .unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.build_reports()[0].report.tool, Tool::Cargo);
    // Opened again: one entry, as the file is now.
    f.ide.open_build_report(&path).unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.build_reports().len(), 2);
    assert_eq!(f.ide.build_reports()[0].report.tool, Tool::MsBuild);

    f.ide
        .open_build_report(&f.root.join("app/src/main.rs"))
        .unwrap();
    settle(&mut f.ide);
    let why = f.ide.build_report_failure().unwrap();
    assert!(why.starts_with("main.rs is no build report"), "{why}");
    let outside = f.dir.path().join("outside.binlog");
    assert!(f.ide.open_build_report(&outside).is_err());
    let around = f.root.join("../outside.binlog");
    assert!(f.ide.open_build_report(&around).is_err());
    #[cfg(unix)]
    {
        let link = f.root.join("link.binlog");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        f.ide.open_build_report(&link).unwrap();
        settle(&mut f.ide);
        assert!(f.ide.build_report_failure().is_some());
    }
    assert_eq!(f.ide.build_reports().len(), 2);
}

#[test]
fn only_a_few_reports_are_kept() {
    let mut f = open(true, false);
    for n in 0..MAX_REPORTS + 2 {
        let path = f.root.join(format!("{n}.html"));
        fs::copy(real("cargo-warm.html"), &path).unwrap();
        f.ide.open_build_report(&path).unwrap();
        settle(&mut f.ide);
    }
    let kept = f.ide.build_reports();
    assert_eq!(kept.len(), MAX_REPORTS);
    let last = f.root.join(format!("{}.html", MAX_REPORTS + 1));
    assert_eq!(kept[0].from, From::File(last));
}

#[test]
fn nothing_is_left_when_it_goes_off() {
    let mut f = open(false, true);
    let there = |ide: &Ide, id: &str| ide.commands().iter().any(|c| c.id == id);
    assert!(!there(&f.ide, OPEN) && !there(&f.ide, BUILD));
    assert!(
        f.ide
            .open_build_report(&f.root.join("warm.binlog"))
            .is_err()
    );
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(there(&f.ide, OPEN) && there(&f.ide, BUILD));
    assert!(f.ide.presentation().views().iter().any(|v| v.id == VIEW));
    let build = whole_build(&mut f.ide);
    f.ide
        .open_build_report(&f.root.join("warm.binlog"))
        .unwrap();
    settle(&mut f.ide);
    // Off while it builds: the build is stopped.
    let run = f.ide.build_with_report(&build).unwrap();
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.build_reports().is_empty());
    assert!(f.ide.build_report_run().is_none());
    let end = Instant::now() + Duration::from_secs(30);
    while !f.ide.task_run(run).unwrap().state.is_finished() {
        assert!(Instant::now() < end, "the build goes on");
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    assert!(!there(&f.ide, OPEN));
}
