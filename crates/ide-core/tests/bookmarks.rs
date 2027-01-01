//! Bookmarks Plus (P4E-036) in the core: marked lines keep to their line
//! through edits, undo, renames and changes from elsewhere, say so when they
//! cannot, and are kept for the workspace.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::bookmarks::{BookmarkId, EXTENSION, GO_TO, Standing, TOGGLE, VIEW, Words};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const TEXT: &str = "fn one() {}\n\nfn two() {\n    work();\n}\nfn three() {}\n";

struct Fixture {
    _dir: tempfile::TempDir,
    config: PathBuf,
    work: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (config, work) = (base.join("config"), base.join("work"));
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(work.join("src")).unwrap();
    fs::write(work.join("src/a.rs"), TEXT).unwrap();
    fs::write(work.join("b.txt"), "x\ny\n").unwrap();
    Fixture {
        _dir: dir,
        config,
        work,
    }
}

fn start(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(f.config.clone())));
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(&f.work).unwrap();
    ide
}

fn tick(ide: &mut Ide) {
    ide.poll(Instant::now());
}

fn mark(ide: &mut Ide, doc: DocumentId, line: usize) -> BookmarkId {
    ide.toggle_bookmark(doc, line).unwrap().unwrap()
}

fn put(ide: &mut Ide, doc: DocumentId, range: std::ops::Range<usize>, text: &str) {
    ide.set_selection(doc, Selection::new(range.start, range.end));
    ide.edit(doc, EditCommand::Insert(text.into()));
}

/// The line, what it says and whether it is known.
fn at(ide: &Ide, id: BookmarkId) -> (usize, &str, Standing) {
    let b = ide.bookmark(id).unwrap();
    (b.line, &b.text, b.standing)
}

fn named(name: &str, group: &str) -> Words {
    Words {
        name: name.into(),
        group: group.into(),
        ..Words::default()
    }
}

#[test]
fn a_bookmark_stays_with_its_line() {
    let f = fixture();
    let mut ide = start(&f);
    let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
    tick(&mut ide);
    let two = mark(&mut ide, doc, 2);
    let find = |ide: &Ide, what: &str| {
        let text = ide.document(doc).unwrap().text.text();
        text[..text.find(what).unwrap()].chars().count()
    };
    // Lines above: put in front of it, in front of the file, and away again.
    let start = find(&ide, "fn two");
    put(&mut ide, doc, start..start, "// why\n");
    assert_eq!(at(&ide, two).0, 3);
    put(&mut ide, doc, 0..0, "\n\n");
    assert_eq!(at(&ide, two).0, 5);
    assert_eq!(
        ide.bookmark_lines(&f.work.join("src/a.rs")),
        [(5, None)],
        "at once, without waiting"
    );
    put(&mut ide, doc, 0..3, "");
    tick(&mut ide);
    assert_eq!(at(&ide, two), (3, "fn two() {", Standing::Found));
    // Its text is changed: it is the same bookmark.
    let name = find(&ide, "two");
    put(&mut ide, doc, name..name + 3, "zwei");
    tick(&mut ide);
    assert_eq!(at(&ide, two), (3, "fn zwei() {", Standing::Found));
    // Enter in the blanks before the text.
    let inner = mark(&mut ide, doc, 4);
    let work = find(&ide, "work");
    put(&mut ide, doc, work - 2..work - 2, "\n");
    tick(&mut ide);
    assert_eq!(at(&ide, inner), (5, "work();", Standing::Found));
    // Below it nothing matters.
    let end = ide.document(doc).unwrap().text.len_chars();
    put(&mut ide, doc, end..end, "\n\n\n");
    tick(&mut ide);
    assert_eq!(at(&ide, two).0, 3);

    // Its line goes away whole, and comes back.
    let line = find(&ide, "fn zwei");
    put(&mut ide, doc, line..line + "fn zwei() {\n".len(), "");
    tick(&mut ide);
    assert_eq!(at(&ide, two), (3, "fn zwei() {", Standing::Lost));
    assert_eq!(ide.bookmark_at(doc, 3).map(|b| b.id), None);
    assert_ne!(ide.next_bookmark(None, true), Some(two));
    ide.undo(doc);
    tick(&mut ide);
    assert_eq!(at(&ide, two), (3, "fn zwei() {", Standing::Found));
}

#[test]
fn a_file_changed_elsewhere_keeps_what_can_be_found() {
    let f = fixture();
    let file = f.work.join("src/a.rs");
    let ids = {
        let mut ide = start(&f);
        let doc = ide.open_file(&file).unwrap();
        tick(&mut ide);
        for line in [0, 2, 3, 5] {
            mark(&mut ide, doc, line);
        }
        let id = ide.bookmarks()[1].id;
        ide.describe_bookmark(
            id,
            Words {
                name: " the \n second ".into(),
                group: "tour".into(),
                note: "first line\nsecond line".into(),
                number: Some(4),
            },
        );
        ide.bookmarks().to_vec()
    };
    assert_eq!(ids[1].words.name, "the second");
    // One line is where it was, one moved, one is there twice, one is gone.
    fs::write(
        &file,
        "fn one() {}\nwork();\nwork();\n// new\nfn two() {\n}\n",
    )
    .unwrap();
    let mut ide = start(&f);
    let all = ide.bookmarks().to_vec();
    assert_eq!(all.len(), 4);
    assert!(all.iter().all(|b| b.standing == Standing::Unread));
    assert_eq!(all[1].words, ids[1].words);
    let doc = ide.open_file(&file).unwrap();
    tick(&mut ide);
    let seen: Vec<_> = ide
        .bookmarks()
        .iter()
        .map(|b| (b.text.as_str(), b.line, b.standing))
        .collect();
    assert_eq!(
        seen,
        [
            ("fn one() {}", 0, Standing::Found),
            ("work();", 3, Standing::Lost),
            ("fn two() {", 4, Standing::Found),
            ("fn three() {}", 5, Standing::Lost),
        ]
    );
    // The steps go round the ones that are found.
    let step = |from: usize, forward: bool| {
        let id = ide.next_bookmark(Some((doc, from)), forward).unwrap();
        ide.bookmark(id).unwrap().line
    };
    assert_eq!((step(0, true), step(4, true)), (4, 0));
    assert_eq!((step(0, false), step(3, false)), (4, 0));
}

#[test]
fn moved_lines_and_files_are_kept() {
    let f = fixture();
    {
        let mut ide = start(&f);
        let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
        tick(&mut ide);
        mark(&mut ide, doc, 2);
        put(&mut ide, doc, 0..0, "\n");
        ide.poll(Instant::now() + Duration::from_secs(5));
        let saved = fs::read_to_string(f.config.join("bookmarks.toml")).unwrap();
        assert!(saved.contains("line = 4"), "{saved}");
        ide.save(doc).unwrap();
        ide.rename_path(&f.work.join("src"), "lib").unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !ide.bookmarks()[0].path.ends_with("lib/a.rs") {
            assert!(Instant::now() < end, "the folder was not renamed");
            tick(&mut ide);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let ide = start(&f);
    assert_eq!(ide.bookmarks()[0].path, f.work.join("lib/a.rs"));
}

#[test]
fn a_number_has_one_bookmark() {
    let f = fixture();
    let mut ide = start(&f);
    let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
    let (a, b) = (mark(&mut ide, doc, 0), mark(&mut ide, doc, 2));
    let three = Words {
        number: Some(3),
        ..Words::default()
    };
    ide.describe_bookmark(a, three.clone());
    ide.describe_bookmark(b, three);
    assert_eq!(ide.bookmark(a).unwrap().words.number, None);
    assert_eq!(ide.bookmark(b).unwrap().words.number, Some(3));
    assert_eq!(ide.toggle_bookmark(doc, 2), Ok(None), "off again");
    assert!(ide.bookmark(b).is_none());
    let untitled = ide.new_untitled();
    assert!(ide.toggle_bookmark(untitled, 0).is_err());
}

#[test]
fn a_list_is_shared_and_checked() {
    let f = fixture();
    let mut ide = start(&f);
    let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
    let (a, b) = (mark(&mut ide, doc, 2), mark(&mut ide, doc, 5));
    ide.describe_bookmark(a, named("Start here", "tour"));
    ide.describe_bookmark(b, named("", "other"));
    let (list, left) = ide.export_bookmarks(Some("tour")).unwrap();
    assert_eq!(left, 0);
    let text = ide.document(list).unwrap().text.text();
    assert!(text.contains("path = \"src/a.rs\"") && !text.contains("other"));
    let home = f.work.to_string_lossy().into_owned();
    assert!(!text.contains(&home), "no path of this computer: {text}");
    assert_eq!(ide.import_bookmarks(list), Ok(0), "all there already");
    ide.remove_bookmarks(&[a, b]);
    assert_eq!(ide.import_bookmarks(list), Ok(1));
    tick(&mut ide);
    let back = &ide.bookmarks()[0];
    assert_eq!((back.line, back.standing), (2, Standing::Found));
    assert_eq!(back.words, named("Start here", "tour"));

    let entry = |path: &str, line: u32| {
        format!(
            "sorite_bookmarks = 1\n[[bookmark]]\npath = \"src/a.rs\"\nline = 1\n[[bookmark]]\npath = {path:?}\nline = {line}\n"
        )
    };
    for (text, why) in [
        (
            entry("../out.rs", 1),
            "Bookmark 2 of the list names a place outside the folder.",
        ),
        (
            entry("/etc/passwd", 1),
            "Bookmark 2 of the list names a place outside the folder.",
        ),
        (
            entry("a\\b", 1),
            "Bookmark 2 of the list names a place outside the folder.",
        ),
        (
            entry("", 1),
            "Bookmark 2 of the list names a place outside the folder.",
        ),
        (entry("a", 0), "Bookmark 2 of the list has line 0."),
        (
            "sorite_bookmarks = 2\n".into(),
            "This list has format 2, and Sorite reads 1.",
        ),
    ] {
        let list = ide.new_untitled();
        put(&mut ide, list, 0..0, &text);
        assert_eq!(ide.import_bookmarks(list).unwrap_err(), why);
        assert_eq!(ide.bookmarks().len(), 1, "all or none");
    }
    let other = ide.open_file(&f.work.join("b.txt")).unwrap();
    assert!(ide.import_bookmarks(other).is_err());
}

#[test]
fn a_damaged_file_is_left_alone() {
    let f = fixture();
    let file = f.config.join("bookmarks.toml");
    for (text, why) in [
        ("version = [", "cannot be read"),
        ("version = 9\n", "newer"),
    ] {
        fs::write(&file, text).unwrap();
        let mut ide = start(&f);
        assert!(ide.bookmarks_problem().unwrap().contains(why));
        let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
        mark(&mut ide, doc, 0);
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}

#[test]
fn off_means_gone_but_kept() {
    let f = fixture();
    let mut ide = start(&f);
    let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
    mark(&mut ide, doc, 2);
    let there = |ide: &Ide| {
        let commands = [TOGGLE.to_owned(), format!("{GO_TO}3")];
        let commands = commands.iter().filter(|c| ide.commands().get(c).is_some());
        (ide.presentation().view(VIEW).is_some(), commands.count())
    };
    assert_eq!(there(&ide), (true, 2));
    ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert_eq!(there(&ide), (false, 0));
    assert!(ide.bookmarks().is_empty());
    assert!(ide.toggle_bookmark(doc, 0).is_err());
    // Edited meanwhile: found again by what the line says.
    put(&mut ide, doc, 0..0, "\n\n");
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    tick(&mut ide);
    let b = &ide.bookmarks()[0];
    assert_eq!((b.line, b.standing), (4, Standing::Found));
    // Another workspace has its own.
    let other = Path::new(&f.work).join("src");
    ide.save(doc).unwrap();
    ide.open_workspace(&other).unwrap();
    assert!(ide.bookmarks().is_empty());
}

/// Figures for the ledger, not a limit: what 2,000 bookmarks cost while a
/// person types above all of them in a file of 100,000 lines.
#[test]
#[ignore = "a measurement, run by hand in an optimised build"]
fn what_bookmarks_cost() {
    let f = fixture();
    let text: String = (0..100_000).map(|i| format!("line {i}\n")).collect();
    fs::write(f.work.join("b.txt"), text).unwrap();
    let mut ide = start(&f);
    let doc = ide.open_file(&f.work.join("b.txt")).unwrap();
    let typed = |ide: &mut Ide| {
        let mut all: Vec<Duration> = (0..500)
            .map(|_| {
                let at = Instant::now();
                put(ide, doc, 0..0, "x\n");
                tick(ide);
                at.elapsed()
            })
            .collect();
        all.sort();
        (all[250], all[475])
    };
    let none = typed(&mut ide);
    let at = Instant::now();
    let list: String = (0..2_000)
        .map(|i| {
            let line = 501 + i * 40;
            let n = line - 501;
            format!("[[bookmark]]\npath = \"b.txt\"\nline = {line}\ntext = \"line {n}\"\n")
        })
        .collect();
    let path = f.work.join("list.toml");
    fs::write(&path, format!("sorite_bookmarks = 1\n{list}")).unwrap();
    let shared = ide.open_file(&path).unwrap();
    assert_eq!(ide.import_bookmarks(shared).unwrap(), 2_000);
    let import = at.elapsed();
    tick(&mut ide);
    let many = typed(&mut ide);
    let found = |b: &ide_core::bookmarks::Bookmark| b.standing == Standing::Found;
    assert!(ide.bookmarks().iter().all(found));
    let path = ide.bookmarks()[0].path.clone();
    let at = Instant::now();
    assert_eq!(ide.bookmark_lines(&path).len(), 2_000);
    let lines = at.elapsed();
    println!("a line typed (median, p95): none {none:?}, 2000 {many:?}");
    println!("import {import:?}, marks of a file {lines:?}");
}
