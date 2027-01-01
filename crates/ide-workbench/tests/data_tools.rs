//! When the Data Tools window asks and about what (P4E-007), through the
//! core with the bundled extension on.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::data_tools::{Answer, EXTENSION, SHOW, VIEW};
use ide_core::documents::DocumentId;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::data_tools::{DataToolsModel, ToolKind, counted, judged};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    ide: Ide,
}

fn fixture(on: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (root, config) = (base.join("work"), base.join("config"));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(root.join("a.json"), "{\"a\": 1}\n").unwrap();
    fs::write(root.join("crlf.txt"), b"\xef\xbb\xbfabc\r\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.clone())));
    ide.open_workspace(&root).unwrap();
    if on {
        ide.set_extension_enabled(EXTENSION, true).unwrap();
    }
    Fixture {
        _dir: dir,
        root,
        config,
        ide,
    }
}

impl Fixture {
    fn open(&mut self, name: &str) -> DocumentId {
        self.ide.open_file(&self.root.join(name)).unwrap()
    }

    /// The answer once nothing waits any more.
    fn answer(&mut self, m: &mut DataToolsModel, doc: Option<DocumentId>) -> Arc<Answer> {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            self.ide.poll(Instant::now());
            // Later by the pause, so the test need not wait for it.
            m.follow(&mut self.ide, doc, Instant::now());
            m.follow(
                &mut self.ide,
                doc,
                Instant::now() + Duration::from_millis(300),
            );
            if let Some(answer) = m.answer(&self.ide) {
                return answer;
            }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn off_is_dead() {
    let mut f = fixture(false);
    let doc = f.open("a.json");
    assert!(f.ide.presentation().view(VIEW).is_none());
    assert!(f.ide.commands().get(SHOW).is_none());
    let mut m = DataToolsModel::default();
    m.follow(&mut f.ide, Some(doc), Instant::now());
    assert!(f.ide.data_tools_question().is_none(), "nothing is asked");

    let mut f = fixture(true);
    let doc = f.open("a.json");
    f.answer(&mut DataToolsModel::default(), Some(doc));
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(f.ide.data_tools_answer().is_none());
    assert!(f.ide.data_tools_question().is_none());
}

#[test]
fn a_text_that_changes_is_asked_about_once_it_stands_still() {
    let mut f = fixture(true);
    let doc = f.open("a.json");
    let mut m = DataToolsModel::default();
    m.choices.query = "$.a".into();
    f.answer(&mut m, Some(doc));
    let asked = f.ide.data_tools_question().cloned();
    let now = Instant::now();
    f.ide.set_selection(doc, Selection::new(6, 7));
    f.ide.set_selection(doc, Selection::caret(7));
    for (i, typed) in ["2", "3", "4"].iter().enumerate() {
        f.ide.edit(doc, EditCommand::Type((*typed).into()));
        let at = now + Duration::from_millis(100 * i as u64);
        assert!(m.follow(&mut f.ide, Some(doc), at).is_some(), "it waits");
        assert!(m.is_waiting());
    }
    assert_eq!(f.ide.data_tools_question().cloned(), asked, "not yet");
    let later = now + Duration::from_secs(1);
    assert!(m.follow(&mut f.ide, Some(doc), later).is_none());
    let Answer::Matches { rows, .. } = &*f.answer(&mut m, Some(doc)) else {
        panic!()
    };
    assert_eq!(rows[0].look.as_deref(), Some("1234"));
    // The place is good while the text is the one that was asked about.
    let row = rows[0].clone();
    assert_eq!(m.place(&f.ide, &row, false), Some((doc, 6..10)));
    f.ide.edit(doc, EditCommand::Type("5".into()));
    assert_eq!(m.place(&f.ide, &row, false), None);
    let changed = m.replace(&mut f.ide, "x").unwrap_err();
    assert!(changed.contains("changed meanwhile"), "{changed}");
}

/// What the tools of other programs say about the same file.
#[test]
fn a_hash_is_that_of_the_saved_file() {
    let mut f = fixture(true);
    let doc = f.open("crlf.txt");
    let mut m = DataToolsModel::default();
    m.choices.tool = ToolKind::Hash;
    let Answer::Hashes(hashes) = &*f.answer(&mut m, Some(doc)) else {
        panic!()
    };
    // sha256sum crlf.txt
    assert_eq!(hashes[0].1, SAVED);
}

const SAVED: &str = "c3199f17595cd7b59cea561d9cb96f204ef903c38b1b9cb4a50b7e68d286f675";

/// What a file holds. Windows refuses to read a locked one, and may take
/// a moment to unlock it after the handle that held it was closed.
fn unlocked(path: &Path) -> Vec<u8> {
    const LOCK_VIOLATION: i32 = 33;
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        match fs::read(path) {
            Ok(bytes) => return bytes,
            Err(why) if cfg!(windows) && why.raw_os_error() == Some(LOCK_VIOLATION) => {
                assert!(Instant::now() < end, "{} stays locked", path.display());
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(why) => panic!("{}: {why}", path.display()),
        }
    }
}

/// A token and its key are in no file of Sorite's, and in no log of it.
#[test]
fn what_is_typed_is_saved_nowhere() {
    let mut f = fixture(true);
    let mut m = DataToolsModel::default();
    m.choices.tool = ToolKind::Token;
    m.choices.own = true;
    m.text = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJtYXJrZXItc2VjcmV0In0.AAAA".into();
    m.key = "marker-key-7731".into();
    m.typed();
    let Answer::Token(told) = &*f.answer(&mut m, None) else {
        panic!()
    };
    assert!(told.claims.contains("marker-secret"));
    let said = judged(told);
    assert!(
        said[0].0 && said[0].1.contains("does not match"),
        "{said:?}"
    );
    assert!(!format!("{m:?}").contains("marker"));
    m.rest(&mut f.ide);
    assert!(f.ide.data_tools_answer().is_none());
    let mut looked = 0;
    let mut folders = vec![f.config.clone(), f.root.clone()];
    drop(f.ide);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            looked += 1;
            let text = String::from_utf8_lossy(&unlocked(&path)).into_owned();
            for secret in ["marker-", "eyJhbGci"] {
                assert!(!text.contains(secret), "{}", path.display());
            }
        }
    }
    assert!(looked >= 2);
}

#[test]
fn what_is_missing_is_said() {
    let mut f = fixture(true);
    let mut m = DataToolsModel::default();
    let now = Instant::now();
    m.follow(&mut f.ide, None, now);
    assert_eq!(m.missing(), Some("Open a file, or choose Own Text."));
    m.choices.own = true;
    m.follow(&mut f.ide, None, now);
    assert_eq!(m.missing(), Some("Type or paste a text above."));
    assert_eq!(counted(0, false, ToolKind::Query), "Nothing matches.");
    assert_eq!(counted(0, false, ToolKind::Compare), "Both say the same.");
    assert!(counted(1000, true, ToolKind::Query).contains("may be more"));
}
