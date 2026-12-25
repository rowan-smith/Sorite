//! Configuration keys (P4-035) through the core: from the code that reads
//! a key to the files that set it and back, and the keys offered where
//! code names one.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::semantics::{LocationList, ResultClass};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const PROGRAM: &str = r#"var host = builder.Configuration["Smtp:Host"];
var main = builder.Configuration.GetConnectionString("Main");
var none = builder.Configuration["Nowhere"];
"#;
const SETTINGS: &str = r#"{
  "Smtp": { "Host": "mail.example", "Password": "do-not-show" },
  "ConnectionStrings": { "Main": "Server=secret-server" }
}
"#;
const JAVA: &str = r#"class Mail {
    @Value("${shop.mail-host}")
    String host;
}
"#;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn workspace() -> Fixture {
    workspace_of(&[
        ("api/Program.cs", PROGRAM),
        ("api/appsettings.json", SETTINGS),
        (
            "api/appsettings.Development.json",
            r#"{ "Smtp": { "Host": "localhost" } }"#,
        ),
        ("mail/src/main/java/Mail.java", JAVA),
        (
            "mail/src/main/resources/application.yml",
            "shop:\n  mailHost: mail.example\n",
        ),
    ])
}

fn workspace_of(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    for (rel, text) in files {
        write(&root, rel, text);
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    until(&mut ide, "indexing", |i| {
        i.indexing_status().is_some() && i.indexing_idle()
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn open(&mut self, rel: &str) -> DocumentId {
        self.ide.open_file(&self.root.join(rel)).unwrap()
    }

    /// The caret after `needle`.
    fn caret(&mut self, id: DocumentId, needle: &str) {
        let text = self.ide.document(id).unwrap().text.text().to_string();
        let byte = text.find(needle).expect("needle") + needle.len();
        let at = self.ide.document(id).unwrap().text.byte_to_char(byte);
        self.ide.set_selection(id, Selection::caret(at));
    }

    fn relations(&mut self, id: DocumentId) -> LocationList {
        self.ide.close_locations();
        self.ide.cross_language_relations(id).unwrap();
        until(&mut self.ide, "the relations", |i| {
            i.locations().is_some() && !i.cross_language_pending()
        });
        self.ide.locations().unwrap().clone()
    }

    /// (file, line, preview) of each result.
    fn places(&self, list: &LocationList) -> Vec<(String, u32, String)> {
        list.items
            .iter()
            .map(|i| {
                let rel = i.path.strip_prefix(&self.root).unwrap();
                (
                    rel.to_string_lossy().replace('\\', "/"),
                    i.position.line,
                    i.preview.clone().unwrap_or_default(),
                )
            })
            .collect()
    }

    fn offered(&mut self, id: DocumentId) -> Vec<(String, String)> {
        self.ide
            .request_completion(id, CompletionTrigger::Invoked)
            .unwrap();
        until(&mut self.ide, "the keys", |i| i.completion().is_some());
        let view = self.ide.completion().unwrap();
        view.entries
            .into_iter()
            .map(|e| (e.label, e.detail.unwrap_or_default()))
            .collect()
    }
}

fn row(file: &str, line: u32, name: &str) -> (String, u32, String) {
    (file.into(), line, name.into())
}

#[test]
fn a_key_leads_to_the_files_that_set_it_and_back() {
    let mut f = workspace();
    let program = f.open("api/Program.cs");
    f.caret(program, "\"Smtp:H");
    let list = f.relations(program);
    assert_eq!(
        f.places(&list),
        [
            row("api/appsettings.Development.json", 0, "Host"),
            row("api/appsettings.json", 1, "Host"),
        ],
        "every file that sets it"
    );
    assert!(
        list.items
            .iter()
            .all(|i| i.class == ResultClass::Approximate),
        "names are not resolved"
    );
    let note = list.items[0].relation.as_deref().unwrap();
    assert!(note.contains("set in configuration"), "{note}");
    assert!(!format!("{list:?}").contains("mail.example"), "no value");

    let settings = f.open("api/appsettings.json");
    f.caret(settings, "\"Mai");
    let list = f.relations(settings);
    assert_eq!(f.places(&list), [row("api/Program.cs", 1, "Main")]);
    let note = list.items[0].relation.as_deref().unwrap();
    assert!(note.contains("read by"), "{note}");

    let java = f.open("mail/src/main/java/Mail.java");
    f.caret(java, "${shop");
    let list = f.relations(java);
    assert_eq!(
        f.places(&list),
        [row(
            "mail/src/main/resources/application.yml",
            1,
            "mailHost"
        )]
    );
}

#[test]
fn keys_are_offered_where_code_names_one_without_their_values() {
    let mut f = workspace();
    let program = f.open("api/Program.cs");
    f.caret(program, "Configuration[\"");
    let offered = f.offered(program);
    let both = "api/appsettings.Development.json, api/appsettings.json";
    assert_eq!(
        offered,
        [
            ("ConnectionStrings".into(), "api/appsettings.json".into()),
            (
                "ConnectionStrings:Main".into(),
                "api/appsettings.json".into()
            ),
            ("Smtp".into(), both.into()),
            ("Smtp:Host".into(), both.into()),
            ("Smtp:Password".into(), "api/appsettings.json".into()),
        ]
    );
    f.ide.completion_close();

    // What the call implies is left out, and what is typed narrows it.
    f.caret(program, "GetConnectionString(\"Ma");
    let offered = f.offered(program);
    assert_eq!(
        offered,
        [("Main".to_owned(), "api/appsettings.json".to_owned())]
    );
    f.ide.completion_accept().unwrap();
    until(&mut f.ide, "the insertion", |i| i.completion().is_none());
    let text = f.ide.document(program).unwrap().text.text().to_string();
    assert!(text.contains("GetConnectionString(\"Mainin\")"), "{text}");
    f.ide.undo(program);

    // Elsewhere nothing of it is offered.
    f.caret(program, "var hos");
    let _ = f
        .ide
        .request_completion(program, CompletionTrigger::Invoked);
    assert!(f.ide.completion().is_none());
}

#[test]
fn an_answer_for_text_that_changed_is_not_shown() {
    let mut f = workspace();
    let program = f.open("api/Program.cs");
    f.caret(program, "Configuration[\"");
    f.ide
        .request_completion(program, CompletionTrigger::Invoked)
        .unwrap();
    assert!(f.ide.cross_language_pending());
    f.ide.edit(program, EditCommand::Insert("\"]; // ".into()));
    until(&mut f.ide, "the lookup", |i| !i.cross_language_pending());
    assert!(f.ide.completion().is_none());
}

/// Two programs that set the same key do not lead into each other's
/// settings; a library that belongs to neither leads to both. On real
/// repositories of many projects, linking every file that set a key gave
/// hundreds of links that were not the program's own.
#[test]
fn a_program_reads_its_own_settings_and_a_library_everyones() {
    let one = r#"var host = builder.Configuration["Smtp:Host"];"#;
    let set = r#"{ "Smtp": { "Host": "a" } }"#;
    let yml = "shop:\n  mail-host: a\n";
    let mut f = workspace_of(&[
        ("src/Web/Pages/Index.cs", one),
        ("src/Web/appsettings.json", set),
        ("src/Api/Program.cs", one),
        ("src/Api/appsettings.json", set),
        ("src/Common/Mail.cs", one),
        ("one/src/main/java/Mail.java", JAVA),
        ("one/src/main/resources/application.yml", yml),
        ("two/src/main/resources/application.yml", yml),
    ]);
    let mut from = |file: &str, needle: &str| -> Vec<String> {
        let id = f.open(file);
        f.caret(id, needle);
        let list = f.relations(id);
        f.places(&list).into_iter().map(|(file, ..)| file).collect()
    };
    assert_eq!(
        from("src/Web/Pages/Index.cs", "\"Smtp"),
        ["src/Web/appsettings.json"]
    );
    assert_eq!(
        from("src/Common/Mail.cs", "\"Smtp"),
        ["src/Api/appsettings.json", "src/Web/appsettings.json"]
    );
    assert_eq!(
        from("one/src/main/java/Mail.java", "${shop"),
        ["one/src/main/resources/application.yml"]
    );
    // And back: only the programs that see this file.
    assert_eq!(
        from("src/Api/appsettings.json", "\"Hos"),
        ["src/Api/Program.cs", "src/Common/Mail.cs"]
    );
}
