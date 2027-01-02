//! P4E-058: a file as bytes: read in pages, searched, compared, never mixed
//! with what it is later, and gone when the extension is off.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::hex_view::tools::find::Pattern;
use ide_core::hex_view::{BytesId, Doing, EXTENSION, LOOK, MAX_OPEN, OPEN, OPEN_ACTIVE, PAGE};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    ide: Ide,
    root: PathBuf,
    dir: tempfile::TempDir,
}

fn open(on: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("shop");
    fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_extension_enabled(EXTENSION, on).unwrap();
    Fixture { ide, root, dir }
}

impl Fixture {
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Wait for everything that was asked of a file.
    fn settle(&mut self, id: BytesId) {
        let end = Instant::now() + Duration::from_secs(20);
        while (self.ide.bytes(id)).is_some_and(|b| b.is_reading() || b.doing().is_some()) {
            assert!(Instant::now() < end, "it does not end");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn read(&mut self, id: BytesId, from: u64, to: u64) -> Vec<u8> {
        self.ide.want_bytes(id, from, to);
        self.settle(id);
        let bytes = self.ide.bytes(id).unwrap();
        bytes.some(from, (to - from) as usize)
    }

    fn find(&mut self, id: BytesId, hex: &str, from: u64, back: bool) -> (Option<u64>, bool) {
        let pattern = Pattern::hex(hex).unwrap();
        self.ide.find_bytes(id, pattern, from, back).unwrap();
        self.settle(id);
        let found = self.ide.bytes(id).unwrap().found().unwrap();
        (found.at, found.wrapped)
    }
}

fn counting(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

#[test]
fn a_file_is_read_where_it_is_looked_at() {
    let mut f = open(true);
    let data = counting(20 * PAGE as usize + 7);
    let path = f.file("app.bin", &data);
    let id = f.ide.open_bytes(&path).unwrap();
    assert_eq!(f.ide.open_bytes(&path), Ok(id), "it is shown once");
    let shown = f.ide.bytes(id).unwrap();
    assert_eq!((shown.size(), shown.pages()), (data.len() as u64, 0));
    assert_eq!(
        shown.byte(0),
        None,
        "nothing is read before it is asked for"
    );
    let (from, to) = (3 * PAGE - 10, 3 * PAGE + 10);
    assert_eq!(f.read(id, from, to), data[from as usize..to as usize]);
    assert_eq!(f.ide.bytes(id).unwrap().pages(), 2);
    let end = data.len() as u64;
    assert_eq!(
        f.read(id, end - 20, end + 50).len(),
        20,
        "it ends where it ends"
    );
    assert_eq!(f.ide.bytes(id).unwrap().byte(end), None);
    assert_eq!(f.ide.bytes(id).unwrap().byte(u64::MAX), None);
    f.ide.close_bytes(id);
    assert_eq!(f.ide.bytes_open(), 0);
}

#[test]
fn nul_bytes_and_bad_text_are_shown_as_they_are() {
    let mut f = open(true);
    let data: Vec<u8> = (0..=255).chain([0, 0xC3, 0x28, 0xFF, 0]).collect();
    let path = f.file("odd", &data);
    let id = f.ide.open_bytes(&path).unwrap();
    assert_eq!(f.read(id, 0, 300), data);
    let empty = f.file("empty", b"");
    let id = f.ide.open_bytes(&empty).unwrap();
    assert!(f.read(id, 0, 16).is_empty());
    assert_eq!(f.find(id, "00", 0, false), (None, false));
}

// On Windows such a file would take its whole size on the disk.
#[cfg(unix)]
#[test]
fn a_file_larger_than_four_gigabytes_takes_little_memory() {
    use std::os::unix::fs::FileExt;

    use ide_core::hex_view::PAGES;

    let mut f = open(true);
    let path = f.root.join("disk.img");
    let file = fs::File::create(&path).unwrap();
    let (size, at) = (5_000_000_000, 4_800_000_001);
    file.set_len(size).unwrap();
    file.write_all_at(b"here", at).unwrap();
    drop(file);
    let id = f.ide.open_bytes(&path).unwrap();
    assert_eq!(f.read(id, at, at + 4), b"here");
    assert_eq!(
        f.find(id, "68 65 72 65", at - 9_000_000, false),
        (Some(at), false)
    );
    assert_eq!(f.find(id, "68 65 72 65", size, true), (Some(at), false));
    // More is looked at than is kept.
    for n in 0..2 * PAGES as u64 {
        f.read(id, n * PAGE, n * PAGE + 1);
        assert!(f.ide.bytes(id).unwrap().pages() <= PAGES);
    }
    f.read(id, 0, size);
    assert!(f.ide.bytes(id).unwrap().pages() <= PAGES);
    // A search through all of it ends at once when it is given up.
    let pattern = Pattern::hex("ab cd").unwrap();
    f.ide.find_bytes(id, pattern, 0, false).unwrap();
    assert_eq!(f.ide.bytes(id).unwrap().doing().unwrap().0, Doing::Finding);
    f.ide.cancel_bytes(id);
    assert!(f.ide.bytes(id).unwrap().doing().is_none());
    assert_eq!(f.read(id, 1, 2), [0], "and the file can still be read");
}

#[test]
fn a_search_goes_on_at_the_other_end() {
    let mut f = open(true);
    let mut data = vec![0; 300_000];
    for at in [1_000, 200_000] {
        data[at..at + 2].copy_from_slice(&[0xAB, 0xCD]);
    }
    let path = f.file("app.bin", &data);
    let id = f.ide.open_bytes(&path).unwrap();
    assert_eq!(f.find(id, "ab cd", 0, false), (Some(1_000), false));
    assert_eq!(f.find(id, "ab cd", 1_001, false), (Some(200_000), false));
    assert_eq!(f.find(id, "ab cd", 200_001, false), (Some(1_000), true));
    assert_eq!(f.find(id, "ab cd", 200_000, true), (Some(1_000), false));
    assert_eq!(f.find(id, "ab cd", 1_000, true), (Some(200_000), true));
    assert_eq!(f.find(id, "ab ce", 5_000, false), (None, false));
    assert_eq!(f.find(id, "ab ce", 5_000, true), (None, false));
    f.ide.forget_found_bytes(id);
    assert!(f.ide.bytes(id).unwrap().found().is_none());
}

#[test]
fn a_file_that_changed_is_never_mixed_with_what_it_was() {
    let mut f = open(true);
    let path = f.file("app.bin", &vec![1; 3 * PAGE as usize]);
    let id = f.ide.open_bytes(&path).unwrap();
    assert_eq!(f.read(id, 0, 4), [1; 4]);
    fs::write(&path, vec![2; 2 * PAGE as usize]).unwrap();
    assert!(f.read(id, PAGE, PAGE + 4).is_empty());
    let shown = f.ide.bytes(id).unwrap();
    assert!(shown.changed());
    assert_eq!(shown.byte(0), Some(1), "what was read stays what it was");
    f.ide.reload_bytes(id).unwrap();
    assert!(!f.ide.bytes(id).unwrap().changed());
    assert_eq!(f.read(id, 0, 4), [2; 4]);
    assert_eq!(f.ide.bytes(id).unwrap().size(), 2 * PAGE);

    // It is noticed without anything being read, too.
    let now = Instant::now();
    f.ide.look_at_bytes(id, now);
    assert!(!f.ide.bytes(id).unwrap().changed());
    fs::remove_file(&path).unwrap();
    f.ide.look_at_bytes(id, now + LOOK / 2);
    assert!(!f.ide.bytes(id).unwrap().changed(), "not at every frame");
    f.ide.look_at_bytes(id, now + LOOK);
    assert!(f.ide.bytes(id).unwrap().changed());
    assert!(f.ide.reload_bytes(id).is_err());
}

#[test]
fn two_files_are_compared() {
    let mut f = open(true);
    let old = counting(500_000);
    let mut new = old.clone();
    new.splice(300_000..300_004, [0xFF; 9]);
    new[17] = 0xEE;
    let (a, b) = (f.file("old.bin", &old), f.file("new.bin", &new));
    let id = f.ide.open_bytes(&a).unwrap();
    assert!(f.ide.compare_bytes(id, &a).is_err(), "not with itself");
    f.ide.compare_bytes(id, &b).unwrap();
    assert_eq!(
        f.ide.bytes(id).unwrap().doing().unwrap().0,
        Doing::Comparing
    );
    f.settle(id);
    let compared = f.ide.bytes(id).unwrap().compared().unwrap().clone();
    let changes = &compared.comparison.changes;
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(changes[0].old, 17..18);
    assert_eq!(changes[1].new, 300_000..300_009);
    assert_eq!(f.ide.bytes_open(), 2);
    assert_eq!(f.read(compared.with, 300_000, 300_002), [0xFF; 2]);
    // The other one is no tab: a person who opens it gets one of its own.
    assert_ne!(f.ide.open_bytes(&b), Ok(compared.with));
    f.ide.forget_compared_bytes(id);
    assert!(f.ide.bytes(compared.with).is_none());

    // Given up, or with a file that is gone: nothing is left.
    f.ide.compare_bytes(id, &b).unwrap();
    f.ide.cancel_bytes(id);
    assert!(f.ide.bytes(id).unwrap().compared().is_none());
    f.ide.compare_bytes(id, &b).unwrap();
    f.ide.close_bytes(id);
    assert_eq!(f.ide.bytes_open(), 1, "only the tab of the other one");
}

#[test]
fn what_may_not_be_read_is_refused() {
    let mut f = open(true);
    let root = f.root.clone();
    assert!(f.ide.open_bytes(&root).is_err(), "a folder");
    assert!(f.ide.open_bytes(&root.join("none")).is_err());
    assert!(f.ide.open_bytes(&root.join("../shop/x")).is_err());
    assert!(f.ide.open_bytes(std::path::Path::new("x")).is_err());
    // A person may look at a file outside of the folders, as with text.
    let outside = ide_core::workspace::canonicalize(f.dir.path())
        .unwrap()
        .join("outside.bin");
    fs::write(&outside, b"abc").unwrap();
    let id = f.ide.open_bytes(&outside).unwrap();
    assert_eq!(f.read(id, 0, 3), b"abc");
    let inside = f.file("in.bin", b"xyz");
    for n in f.ide.bytes_open()..MAX_OPEN {
        let path = f.file(&format!("{n}.bin"), b"1");
        f.ide.open_bytes(&path).unwrap();
    }
    let why = f.ide.open_bytes(&inside).unwrap_err();
    assert!(why.starts_with("At most 32 files"), "{why}");
    // With the folder, what was in it is closed.
    let other = ide_core::workspace::canonicalize(f.dir.path())
        .unwrap()
        .join("other");
    fs::create_dir(&other).unwrap();
    f.ide.open_workspace(&other).unwrap();
    assert_eq!(f.ide.bytes_open(), 1);
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_not_followed() {
    let mut f = open(true);
    let outside = ide_core::workspace::canonicalize(f.dir.path())
        .unwrap()
        .join("secret");
    fs::write(&outside, b"abc").unwrap();
    let link = f.root.join("link");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert!(f.ide.open_bytes(&link).is_err());
}

#[test]
fn nothing_is_left_when_the_extension_is_off() {
    let mut f = open(false);
    let path = f.file("app.bin", &counting(200_000));
    assert_eq!(f.ide.open_bytes(&path).unwrap_err(), "Hex Editor is off.");
    let has = |ide: &Ide, id: &str| ide.commands().iter().any(|c| c.id == id);
    assert!(!has(&f.ide, OPEN));
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(has(&f.ide, OPEN) && has(&f.ide, OPEN_ACTIVE));
    let id = f.ide.open_bytes(&path).unwrap();
    f.ide.want_bytes(id, 0, 100);
    f.ide
        .find_bytes(id, Pattern::hex("fe").unwrap(), 0, false)
        .unwrap();
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert_eq!(f.ide.bytes_open(), 0);
    assert!(!has(&f.ide, OPEN) && !has(&f.ide, OPEN_ACTIVE));
    f.ide.wait_for_background(Duration::from_millis(50));
    f.ide.poll(Instant::now());
    assert_eq!(f.ide.bytes_open(), 0, "a late answer brings nothing back");
}
