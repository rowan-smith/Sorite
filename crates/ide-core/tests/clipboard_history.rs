//! Clipboard History (P4E-043) through the core: what is kept of what was
//! copied, what never is, and that nothing of it is written down.

use std::fs;
use std::path::{Path, PathBuf};

use ide_core::clipboard_history::{
    EXTENSION, LeftOut, MAX_ALL, MAX_KEPT, MAX_PINNED, MAX_TEXT, PASTE,
};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::{Ide, IdeOptions};

struct Work {
    _dir: tempfile::TempDir,
    ide: Ide,
    base: PathBuf,
}

impl Work {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        fs::create_dir_all(base.join("config")).unwrap();
        fs::create_dir_all(base.join("work/docs/internal")).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&base.join("work")).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        Self {
            _dir: dir,
            ide,
            base,
        }
    }

    fn open(&mut self, name: &str) -> DocumentId {
        let path = self.base.join("work").join(name);
        fs::write(&path, "text\n").unwrap();
        self.ide.open_file(&path).unwrap()
    }

    fn texts(&self) -> Vec<String> {
        self.ide.clips().map(|c| c.text.to_string()).collect()
    }
}

#[test]
fn the_newest_is_first_and_nothing_is_there_twice() {
    let mut w = Work::new();
    let doc = w.open("a.txt");
    for text in ["one", "two", "  \n", "one"] {
        w.ide.copied(doc, text);
    }
    assert_eq!(w.texts(), ["one", "two"]);
    assert_eq!(w.ide.clips().next().unwrap().from, "a.txt");
    let id = w.ide.clips().next().unwrap().id;
    w.ide.remove_clip(id);
    assert_eq!(w.texts(), ["two"]);
    w.ide.clear_clips();
    assert!(w.texts().is_empty());
}

#[test]
fn the_oldest_go_and_the_pinned_stay() {
    let mut w = Work::new();
    let doc = w.open("a.txt");
    w.ide.copied(doc, "keep me");
    let id = w.ide.clips().next().unwrap().id;
    w.ide.pin_clip(id, true).unwrap();
    for n in 0..MAX_KEPT + 5 {
        w.ide.copied(doc, &format!("text {n}"));
    }
    let texts = w.texts();
    assert_eq!(texts.len(), MAX_KEPT);
    assert_eq!(texts.last().unwrap(), "keep me");
    assert_eq!(texts[0], format!("text {}", MAX_KEPT + 4));
    // Copied again it is still pinned.
    w.ide.copied(doc, "keep me");
    assert!(w.ide.clips().next().unwrap().pinned);

    let others: Vec<_> = w.ide.clips().skip(1).map(|c| c.id).collect();
    for id in &others[..MAX_PINNED - 1] {
        w.ide.pin_clip(*id, true).unwrap();
    }
    assert!(w.ide.pin_clip(others[MAX_PINNED], true).is_err());
}

#[test]
fn its_memory_has_a_bound_also_when_all_is_pinned() {
    let mut w = Work::new();
    let doc = w.open("a.txt");
    w.ide.copied(doc, &"x".repeat(MAX_TEXT + 1));
    assert_eq!(w.ide.clip_left_out(), Some(LeftOut::TooLong));
    let long = |n: usize| format!("{n:03} ").repeat(MAX_TEXT / 4);
    for n in 0..40 {
        w.ide.copied(doc, &long(n));
        let all: usize = w.ide.clips().map(|c| c.text.len()).sum();
        assert!(all <= MAX_ALL);
        let ids: Vec<_> = w.ide.clips().map(|c| c.id).collect();
        for id in ids {
            w.ide.pin_clip(id, true).unwrap();
        }
    }
    assert!(w.ide.clips().all(|c| c.pinned));
    assert_eq!(w.ide.clip_left_out(), Some(LeftOut::TooLong));
    w.ide.copied(doc, "short");
    assert!(w.ide.clips().len() > 1);
}

#[test]
fn secrets_are_not_kept() {
    let mut w = Work::new();
    let doc = w.open("a.rs");
    for secret in [
        "password = \"hunter2hunter2\"",
        "ghp_0123456789abcdefghijABCDEFGHIJ012345",
        "https://me:hunter2@example.org/x",
        "-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----",
    ] {
        w.ide.copied(doc, secret);
        assert_eq!(
            w.ide.clip_left_out(),
            Some(LeftOut::LooksSecret),
            "{secret}"
        );
    }
    let key = w.open("server.key");
    w.ide.copied(key, "harmless to look at");
    assert_eq!(w.ide.clip_left_out(), Some(LeftOut::File));

    let notes = w.open("docs/internal/plan.md");
    w.ide.copied(notes, "a plan");
    assert_eq!(w.texts(), ["a plan"]);
    let left = SettingData::List(vec!["docs/internal".into()]);
    w.ide
        .set_extension_setting(EXTENSION, "leave_out", SettingLayer::User, left)
        .unwrap();
    w.ide.copied(notes, "another plan");
    assert_eq!(w.ide.clip_left_out(), Some(LeftOut::File));
    w.ide.copied(doc, "let token = next_token();");
    assert_eq!(w.ide.clip_left_out(), None);
    assert_eq!(w.texts(), ["let token = next_token();", "a plan"]);
}

fn holds(folder: &Path, what: &str) -> bool {
    fs::read_dir(folder).unwrap().flatten().any(|e| {
        let path = e.path();
        if path.is_dir() {
            return holds(&path, what);
        }
        let bytes = fs::read(&path).unwrap();
        bytes.windows(what.len()).any(|w| w == what.as_bytes())
    })
}

#[test]
fn nothing_is_written_down_and_off_forgets_it() {
    let mut w = Work::new();
    let doc = w.open("a.txt");
    w.ide.copied(doc, "only-in-memory");
    w.ide.poll(std::time::Instant::now());
    let clip = w.ide.clips().next().unwrap();
    assert!(!format!("{clip:?}").contains("only-in"));
    assert!(w.ide.commands().iter().any(|c| c.id == PASTE));
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(w.texts().is_empty());
    assert!(!w.ide.commands().iter().any(|c| c.id == PASTE));
    w.ide.copied(doc, "only-in-memory");
    assert!(w.texts().is_empty());
    w.ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert!(w.texts().is_empty(), "it came back");
    w.ide.copied(doc, "only-in-memory");
    w.ide.shutdown();
    // Windows lets nobody read the file by which Sorite holds the folder,
    // as long as it does.
    let Work { _dir, ide, base } = w;
    drop(ide);
    assert!(!holds(&base, "only-in-memory"));
}

#[test]
#[ignore = "a measurement: run it alone, with --nocapture"]
fn what_it_costs() {
    let mut w = Work::new();
    let doc = w.open("a.rs");
    let line = "    let total = price.net * (100 + rate) / 100; // as the shop rounds\n";
    for (what, text) in [
        ("one line", line.to_owned()),
        ("64 KiB", line.repeat(64 * 1024 / line.len())),
        ("256 KiB", line.repeat(MAX_TEXT / line.len())),
    ] {
        let begin = std::time::Instant::now();
        w.ide.copied(doc, &text);
        println!("{what}: {:?}", begin.elapsed());
    }
}
