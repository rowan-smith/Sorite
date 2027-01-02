//! P4E-056: how the types of a program lie in memory, read in the
//! background when somebody asks, compared with the build before, and gone
//! when the extension is off.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::memory_layout::{AGAIN, AT_CARET, EXTENSION, LOOK, Pick, SHOW, own_name};
use ide_core::{Ide, IdeOptions};

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("../ide-artifacts-native/tests/fixtures")
        .join(name)
}

struct Fixture {
    ide: Ide,
    app: PathBuf,
    dir: tempfile::TempDir,
}

fn open(on: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("shop");
    fs::create_dir_all(root.join("out")).unwrap();
    let app = root.join("out/app");
    fs::copy(fixture("layout-cpp-x86.so"), &app).unwrap();
    fs::copy(fixture("layout-cpp-windows.dll"), root.join("out/other")).unwrap();
    let paths = ConfigPaths::at(dir.path().join("config"));
    let mut ide = Ide::new(IdeOptions::new(paths));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, on).unwrap();
    Fixture { ide, app, dir }
}

fn read(ide: &mut Ide) {
    let end = Instant::now() + Duration::from_secs(20);
    while ide.layouts_reading().is_some() || ide.picking_layout() {
        assert!(Instant::now() < end, "the file is not read");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

/// Look at the type with this name in the program that is shown.
fn pick(ide: &mut Ide, name: &str) {
    let [new] = ide.layouts_named(name)[..] else {
        panic!("not one {name}");
    };
    let new = Some(new);
    ide.pick_layout(Pick { new, old: None }).unwrap();
    read(ide);
}

#[test]
fn a_type_is_looked_at_and_compared_with_the_build_before() {
    let mut f = open(true);
    let ide = &mut f.ide;
    assert!(
        ide.layouts().is_none(),
        "nothing is read before it is asked for"
    );
    ide.show_layouts(&f.app).unwrap();
    assert_eq!(ide.layouts_reading(), Some(f.app.as_path()));
    read(ide);
    assert_eq!(ide.layout_failure(), None);
    assert_eq!(ide.layouts().unwrap().layouts.types.len(), 10);
    pick(ide, "Tea");
    let shown = ide.picked_layout().unwrap();
    assert_eq!(shown.new.as_ref().unwrap().size, 24);
    assert!(shown.old.is_none());
    let why = ide.show_layouts_again().unwrap_err();
    assert_eq!(why, "app was not built since.");

    // Another build: it is said, and never read by itself.
    fs::copy(fixture("layout-cpp-x64.so"), &f.app).unwrap();
    let later = Instant::now() + LOOK;
    assert!(ide.layouts_outdated(later));
    assert_eq!(ide.layouts().unwrap().layouts.pointer, 4);
    // The fields of another type are not those of the new file.
    let pack = ide.layouts_named("Packed")[0];
    let new = Some(pack);
    ide.pick_layout(Pick { new, old: None }).unwrap();
    read(ide);
    let why = ide.layout_failure().unwrap();
    assert_eq!(why, "app was built again since. Read it again first.");
    pick(ide, "Tea");

    ide.show_layouts_again().unwrap();
    read(ide);
    let compared = ide.layout_comparison().unwrap();
    assert!(compared.before);
    assert_eq!(compared.changes.len(), 5);
    // The same type is looked at, as it is and as it was.
    let shown = ide.picked_layout().unwrap();
    let sizes = [&shown.new, &shown.old].map(|d| d.as_ref().unwrap().size);
    assert_eq!(sizes, [32, 24]);
    assert!(!ide.layouts_outdated(later + LOOK));
    // One that nobody looked at is only known as it is.
    let compared = ide.layout_comparison().unwrap();
    let base = compared.changes[0];
    let (new, old) = (base.new, base.old);
    ide.pick_layout(Pick { new, old }).unwrap();
    read(ide);
    let shown = ide.picked_layout().unwrap();
    assert!(shown.new.is_some() && shown.old.is_none());
}

#[test]
fn two_programs_are_compared_and_both_are_read() {
    let mut f = open(true);
    let ide = &mut f.ide;
    fs::copy(fixture("layout-cpp-x64.so"), &f.app).unwrap();
    ide.show_layouts(&f.app).unwrap();
    read(ide);
    let other = f.app.with_file_name("other");
    ide.compare_layouts(&other).unwrap();
    read(ide);
    assert_eq!(ide.layouts().unwrap().path, f.app);
    let compared = ide.layout_comparison().unwrap();
    assert_eq!((compared.before, &compared.with.path), (false, &other));
    // Windows keeps bits in storage of their own, and `Tea` has them in it.
    let change = compared.changes[0];
    assert_eq!(compared.changes.len(), 2);
    let (new, old) = (change.new, change.old);
    ide.pick_layout(Pick { new, old }).unwrap();
    read(ide);
    let shown = ide.picked_layout().unwrap();
    let sizes = [&shown.new, &shown.old].map(|d| d.as_ref().unwrap().size);
    assert_eq!(sizes, [4, 8]);
    ide.forget_layout_comparison();
    let shown = ide.picked_layout().unwrap();
    assert!(shown.new.is_some() && shown.old.is_none() && shown.pick.old.is_none());
    assert!(ide.layout_comparison().is_none());
}

/// On macOS the debug information is beside the program.
#[test]
fn a_dsym_is_read_only_when_it_is_of_the_same_build() {
    let mut f = open(true);
    let ide = &mut f.ide;
    let app = f.app.with_file_name("tea");
    fs::copy(fixture("layout-cpp-macos.dylib"), &app).unwrap();
    ide.show_layouts(&app).unwrap();
    read(ide);
    assert!(ide.layout_failure().unwrap().contains("dsymutil"));
    let inside = f.app.with_file_name("tea.dSYM/Contents/Resources/DWARF");
    fs::create_dir_all(&inside).unwrap();
    fs::copy(fixture("layout-cpp-macos.dwarf"), inside.join("tea")).unwrap();
    ide.show_layouts(&app).unwrap();
    read(ide);
    assert_eq!(ide.layout_failure(), None);
    assert_eq!(ide.layouts().unwrap().from, inside.join("tea"));
    pick(ide, "Tea");
    assert!(ide.picked_layout().unwrap().new.is_some());

    // The id of its build, in the program alone.
    let mut other = fs::read(&app).unwrap();
    let id = fs::read(inside.join("tea")).unwrap();
    let start = (0..other.len() - 16)
        .find(|at| id.windows(16).any(|w| w == &other[*at..*at + 16]) && uuid_at(&other, *at))
        .unwrap();
    other[start] ^= 0xFF;
    fs::write(&app, other).unwrap();
    ide.show_layouts(&app).unwrap();
    read(ide);
    let why = ide.layout_failure().unwrap();
    assert!(
        why.starts_with("tea.dSYM belongs to another build"),
        "{why}"
    );
}

/// Whether the 16 bytes at `at` follow the load command of an id.
fn uuid_at(file: &[u8], at: usize) -> bool {
    at >= 8 && file[at - 8..at] == [0x1B, 0, 0, 0, 24, 0, 0, 0]
}

#[test]
fn what_cannot_be_read_says_why_and_keeps_what_was_shown() {
    let mut f = open(true);
    f.ide.show_layouts(&f.app).unwrap();
    read(&mut f.ide);
    let stripped = f.app.with_file_name("stripped");
    fs::copy(fixture("shapes-x64-stripped"), &stripped).unwrap();
    f.ide.show_layouts(&stripped).unwrap();
    read(&mut f.ide);
    assert!(
        f.ide
            .layout_failure()
            .unwrap()
            .starts_with("stripped: It has no debug information.")
    );
    assert_eq!(f.ide.layouts().unwrap().path, f.app);

    let outside = ide_core::workspace::canonicalize(f.dir.path())
        .unwrap()
        .join("outside");
    fs::copy(&stripped, &outside).unwrap();
    let why = f.ide.show_layouts(&outside).unwrap_err();
    assert_eq!(why, "The file is outside the open folders.");
    let up = f.app.with_file_name("..").join("../../outside");
    assert!(f.ide.show_layouts(&up).is_err());
    assert!(
        f.ide.compare_layouts(&f.app.clone()).is_err(),
        "with itself"
    );
    #[cfg(unix)]
    {
        let link = f.app.with_file_name("link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        f.ide.show_layouts(&link).unwrap();
        read(&mut f.ide);
        assert!(f.ide.layout_failure().is_some(), "a link leads outside");
        assert_eq!(f.ide.layouts().unwrap().path, f.app);
    }
}

#[test]
fn what_is_cancelled_closed_or_off_leaves_nothing() {
    let mut f = open(false);
    let all = [SHOW, AT_CARET, AGAIN];
    assert!(f.ide.show_layouts(&f.app).is_err());
    assert!(all.iter().all(|id| f.ide.commands().get(id).is_none()));
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(all.iter().all(|id| f.ide.commands().get(id).is_some()));
    f.ide.show_layouts(&f.app).unwrap();
    f.ide.cancel_layouts();
    assert!(f.ide.layouts_reading().is_none());
    // The answer of what was given up comes to nothing.
    let end = Instant::now() + Duration::from_millis(200);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    assert!(f.ide.layouts().is_none() && f.ide.layout_failure().is_none());

    f.ide.show_layouts(&f.app).unwrap();
    read(&mut f.ide);
    pick(&mut f.ide, "Tea");
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.layouts().is_none() && f.ide.picked_layout().is_none());
    assert!(all.iter().all(|id| f.ide.commands().get(id).is_none()));

    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    f.ide.show_layouts(&f.app).unwrap();
    read(&mut f.ide);
    f.ide.close_layouts();
    assert!(f.ide.layouts().is_none());
}

#[test]
fn a_type_is_called_by_its_own_name() {
    let names = [
        ("shop::Pair<u8, shop::Tea>", "Pair"),
        ("Order", "Order"),
        ("alloc::vec::Vec<(u8, a::B), alloc::alloc::Global>", "Vec"),
        ("<closure>", "<closure>"),
    ];
    for (whole, own) in names {
        assert_eq!(own_name(whole), own);
    }
}
