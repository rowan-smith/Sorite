//! Rainbow CSV (P4E-052) in the core: where the caret is in a table, the
//! steps from field to field, what is wrong in the file, and nothing of it
//! while the extension is off.

use std::fs;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::decorations::ComputedKind;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::tables::{COMMANDS, EXTENSION, STATUS, Step, says};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

fn open(name: &str, text: &str, on: bool) -> (tempfile::TempDir, Ide, DocumentId) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::create_dir_all(base.join("work")).unwrap();
    fs::write(base.join("work").join(name), text).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("work")).unwrap();
    ide.set_extension_enabled(EXTENSION, on).unwrap();
    let doc = ide.open_file(&base.join("work").join(name)).unwrap();
    (dir, ide, doc)
}

/// Wait until the text as it is now has been read.
fn read(ide: &mut Ide, doc: DocumentId) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        ide.follow_table(Some(doc), Instant::now());
        ide.poll(Instant::now());
        if ide.table_step(doc, 0, Step::NextMistake).is_ok() {
            return;
        }
        assert!(Instant::now() < end, "the table was not read");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_caret_has_a_column_with_a_name() {
    // A byte order mark, Windows line ends and wide characters.
    let text = "\u{feff}naïve,city,note\r\n1,\"Köln, 𝄞\r\nsüd\",x\r\n2,Brno\r\n";
    let (_dir, mut ide, doc) = open("t.csv", text, true);
    assert_eq!(ide.document(doc).unwrap().language.as_str(), "csv");
    assert_eq!(ide.table_place(doc, 0), None, "not read yet");
    read(&mut ide, doc);
    let now = ide.document(doc).unwrap().text.text();
    let find = |what: &str| now[..now.find(what).unwrap()].chars().count();
    let place = |at: usize| ide.table_place(doc, at).unwrap();
    assert_eq!((place(0).record, place(0).column), (0, 0));
    let wide = place(find("süd"));
    assert_eq!((wide.record, wide.column, wide.columns), (1, 1, 3));
    assert_eq!(wide.name.as_deref(), Some("city"));
    // On the separator the caret is still in the field before it.
    assert_eq!(place(find(",x")).column, 1);
    assert_eq!(place(find("x\n")).column, 2);

    let summary = ide.table_summary(doc).unwrap();
    assert_eq!((summary.records, summary.columns), (3, 3));
    assert_eq!((summary.separator, summary.mistakes), (',', 1));
    let wrong = ide.table_mistakes(doc, find("Brno"));
    assert_eq!(wrong.len(), 1);
    assert_eq!(
        says(wrong[0]),
        "This record has 2 fields. The first one has 3."
    );
    assert!(ide.table_mistakes(doc, find("süd")).is_empty());

    let (x, two) = (find("x\n"), find("2,Brno"));
    ide.request_hover(doc, x).unwrap();
    let hover = ide.hover().unwrap().text.clone();
    assert_eq!(hover, "`note`\n\nColumn 3 of 3, record 2");
    let step = |at: usize, step: Step| ide.table_step(doc, at, step).unwrap();
    assert_eq!(step(0, Step::NextColumn), Some(find("city")));
    assert_eq!(step(find("süd"), Step::NextColumn), Some(x));
    assert_eq!(step(x, Step::NextColumn), Some(two));
    assert_eq!(step(two, Step::PreviousColumn), Some(x));
    assert_eq!(step(0, Step::PreviousColumn), None);
    // The third column of a record that has two: its last.
    assert_eq!(step(x, Step::NextRecord), Some(find("Brno")));
    assert_eq!(step(find("Brno"), Step::PreviousRecord), Some(find("\"K")));
    assert_eq!(step(two, Step::NextRecord), None);
    assert_eq!(step(0, Step::NextMistake), Some(two));
    assert_eq!(step(two, Step::NextMistake), Some(two), "the only one");
    assert_eq!(step(now.chars().count(), Step::PreviousMistake), Some(two));
}

#[test]
fn what_is_typed_is_read_again() {
    let (_dir, mut ide, doc) = open("t.csv", "1,2\n3\n", true);
    read(&mut ide, doc);
    // A first record with numbers has no names.
    assert_eq!(ide.table_place(doc, 2).unwrap().name, None);
    let end = ide.document(doc).unwrap().text.len_chars() - 1;
    ide.set_selection(doc, ide_core::text::Selection::caret(end));
    ide.edit(doc, EditCommand::Insert(",4".into()));
    assert_eq!(ide.table_place(doc, 2), None, "an old reading says nothing");
    assert!(ide.table_step(doc, 0, Step::NextColumn).is_err());
    assert_eq!(ide.table_summary(doc).unwrap().mistakes, 1);
    // Not with every key: it waits until the typing pauses.
    let now = Instant::now();
    let wait = ide.follow_table(Some(doc), now).expect("a pause");
    assert_eq!(ide.follow_table(Some(doc), now + wait), None);
    read(&mut ide, doc);
    assert_eq!(ide.table_summary(doc).unwrap().mistakes, 0);

    // The person's separator counts, for the colours too.
    let pipe = SettingData::Text("pipe".into());
    ide.set_extension_setting(EXTENSION, "separator", SettingLayer::User, pipe)
        .unwrap();
    ide.follow_table(Some(doc), Instant::now());
    let end = Instant::now() + Duration::from_secs(20);
    while ide.table_summary(doc).unwrap().separator != '|' {
        assert!(Instant::now() < end);
        ide.follow_table(Some(doc), Instant::now());
        ide.poll(Instant::now());
    }
    assert_eq!(ide.table_summary(doc).unwrap().columns, 1);

    // Another file, or none, in front: it is forgotten.
    ide.follow_table(None, Instant::now());
    assert_eq!(ide.table_summary(doc), None);
}

#[test]
fn off_means_gone() {
    let (_dir, mut ide, doc) = open("t.tsv", "a\tb\n1\t2\n", false);
    let coloured = |ide: &Ide| {
        let all = ide.decorations(doc, 0..3);
        all.iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DecorationKind::Computed(ComputedKind::Foreground(_))
                )
            })
            .count()
    };
    assert_eq!(coloured(&ide), 0);
    assert_eq!(ide.follow_table(Some(doc), Instant::now()), None);
    assert!(ide.presentation().status_item(STATUS).is_none());
    assert!(ide.commands().get(COMMANDS[0].0).is_none());

    ide.set_extension_enabled(EXTENSION, true).unwrap();
    assert_eq!(ide.document(doc).unwrap().language.as_str(), "tsv");
    assert_eq!(coloured(&ide), 4);
    read(&mut ide, doc);
    assert_eq!(ide.table_summary(doc).unwrap().separator, '\t');
    assert!(ide.commands().get(COMMANDS[0].0).is_some());

    ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert_eq!(coloured(&ide), 0);
    assert_eq!(ide.table_summary(doc), None);
    assert!(ide.presentation().status_item(STATUS).is_none());
    assert!(ide.commands().get(COMMANDS[0].0).is_none());
}
