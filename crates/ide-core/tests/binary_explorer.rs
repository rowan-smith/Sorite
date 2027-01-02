//! P4E-012: a program's sizes, read in the background when somebody asks,
//! compared with the build before, and gone when the extension is off.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::binary_explorer::{AGAIN, EXTENSION, LOOK, SHOW};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("../ide-artifacts-native/tests/fixtures")
        .join(name)
}

struct Fixture {
    ide: Ide,
    app: PathBuf,
    _dir: tempfile::TempDir,
}

fn open(on: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("shop");
    fs::create_dir_all(root.join("out")).unwrap();
    let app = root.join("out/app");
    fs::copy(fixture("shapes-x64-debug"), &app).unwrap();
    fs::copy(fixture("shapes-arm64-debug"), root.join("out/other")).unwrap();
    fs::copy(fixture("shapes-x64-debug"), dir.path().join("outside")).unwrap();
    let paths = ConfigPaths::at(dir.path().join("config"));
    let mut ide = Ide::new(IdeOptions::new(paths));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, on).unwrap();
    Fixture {
        ide,
        app,
        _dir: dir,
    }
}

fn read(ide: &mut Ide) {
    let end = Instant::now() + Duration::from_secs(20);
    while ide.binary_reading().is_some() {
        assert!(Instant::now() < end, "the file is not read");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

#[test]
fn a_program_is_read_and_compared_with_the_build_before() {
    let mut f = open(true);
    assert!(
        f.ide.binary().is_none(),
        "nothing is read before it is asked for"
    );
    f.ide.explore_binary(&f.app).unwrap();
    assert_eq!(f.ide.binary_reading(), Some(f.app.as_path()));
    read(&mut f.ide);
    assert_eq!(f.ide.binary_failure(), None);
    let first = f.ide.binary().unwrap().sizes.file;
    assert!(f.ide.binary_comparison().is_none());
    assert!(!f.ide.binary_outdated(Instant::now()));
    let why = f.ide.explore_binary_again().unwrap_err();
    assert_eq!(why, "app was not built since.");

    // Another build: it is said, and never read by itself.
    fs::copy(fixture("shapes-x64-release"), &f.app).unwrap();
    let later = Instant::now() + LOOK;
    assert!(f.ide.binary_outdated(later));
    assert_eq!(f.ide.binary().unwrap().sizes.file, first);
    f.ide.explore_binary_again().unwrap();
    read(&mut f.ide);
    let compared = f.ide.binary_comparison().unwrap();
    assert!(compared.before);
    assert_eq!(compared.difference.file, 3384 - 3392);
    assert!(!f.ide.binary_outdated(later + LOOK));

    // With another file: what is shown stays the newer one.
    let other = f.app.with_file_name("other");
    f.ide.compare_binary(&other).unwrap();
    read(&mut f.ide);
    assert_eq!(f.ide.binary().unwrap().path, f.app);
    let compared = f.ide.binary_comparison().unwrap();
    assert_eq!((compared.before, &compared.with), (false, &other));
    assert_eq!(compared.difference.file, 3384 - 3792);
    f.ide.forget_binary_comparison();
    assert!(f.ide.binary_comparison().is_none());
}

#[test]
fn what_cannot_be_read_says_why_and_keeps_what_was_shown() {
    let mut f = open(true);
    f.ide.explore_binary(&f.app).unwrap();
    read(&mut f.ide);
    let text = f.app.with_file_name("notes.txt");
    fs::write(&text, "no program").unwrap();
    f.ide.explore_binary(&text).unwrap();
    read(&mut f.ide);
    assert!(f.ide.binary_failure().unwrap().ends_with('.'));
    assert_eq!(f.ide.binary().unwrap().path, f.app);

    let outside = ide_core::workspace::canonicalize(f._dir.path())
        .unwrap()
        .join("outside");
    let why = f.ide.explore_binary(&outside).unwrap_err();
    assert_eq!(why, "The file is outside the open folders.");
    let up = f.app.with_file_name("..").join("../../outside");
    assert!(f.ide.explore_binary(&up).is_err());
    assert!(f.ide.compare_binary(&f.app.clone()).is_err(), "with itself");
    #[cfg(unix)]
    {
        let link = f.app.with_file_name("link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        f.ide.explore_binary(&link).unwrap();
        read(&mut f.ide);
        assert!(f.ide.binary_failure().is_some(), "a link leads outside");
        assert_eq!(f.ide.binary().unwrap().path, f.app);
    }
}

#[test]
fn what_is_cancelled_closed_or_off_leaves_nothing() {
    let mut f = open(false);
    assert!(f.ide.explore_binary(&f.app).is_err());
    for id in [SHOW, AGAIN] {
        assert!(f.ide.commands().get(id).is_none());
    }
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    for id in [SHOW, AGAIN] {
        assert!(f.ide.commands().get(id).is_some());
    }
    f.ide.explore_binary(&f.app).unwrap();
    f.ide.cancel_binary();
    assert!(f.ide.binary_reading().is_none());
    // The answer of what was given up comes to nothing.
    let end = Instant::now() + Duration::from_millis(200);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    assert!(f.ide.binary().is_none() && f.ide.binary_failure().is_none());

    f.ide.explore_binary(&f.app).unwrap();
    read(&mut f.ide);
    assert!(f.ide.binary().is_some());
    f.ide.close_binary();
    assert!(f.ide.binary().is_none());

    f.ide.explore_binary(&f.app).unwrap();
    read(&mut f.ide);
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.binary().is_none() && !f.ide.binary_explorer_on());
    assert!(f.ide.commands().get(SHOW).is_none());
}
