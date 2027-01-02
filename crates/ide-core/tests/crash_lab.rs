//! P4E-055: a crash is read in the background when somebody asks, with the
//! programs and source files of the open folders, and is gone when the
//! extension is off.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ide_core::config::ConfigPaths;
use ide_core::crash_lab::tools::{End, State};
use ide_core::crash_lab::{COPY, EXTENSION, MAX_TEXT, PROGRAM, SHOW};
use ide_core::{Ide, IdeOptions};

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("../ide-artifacts-native/tests/fixtures")
        .join(name)
}

struct Fixture {
    ide: Ide,
    root: PathBuf,
    dir: tempfile::TempDir,
}

/// A folder `shop` with the source, and the crash file beside the program.
fn open(on: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("shop");
    fs::create_dir_all(root.join("out")).unwrap();
    fs::copy(fixture("src/crash.c"), root.join("shop.c")).unwrap();
    fs::copy(fixture("crash-linux"), root.join("out/shop")).unwrap();
    fs::copy(fixture("crash-linux.core"), root.join("out/core")).unwrap();
    let paths = ConfigPaths::at(dir.path().join("config"));
    let mut ide = Ide::new(IdeOptions::new(paths));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, on).unwrap();
    Fixture { ide, root, dir }
}

fn wait(ide: &mut Ide) {
    let end = Instant::now() + Duration::from_secs(20);
    while ide.crash_reading().is_some() {
        assert!(Instant::now() < end, "the file is not read");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

fn changed(path: &Path, when: SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}

#[test]
fn a_crash_is_read_with_its_program_and_its_source() {
    let mut f = open(true);
    let now = SystemTime::now();
    let hour = Duration::from_secs(3_600);
    changed(&f.root.join("shop.c"), now - 2 * hour);
    changed(&f.root.join("out/shop"), now - hour);
    let ide = &mut f.ide;
    assert!(
        ide.crash().is_none(),
        "nothing is read before it is asked for"
    );
    let before = fs::read(f.root.join("out/core")).unwrap();
    ide.show_crash(&f.root.join("out/core")).unwrap();
    assert_eq!(ide.crash_reading(), Some("core"));
    wait(ide);
    assert_eq!(ide.crash_failure(), None);
    let read = ide.crash().unwrap();
    // The program is beside the crash file: it says another folder.
    assert_eq!(read.crash.modules[0].state, State::Used);
    assert_eq!(read.crash.threads[0].frames.len(), 7);
    let source = &read.sources["/src/shop/shop.c"];
    assert_eq!(source.path, f.root.join("shop.c"));
    assert!(source.by_end && !source.newer);
    assert_eq!(fs::read(f.root.join("out/core")).unwrap(), before);

    // A source file that was changed since may have other lines.
    changed(&f.root.join("shop.c"), now);
    ide.show_crash(&f.root.join("out/core")).unwrap();
    wait(ide);
    assert!(ide.crash().unwrap().sources["/src/shop/shop.c"].newer);
}

#[test]
fn a_person_chooses_the_program() {
    let mut f = open(true);
    let ide = &mut f.ide;
    let kept = f.root.join("release-1.2");
    fs::rename(f.root.join("out/shop"), &kept).unwrap();
    ide.show_crash(&f.root.join("out/core")).unwrap();
    wait(ide);
    let crash = &ide.crash().unwrap().crash;
    assert_eq!(crash.modules[0].state, State::Missing);
    assert_eq!(crash.threads[0].end, End::Module(0));
    // One that is another build is said to be one.
    fs::copy(fixture("layout-cpp-x64.so"), f.root.join("other")).unwrap();
    ide.choose_crash_program(&f.root.join("other")).unwrap();
    wait(ide);
    let state = ide.crash().unwrap().crash.modules[0].state;
    assert_eq!(state, State::OtherBuild);
    ide.choose_crash_program(&kept).unwrap();
    wait(ide);
    let read = ide.crash().unwrap();
    assert_eq!(read.crash.modules[0].state, State::Used);
    assert_eq!(read.program.as_deref(), Some(kept.as_path()));
}

#[test]
fn the_text_of_a_panic_finds_its_source() {
    let mut f = open(true);
    let ide = &mut f.ide;
    fs::create_dir(f.root.join("src")).unwrap();
    fs::write(f.root.join("src/till.rs"), "fn take() {}\n").unwrap();
    let text = "thread 'main' panicked at src/till.rs:1:4:\nno cups\n";
    ide.show_crash_text(text.into()).unwrap();
    wait(ide);
    let read = ide.crash().unwrap();
    assert_eq!(read.crash.cause.as_ref().unwrap().name, "no cups");
    let source = &read.sources["src/till.rs"];
    assert_eq!(source.path, f.root.join("src/till.rs"));
    assert!(!source.by_end && !source.newer);
    let why = ide.choose_crash_program(&f.root.join("out/shop"));
    assert_eq!(why.unwrap_err(), "The text of a panic needs no program.");
    // From a file, and a text without one.
    fs::write(f.root.join("run.log"), text).unwrap();
    ide.show_crash(&f.root.join("run.log")).unwrap();
    wait(ide);
    assert!(ide.crash().unwrap().path.is_some());
    ide.show_crash_text("all is well".into()).unwrap();
    wait(ide);
    let why = ide.crash_failure().unwrap();
    assert_eq!(why, "There is no panic of Rust in this text.");
    assert!(ide.crash().is_some(), "what was shown stays");
    assert!(ide.show_crash_text(" ".repeat(MAX_TEXT + 1)).is_err());
}

#[test]
fn what_cannot_be_read_is_said() {
    let mut f = open(true);
    let ide = &mut f.ide;
    let outside = f.dir.path().join("core");
    fs::copy(fixture("crash-linux.core"), &outside).unwrap();
    let why = ide.show_crash(&outside).unwrap_err();
    assert_eq!(why, "The file is outside the open folders.");
    assert!(ide.show_crash(&f.root.join("../core")).is_err());
    for (name, bytes, says) in [
        ("notes.txt", b"hello".to_vec(), "no core file, no minidump"),
        (
            "half.dmp",
            b"MDMP".repeat(20),
            "half.dmp: This minidump is damaged.",
        ),
    ] {
        fs::write(f.root.join(name), bytes).unwrap();
        ide.show_crash(&f.root.join(name)).unwrap();
        wait(ide);
        let why = ide.crash_failure().unwrap();
        assert!(why.contains(says), "{why}");
    }
    assert!(ide.crash().is_none());
}

#[cfg(unix)]
#[test]
fn a_crash_file_opens_nothing_outside_by_a_link() {
    let mut f = open(true);
    let ide = &mut f.ide;
    // The name that the crash file gives is a link out of the folder.
    let outside = f.dir.path().join("shop-outside");
    fs::rename(f.root.join("out/shop"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, f.root.join("out/shop")).unwrap();
    ide.show_crash(&f.root.join("out/core")).unwrap();
    wait(ide);
    let state = ide.crash().unwrap().crash.modules[0].state;
    assert_eq!(state, State::Missing);
}

#[test]
fn off_means_gone() {
    let mut f = open(false);
    let ide = &mut f.ide;
    let has = |ide: &Ide, id: &str| ide.commands().get(id).is_some();
    for id in [SHOW, PROGRAM, COPY] {
        assert!(!has(ide, id), "{id}");
    }
    let core = f.root.join("out/core");
    assert_eq!(ide.show_crash(&core).unwrap_err(), "Crash Lab is off.");
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    for id in [SHOW, PROGRAM, COPY] {
        assert!(has(ide, id), "{id}");
    }
    ide.show_crash(&core).unwrap();
    wait(ide);
    assert!(ide.crash().is_some());
    // While it is read: the answer that is under way is dropped.
    ide.show_crash(&core).unwrap();
    ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(ide.crash().is_none() && ide.crash_reading().is_none());
    ide.wait_for_background(Duration::from_millis(50));
    ide.poll(Instant::now());
    assert!(ide.crash().is_none());
    // And when its folder is closed.
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.show_crash(&core).unwrap();
    wait(ide);
    let root = ide.roots()[0].id();
    ide.remove_root(root).unwrap();
    assert!(ide.crash().is_none());
}
