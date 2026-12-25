//! Query facts of a document (ADR 0108 stage 2): the preliminary reading,
//! the compiler's answer that replaces it, and every reason not to use
//! one. The deterministic fake server stands in for the Roslyn language
//! server with Sorite's extension; `intelligence_real.rs` uses the real
//! ones.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_contracts::{Confidence, IntelligenceState, QueryEvidence, QueryExecution, Relation};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServerExtension, ServerStartup};
use ide_core::queries::{Answer, QueryReport};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const CODE: &str = "class C { void M(System.Collections.Generic.List<int> é) {
é.Where(v => v > 1).ToList();
} }
";

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn record(&self) -> PathBuf {
        self.dir.path().join("messages")
    }

    /// How often the server received `method`.
    fn received(&self, method: &str) -> usize {
        let quoted = format!("\"{method}\"");
        fs::read_to_string(self.record())
            .unwrap_or_default()
            .matches(&quoted)
            .count()
    }
}

fn fixture(code: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("A.cs"), code).unwrap();
    fs::write(root.join("notes.txt"), "a.Where(b)").unwrap();
    // The host only checks that the file is there; the fake loads nothing.
    let extensions = dir.path().join("extensions");
    fs::create_dir_all(&extensions).unwrap();
    fs::write(extensions.join("Fake.dll"), "").unwrap();
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        dir,
    }
}

fn server(f: &Fixture, args: &[&str]) -> ServerConfig {
    let record = f.record();
    let mut all = vec!["--record", record.to_str().unwrap()];
    all.extend(args);
    let mut config = ServerConfig::new("fake", fake_server(), &all);
    config.startup = Some(ServerStartup {
        extension: Some(ServerExtension {
            id: "test.fake".into(),
            file: "Fake.dll".into(),
            path: None,
            version: "1.0.0".into(),
            servers: vec!["9.9.9".into()],
            contract: 1,
            hello: "Fake.Hello".into(),
            queries: "Fake.Queries".into(),
        }),
        ..Default::default()
    });
    config
}

fn open(f: &Fixture, config: Option<ServerConfig>, extensions: &Path) -> (Ide, DocumentId) {
    let mut options = IdeOptions::new(ConfigPaths::at(f.dir.path().join("config")));
    options.server_overrides = vec![(LanguageId::new("csharp"), config)];
    options.server_extensions = vec![extensions.to_owned()];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let id = ide.open_file(&f.root.join("A.cs")).unwrap();
    (ide, id)
}

fn wait(ide: &mut Ide, what: &str, done: impl Fn(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out: {what}: {:?}",
            ide.query_report()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn insert_at_start(ide: &mut Ide, id: DocumentId, text: &str) {
    ide.set_selection(id, Selection::caret(0));
    ide.edit(id, EditCommand::Insert(text.into()));
}

/// Ask, and wait for both answers.
fn inspect(ide: &mut Ide, id: DocumentId) -> QueryReport {
    ide.inspect_queries(id).unwrap();
    wait(ide, "both answers", |ide| {
        ide.query_report()
            .is_some_and(|r| r.preliminary != Answer::Waiting && r.compiler != Answer::Waiting)
    });
    ide.query_report().unwrap().clone()
}

fn why(report: &QueryReport) -> &str {
    match &report.compiler {
        Answer::Unavailable(why) => why,
        other => panic!("expected no compiler answer: {other:?}"),
    }
}

#[test]
fn syntax_answers_first_and_the_compiler_replaces_it() {
    let f = fixture(CODE);
    let slow = "textDocument/_vs_dispatchExtensionMessage=300";
    let (mut ide, id) = open(
        &f,
        Some(server(&f, &["--delay", slow])),
        &f.dir.path().join("extensions"),
    );
    ide.inspect_queries(id).unwrap();
    wait(&mut ide, "the preliminary answer", |ide| {
        !ide.query_report().unwrap().facts().is_empty()
    });
    let report = ide.query_report().unwrap();
    assert_eq!(report.compiler, Answer::Waiting);
    let first = &report.facts()[0];
    assert_eq!(first.provenance.confidence, Confidence::Approximate);
    assert_eq!(first.steps.len(), 2);
    assert!(first.steps.iter().all(|s| s.evidence == QueryEvidence::Name
        && s.symbol.is_none()
        && s.type_name.is_empty()));
    assert!(first.facts().is_empty(), "names are not symbols");
    assert!(matches!(
        ide.query_intelligence(),
        IntelligenceState::Partial(_)
    ));

    wait(&mut ide, "the compiler's answer", |ide| {
        matches!(ide.query_report().unwrap().compiler, Answer::Ready(_))
    });
    let report = ide.query_report().unwrap();
    let fact = &report.facts()[0];
    assert_eq!(fact.provenance.confidence, Confidence::Authoritative);
    assert_eq!(fact.provenance.source.to_string(), "test.fake 1.0.0");
    assert_eq!(fact.source.element.as_deref(), Some("int"));
    assert_eq!(fact.steps[0].execution, QueryExecution::Streaming);
    // `é` is one UTF-16 unit and two bytes.
    assert_eq!(fact.steps[0].location.start.character, 2);
    let facts = fact.facts();
    assert_eq!(facts[0].relation, Relation::References);
    assert_eq!(ide.query_intelligence(), IntelligenceState::Ready);

    // An edit makes it stale at once; asking again renews it.
    insert_at_start(&mut ide, id, "\n");
    assert_eq!(ide.query_intelligence(), IntelligenceState::Stale);
    let again = inspect(&mut ide, id);
    assert_eq!(again.facts()[0].location.start.line, 2, "unsaved text");
    assert_eq!(ide.query_intelligence(), IntelligenceState::Ready);
}

#[test]
fn the_extension_is_loaded_once_and_only_when_asked() {
    let f = fixture(CODE);
    let (mut ide, id) = open(&f, Some(server(&f, &[])), &f.dir.path().join("extensions"));
    wait(&mut ide, "the server", |ide| {
        ide.server_extension_available(id, "language.inspectQueries")
            && f.received("textDocument/didOpen") == 1
            && ide.service_statuses().iter().all(|s| s.pid.is_some())
    });
    assert_eq!(f.received("server/_vs_activateExtension"), 0);
    inspect(&mut ide, id);
    inspect(&mut ide, id);
    assert_eq!(f.received("server/_vs_activateExtension"), 1);
    assert_eq!(f.received("workspace/_vs_dispatchExtensionMessage"), 1);
    assert_eq!(f.received("textDocument/_vs_dispatchExtensionMessage"), 2);
}

#[test]
fn other_versions_are_refused_and_the_server_goes_on() {
    for (args, says) in [
        (
            &["--extension-compiler", "10.0.0"][..],
            "tested with server version 9.9.9, and this one is 10.0.0",
        ),
        (&["--extension-broken"][..], "found no handler Fake.Queries"),
    ] {
        let f = fixture(CODE);
        let (mut ide, id) = open(&f, Some(server(&f, args)), &f.dir.path().join("extensions"));
        let report = inspect(&mut ide, id);
        assert!(why(&report).contains(says), "{report:?}");
        assert!(!report.facts().is_empty(), "the preliminary facts stay");
        assert_eq!(
            report.facts()[0].provenance.confidence,
            Confidence::Approximate
        );
        // Not asked again, and never asked about a document.
        inspect(&mut ide, id);
        assert!(ide.goto_definition(id).is_ok(), "the server still serves");
        // The server writes down what it receives in order: once this one
        // is there, so is everything sent before it.
        wait(&mut ide, "the server to receive the request", |_| {
            f.received("textDocument/definition") == 1
        });
        assert_eq!(f.received("server/_vs_activateExtension"), 1);
        assert_eq!(f.received("server/_vs_deactivateExtension"), 1);
        assert_eq!(f.received("textDocument/_vs_dispatchExtensionMessage"), 0);
    }
}

#[test]
fn a_spoiled_answer_is_not_shown() {
    for (marker, says) in [
        ("EXT_THROWS", "the extension failed: System.Exception"),
        ("EXT_UNLOADS", "was unloaded"),
        ("EXT_OTHER_TEXT", "another version of the text"),
        ("EXT_CONTRACT", "contract 9"),
        ("EXT_OUTSIDE", "outside the document"),
    ] {
        let f = fixture(&format!("// {marker}\n{CODE}"));
        let (mut ide, id) = open(&f, Some(server(&f, &[])), &f.dir.path().join("extensions"));
        let report = inspect(&mut ide, id);
        assert!(why(&report).contains(says), "{marker}: {report:?}");
        assert_eq!(
            report.facts()[0].provenance.confidence,
            Confidence::Approximate
        );
        inspect(&mut ide, id);
        // After an unload it is not used again by this process.
        let asked = if marker == "EXT_UNLOADS" { 1 } else { 2 };
        assert_eq!(
            f.received("textDocument/_vs_dispatchExtensionMessage"),
            asked,
            "{marker}"
        );
    }
}

#[test]
fn an_answer_for_older_text_is_dropped() {
    let f = fixture(CODE);
    let slow = "textDocument/_vs_dispatchExtensionMessage=300";
    let (mut ide, id) = open(
        &f,
        Some(server(&f, &["--delay", slow])),
        &f.dir.path().join("extensions"),
    );
    ide.inspect_queries(id).unwrap();
    wait(&mut ide, "the request", |_| {
        f.received("textDocument/_vs_dispatchExtensionMessage") == 1
    });
    insert_at_start(&mut ide, id, "// edited\n");
    wait(&mut ide, "the answer", |ide| {
        ide.query_report().unwrap().compiler != Answer::Waiting
    });
    let why = why(ide.query_report().unwrap());
    assert!(why.contains("dropped"), "{why}");
    assert_eq!(ide.query_intelligence(), IntelligenceState::Stale);
}

#[test]
fn revoking_trust_ends_the_request_and_closing_the_report_forgets_it() {
    let f = fixture(CODE);
    let slow = "textDocument/_vs_dispatchExtensionMessage=2000";
    let (mut ide, id) = open(
        &f,
        Some(server(&f, &["--delay", slow])),
        &f.dir.path().join("extensions"),
    );
    ide.inspect_queries(id).unwrap();
    wait(&mut ide, "the request", |_| {
        f.received("textDocument/_vs_dispatchExtensionMessage") == 1
    });
    ide.set_workspace_trust(false).unwrap();
    // What was learned under trust goes with it.
    assert!(ide.query_report().is_none());
    // Restricted: syntax still answers, no server is asked.
    let report = inspect(&mut ide, id);
    assert!(why(&report).contains("restricted"), "{report:?}");
    assert!(!report.facts().is_empty());
    ide.close_queries();
    assert!(ide.query_report().is_none());
}

#[test]
fn without_the_extension_or_a_server_only_syntax_answers() {
    // Not installed.
    let f = fixture(CODE);
    let (mut ide, id) = open(&f, Some(server(&f, &[])), &f.dir.path().join("nothing"));
    let report = inspect(&mut ide, id);
    assert!(why(&report).contains("not installed"), "{report:?}");
    assert_eq!(f.received("server/_vs_activateExtension"), 0);
    // In the workspace, where opened code could have put it.
    let f = fixture(CODE);
    fs::write(f.root.join("Fake.dll"), "").unwrap();
    let (mut ide, id) = open(&f, Some(server(&f, &[])), &f.root.clone());
    let report = inspect(&mut ide, id);
    assert!(!why(&report).is_empty());
    assert_eq!(f.received("server/_vs_activateExtension"), 0);
    // No server at all.
    let f = fixture(CODE);
    let (mut ide, id) = open(&f, None, &f.dir.path().join("extensions"));
    let report = inspect(&mut ide, id);
    assert!(!why(&report).is_empty());
    assert_eq!(report.facts().len(), 1);
    // A language without query pipelines.
    let notes = ide.open_file(&f.root.join("notes.txt")).unwrap();
    assert!(!ide.server_extension_available(notes, "language.inspectQueries"));
    assert!(ide.inspect_queries(notes).is_err());
}
