//! P4E-035: TODO Explorer. Words left for later count in comments only,
//! with the language's own comment marks; the list of the folder agrees
//! with the marks in the editor, reads nothing before it is shown, follows
//! edits and files, and goes with the extension; changes are reviewed,
//! checked against what stands there, and undone as any edit.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_contracts::decorations::{ComputedKind, Urgency};
use ide_core::config::ConfigPaths;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::extensions::{SettingData, SettingLayer};
use ide_core::markers::{EXTENSION, MarkerChange, MarkersState, SHOW, VIEW};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const INSERT: &str = "sorite.todo-highlights/insert-todo";

struct Fixture {
    dir: tempfile::TempDir,
    work: PathBuf,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    for (name, text) in files {
        write(&work, name, text);
    }
    fs::create_dir_all(dir.path().join("config")).unwrap();
    Fixture {
        work: ide_core::workspace::canonicalize(&work).unwrap(),
        dir,
    }
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn ide(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(
        f.dir.path().join("config"),
    )));
    ide.open_workspace(&f.work).unwrap();
    ide
}

/// As a frontend that shows the view, until `done`.
fn show(ide: &mut Ide, what: &str, done: impl Fn(&Ide) -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        ide.follow_markers();
        ide.poll(Instant::now());
        let list = ide.markers();
        if list.state == MarkersState::Done && !list.refreshing && done(ide) {
            return;
        }
        assert!(
            Instant::now() < until,
            "{what}: {} markers",
            list.markers.len()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The list as `file:line word(owner) text`, `?` for a guess.
fn list(ide: &Ide, f: &Fixture) -> Vec<String> {
    let one = |m: &ide_core::markers::Marker| {
        let name = m.path.strip_prefix(&f.work).unwrap_or(&m.path);
        let owner = m.owner.as_ref().map_or(String::new(), |o| format!("({o})"));
        format!(
            "{}:{} {}{owner}{} {}",
            name.display().to_string().replace('\\', "/"),
            m.line + 1,
            m.word,
            if m.sure { "" } else { "?" },
            m.text
        )
    };
    ide.markers().markers.iter().map(one).collect()
}

/// The marked words of an open document.
fn marked(ide: &Ide, doc: DocumentId) -> Vec<(String, Urgency)> {
    let text = &ide.document(doc).unwrap().text;
    ide.decorations(doc, 0..text.len_lines())
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Marker { urgency, .. }) => {
                Some((text.slice_to_string(d.range), urgency))
            }
            _ => None,
        })
        .collect()
}

fn set(ide: &mut Ide, key: &str, value: &str) {
    ide.set_extension_setting(
        EXTENSION,
        key,
        SettingLayer::User,
        SettingData::Text(value.into()),
    )
    .unwrap();
}

const RUST: &str = "// TODO(sam): round up\nlet a = \"TODO\"; /* FIXME: why */\nlet todo = 1;\n";

#[test]
fn the_list_and_the_editor_agree_and_strings_do_not_count() {
    let f = fixture(&[
        ("src/a.rs", RUST),
        ("b.py", "x = '# TODO'  # HACK - slow\n"),
        ("c.html", "<p>TODO</p>\n<!-- TODO: title -->\n"),
        ("d.yaml", "a: b # TODO name\n"),
        ("notes.txt", "TODO buy milk\n"),
        ("node_modules/e.js", "// TODO: not ours\n"),
    ]);
    let mut ide = ide(&f);
    assert_eq!(ide.markers().state, MarkersState::Idle);
    ide.poll(Instant::now());
    assert_eq!(ide.markers().state, MarkersState::Idle, "nothing asked");
    show(&mut ide, "the list", |_| true);
    assert_eq!(
        list(&ide, &f),
        [
            "b.py:1 HACK slow",
            "c.html:2 TODO title",
            "d.yaml:1 TODO name",
            "notes.txt:1 TODO? buy milk",
            "src/a.rs:1 TODO(sam) round up",
            "src/a.rs:2 FIXME why",
        ]
    );
    let doc = ide.open_file(&f.work.join("src/a.rs")).unwrap();
    assert_eq!(
        marked(&ide, doc),
        [
            ("TODO(sam)".to_owned(), Urgency::Normal),
            ("FIXME".to_owned(), Urgency::High)
        ]
    );
    let plain = ide.open_file(&f.work.join("notes.txt")).unwrap();
    let guess = ide.decorations(plain, 0..1);
    assert!(guess[0].tooltip.as_ref().unwrap().contains("does not know"));
    let yaml = ide.open_file(&f.work.join("d.yaml")).unwrap();
    assert_eq!(marked(&ide, yaml).len(), 1);
}

#[test]
fn the_words_are_settings_and_both_follow_them() {
    let f = fixture(&[(
        "a.rs",
        "// NOTE one TODO two\n// fixme three\nlet NOTE = 1;\n",
    )]);
    let mut ide = ide(&f);
    show(&mut ide, "the list", |_| true);
    assert_eq!(list(&ide, &f), ["a.rs:1 TODO two"]);
    assert_eq!(ide.marker_words(), ["FIXME", "TODO", "HACK"]);
    let doc = ide.open_file(&f.work.join("a.rs")).unwrap();
    set(&mut ide, "notes", "NOTE");
    set(&mut ide, "words", "");
    show(&mut ide, "other words", |i| {
        i.markers().markers.len() == 1 && i.markers().markers[0].word == "NOTE"
    });
    assert_eq!(list(&ide, &f), ["a.rs:1 NOTE one TODO two"]);
    assert_eq!(marked(&ide, doc), [("NOTE".to_owned(), Urgency::Low)]);
    for key in ["anycase", "anywhere"] {
        ide.set_extension_setting(EXTENSION, key, SettingLayer::User, SettingData::Bool(true))
            .unwrap();
    }
    show(&mut ide, "any case, anywhere", |i| {
        i.markers().markers.len() == 3
    });
    assert_eq!(
        list(&ide, &f),
        [
            "a.rs:1 NOTE one TODO two",
            "a.rs:2 fixme three",
            "a.rs:3 NOTE? = 1;"
        ]
    );
    // No words: nothing is searched for.
    for key in ["urgent", "notes"] {
        set(&mut ide, key, " , ");
    }
    show(&mut ide, "no words", |i| i.markers().markers.is_empty());
}

#[test]
fn the_list_follows_edits_files_and_folders() {
    let f = fixture(&[("a.rs", "// TODO: a\n"), ("b.rs", "// TODO: b\n")]);
    let mut ide = ide(&f);
    show(&mut ide, "the list", |i| i.markers().markers.len() == 2);
    // Unsaved text counts as it stands, and again the file once it closes.
    let doc = ide.open_file(&f.work.join("a.rs")).unwrap();
    ide.set_selection(doc, Selection::caret(0));
    ide.edit(doc, EditCommand::Insert("// FIXME: first\n".into()));
    show(&mut ide, "the edit", |i| i.markers().markers.len() == 3);
    assert_eq!(list(&ide, &f)[..2], ["a.rs:1 FIXME first", "a.rs:2 TODO a"]);
    ide.undo(doc);
    show(&mut ide, "the undo", |i| i.markers().markers.len() == 2);
    // Files written, added and deleted outside.
    write(&f.work, "b.rs", "// TODO: changed\n");
    write(&f.work, "new/c.rs", "// HACK: c\n");
    show(&mut ide, "the files", |i| {
        i.markers().markers.len() == 3 && i.markers().markers[1].text == "changed"
    });
    fs::remove_file(f.work.join("b.rs")).unwrap();
    show(&mut ide, "the deletion", |i| i.markers().markers.len() == 2);
    // A second folder.
    let other = f.dir.path().join("other");
    write(&other, "d.go", "// TODO: d\n");
    ide.add_roots(vec![ide_core::workspace::canonicalize(&other).unwrap()])
        .unwrap();
    show(&mut ide, "the folder", |i| i.markers().markers.len() == 3);
    assert!(
        ide.markers()
            .markers
            .iter()
            .any(|m| m.path.ends_with("d.go"))
    );
}

/// Folders nobody has open are not watched: coming back to the window reads
/// the list again, and the old one stays until then.
#[test]
fn coming_back_to_the_window_reads_the_closed_folders() {
    let f = fixture(&[("a.rs", "// TODO: a\n"), ("deep/er/b.rs", "// TODO: b\n")]);
    let mut ide = ide(&f);
    // No list, nothing to read again.
    ide.check_external_changes_async();
    assert_eq!(ide.markers().state, MarkersState::Idle);
    show(&mut ide, "the list", |i| i.markers().markers.len() == 2);
    write(&f.work, "deep/er/b.rs", "// TODO: b\n// FIXME: c\n");
    ide.check_external_changes_async();
    show(&mut ide, "the closed folder", |i| {
        assert!(i.markers().markers.len() >= 2, "the old list stays");
        i.markers().markers.len() == 3
    });
}

#[test]
fn changes_are_proposed_checked_and_undone() {
    let text = "fn a() {\n    // TODO: gone\n    b(); // TODO: tail  \n    /* FIXME: one */ c();\n    /* long\n     * TODO: inside\n     */\n    /* TODO: starts\n     */\n}\n// HACK: last";
    let f = fixture(&[("a.rs", text)]);
    let mut ide = ide(&f);
    show(&mut ide, "the list", |_| true);
    let markers = ide.markers().markers.clone();
    let removable: Vec<bool> = markers.iter().map(|m| m.is_removable()).collect();
    assert_eq!(removable, [true, true, true, true, false, true]);
    assert!(
        ide.marker_proposal(&markers[4], &MarkerChange::Remove)
            .is_err()
    );
    let after = |ide: &Ide, n: usize, change: MarkerChange| {
        let proposal = ide.marker_proposal(&markers[n], &change).unwrap();
        ide.proposed_text(&proposal, &|_, _| true, 0).unwrap().1
    };
    let without = |old: &str, new: &str| text.replacen(old, new, 1);
    let gone = after(&ide, 0, MarkerChange::Remove);
    assert_eq!(gone, without("    // TODO: gone\n", ""));
    let tail = after(&ide, 1, MarkerChange::Remove);
    assert_eq!(tail, without(" // TODO: tail  ", ""));
    let one = after(&ide, 2, MarkerChange::Remove);
    assert_eq!(one, without("/* FIXME: one */", ""));
    let inside = after(&ide, 3, MarkerChange::Remove);
    assert_eq!(inside, without("     * TODO: inside\n", ""));
    assert_eq!(
        after(&ide, 5, MarkerChange::Remove),
        without("// HACK: last", "")
    );
    let word = after(&ide, 1, MarkerChange::Word("FIXME".into()));
    assert_eq!(word, without("TODO: tail", "FIXME: tail"));
    assert!(
        ide.marker_proposal(&markers[1], &MarkerChange::Word("a b".into()))
            .is_err()
    );

    // Applied to the open document, and undone there.
    let doc = ide.open_file(&f.work.join("a.rs")).unwrap();
    let proposal = ide
        .marker_proposal(&markers[0], &MarkerChange::Remove)
        .unwrap();
    ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert_eq!(ide.document(doc).unwrap().text.text(), gone);
    // What the list still shows is not there any more: refused.
    let stale = ide
        .marker_proposal(&markers[1], &MarkerChange::Remove)
        .unwrap();
    assert!(ide.preview_proposal(&stale).is_err());
    ide.undo(doc);
    assert_eq!(ide.document(doc).unwrap().text.text(), text);
}

#[test]
fn a_comment_is_inserted_as_the_language_writes_it() {
    let f = fixture(&[
        ("a.rs", ""),
        ("b.py", ""),
        ("c.html", ""),
        ("d.txt", ""),
        ("e.sql", ""),
    ]);
    let mut ide = ide(&f);
    for (name, text, caret) in [
        ("a.rs", "// TODO: ", 9),
        ("b.py", "# TODO: ", 8),
        ("c.html", "<!-- TODO:  -->", 11),
        ("d.txt", "TODO: ", 6),
        ("e.sql", "-- TODO: ", 9),
    ] {
        let doc = ide.open_file(&f.work.join(name)).unwrap();
        ide.execute_command(INSERT, Some(doc)).unwrap();
        let now = ide.document(doc).unwrap();
        assert_eq!(now.text.text(), text, "{name}");
        assert_eq!(now.selection, Selection::caret(caret), "{name}");
        ide.undo(doc);
        assert_eq!(ide.document(doc).unwrap().text.text(), "", "{name}");
    }
}

#[test]
fn off_is_dead() {
    let f = fixture(&[("a.rs", RUST)]);
    let mut ide = ide(&f);
    assert!(
        ide.extensions().get(EXTENSION).unwrap().is_enabled(),
        "as before"
    );
    assert!(ide.commands().get(SHOW).is_some());
    assert!(ide.presentation().view(VIEW).is_some());
    show(&mut ide, "the list", |_| true);
    let doc = ide.open_file(&f.work.join("a.rs")).unwrap();
    assert!(!marked(&ide, doc).is_empty());
    ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(ide.commands().get(SHOW).is_none());
    assert!(ide.commands().get(INSERT).is_none());
    assert!(ide.presentation().view(VIEW).is_none());
    assert!(marked(&ide, doc).is_empty());
    assert_eq!(ide.markers().markers, []);
    assert_eq!(ide.follow_markers(), None);
    ide.refresh_markers();
    assert_eq!(ide.markers().state, MarkersState::Idle);
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    show(&mut ide, "on again", |i| i.markers().markers.len() == 2);
}

#[test]
fn a_folder_full_of_them_is_cut_and_says_so() {
    let many = "// TODO: x\n".repeat(3_000);
    let f = fixture(&[("a.rs", &many), ("b.rs", &many), ("c.rs", &many)]);
    let mut ide = ide(&f);
    show(&mut ide, "the list", |_| true);
    let list = ide.markers();
    assert_eq!(list.markers.len(), ide_core::markers::MAX_MARKERS);
    assert!(list.truncated.as_ref().unwrap().contains("5000"));
}

/// What the marks and the list cost; printed with
/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_markers_cost() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let code = "fn a() {\n    let t = \"TODO\"; // plain\n    b(t); // TODO: c\n}\n";
    let bare = code.replace("TODO: c", "c");
    // Fewer than the list holds, so that one more shows in it.
    let big: String = (0..12_500)
        .map(|n| if n % 6_250 < 100 { code } else { &bare })
        .collect();
    let f = fixture(&[("a.rs", &big)]);
    for file in 0..5_000 {
        let text = "fn a() { b(); } // c\n".repeat(200);
        let text = if file % 100 == 0 {
            text + "// TODO: d\n"
        } else {
            text
        };
        write(&f.work, &format!("m{}/f{file}.rs", file % 50), &text);
    }
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.work.join("a.rs")).unwrap();
    for first in [0, 25_000] {
        while ide.decorations(doc, first..first + 60).len() < 10 {
            ide.poll(Instant::now());
        }
        let mut times: Vec<f64> = (0..50)
            .map(|n| {
                let at = ide.document(doc).unwrap().text.line_to_char(first + n);
                ide.set_selection(doc, Selection::caret(at));
                ide.edit(doc, EditCommand::Insert(" ".into()));
                let t = Instant::now();
                assert!(ide.decorations(doc, first..first + 60).len() >= 10);
                ms(t)
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("line {first}: an edit and a screen {:.2} ms", times[25]);
    }
    for _ in 0..3 {
        ide.refresh_markers();
        let t = Instant::now();
        show(&mut ide, "the list", |_| true);
        let n = ide.markers().markers.len();
        println!(
            "the folder, without the index: {:.0} ms, {n} markers",
            ms(t)
        );
    }
    std::thread::sleep(Duration::from_secs(1));
    write(&f.work, "new.rs", "// TODO: new\n");
    let t = Instant::now();
    let here = |i: &Ide| i.markers().markers.iter().any(|m| m.text == "new");
    show(&mut ide, "one file", here);
    println!("one file changed: {:.0} ms with the watcher", ms(t));
    let t = Instant::now();
    for _ in 0..1_000 {
        ide.follow_markers();
    }
    println!("asking while nothing changed: {:.1} µs", ms(t));
}
