//! ADR 0095: in-process analysers in the core, with a synthetic analyser.
//! No worker before first use and none after the last document closes;
//! results are applied only while their stamp holds; a stalled analyser
//! holds one thread and gets nothing new; repeated failures switch it
//! off; disabling the extension removes everything it published;
//! retained state is host-owned and capped; completion and formatting are
//! answered only for the text they were asked at, and bad edits are
//! refused whole.

use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::analysis::{
    Analyser, AnalyserInfo, AnalysisDiagnostic, AnalysisError, AnalysisRequest, AnalysisResult,
    CompletionItem, DiagnosticSeverity, FoldKind, FoldRange, FormatOptions, OutlineItem, TextEdit,
};
use ide_core::languages::provider::{LanguageProvider, ProviderId, ProviderRole};
use ide_core::{Ide, IdeOptions};
use ide_text::EditCommand;

/// Released by a test to let a stalled call return.
static RELEASE: AtomicBool = AtomicBool::new(false);
/// Calls on texts with `STALL` that have started (to see that nothing
/// new is scheduled; other tests never use that word).
static CALLS: AtomicUsize = AtomicUsize::new(0);

/// `!` lines are errors, `# ` lines are outline entries, `{` ... `}` fold.
/// `STALL` ignores its budget until released, `PANIC` panics, `HUGE`
/// returns more state than declared, `OVERLAP` formats with overlapping
/// edits.
#[derive(Debug)]
struct Lines;

impl Analyser for Lines {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: "lines".into(),
            completion: true,
            formatting: true,
            state_bytes: 64,
        }
    }

    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError> {
        let text = request.text;
        if text.contains("STALL") {
            CALLS.fetch_add(1, Ordering::SeqCst);
            while !RELEASE.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if text.contains("PANIC") {
            panic!("synthetic analyser panic");
        }
        let mut result = AnalysisResult::default();
        let mut offset = 0;
        let mut open = Vec::new();
        for line in text.split_inclusive('\n') {
            request.budget.check()?;
            let body = line.trim_end_matches('\n');
            let range = offset..offset + body.len();
            if body.starts_with('!') {
                result.diagnostics.push(AnalysisDiagnostic {
                    range: range.clone(),
                    severity: DiagnosticSeverity::Error,
                    message: format!("bang: {body}"),
                    code: Some("bang".into()),
                });
            }
            if let Some(name) = body.strip_prefix("# ") {
                result.outline.push(OutlineItem {
                    name: name.into(),
                    detail: None,
                    kind: 2,
                    range: range.clone(),
                    selection: range.start + 2..range.end,
                    depth: 0,
                });
            }
            if body == "{" {
                open.push(offset);
            }
            if body == "}"
                && let Some(start) = open.pop()
            {
                result.folds.push(FoldRange {
                    range: start..range.end,
                    kind: Some(FoldKind::Region),
                });
            }
            offset += line.len();
        }
        // Count analyses in the retained state: the host hands it back.
        let previous = request
            .state
            .and_then(|s| s.try_into().ok())
            .map(u64::from_le_bytes)
            .unwrap_or(0);
        result.state = Some(if text.contains("HUGE") {
            vec![0; 1000]
        } else {
            (previous + 1).to_le_bytes().to_vec()
        });
        Ok(result)
    }

    fn complete(
        &self,
        _request: &AnalysisRequest<'_>,
        _offset: usize,
    ) -> Result<Vec<CompletionItem>, AnalysisError> {
        Ok(["alpha", "beta"]
            .map(|w| CompletionItem {
                label: w.into(),
                kind: 14,
                detail: None,
                insert: w.into(),
            })
            .to_vec())
    }

    fn format(
        &self,
        request: &AnalysisRequest<'_>,
        _range: Option<Range<usize>>,
        _options: FormatOptions,
    ) -> Result<Vec<TextEdit>, AnalysisError> {
        if request.text.contains("OVERLAP") {
            return Ok(vec![
                TextEdit {
                    range: 0..3,
                    text: "x".into(),
                },
                TextEdit {
                    range: 1..2,
                    text: "y".into(),
                },
            ]);
        }
        Ok(vec![TextEdit {
            range: 0..request.text.len(),
            text: request.text.to_uppercase(),
        }])
    }
}

#[derive(Debug)]
struct Provider {
    id: ProviderId,
}

impl LanguageProvider for Provider {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Analysis]
    }
    fn analyser(&self) -> Option<Arc<dyn Analyser>> {
        Some(Arc::new(Lines))
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.lin\"\nname = \"lin\"\nversion = \"0.1.0\"\n\
     engine = \"^0.1\"\n[[contributes.languages]]\nid = \"lin\"\nname = \"lin\"\nextensions = [\"lin\"]\n\
     providers = { analysis = \"test.lin/analysis\" }\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let paths = ConfigPaths::at(dir.path().join("config"));
    fs::create_dir_all(paths.settings().parent().unwrap()).unwrap();
    fs::write(paths.settings(), settings).unwrap();
    let mut options = IdeOptions::new(paths);
    options.extra_extensions = vec![MANIFEST.into()];
    options.providers = vec![Arc::new(Provider {
        id: ProviderId::parse("test.lin/analysis").unwrap(),
    })];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn open(f: &mut Fixture, name: &str, text: &str) -> DocumentId {
    let path = f.root.join(name);
    fs::write(&path, text).unwrap();
    f.ide.open_file(&path).unwrap()
}

fn messages(ide: &Ide, id: DocumentId) -> Vec<String> {
    ide.document(id)
        .unwrap()
        .diagnostics
        .iter()
        .map(|d| format!("{}|{}", d.source.as_deref().unwrap_or(""), d.message))
        .collect()
}

fn settle(ide: &mut Ide) {
    assert!(
        ide.wait_for_analysis(Duration::from_secs(10)),
        "analysis did not finish"
    );
}

#[test]
fn an_analyser_serves_a_document_and_starts_no_worker_before_use_or_after_close() {
    let mut f = fixture("");
    f.ide.poll(Instant::now());
    assert_eq!(f.ide.analysis_workers(), 0, "nothing runs before first use");
    let other = open(&mut f, "notes.txt", "! not mine\n");
    settle(&mut f.ide);
    assert_eq!(f.ide.analysis_workers(), 0);
    assert!(f.ide.analysis_status(other).is_none());

    let id = open(&mut f, "a.lin", "# Öne\n{\n! bad\n}\n# Two\n");
    settle(&mut f.ide);
    assert_eq!(f.ide.analysis_workers(), 1);
    assert_eq!(messages(&f.ide, id), ["lines|bang: ! bad"]);
    let d = &f.ide.document(id).unwrap().diagnostics[0];
    // `Ö` is two bytes: the analyser's byte offsets 9..14 are chars 8..13.
    assert_eq!(d.range, 8..13, "byte offsets become char offsets");
    assert_eq!(d.code.as_deref(), Some("bang"));

    f.ide.request_outline(id).unwrap();
    let names: Vec<String> = f
        .ide
        .outline(id)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["Öne", "Two"]);
    f.ide.request_folds(id).unwrap();
    let folds = &f.ide.folds(id).unwrap().folds;
    assert_eq!((folds[0].start_line, folds[0].end_line), (1, 3));

    f.ide.close_document(id, true).unwrap();
    settle(&mut f.ide);
    assert_eq!(
        f.ide.analysis_workers(),
        0,
        "the worker stops with the last document"
    );
}

#[test]
fn results_follow_the_newest_text_and_state_is_handed_back() {
    let mut f = fixture("");
    let id = open(&mut f, "a.lin", "! one\n");
    settle(&mut f.ide);
    assert_eq!(messages(&f.ide, id), ["lines|bang: ! one"]);
    let before = f.ide.analysis_status(id).unwrap();
    assert!(before.current);
    assert_eq!(before.retained_bytes, 8);
    let mut end = f.ide.document(id).unwrap().selection;
    end.anchor = 6;
    end.head = 6;
    f.ide.set_selection(id, end);
    // Several edits before the worker catches up: one analysis of the
    // newest text is enough, and the old diagnostic is gone.
    for c in ["x", "y", "z"] {
        f.ide.edit(id, EditCommand::Type(c.into()));
    }
    f.ide.edit(id, EditCommand::Insert("\n! two".into()));
    settle(&mut f.ide);
    let text = f.ide.document(id).unwrap().text.text();
    assert!(text.ends_with("! two"), "{text}");
    assert_eq!(messages(&f.ide, id).len(), 2, "{:?}", messages(&f.ide, id));
    assert!(messages(&f.ide, id).iter().any(|m| m.ends_with("! two")));

    // More state than the analyser declared is not kept.
    f.ide.edit(id, EditCommand::Insert("\nHUGE".into()));
    settle(&mut f.ide);
    assert_eq!(f.ide.analysis_status(id).unwrap().retained_bytes, 0);
}

#[test]
fn a_stalled_analyser_holds_one_thread_gets_nothing_new_and_repeated_failures_switch_it_off() {
    RELEASE.store(false, Ordering::SeqCst);
    let mut f = fixture("");
    f.ide.set_analysis_deadline(Duration::from_millis(50));
    let id = open(&mut f, "a.lin", "STALL\n");
    let start = Instant::now();
    while !f.ide.analysis_status(id).is_some_and(|s| s.unhealthy) {
        assert!(start.elapsed() < Duration::from_secs(10), "never unhealthy");
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    // Edits while it is stalled are queued (newest only), not started.
    let calls = CALLS.load(Ordering::SeqCst);
    f.ide.edit(id, EditCommand::Type("a".into()));
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        CALLS.load(Ordering::SeqCst),
        calls,
        "a stalled analyser got new work"
    );
    assert_eq!(f.ide.analysis_workers(), 1);
    // Released, the late result is discarded and the queued text runs.
    RELEASE.store(true, Ordering::SeqCst);
    settle(&mut f.ide);
    assert!(!f.ide.analysis_status(id).unwrap().unhealthy);

    // Two more failures (panics) make three: switched off, with a notice.
    let _ = f.ide.take_notices();
    for n in 0..2 {
        f.ide.edit(id, EditCommand::Insert(format!("\nPANIC{n}")));
        settle(&mut f.ide);
    }
    let status = f.ide.analysis_status(id).unwrap();
    assert!(status.off, "{status:?}");
    assert!(
        f.ide
            .take_notices()
            .iter()
            .any(|n| format!("{n:?}").contains("switched off for this session")),
    );
    // Off: no new work is accepted.
    let calls = CALLS.load(Ordering::SeqCst);
    f.ide.edit(id, EditCommand::Insert("\n! more".into()));
    settle(&mut f.ide);
    assert_eq!(CALLS.load(Ordering::SeqCst), calls);
}

#[test]
fn disabling_the_extension_removes_what_the_analyser_published() {
    let mut f = fixture("");
    let id = open(&mut f, "a.lin", "! one\n");
    settle(&mut f.ide);
    assert_eq!(messages(&f.ide, id).len(), 1);
    f.ide.set_extension_enabled("test.lin", false).unwrap();
    settle(&mut f.ide);
    assert!(
        messages(&f.ide, id).is_empty(),
        "{:?}",
        messages(&f.ide, id)
    );
    assert!(f.ide.analysis_status(id).is_none());
    assert_eq!(f.ide.analysis_workers(), 0);
    f.ide.set_extension_enabled("test.lin", true).unwrap();
    settle(&mut f.ide);
    // Enabled again: a new activation serves the open document.
    assert!(f.ide.analysis_status(id).is_some());
    assert_eq!(messages(&f.ide, id).len(), 1);
}

#[test]
fn the_server_preference_turns_the_analyser_off_for_that_language() {
    let mut f = fixture("[language.lin]\nanalysis = \"server\"\n");
    let id = open(&mut f, "a.lin", "! one\n");
    settle(&mut f.ide);
    assert!(f.ide.analysis_status(id).is_none());
    assert!(messages(&f.ide, id).is_empty());
    assert_eq!(f.ide.analysis_workers(), 0);
}

#[test]
fn completion_and_formatting_answer_for_the_text_they_were_asked_at() {
    let mut f = fixture("");
    let id = open(&mut f, "a.lin", "al");
    settle(&mut f.ide);
    let mut caret = f.ide.document(id).unwrap().selection;
    caret.anchor = 2;
    caret.head = 2;
    f.ide.set_selection(id, caret);
    f.ide
        .request_completion(
            id,
            ide_core::languages::lsp::semantic::CompletionTrigger::Invoked,
        )
        .unwrap();
    settle(&mut f.ide);
    let view = f.ide.completion().expect("a completion popup");
    let labels: Vec<&str> = view.entries.iter().map(|e| e.label.as_str()).collect();
    assert!(labels.contains(&"alpha"), "{labels:?}");
    assert_eq!(view.anchor, 0);

    f.ide.format_document(id).unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.document(id).unwrap().text.text(), "AL");
    f.ide.undo(id);
    assert_eq!(
        f.ide.document(id).unwrap().text.text(),
        "al",
        "one undo step"
    );

    // Overlapping edits are refused whole.
    f.ide.edit(id, EditCommand::Insert("OVERLAP".into()));
    let _ = f.ide.take_notices();
    let before = f.ide.document(id).unwrap().text.text();
    f.ide.format_document(id).unwrap();
    settle(&mut f.ide);
    assert_eq!(f.ide.document(id).unwrap().text.text(), before);
    assert!(
        f.ide
            .take_notices()
            .iter()
            .any(|n| format!("{n:?}").contains("edits were refused")),
    );
}

#[test]
fn a_file_over_the_input_limit_is_not_analysed() {
    let mut f = fixture("");
    let big = "! x\n".repeat(1_200_000);
    let id = open(&mut f, "big.lin", &big);
    settle(&mut f.ide);
    assert!(messages(&f.ide, id).is_empty());
    assert!(!f.ide.analysis_status(id).unwrap().current);
}

/// The bundled SQL analyser (`sorite.sql`) through the core: lexical
/// errors with source `sql`, one outline entry per statement, and the
/// dialect setting re-analysing the document.
#[test]
fn the_bundled_sql_analyser_follows_the_dialect_setting() {
    use ide_core::extensions::{SettingData, SettingLayer};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let path = root.join("q.sql");
    // A backslash escape: valid MySQL, an unterminated string elsewhere.
    fs::write(&path, "CREATE TABLE app.t (a int);\nSELECT 'it\\'s';\n").unwrap();
    let id = ide.open_file(&path).unwrap();
    settle(&mut ide);
    assert_eq!(messages(&ide, id), ["sql|This string is never closed"]);
    ide.request_outline(id).unwrap();
    let names: Vec<String> = ide
        .outline(id)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["app.t", "SELECT"]);

    ide.set_extension_setting(
        "sorite.sql",
        "dialect",
        SettingLayer::User,
        SettingData::Text("mysql".into()),
    )
    .unwrap();
    for _ in 0..3 {
        ide.poll(Instant::now());
        settle(&mut ide);
    }
    assert!(messages(&ide, id).is_empty(), "{:?}", messages(&ide, id));
}
