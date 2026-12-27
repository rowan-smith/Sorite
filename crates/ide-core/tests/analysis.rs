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

use ide_core::analysis::{FormatReport, FormatReportKind};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::analysis::{
    Analyser, AnalyserInfo, AnalysisDiagnostic, AnalysisError, AnalysisRequest, AnalysisResult,
    CompletionItem, DiagnosticSeverity, FoldKind, FoldRange, FormatOptions, FormatOutcome,
    OutlineItem, Skipped, SkippedRegion, TextEdit,
};
use ide_core::languages::provider::{LanguageProvider, ProviderId, ProviderRole};
use ide_core::notifications::{Notification, NotificationSource, NotificationTarget};
use ide_core::{Ide, IdeOptions};
use ide_text::EditCommand;

/// Released by a test to let a stalled call return.
static RELEASE: AtomicBool = AtomicBool::new(false);
/// Calls on texts with `STALL` that have started (to see that nothing
/// new is scheduled; other tests never use that word).
static CALLS: AtomicUsize = AtomicUsize::new(0);

/// `!` lines are errors, `# ` lines are outline entries, `{` ... `}` fold.
/// `STALL` ignores its budget until released, `PANIC` panics, `HUGE`
/// returns more state than declared.
///
/// Formatting upper-cases each line, except: lines starting `KEEP` are
/// skipped (a partial outcome), `REFUSE` refuses, `OVERLAP` answers with
/// overlapping edits, `slowfmt` waits until cancelled or past its
/// deadline, and `slowignore` ignores its budget for 300 ms.
#[derive(Debug)]
struct Lines;

impl Analyser for Lines {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: "lines".into(),
            completion: true,
            formatting: true,
            navigation: false,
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
                    fix: None,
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
    ) -> Result<FormatOutcome, AnalysisError> {
        let text = request.text;
        if text.contains("OVERLAP") {
            return Ok(FormatOutcome::Complete {
                edits: vec![
                    TextEdit {
                        range: 0..3,
                        text: "x".into(),
                    },
                    TextEdit {
                        range: 1..2,
                        text: "y".into(),
                    },
                ],
            });
        }
        if text.contains("REFUSE") {
            return Ok(FormatOutcome::Refused {
                reason: "asked to refuse".into(),
                skipped: Skipped::default(),
            });
        }
        if text.contains("slowfmt") {
            loop {
                request.budget.check()?;
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        if text.contains("slowignore") {
            std::thread::sleep(Duration::from_millis(300));
        }
        let mut edits = Vec::new();
        let mut skipped = Skipped::default();
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches('\n');
            let range = offset..offset + body.len();
            if body.starts_with("KEEP") {
                skipped.push(
                    SkippedRegion {
                        range,
                        reason: format!("kept: {}", body.len()),
                    },
                    request.limits,
                );
            } else if body.to_uppercase() != body {
                edits.push(TextEdit {
                    range,
                    text: body.to_uppercase(),
                });
            }
            offset += line.len();
        }
        let checked = text.lines().any(|l| !l.starts_with("KEEP"));
        Ok(FormatOutcome::from_parts(edits, skipped, checked, || {
            "every line was kept".into()
        }))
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
    let report = f.ide.analysis_format_report(id).unwrap();
    assert_eq!(report.kind, FormatReportKind::Failed);
    assert!(
        report
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("edits were refused")),
        "{report:?}"
    );
}

/// The analysis notifications for formatting (one per document).
fn format_notices(ide: &Ide) -> Vec<Notification> {
    ide.notifications_since(0)
        .changed
        .into_iter()
        .filter(|n| n.source == NotificationSource::Subsystem("analysis"))
        .collect()
}

fn format(f: &mut Fixture, id: DocumentId) -> FormatReport {
    f.ide.format_document(id).unwrap();
    settle(&mut f.ide);
    f.ide.analysis_format_report(id).cloned().expect("a report")
}

/// Wait until `id`'s formatting call is running (it can be cancelled).
fn running_format(f: &mut Fixture, id: DocumentId) {
    let start = Instant::now();
    loop {
        f.ide.poll(Instant::now());
        if f.ide.analysis_format_running(id) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "never ran");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn formatting_outcomes_complete_partial_unchanged_and_refused() {
    let mut f = fixture("");
    // Partial: the kept line stays byte for byte, the rest is formatted
    // as one undo step, and one notification points at the kept line.
    let original = "aa\nKEEP ß  \t x\ncc\n";
    let id = open(&mut f, "a.lin", original);
    settle(&mut f.ide);
    let report = format(&mut f, id);
    assert_eq!(report.kind, FormatReportKind::Partial, "{report:?}");
    let text = f.ide.document(id).unwrap().text.text();
    assert_eq!(text, "AA\nKEEP ß  \t x\nCC\n");
    assert_eq!((report.edits, report.skipped_total), (2, 1));
    let kept: String = text
        .chars()
        .skip(report.skipped[0].range.start)
        .take(report.skipped[0].range.len())
        .collect();
    assert_eq!(kept, "KEEP ß  \t x", "skipped ranges are of the new text");
    assert_eq!(report.revision, f.ide.document(id).unwrap().revision().0);
    let notices = format_notices(&f.ide);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].title, "Partly formatted");
    assert!(notices[0].text.contains("1 region"), "{}", notices[0].text);
    assert!(matches!(
        &notices[0].target,
        Some(NotificationTarget::File {
            line: 2,
            column: 1,
            ..
        })
    ));
    f.ide.undo(id);
    assert_eq!(
        f.ide.document(id).unwrap().text.text(),
        original,
        "one undo step"
    );

    // Again: still one notification for the document, not one per call
    // or per region.
    let _ = format(&mut f, id);
    let _ = format(&mut f, id);
    assert_eq!(format_notices(&f.ide).len(), 1);

    // Formatted already apart from the kept line: partial, no edits.
    let report = format(&mut f, id);
    assert_eq!((report.kind, report.edits), (FormatReportKind::Partial, 0));

    // Complete: applied, and the document's notification goes.
    let mut all = f.ide.document(id).unwrap().selection;
    all.anchor = 0;
    all.head = f.ide.document(id).unwrap().text.len_chars();
    f.ide.set_selection(id, all);
    f.ide.edit(id, EditCommand::Insert("one\ntwo\n".into()));
    let report = format(&mut f, id);
    assert_eq!(report.kind, FormatReportKind::Complete, "{report:?}");
    assert_eq!(f.ide.document(id).unwrap().text.text(), "ONE\nTWO\n");
    assert!(format_notices(&f.ide).is_empty());

    // Unchanged: nothing applied, "Already formatted".
    let report = format(&mut f, id);
    assert_eq!(report.kind, FormatReportKind::Unchanged, "{report:?}");
    let notices = format_notices(&f.ide);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].title, "Already formatted");

    // Refused: nothing applied, with the reason.
    let id = open(&mut f, "b.lin", "REFUSE\nx\n");
    settle(&mut f.ide);
    let report = format(&mut f, id);
    assert_eq!(report.kind, FormatReportKind::Refused);
    assert_eq!(report.reason.as_deref(), Some("asked to refuse"));
    assert_eq!(f.ide.document(id).unwrap().text.text(), "REFUSE\nx\n");
    // Every line kept: refused, with the regions listed.
    let id = open(&mut f, "c.lin", "KEEP a\nKEEP b\n");
    settle(&mut f.ide);
    let report = format(&mut f, id);
    assert_eq!(report.kind, FormatReportKind::Refused);
    assert_eq!((report.skipped.len(), report.skipped_total), (2, 2));
    let titles: Vec<String> = format_notices(&f.ide)
        .into_iter()
        .map(|n| n.title)
        .collect();
    assert_eq!(
        titles,
        ["Already formatted", "Not formatted", "Not formatted"],
        "one per document"
    );
}

#[test]
fn a_cancelled_or_timed_out_format_changes_nothing() {
    let mut f = fixture("");
    let id = open(&mut f, "a.lin", "slowfmt\n");
    settle(&mut f.ide);
    f.ide.format_document(id).unwrap();
    running_format(&mut f, id);
    assert!(f.ide.cancel_analysis_format(id));
    settle(&mut f.ide);
    assert_eq!(f.ide.document(id).unwrap().text.text(), "slowfmt\n");
    let report = f.ide.analysis_format_report(id).unwrap();
    assert_eq!(report.kind, FormatReportKind::Cancelled);
    assert_eq!(format_notices(&f.ide)[0].title, "Formatting cancelled");

    f.ide.set_analysis_deadline(Duration::from_millis(50));
    let report = format(&mut f, id);
    assert_eq!(report.kind, FormatReportKind::TimedOut, "{report:?}");
    assert_eq!(f.ide.document(id).unwrap().text.text(), "slowfmt\n");
    assert_eq!(format_notices(&f.ide)[0].title, "Formatting took too long");
}

#[test]
fn a_stale_format_is_dropped_with_no_notice() {
    let mut f = fixture("");
    // The analyser ignores cancellation: its answer comes, for a text
    // that has moved on, and is dropped.
    let id = open(&mut f, "a.lin", "slowignore\n");
    settle(&mut f.ide);
    f.ide.format_document(id).unwrap();
    running_format(&mut f, id);
    f.ide.edit(id, EditCommand::Insert("x".into()));
    settle(&mut f.ide);
    assert_eq!(f.ide.document(id).unwrap().text.text(), "xslowignore\n");
    assert!(f.ide.analysis_format_report(id).is_none());
    assert!(format_notices(&f.ide).is_empty());
    assert!(
        !f.ide
            .take_notices()
            .iter()
            .any(|n| format!("{n:?}").to_lowercase().contains("format")),
    );

    // A cooperative analyser is cancelled when the text moves on, and
    // that cancellation is not reported either.
    let id = open(&mut f, "b.lin", "slowfmt\n");
    settle(&mut f.ide);
    f.ide.format_document(id).unwrap();
    running_format(&mut f, id);
    f.ide.edit(id, EditCommand::Insert("y".into()));
    settle(&mut f.ide);
    assert_eq!(f.ide.document(id).unwrap().text.text(), "yslowfmt\n");
    assert!(f.ide.analysis_format_report(id).is_none());
    assert!(format_notices(&f.ide).is_empty());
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
    assert_eq!(
        messages(&ide, id),
        ["sql|Lexical: This string is never closed"]
    );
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

/// Embedded SQL in a Rust string (ADR 0096): the annotation names the
/// region and its dialect, the bundled SQL analyser checks the decoded
/// text, and its diagnostic lands on the right host characters. Fixing
/// the text, or removing the annotation, removes the diagnostic.
#[test]
fn an_annotated_rust_string_is_checked_by_the_sql_analyser() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let path = root.join("lib.rs");
    // `\\'` is a backslash and a quote: in PostgreSQL the backslash is
    // plain, so the quote after `s` opens a string that never closes.
    let source = "fn f() {\n    // language=sql dialect=postgresql\n    let q = \"SELECT 'it\\\\'s' FROM t\";\n    let r = \"SELECT 'not checked\";\n}\n";
    fs::write(&path, source).unwrap();
    let id = ide.open_file(&path).unwrap();
    let settle_all = |ide: &mut Ide| {
        for _ in 0..4 {
            assert!(ide.wait_for_syntax(Duration::from_secs(10)));
            ide.poll(Instant::now());
            settle(ide);
        }
    };
    settle_all(&mut ide);
    let status = ide.embedded_status(id).expect("a host");
    assert_eq!(status.literals, "sorite.rust/literals");
    let regions = status.regions.expect("regions");
    assert_eq!(regions.regions.len(), 1, "only the annotated literal");
    assert_eq!(regions.regions[0].text, "SELECT 'it\\'s' FROM t");
    assert_eq!(status.analysed, 1);
    let embedded: Vec<_> = ide
        .document(id)
        .unwrap()
        .diagnostics
        .iter()
        .filter(|d| d.source.as_deref() == Some("sql (embedded)"))
        .cloned()
        .collect();
    assert_eq!(embedded.len(), 1, "{embedded:?}");
    assert!(embedded[0].message.contains("never closed"), "{embedded:?}");
    let quote = source.find("s' FROM").unwrap() + 1;
    assert_eq!(embedded[0].range.start, quote, "mapped through the escape");

    // MySQL reads the backslash as an escape: nothing to report.
    let mysql = source.replace("dialect=postgresql", "dialect=mysql");
    let mut all = ide.document(id).unwrap().selection;
    all.anchor = 0;
    all.head = ide.document(id).unwrap().text.len_chars();
    ide.set_selection(id, all);
    ide.edit(id, EditCommand::Insert(mysql));
    settle_all(&mut ide);
    assert!(
        !ide.document(id)
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| d.source.as_deref() == Some("sql (embedded)")),
        "{:?}",
        ide.document(id).unwrap().diagnostics
    );
}

/// Formatting an embedded region (ADR 0096 decision 4): the analyser's
/// edits are encoded for the host literal, validated by decoding the
/// rebuilt literal, and applied as one undo step; a refusal changes
/// nothing and is reported.
#[test]
fn an_embedded_region_is_formatted_through_its_literal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let path = root.join("lib.rs");
    let source = "fn f() {\n    // language=sql\n    let q = \"select a,b from \\\"t\\\" where x=1\";\n    // language=sql\n    let bad = \"select 'open\";\n}\n";
    fs::write(&path, source).unwrap();
    let id = ide.open_file(&path).unwrap();
    let settle_all = |ide: &mut Ide| {
        for _ in 0..4 {
            assert!(ide.wait_for_syntax(Duration::from_secs(10)));
            ide.poll(Instant::now());
            settle(ide);
        }
    };
    settle_all(&mut ide);
    let at = source.find("select a").unwrap() + 3;
    ide.format_embedded_region(id, at).unwrap();
    settle_all(&mut ide);
    let report = ide.embedded_format_report(id).cloned().expect("a report");
    assert_eq!(report.kind, FormatReportKind::Complete, "{report:?}");
    let text = ide.document(id).unwrap().text.text();
    assert_ne!(text, source);
    // Still one Rust string, quotes still escaped, and the region decodes
    // to formatted SQL with the same tokens.
    let status = ide.embedded_status(id).unwrap();
    let regions = status.regions.unwrap();
    let sql = &regions.regions[0].text;
    assert!(sql.contains("\"t\"") && sql.contains('\n'), "{sql:?}");
    assert!(text.contains("\\\"t\\\""), "{text}");
    ide.undo(id);
    assert_eq!(
        ide.document(id).unwrap().text.text(),
        source,
        "one undo step"
    );

    // A region with a lexical error is refused whole.
    settle_all(&mut ide);
    let at = source.find("select 'open").unwrap() + 2;
    ide.format_embedded_region(id, at).unwrap();
    settle_all(&mut ide);
    let report = ide.embedded_format_report(id).cloned().unwrap();
    assert_eq!(report.kind, FormatReportKind::Refused, "{report:?}");
    assert_eq!(ide.document(id).unwrap().text.text(), source);
    // Nowhere near a region.
    assert!(ide.format_embedded_region(id, 0).is_err());

    // The registered command formats the region at the caret.
    let descriptor = ide
        .commands()
        .get(ide_core::commands::ids::FORMAT_EMBEDDED)
        .expect("registered");
    assert_eq!(descriptor.title, "Format Embedded Code");
    assert!(
        descriptor
            .meta
            .menus
            .contains(&ide_core::commands::MenuLocation::EditorContext)
    );
    let at = source.find("select a").unwrap() + 3;
    ide.set_selection(id, ide_text::Selection::caret(at));
    ide.execute_command(ide_core::commands::ids::FORMAT_EMBEDDED, Some(id))
        .unwrap();
    settle_all(&mut ide);
    assert_eq!(
        ide.embedded_format_report(id).unwrap().kind,
        FormatReportKind::Complete
    );
    assert_ne!(ide.document(id).unwrap().text.text(), source);
    // With the caret outside every region the command says so.
    ide.undo(id);
    ide.set_selection(id, ide_text::Selection::caret(0));
    assert!(
        ide.execute_command(ide_core::commands::ids::FORMAT_EMBEDDED, Some(id))
            .is_err()
    );
}

/// A regex in a Rust string is checked by the Rust engine's own parser
/// (decision D-6); one in Python is not checked, since no Python-engine
/// validator exists yet.
#[test]
fn embedded_regexes_are_checked_only_by_their_own_engine() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let rust = root.join("lib.rs");
    let rust_source = "fn f() {\n    // language=regex\n    let re = r\"^\\d+(a\";\n}\n";
    fs::write(&rust, rust_source).unwrap();
    let python = root.join("m.py");
    fs::write(&python, "# language=regex\nPATTERN = r'(?<=x)(a'\n").unwrap();
    let rust = ide.open_file(&rust).unwrap();
    let python = ide.open_file(&python).unwrap();
    for _ in 0..4 {
        assert!(ide.wait_for_syntax(Duration::from_secs(10)));
        ide.poll(Instant::now());
        settle(&mut ide);
    }
    let embedded = |ide: &Ide, id| -> Vec<String> {
        ide.document(id)
            .unwrap()
            .diagnostics
            .iter()
            .filter(|d| d.source.as_deref() == Some("regex (embedded)"))
            .map(|d| d.message.clone())
            .collect()
    };
    let found = embedded(&ide, rust);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("Rust regex:"), "{found:?}");
    // The Python pattern is not checked, and says so (a hint), so it does
    // not look like a pattern that passed.
    let python_found = embedded(&ide, python);
    assert_eq!(python_found.len(), 1, "{python_found:?}");
    assert!(
        python_found[0].starts_with("Not checked: the python (assumed) regex engine"),
        "{python_found:?}"
    );
    assert_eq!(
        ide.embedded_status(python)
            .unwrap()
            .regions
            .unwrap()
            .regions
            .len(),
        1
    );
}

/// Completion inside an annotated literal comes from the region's own
/// analyser: the word is taken in the decoded text (so `\n` before it is
/// not part of it), and the accepted item is written through the codec.
#[test]
fn completion_inside_an_annotated_literal_comes_from_its_language() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let path = root.join("lib.rs");
    let source = "fn f() {\n    // language=sql\n    let q = \"SELECT *\\nFR\";\n}\n";
    fs::write(&path, source).unwrap();
    let id = ide.open_file(&path).unwrap();
    for _ in 0..4 {
        assert!(ide.wait_for_syntax(Duration::from_secs(10)));
        ide.poll(Instant::now());
        settle(&mut ide);
    }
    let caret = source.find("FR\"").unwrap() + 2;
    let mut selection = ide.document(id).unwrap().selection;
    selection.anchor = caret;
    selection.head = caret;
    ide.set_selection(id, selection);
    ide.request_completion(
        id,
        ide_core::languages::lsp::semantic::CompletionTrigger::Invoked,
    )
    .unwrap();
    settle(&mut ide);
    let view = ide.completion().expect("a completion popup");
    let labels: Vec<&str> = view.entries.iter().map(|e| e.label.as_str()).collect();
    assert!(labels.contains(&"FROM"), "{labels:?}");
    assert_eq!(view.anchor, caret - 2, "the word is FR, not nFR");
    let from = labels.iter().position(|l| *l == "FROM").unwrap();
    while ide.completion().unwrap().selected != from {
        ide.completion_select(1);
    }
    ide.completion_accept().unwrap();
    assert_eq!(
        ide.document(id).unwrap().text.text(),
        source.replace("\\nFR\"", "\\nFROM\""),
    );

    // Outside the literal the region does not answer.
    let outside = source.find("let q").unwrap() + 2;
    let mut selection = ide.document(id).unwrap().selection;
    selection.anchor = outside;
    selection.head = outside;
    ide.set_selection(id, selection);
    ide.completion_close();
    ide.request_completion(
        id,
        ide_core::languages::lsp::semantic::CompletionTrigger::Invoked,
    )
    .ok();
    settle(&mut ide);
    assert!(
        ide.completion()
            .is_none_or(|v| !v.entries.iter().any(|e| e.label == "FROM"))
    );
}

/// A Python implicit concatenation is one SQL region: a diagnostic in
/// its second part lands on that part's characters.
#[test]
fn a_python_concatenation_is_checked_as_one_statement() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let path = root.join("q.py");
    let source = "# language=sql\nQ = (\"SELECT id \"\n     \"FROM t WHERE n = 'open\")\n";
    fs::write(&path, source).unwrap();
    let id = ide.open_file(&path).unwrap();
    for _ in 0..4 {
        assert!(ide.wait_for_syntax(Duration::from_secs(10)));
        ide.poll(Instant::now());
        settle(&mut ide);
    }
    let regions = ide.embedded_status(id).unwrap().regions.unwrap();
    assert_eq!(regions.regions[0].text, "SELECT id FROM t WHERE n = 'open");
    let found: Vec<_> = ide
        .document(id)
        .unwrap()
        .diagnostics
        .iter()
        .filter(|d| d.source.as_deref() == Some("sql (embedded)"))
        .cloned()
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].range.start, source.find("'open").unwrap());
}

/// P4-023: the JavaScript, TypeScript, Java, C# and C++ codecs. An
/// annotated literal in each is decoded (a template hole, a Java text
/// block, a C# raw string, a C++ raw string) and checked by the SQL
/// analyser; its unclosed quote is reported at the host character.
#[test]
fn annotated_literals_in_javascript_java_csharp_and_cpp_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let cases = [
        (
            "q.ts",
            "sorite.javascript/literals",
            "// language=sql\nconst q = `SELECT * FROM ${table} WHERE a = 'x`;\n",
            "SELECT * FROM __hole0__ WHERE a = 'x",
        ),
        (
            "q.js",
            "sorite.javascript/literals",
            "// language=sql\nconst q = \"SELECT \\\"a\\\" FROM t WHERE b = 'x\";\n",
            "SELECT \"a\" FROM t WHERE b = 'x",
        ),
        (
            "Q.java",
            "sorite.java/literals",
            "class Q {\n    // language=sql\n    String q = \"\"\"\n        SELECT a\n        FROM t WHERE b = 'x\n        \"\"\";\n}\n",
            "SELECT a\nFROM t WHERE b = 'x\n",
        ),
        (
            "Q.cs",
            "sorite.csharp/literals",
            "class Q {\n    // language=sql\n    string q = \"\"\"\n        SELECT a\n        FROM t WHERE b = 'x\n        \"\"\";\n}\n",
            "SELECT a\nFROM t WHERE b = 'x",
        ),
        (
            "q.cpp",
            "sorite.cpp/literals",
            "// language=sql\nconst char* q = R\"(SELECT a FROM t WHERE b = 'x)\";\n",
            "SELECT a FROM t WHERE b = 'x",
        ),
    ];
    for (name, literals, source, decoded) in cases {
        let path = root.join(name);
        fs::write(&path, source).unwrap();
        let id = ide.open_file(&path).unwrap();
        for _ in 0..4 {
            assert!(ide.wait_for_syntax(Duration::from_secs(10)));
            ide.poll(Instant::now());
            settle(&mut ide);
        }
        let status = ide.embedded_status(id).expect("a host");
        assert_eq!(status.literals, literals, "{name}");
        let regions = status.regions.expect("regions");
        assert_eq!(regions.regions.len(), 1, "{name}");
        assert_eq!(regions.regions[0].text, decoded, "{name}");
        let embedded: Vec<_> = ide
            .document(id)
            .unwrap()
            .diagnostics
            .iter()
            .filter(|d| d.source.as_deref() == Some("sql (embedded)"))
            .cloned()
            .collect();
        assert_eq!(embedded.len(), 1, "{name}: {embedded:?}");
        let quote = ide
            .document(id)
            .unwrap()
            .text
            .byte_to_char(source.rfind("'x").unwrap());
        assert_eq!(embedded[0].range.start, quote, "{name}: mapped to the host");
        // The region's outline symbol, in host chars over the statement.
        let outline = ide.embedded_outline(id);
        assert_eq!(outline.len(), 1, "{name}: {outline:?}");
        assert_eq!(outline[0].language, "sql");
        let select = ide
            .document(id)
            .unwrap()
            .text
            .byte_to_char(source.find("SELECT").unwrap());
        assert_eq!(outline[0].entry.selection.start, select, "{name}");
    }
}
