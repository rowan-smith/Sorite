//! Scratchpad (P4E-044) through the core: a scratch saves itself, stays out
//! of the project, and is not lost by deleting, closing or switching off.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::ai::host::{AiHost, ContextRequest};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::scratchpads::{EXTENSION, Keep, Place, Scratch, VIEW};
use ide_core::text::{EditCommand, Selection, SelectionSet};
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
        for folder in ["config", "work", "other"] {
            fs::create_dir_all(base.join(folder)).unwrap();
        }
        let ide = open(&base, "work");
        Self {
            _dir: dir,
            ide,
            base,
        }
    }

    fn write(&mut self, doc: DocumentId, text: &str) {
        self.ide.edit(doc, EditCommand::Type(text.into()));
    }

    fn path(&self, doc: DocumentId) -> PathBuf {
        self.ide.document(doc).unwrap().path.clone()
    }

    fn until(&mut self, what: &str, done: impl Fn(&Ide) -> bool) {
        until(&mut self.ide, what, done);
    }

    fn list(&mut self) -> Vec<Scratch> {
        list(&mut self.ide)
    }
}

fn open(base: &Path, folder: &str) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join(folder)).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide
}

fn until(ide: &mut Ide, what: &str, done: impl Fn(&Ide) -> bool) {
    let begin = Instant::now();
    while !done(ide) {
        assert!(begin.elapsed() < Duration::from_secs(30), "{what}");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The scratches as they are now, by name.
fn list(ide: &mut Ide) -> Vec<Scratch> {
    ide.show_scratches(false);
    ide.show_scratches(true);
    // An answer that is on its way may be older than this question.
    for _ in 0..2 {
        let before = ide.scratches_generation();
        ide.look_for_scratches();
        until(ide, "the list", |ide| ide.scratches_generation() > before);
    }
    let mut all = ide.scratches().to_vec();
    all.sort_by(|a, b| (&a.place, &a.name).cmp(&(&b.place, &b.name)));
    all
}

fn names(all: &[Scratch]) -> Vec<&str> {
    all.iter().map(|s| s.name.as_str()).collect()
}

#[test]
fn a_scratch_saves_itself_as_it_was_written() {
    let mut w = Work::new();
    // A rule for every file must not change a text that is being written.
    let rule = "root = true\n[*]\ntrim_trailing_whitespace = true\ninsert_final_newline = true\n";
    fs::write(w.base.join("config/.editorconfig"), rule).unwrap();
    let doc = w.ide.new_scratch(Keep::Folder, "sql", "").unwrap();
    let path = w.path(doc);
    assert!(path.starts_with(w.base.join("config/scratchpads/folders")));
    assert_eq!(path.file_name().unwrap(), "Scratch 1.sql");
    assert_eq!(w.ide.document(doc).unwrap().language.as_str(), "sql");

    w.write(doc, "select 1;  ");
    assert!(w.ide.document(doc).unwrap().is_dirty());
    w.ide.poll(Instant::now());
    let wake = w
        .ide
        .next_wakeup()
        .expect("nothing else wakes an idle host");
    assert!(wake <= Instant::now() + Duration::from_secs(1));
    assert_eq!(fs::read_to_string(&path).unwrap(), "", "written too early");
    w.until("never saved", |ide| !ide.document(doc).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "select 1;  ");

    // Undo is as it was before the save.
    w.ide.undo(doc);
    assert_eq!(w.ide.document(doc).unwrap().text.text(), "");
}

#[test]
fn someone_who_never_stops_writing_is_saved_too() {
    let mut w = Work::new();
    let doc = w.ide.new_scratch(Keep::Everywhere, "txt", "").unwrap();
    let path = w.path(doc);
    let start = Instant::now();
    for tenth in 0..60 {
        w.write(doc, "a");
        w.ide.poll(start + Duration::from_millis(tenth * 100));
    }
    w.until("no save", |_| fs::metadata(&path).unwrap().len() > 0);
    assert!(w.ide.document(doc).unwrap().text.len_bytes() == 60);
}

#[test]
fn closing_saves_first_and_never_asks() {
    let mut w = Work::new();
    let doc = w.ide.new_scratch(Keep::Folder, "json", "").unwrap();
    let path = w.path(doc);
    w.write(doc, "{}");
    w.ide.close_document(doc, false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "{}");

    // A change by someone else is not written over: then it asks.
    let doc = w.ide.open_file(&path).unwrap();
    w.write(doc, " ");
    fs::write(&path, "[1, 2, 3]").unwrap();
    assert!(w.ide.close_document(doc, false).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "[1, 2, 3]");
    assert_eq!(w.ide.settle_scratches().len(), 1);
    // And while it is not settled it does not try again by itself.
    for _ in 0..100 {
        w.ide.poll(Instant::now() + Duration::from_secs(60));
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "[1, 2, 3]");
}

#[test]
fn a_scratch_is_not_part_of_the_project() {
    let mut w = Work::new();
    let doc = w
        .ide
        .new_scratch(Keep::Folder, "rs", "fn scratch() {}")
        .unwrap();
    let path = w.path(doc);
    assert_eq!(fs::read_dir(w.base.join("work")).unwrap().count(), 0);
    assert!(w.ide.owner_root(&path).is_none());
    w.ide.set_workspace_trust(true).unwrap();
    for _ in 0..50 {
        w.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(w.ide.service_root_of(doc).is_none());
    // Not even in a folder whose files may be shared with a model.
    w.ide.set_workspace_sharing(true).unwrap();
    w.ide.set_selection(doc, Selection { anchor: 0, head: 9 });
    let selection = ContextRequest::Selection {
        document: doc.as_u64(),
    };
    assert!(w.ide.sharing_allowed().is_ok());
    assert!(w.ide.ai_context(&selection).is_err());
    assert_eq!(w.ide.services_spawned(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        w.write(doc, " ");
        w.ide.settle_scratch(doc).unwrap();
        assert_eq!(mode(&path), 0o600, "a save opened it to others");
    }
}

#[test]
fn a_text_that_is_not_kept_has_no_file() {
    let mut w = Work::new();
    assert_eq!(w.ide.scratch_kinds()[0].name, "Plain Text");
    let doc = w.ide.new_scratch(Keep::Not, "json", "{}").unwrap();
    let kinds = w.ide.scratch_kinds();
    let first: Vec<&str> = kinds[..2].iter().map(|k| &*k.extension).collect();
    assert_eq!(first, ["json", "txt"], "the last one is offered first");
    assert!(w.ide.document(doc).unwrap().untitled);
    assert_eq!(w.ide.document(doc).unwrap().language.as_str(), "json");
    assert!(!w.ide.is_scratch(doc));
    assert!(w.list().is_empty());
    assert!(!w.base.join("config/scratchpads").exists());
}

#[test]
fn requests_can_be_written_in_a_scratch() {
    let mut w = Work::new();
    let text = "### Health\nGET http://localhost:1/health\n";
    let doc = w.ide.new_scratch(Keep::Folder, "http", text).unwrap();
    let file = w.ide.http_requests(doc).expect("a file of requests");
    assert_eq!(file.requests[0].name.as_deref(), Some("Health"));
}

#[test]
fn the_list_says_where_each_is_and_what_it_says() {
    let mut w = Work::new();
    w.ide
        .new_scratch(Keep::Folder, "sql", "select here")
        .unwrap();
    w.ide
        .new_scratch(Keep::Folder, "sql", "select two")
        .unwrap();
    let all = w
        .ide
        .new_scratch(Keep::Everywhere, "txt", "for all")
        .unwrap();
    let all = w.path(all);
    w.ide.pin_scratch(&all, true).unwrap();
    // The same folder name in another place is another folder.
    let mut other = open(&w.base, "other");
    other.new_scratch(Keep::Folder, "txt", "elsewhere").unwrap();

    let found = w.list();
    assert_eq!(
        names(&found),
        [
            "Scratch 1.txt",
            "Scratch 1.sql",
            "Scratch 2.sql",
            "Scratch 1.txt"
        ]
    );
    assert_eq!(found[0].place, Place::Folder(w.base.join("other")));
    assert_eq!(found[1].place, Place::Folder(w.base.join("work")));
    assert_eq!(&*found[1].text, "select here");
    assert_eq!(found[3].place, Place::Everywhere);
    assert!(found[3].pinned && !found[1].pinned);
    w.ide.pin_scratch(&all, false).unwrap();
    assert!(!w.list()[3].pinned);

    // Nothing is kept of it once the window is closed.
    w.ide.show_scratches(false);
    assert!(w.ide.scratches().is_empty());
}

#[test]
fn another_name_can_be_another_language() {
    let mut w = Work::new();
    let doc = w.ide.new_scratch(Keep::Folder, "txt", "").unwrap();
    let path = w.path(doc);
    w.ide.pin_scratch(&path, true).unwrap();
    w.write(doc, "{");
    let to = w.ide.rename_scratch(&path, "Answer").unwrap();
    assert_eq!(to.file_name().unwrap(), "Answer.txt");
    let to = w.ide.rename_scratch(&to, "Answer.json").unwrap();
    assert_eq!(w.path(doc), to);
    assert_eq!(w.ide.document(doc).unwrap().language.as_str(), "json");
    w.write(doc, "}");
    w.ide.settle_scratch(doc).unwrap();
    assert_eq!(fs::read_to_string(&to).unwrap(), "{}");
    assert!(!path.exists());
    let found = w.list();
    assert_eq!(names(&found), ["Answer.json"]);
    assert!(found[0].pinned, "its pin was lost");

    let second = w.ide.new_scratch(Keep::Folder, "json", "").unwrap();
    let second = w.path(second);
    for bad in ["Answer", "../x", "", "a/b", "nul"] {
        assert!(w.ide.rename_scratch(&second, bad).is_err(), "{bad:?}");
    }
    assert!(second.exists());
}

#[test]
fn a_deleted_scratch_can_be_brought_back() {
    let mut w = Work::new();
    let doc = w.ide.new_scratch(Keep::Folder, "txt", "").unwrap();
    let path = w.path(doc);
    w.write(doc, "not saved yet");
    w.ide.delete_scratch(&path).unwrap();
    assert!(w.ide.document(doc).is_none());
    assert!(!path.exists());
    let gone = w.list();
    assert!(matches!(gone[0].place, Place::Deleted(_)));
    assert_eq!(&*gone[0].text, "not saved yet");
    assert!(w.ide.delete_scratch(&gone[0].path).is_err());

    // Its name was given away meanwhile.
    w.ide.new_scratch(Keep::Folder, "txt", "new").unwrap();
    let back = w.ide.restore_scratch(&gone[0].path).unwrap();
    assert_eq!(back, path.with_file_name("Scratch 1 2.txt"));
    assert_eq!(fs::read_to_string(&back).unwrap(), "not saved yet");
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    let deleted = w.base.join("config/scratchpads/deleted");
    assert_eq!(fs::read_dir(&deleted).unwrap().count(), 0);

    w.ide.delete_scratch(&back).unwrap();
    assert!(w.ide.forget_scratch(&path).is_err(), "it is not deleted");
    let gone = w.list().pop().unwrap();
    w.ide.forget_scratch(&gone.path).unwrap();
    assert!(!gone.path.exists());
    assert_eq!(names(&w.list()), ["Scratch 1.txt"]);
}

#[test]
fn what_was_deleted_long_ago_goes_and_nothing_else() {
    let mut w = Work::new();
    let doc = w.ide.new_scratch(Keep::Everywhere, "txt", "old").unwrap();
    let path = w.path(doc);
    w.ide.delete_scratch(&path).unwrap();
    let deleted = w.base.join("config/scratchpads/deleted");
    let now = fs::read_dir(&deleted).unwrap().next().unwrap().unwrap();
    let seconds = now
        .file_name()
        .to_string_lossy()
        .split_once('-')
        .unwrap()
        .0
        .to_owned();
    let seconds: u64 = seconds.parse().unwrap();
    let days = |n: u64| deleted.join(format!("{}-0", seconds - n * 24 * 60 * 60));
    fs::create_dir_all(days(13).join("everywhere")).unwrap();
    fs::write(days(13).join("everywhere/recent.txt"), "").unwrap();
    fs::rename(now.path(), days(15)).unwrap();
    fs::create_dir_all(deleted.join("mine")).unwrap();
    assert_eq!(names(&w.list()), ["recent.txt"]);
    assert!(!days(15).exists());
    assert!(deleted.join("mine").exists(), "not one of ours");
}

#[test]
fn a_selection_becomes_a_scratch_in_its_language() {
    let mut w = Work::new();
    let file = w.base.join("work/a.py");
    fs::write(&file, "def f():\n    return 1\n").unwrap();
    let doc = w.ide.open_file(&file).unwrap();
    assert_eq!(w.ide.scratch_source(doc), None);
    let part = Selection { anchor: 0, head: 8 };
    w.ide
        .set_selections(doc, SelectionSet::new(part, Vec::new()));
    let (text, extension) = w.ide.scratch_source(doc).unwrap();
    assert_eq!((text.as_str(), extension.as_str()), ("def f():", "py"));
}

#[test]
fn switched_off_it_saves_and_leaves_everything_there() {
    let mut w = Work::new();
    let doc = w.ide.new_scratch(Keep::Folder, "txt", "").unwrap();
    let path = w.path(doc);
    w.write(doc, "kept");
    assert!(w.ide.presentation().view(VIEW).is_some());
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "kept");
    assert!(w.ide.document(doc).is_some(), "the tab went away");
    assert!(w.ide.presentation().view(VIEW).is_none());
    assert!(w.ide.new_scratch(Keep::Folder, "txt", "").is_err());

    // It is an ordinary file now, which the person saves.
    w.write(doc, " not");
    for s in 0..10 {
        w.ide.poll(Instant::now() + Duration::from_secs(s * 10));
    }
    assert!(w.ide.document(doc).unwrap().is_dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "kept");
    w.ide.set_extension_enabled(EXTENSION, true).unwrap();
    w.until("never saved", |ide| !ide.document(doc).unwrap().is_dirty());
    assert_eq!(names(&w.list()), ["Scratch 1.txt"]);
}

#[test]
#[ignore = "a measurement: run it alone, with --nocapture"]
fn what_it_costs() {
    let mut w = Work::new();
    let first = w.ide.new_scratch(Keep::Folder, "txt", "x").unwrap();
    let folder = w.path(first).parent().unwrap().to_path_buf();
    for n in 0..1_999 {
        let line = format!("line of scratch {n}\n");
        fs::write(folder.join(format!("n{n}.txt")), line.repeat(100)).unwrap();
    }
    let begin = Instant::now();
    w.ide.show_scratches(true);
    println!("asked on the owner's thread in {:?}", begin.elapsed());
    w.until("the list", |ide| !ide.scratches().is_empty());
    println!("2,000 scratches listed after {:?}", begin.elapsed());
    w.write(first, "y");
    let begin = Instant::now();
    for _ in 0..1_000 {
        w.ide.poll(begin);
    }
    println!(
        "a poll with one unsaved scratch: {:?}",
        begin.elapsed() / 1_000
    );
}
