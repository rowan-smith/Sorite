//! Sorite Localization in the core (P4E-022): translation files of a folder,
//! their problems, where sources ask for a text, and reviewed changes.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::localization::{Book, Change, EXTENSION, Kind, SOURCE, VIEW};
use ide_core::text::{EditCommand, Selection};
use ide_core::transaction::{ChangeKind, EditProposal};
use ide_core::{Ide, IdeEvent, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn wait(&mut self, what: &str, done: impl Fn(&Ide) -> bool) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut said = Vec::new();
        while !done(&self.ide) {
            assert!(Instant::now() < end, "timed out: {what}");
            said.extend(self.step());
        }
        said
    }

    fn step(&mut self) -> Vec<String> {
        let mut events = self.ide.poll(Instant::now());
        events.extend(self.ide.wait_for_background(Duration::from_millis(5)));
        let said = events.into_iter().filter_map(|e| match e {
            IdeEvent::Notice(n) => Some(n.text().to_owned()),
            _ => None,
        });
        said.collect()
    }

    fn open(&mut self, name: &str) -> DocumentId {
        self.ide.open_file(&self.root.join(name)).unwrap()
    }

    /// Put the caret behind these words.
    fn caret(&mut self, id: DocumentId, after: &str) {
        let text = self.ide.document(id).unwrap().text.text();
        let at = text.find(after).unwrap() + after.len();
        let at = text[..at].chars().count();
        self.ide.set_selection(id, Selection::caret(at));
    }

    fn book(&mut self) -> Arc<Book> {
        self.ide.read_localization().unwrap();
        self.wait("the book", |ide| !ide.reading_localization());
        assert_eq!(self.ide.localization_failure(), None);
        Arc::clone(self.ide.localization_book().unwrap())
    }

    /// The change as it is proposed for the only group, or why it is not.
    fn change(&mut self, change: Change) -> Result<EditProposal, String> {
        let book = self.book();
        self.ide.change_translations(&book.groups[0].id, change)?;
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < end, "timed out: the proposal");
            if let Some(said) = self.step().into_iter().next() {
                return Err(said);
            }
            if let Some(proposal) = self.ide.take_localization_proposal() {
                return Ok(proposal);
            }
        }
    }

    fn apply(&mut self, proposal: &EditProposal) {
        self.ide.open_refactoring(proposal.clone()).unwrap();
        self.ide.apply_refactoring(&[]).unwrap();
        self.wait("the change", |ide| ide.refactoring().is_none());
        self.ide.save_all();
    }

    fn file(&self, name: &str) -> String {
        let path = self.root.join(name);
        let open = self.ide.documents().find(|d| d.path == path);
        open.map_or_else(|| std::fs::read_to_string(path).unwrap(), |d| d.text.text())
    }

    /// The list of places, each as `file:line` with what stands beside it.
    fn places(&self) -> (String, Vec<String>) {
        let list = self.ide.locations().unwrap();
        let items = list.items.iter().map(|i| {
            let name = i.path.strip_prefix(&self.root).unwrap();
            let name = name.to_string_lossy().replace('\\', "/");
            let preview = i.preview.as_deref().unwrap_or("");
            format!("{name}:{} {preview}", i.position.line + 1)
        });
        (list.title.clone(), items.collect())
    }
}

/// `line code message` of what is among the problems of an open file.
fn shown(ide: &Ide, id: DocumentId) -> Vec<String> {
    let doc = ide.document(id).unwrap();
    let ours = (doc.diagnostics.iter()).filter(|d| d.source.as_deref() == Some(SOURCE));
    ours.map(|d| {
        let line = doc.text.char_to_line(d.range.start) + 1;
        format!("{line} {} {}", d.code.as_deref().unwrap_or(""), d.message)
    })
    .collect()
}

const EN: &str = "{\n  \"title\": \"Basket\",\n  \"things\": \"{{count}} things\",\n  \"pay\": \"Pay now\",\n  \"old\": \"Old\"\n}\n";
const DE: &str = "{\n  \"title\": \"Warenkorb é\",\n  \"things\": \"{{zahl}} Dinge\",\n  \"more\": \"Mehr\"\n}\n";
const APP: &str = "import { t } from 'i18next';\n\nexport const title = t('title');\nexport const pay = [t(\"pay\"), t('title'), t(`kind.${name}`)];\nexport const none = t('nowhere');\n";

fn shop() -> Fixture {
    fixture(&[
        ("locales/en.json", EN),
        ("locales/de.json", DE),
        ("src/app.ts", APP),
        ("package.json", "{\n  \"name\": \"shop\"\n}\n"),
        ("node_modules/x/locales/en.json", EN),
        ("node_modules/x/locales/de.json", DE),
    ])
}

#[test]
fn languages_are_compared_and_problems_shown_in_the_editor() {
    let mut f = shop();
    let de = f.open("locales/de.json");
    f.wait("problems", |ide| !shown(ide, de).is_empty());
    let all = shown(&f.ide, de);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(
        all.iter().any(|p| p.starts_with("3 placeholders")),
        "{all:?}"
    );
    assert!(all.iter().any(|p| p.starts_with("4 extra-key")), "{all:?}");
    let en = f.open("locales/en.json");
    f.wait("problems", |ide| !shown(ide, en).is_empty());
    assert_eq!(
        shown(&f.ide, en),
        [
            "4 missing-text No text for this in de",
            "5 missing-text No text for this in de"
        ]
    );

    let book = Arc::clone(f.ide.localization_book().unwrap());
    // The packages of others are not read.
    assert_eq!(book.groups.len(), 1);
    let group = &book.groups[0];
    assert!(group.compared);
    let names: Vec<String> = group.languages.iter().map(|l| l.name()).collect();
    assert_eq!(names, ["en", "de"]);
    assert_eq!(group.keys, ["title", "things", "pay", "old", "more"]);
    assert_eq!(group.findings.len(), 2);
    assert!(group.findings.iter().all(|x| x.kind != Kind::Missing));
    assert_eq!(book.uses("title").len(), 2);
    assert_eq!(book.uses("old").len(), 0);
    assert_eq!(book.dynamic(), 1);
    assert_eq!(book.unknown.keys().collect::<Vec<_>>(), ["nowhere"]);

    // What is typed counts at once, and goes with what was wrong.
    f.caret(de, "{{zahl");
    for _ in 0..4 {
        f.ide.edit(de, EditCommand::Backspace);
    }
    f.ide.edit(de, EditCommand::Insert("count".into()));
    f.wait("one problem", |ide| shown(ide, de).len() == 1);
    assert!(shown(&f.ide, de)[0].starts_with("4 extra-key"));

    // Nothing of it stays when it is switched off.
    f.ide.set_extension_enabled(EXTENSION, false).unwrap();
    f.step();
    assert!(shown(&f.ide, de).is_empty() && shown(&f.ide, en).is_empty());
    assert!(f.ide.localization_book().is_none());
    assert!(!f.ide.presentation().views().iter().any(|v| v.id == VIEW));
}

#[test]
fn a_key_leads_to_its_texts_and_back() {
    let mut f = shop();
    let app = f.open("src/app.ts");
    f.caret(app, "title = t('ti");
    f.ide.goto_definition(app).unwrap();
    f.wait("places", |ide| ide.locations().is_some());
    let (title, places) = f.places();
    assert_eq!(title, "title: 2 languages");
    assert_eq!(
        places,
        ["locales/en.json:2 Basket", "locales/de.json:2 Warenkorb é"]
    );

    // One text: there it goes.
    f.caret(app, "[t(\"pa");
    f.ide.go_to_translation(app).unwrap();
    f.wait("the file", |ide| {
        ide.documents().any(|d| d.path.ends_with("en.json"))
    });
    f.caret(app, "t('nowh");
    f.ide.go_to_translation(app).unwrap();
    let mut said = Vec::new();
    while said.is_empty() {
        said = f.step();
    }
    assert_eq!(said, ["No translation file has “nowhere”"]);
    f.caret(app, "export");
    assert!(f.ide.go_to_translation(app).is_err());

    let de = f.open("locales/de.json");
    f.caret(de, "\"titl");
    f.ide.find_references(de).unwrap();
    f.wait("uses", |ide| ide.locations().is_some_and(|l| l.references));
    let (title, places) = f.places();
    assert_eq!(title, "title: 2 places in sources");
    assert_eq!(places, ["src/app.ts:3 title", "src/app.ts:4 title"]);
    let list = f.ide.locations().unwrap();
    assert!(list.partial[0].contains("not by a compiler"));
}

#[test]
fn changes_are_proposed_and_leave_the_rest_as_it_is() {
    let mut f = shop();
    let text = |language: &str, key: &str, text: &str| Change::Text {
        language: language.into(),
        key: key.into(),
        texts: vec![(None, text.into())],
    };
    // A missing text is put where its neighbours are.
    let proposal = f.change(text("de", "pay", "Jetzt \"zahlen\"")).unwrap();
    assert_eq!(f.file("locales/de.json"), DE);
    f.apply(&proposal);
    let de = DE.replace(
        "Dinge\",\n",
        "Dinge\",\n  \"pay\": \"Jetzt \\\"zahlen\\\"\",\n",
    );
    assert_eq!(f.file("locales/de.json"), de);
    let same = f.change(text("de", "pay", "Jetzt \"zahlen\"")).unwrap_err();
    assert_eq!(same, "The text is the same already.");

    // A new name in all languages and where sources ask for it.
    let rename = |key: &str, name: &str| Change::Rename {
        key: key.into(),
        name: name.into(),
    };
    let proposal = f.change(rename("title", "heading")).unwrap();
    assert_eq!(proposal.kind, ChangeKind::Textual);
    assert!(proposal.explanation.contains("in 2 places"));
    assert!(proposal.explanation.contains("1 places put their key"));
    f.apply(&proposal);
    assert_eq!(
        f.file("src/app.ts"),
        APP.replace("t('title')", "t('heading')")
    );
    assert_eq!(f.file("locales/de.json"), de.replace("title", "heading"));
    assert_eq!(f.file("locales/en.json"), EN.replace("title", "heading"));
    let there = f.change(rename("heading", "pay")).unwrap_err();
    assert_eq!(there, "pay is there already.");

    // A new key, one that goes, and a new language.
    let proposal = f
        .change(Change::Key {
            key: "late".into(),
            text: "Late".into(),
        })
        .unwrap();
    f.apply(&proposal);
    assert!(
        f.file("locales/en.json")
            .ends_with("\"old\": \"Old\",\n  \"late\": \"Late\"\n}\n")
    );
    let proposal = f.change(Change::Remove { key: "old".into() }).unwrap();
    assert!(proposal.explanation.contains("1 places put their key"));
    f.apply(&proposal);
    assert!(!f.file("locales/en.json").contains("old"));
    let language = |code: &str| Change::Language { code: code.into() };
    assert!(f.change(language("de")).is_err());
    assert!(f.change(language("not one")).is_err());
    let proposal = f.change(language("fr")).unwrap();
    f.apply(&proposal);
    let french = f.root.join("locales/fr.json");
    f.wait("the file", |_| french.is_file());
    let book = f.book();
    let french = (book.groups[0].languages.iter()).find(|l| l.name() == "fr");
    assert_eq!(french.unwrap().missing.len(), 4);
}

const RESX: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<root>\n  <data name=\"Title\" xml:space=\"preserve\">\n    <value>Basket of {0}</value>\n  </data>\n</root>\n";

#[test]
fn names_of_dotnet_are_found_but_left_to_the_language_server() {
    let code = "class Page\n{\n    string Title() => Texts.Title;\n}\n";
    let mut f = fixture(&[
        ("Shop/Texts.resx", RESX),
        ("Shop/Texts.de.resx", &RESX.replace("Basket of {0}", "Korb")),
        ("Shop/Page.cs", code),
    ]);
    let book = f.book();
    assert_eq!(book.groups[0].name, "Shop/Texts.resx");
    let names: Vec<String> = (book.groups[0].languages.iter())
        .map(|l| l.name())
        .collect();
    assert_eq!(names, ["Default", "de"]);
    assert_eq!(book.groups[0].findings[0].kind, Kind::Values);
    assert_eq!(book.uses("Title").len(), 1);
    let page = f.open("Shop/Page.cs");
    f.caret(page, "Texts.Ti");
    f.ide.go_to_translation(page).unwrap();
    f.wait("places", |ide| ide.locations().is_some());
    assert_eq!(f.places().1[1], "Shop/Texts.de.resx:3 Korb");

    // A name of C# stays one.
    let rename = |key: &str, name: &str| Change::Rename {
        key: key.into(),
        name: name.into(),
    };
    let why = f.change(rename("Title", "Page.Title")).unwrap_err();
    assert!(why.contains("cannot be one"), "{why}");
    let proposal = f.change(rename("Title", "Heading")).unwrap();
    f.apply(&proposal);
    assert!(f.file("Shop/Page.cs").contains("Texts.Heading;"));
    assert!(f.file("Shop/Page.cs").contains("string Title()"));

    // A class that a tool writes is not ours to change.
    let made =
        "class Texts\n{\n    static string Heading => ResourceManager.GetString(\"Heading\");\n}\n";
    std::fs::write(f.root.join("Shop/Texts.Designer.cs"), made).unwrap();
    assert!(f.change(rename("Title", "Top")).is_err());
    let why = f.change(rename("Heading", "Top")).unwrap_err();
    assert!(why.contains("A tool of .NET writes"), "{why}");
}

const PO: &str = "msgid \"\"\nmsgstr \"\"\n\"Language: de\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n#: shop.py:3\nmsgid \"Basket\"\nmsgstr \"Korb\"\n\n#, fuzzy\nmsgid \"Pay\"\nmsgstr \"Kauf\"\n\nmsgid \"Nothing\"\nmsgstr \"\"\n";

#[test]
fn a_gettext_file_is_looked_at_by_itself() {
    let mut f = fixture(&[
        ("locale/de/LC_MESSAGES/shop.po", PO),
        (
            "shop.py",
            "from gettext import gettext as _\n\nprint(_(\"Basket\"))\n",
        ),
    ]);
    let po = f.open("locale/de/LC_MESSAGES/shop.po");
    f.wait("problems", |ide| shown(ide, po).len() == 2);
    let all = shown(&f.ide, po);
    assert!(
        all.iter().any(|p| p.starts_with("13 unsure-text")),
        "{all:?}"
    );
    assert!(
        all.contains(&"15 missing-text There is no text yet".to_owned()),
        "{all:?}"
    );
    assert!(!f.ide.localization_book().unwrap().groups[0].compared);
    f.caret(po, "msgid \"Bask");
    f.ide.find_references(po).unwrap();
    f.wait("uses", |ide| ide.locations().is_some());
    assert_eq!(f.places().1, ["shop.py:3 Basket"]);
    // New texts come from the sources here.
    let new = Change::Key {
        key: "New".into(),
        text: "Neu".into(),
    };
    assert!(f.change(new).unwrap_err().contains("gettext"));
}

#[test]
fn nothing_is_read_before_it_is_needed_and_then_what_changes() {
    let mut f = shop();
    let app = f.open("src/app.ts");
    let package = f.open("package.json");
    for _ in 0..20 {
        f.step();
    }
    assert!(f.ide.localization_book().is_none() && !f.ide.reading_localization());
    assert!(shown(&f.ide, package).is_empty());
    f.ide.watch_localization(true);
    f.wait("the book", |ide| ide.localization_book().is_some());

    // Typed and not saved.
    f.caret(app, "export const none = t('");
    f.ide.edit(app, EditCommand::Insert("else".into()));
    f.wait("the new key", |ide| {
        let book = ide.localization_book().unwrap();
        book.unknown.contains_key("elsenowhere")
    });
    // A new file changes what belongs together.
    let path = f.root.join("locales/fr.json");
    std::fs::write(path, "{\n}\n").unwrap();
    f.wait("a language", |ide| {
        ide.localization_book().unwrap().groups[0].languages.len() == 3
    });
}
