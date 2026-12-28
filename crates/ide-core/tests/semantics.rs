//! Semantic features through the core: completion (with typing, resolve,
//! snippets and refused edits), hover, signature help, references,
//! formatting, rename and code-action proposals, and workspace problems.
//! Uses the deterministic fake server with `--semantic`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::{DocumentId, Severity};
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::semantics::SemanticRefreshes;
use ide_core::text::{EditCommand, Movement, Selection, Utf16Position};
use ide_core::{Ide, IdeEvent, IdeOptions, Notice, SemanticStatus};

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
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

const MAIN: &str = "fn helper(a: i32, b: &str) {}\nfn main() {\n    hel\n}\n";

fn fixture(args: &[&str], files: &[(&str, &str)]) -> Fixture {
    fixture_with_settings(args, files, "")
}

fn fixture_with_settings(args: &[&str], files: &[(&str, &str)], settings: &str) -> Fixture {
    fixture_with_options(args, files, settings, |_| {})
}

fn fixture_with_options(
    args: &[&str],
    files: &[(&str, &str)],
    settings: &str,
    tweak: impl FnOnce(&mut IdeOptions),
) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("config")).unwrap();
    fs::write(dir.path().join("config").join("settings.toml"), settings).unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "fake".into(),
            command: fake_server(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ide_core::languages::lsp::ServerReadiness::Running,
        }),
    )];
    tweak(&mut options);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn poll_until(
    ide: &mut Ide,
    what: &str,
    mut done: impl FnMut(&mut Ide, &[IdeEvent]) -> bool,
) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while Instant::now() < deadline {
        let events = ide.poll(Instant::now());
        all.extend(events.iter().cloned());
        if done(ide, &events) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    panic!("timed out waiting for {what}; events: {all:?}");
}

/// Open `name` and wait until its server is running.
fn open(f: &mut Fixture, name: &str) -> DocumentId {
    let id = f.ide.open_file(&f.root.join(name)).unwrap();
    poll_until(&mut f.ide, "the server", |ide, _| {
        matches!(
            ide.language_status(id).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    id
}

fn caret_after(ide: &mut Ide, id: DocumentId, needle: &str) {
    let doc = ide.document(id).unwrap();
    let byte = doc.text.text().find(needle).expect("needle") + needle.len();
    let offset = doc.text.byte_to_char(byte);
    ide.set_selection(id, Selection::caret(offset));
}

fn text(ide: &Ide, id: DocumentId) -> String {
    ide.document(id).unwrap().text.text()
}

fn type_text(ide: &mut Ide, id: DocumentId, text: &str) {
    for ch in text.chars() {
        ide.edit(id, EditCommand::Type(ch.to_string()));
    }
}

fn wait_completion(ide: &mut Ide, label: &str) {
    poll_until(ide, &format!("completion `{label}`"), |ide, _| {
        ide.completion()
            .is_some_and(|c| !c.loading && c.entries.iter().any(|e| e.label == label))
    });
}

fn select(ide: &mut Ide, label: &str) {
    let view = ide.completion().unwrap();
    let target = view.entries.iter().position(|e| e.label == label).unwrap();
    ide.completion_select(target as isize - view.selected as isize);
}

#[test]
fn completion_keeps_working_while_typing_and_accepting_is_one_undo_step() {
    let mut f = fixture(
        &["--semantic", "--delay", "textDocument/completion=150"],
        &[("src/main.rs", MAIN)],
    );
    let main = open(&mut f, "src/main.rs");
    caret_after(&mut f.ide, main, "    hel");
    f.ide
        .request_completion(main, CompletionTrigger::Invoked)
        .unwrap();
    assert!(f.ide.completion().unwrap().loading);
    // The user keeps typing before the answer arrives: the list still
    // applies to the same word and is filtered by it.
    f.ide.edit(main, EditCommand::Type("p".into()));
    wait_completion(&mut f.ide, "helper");
    let view = f.ide.completion().unwrap();
    assert_eq!(view.entries[0].label, "helper", "{view:?}");
    assert_eq!(view.entries[0].kind, Some("function"));
    assert!(
        view.entries
            .iter()
            .all(|e| e.label.to_lowercase().contains('h'))
    );

    let before = text(&f.ide, main);
    f.ide.completion_accept().unwrap();
    // `helper` needs resolving first (the server supports it).
    poll_until(&mut f.ide, "the insertion", |ide, _| {
        text(ide, main).contains("    helper\n")
    });
    assert!(f.ide.completion().is_none());
    let doc = f.ide.document(main).unwrap();
    assert_eq!(
        doc.selection.head,
        doc.text
            .byte_to_char(doc.text.text().find("    helper").unwrap() + 10)
    );
    f.ide.undo(main);
    assert_eq!(text(&f.ide, main), before, "one undo step");
}

#[test]
fn resolved_import_edits_snippets_and_refused_edits() {
    let source =
        "fn helper() {}\nfn main() {\n    Hash\n    snip\n}\n// MALFORMED_EDIT OVERLAP_EDIT\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");

    // The import comes only from completionItem/resolve; both edits are
    // one undo step and the caret ends after the inserted word.
    caret_after(&mut f.ide, main, "    Hash");
    f.ide
        .request_completion(main, CompletionTrigger::Invoked)
        .unwrap();
    wait_completion(&mut f.ide, "HashMap");
    select(&mut f.ide, "HashMap");
    f.ide.completion_accept().unwrap();
    poll_until(&mut f.ide, "the import", |ide, _| {
        text(ide, main).starts_with("use std::collections::HashMap;\n")
    });
    let after = text(&f.ide, main);
    assert!(after.contains("    HashMap\n"), "{after}");
    let doc = f.ide.document(main).unwrap();
    let expected = doc
        .text
        .byte_to_char(after.find("    HashMap").unwrap() + 11);
    assert_eq!(
        doc.selection.head, expected,
        "caret follows the import shift"
    );
    f.ide.undo(main);
    assert_eq!(text(&f.ide, main), source);

    // Snippet syntax becomes plain text with the caret at `$0`.
    caret_after(&mut f.ide, main, "    snip");
    f.ide
        .request_completion(main, CompletionTrigger::Invoked)
        .unwrap();
    wait_completion(&mut f.ide, "snippet_call");
    select(&mut f.ide, "snippet_call");
    f.ide.completion_accept().unwrap();
    poll_until(&mut f.ide, "the snippet", |ide, _| {
        text(ide, main).contains("    snippet_call(arg)\n")
    });
    // The placeholder is selected and the tab stops are offered: `arg`,
    // then `$0` after the parenthesis.
    let after = text(&f.ide, main);
    let doc = f.ide.document(main).unwrap();
    let arg = doc
        .text
        .byte_to_char(after.find("snippet_call(arg)").unwrap() + 13);
    assert_eq!((doc.selection.anchor, doc.selection.head), (arg, arg + 3));
    let fields = f.ide.snippet_fields(main).expect("snippet fields");
    assert_eq!(
        fields.fields,
        vec![vec![arg..arg + 3], vec![arg + 4..arg + 4]]
    );
    f.ide.undo(main);
    assert!(f.ide.snippet_fields(main).is_none(), "an edit ends them");

    // An edit outside the document and an overlapping additional edit are
    // refused; nothing changes.
    for (label, reason) in [
        ("malformed", "outside the current text"),
        ("overlapping", "overlap"),
    ] {
        // Ask at an empty word so the list is not filtered.
        caret_after(&mut f.ide, main, "    ");
        f.ide
            .request_completion(main, CompletionTrigger::Invoked)
            .unwrap();
        wait_completion(&mut f.ide, label);
        select(&mut f.ide, label);
        let before = text(&f.ide, main);
        // Accepting resolves first (the server supports it), then refuses.
        f.ide.completion_accept().unwrap();
        let events = poll_until(&mut f.ide, "the refusal", |ide, _| {
            ide.completion().is_none()
        });
        let warning = events
            .iter()
            .find_map(|e| match e {
                IdeEvent::Notice(Notice::Warning(m)) => Some(m.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label} was not refused: {events:?}"));
        assert!(warning.contains(reason), "{label}: {warning}");
        assert_eq!(text(&f.ide, main), before, "{label} changed the text");
    }
}

#[test]
fn moving_the_caret_drops_a_late_list_and_typing_triggers_automatically() {
    let mut f = fixture(
        &["--semantic", "--delay", "textDocument/completion=150"],
        &[("src/main.rs", MAIN)],
    );
    let main = open(&mut f, "src/main.rs");
    caret_after(&mut f.ide, main, "    hel");
    f.ide
        .request_completion(main, CompletionTrigger::Invoked)
        .unwrap();
    f.ide.move_caret(main, Movement::Left, false);
    assert!(f.ide.completion().is_none());
    // The answer arrives later and is dropped.
    let end = Instant::now() + Duration::from_millis(400);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        assert!(f.ide.completion().is_none(), "late list shown");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Typing an identifier asks after a pause; a non-word char closes.
    f.ide.move_caret(main, Movement::Right, false);
    type_text(&mut f.ide, main, "p");
    assert!(f.ide.next_wakeup().is_some(), "a wakeup is scheduled");
    wait_completion(&mut f.ide, "helper");
    type_text(&mut f.ide, main, " ");
    assert!(f.ide.completion().is_none());

    // A trigger character asks immediately.
    type_text(&mut f.ide, main, "x.");
    poll_until(&mut f.ide, "trigger completion", |ide, _| {
        ide.completion().is_some_and(|c| !c.loading)
    });
}

#[test]
fn hover_and_signature_help_follow_the_text() {
    let source = "fn helper(a: i32, b: &str) {}\nfn main() {\n    helper\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    let offset = f
        .ide
        .document(main)
        .unwrap()
        .text
        .byte_to_char(source.find("    helper").unwrap() + 6);
    f.ide.request_hover(main, offset).unwrap();
    poll_until(&mut f.ide, "hover", |ide, _| ide.hover().is_some());
    let hover = f.ide.hover().unwrap();
    assert!(
        hover.text.contains("fn helper(a: i32, b: &str)"),
        "{}",
        hover.text
    );
    assert!(!hover.text.contains("```") && !hover.text.contains("**"));

    caret_after(&mut f.ide, main, "    helper");
    type_text(&mut f.ide, main, "(");
    poll_until(&mut f.ide, "signature help", |ide, _| {
        ide.signature_help().is_some()
    });
    let help = f.ide.signature_help().unwrap();
    assert_eq!(help.label, "fn helper(a: i32, b: &str)");
    assert_eq!(&help.label[help.active.clone().unwrap()], "a: i32");
    type_text(&mut f.ide, main, "1,");
    poll_until(&mut f.ide, "second parameter", |ide, _| {
        ide.signature_help().is_some_and(|h| {
            h.active
                .as_ref()
                .is_some_and(|r| &h.label[r.clone()] == "b: &str")
        })
    });
    type_text(&mut f.ide, main, " x)");
    assert!(f.ide.signature_help().is_none(), "closed by `)`");
}

#[test]
fn outline_and_occurrences_follow_the_document_revision() {
    let source = "mod tools {\n    fn helper() {}\n    fn other() {}\n}\nfn main() {\n    let x = 1;\n    x = x + 2;\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "server ready", |ide, _| {
        ide.request_outline(main).is_ok()
    });
    poll_until(&mut f.ide, "outline", |ide, _| ide.outline(main).is_some());
    let outline = f.ide.outline(main).unwrap().clone();
    let names: Vec<(&str, usize, u32)> = outline
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.depth, e.kind))
        .collect();
    assert_eq!(
        names,
        [
            ("tools", 0, 2),
            ("helper", 1, 12),
            ("other", 1, 12),
            ("main", 0, 12)
        ]
    );
    assert!(!outline.truncated);
    let text = f.ide.document(main).unwrap().text.text();
    let helper = &outline.entries[1];
    assert_eq!(&text[helper.selection.clone()], "helper");
    // The module spans its children (for breadcrumbs).
    assert!(outline.entries[0].range.end >= helper.range.end);

    // Occurrences of `x`: one read-only declaration, one write, one read.
    let x = text.find("x = x").unwrap();
    f.ide.request_occurrences(main, x).unwrap();
    poll_until(&mut f.ide, "occurrences", |ide, _| {
        ide.occurrences(main).is_some()
    });
    let occ = f.ide.occurrences(main).unwrap();
    assert_eq!(occ.ranges.len(), 3, "{:?}", occ.ranges);
    assert_eq!(occ.ranges.iter().filter(|(_, w)| *w).count(), 2);

    // An edit makes both stale until asked again.
    caret_after(&mut f.ide, main, "fn main() {");
    type_text(&mut f.ide, main, " ");
    assert!(f.ide.outline(main).is_none() && f.ide.occurrences(main).is_none());
    f.ide.request_outline(main).unwrap();
    poll_until(&mut f.ide, "outline again", |ide, _| {
        ide.outline(main).is_some()
    });
}

#[test]
fn folding_ranges_and_inlay_hints_follow_the_revision() {
    let source = "// é\nfn main() {\n    let x = 1;\n    if x {\n        let y = 2;\n    }\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "server ready", |ide, _| {
        ide.request_folds(main).is_ok()
    });
    poll_until(&mut f.ide, "folds", |ide, _| ide.folds(main).is_some());
    let folds: Vec<(u32, u32)> = f
        .ide
        .folds(main)
        .unwrap()
        .folds
        .iter()
        .map(|f| (f.start_line, f.end_line))
        .collect();
    assert_eq!(folds, [(1, 6), (3, 5)]);

    // Hints for lines 0-3 only: one for `x`, placed after the name.
    let text = f.ide.document(main).unwrap().text.text();
    let line4 = text
        .char_indices()
        .filter(|(_, c)| *c == '\n')
        .nth(3)
        .unwrap()
        .0;
    let end = text[..line4].chars().count();
    f.ide.request_inlay_hints(main, 0..end).unwrap();
    poll_until(&mut f.ide, "hints", |ide, _| {
        ide.inlay_hints(main).is_some()
    });
    let hints = f.ide.inlay_hints(main).unwrap().clone();
    assert_eq!(hints.hints.len(), 1);
    let x = text.chars().collect::<Vec<_>>();
    let at = hints.hints[0].offset;
    assert_eq!(x[at - 1], 'x', "after the name, in chars (é before it)");
    assert_eq!(hints.hints[0].label, ": i32");
    assert_eq!(hints.hints[0].kind.as_deref(), Some("type"));
    // A covered range is not asked again; an edit makes both stale.
    f.ide.request_inlay_hints(main, 2..end).unwrap();
    assert!(f.ide.inlay_hints(main).is_some());
    caret_after(&mut f.ide, main, "fn main() {");
    type_text(&mut f.ide, main, " ");
    assert!(f.ide.folds(main).is_none() && f.ide.inlay_hints(main).is_none());
}

/// Decode relative tokens to (line, start, len, type name).
fn decode_tokens(t: &ide_core::semantics::SemanticTokens) -> Vec<(u32, u32, u32, String)> {
    let (mut line, mut start) = (0, 0);
    t.data
        .chunks(5)
        .map(|c| {
            line += c[0];
            start = if c[0] == 0 { start + c[1] } else { c[1] };
            (line, start, c[2], t.types[c[3] as usize].clone())
        })
        .collect()
}

#[test]
fn semantic_tokens_use_deltas_and_fall_back_to_the_whole_set() {
    let source = "fn main() {\n    let x = 1;\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "server ready", |ide, _| {
        ide.request_semantic_tokens(main).is_ok()
    });
    poll_until(&mut f.ide, "tokens", |ide, _| {
        ide.semantic_tokens(main).is_some()
    });
    let tokens = decode_tokens(f.ide.semantic_tokens(main).unwrap());
    assert_eq!(
        tokens,
        [
            (0, 0, 2, "keyword".into()),
            (0, 3, 4, "function".into()),
            (1, 4, 3, "keyword".into()),
            (1, 8, 1, "variable".into()),
        ]
    );
    assert_eq!(f.ide.semantic_token_requests(), (1, 0));

    // An edit asks for a delta, applied to the kept set.
    caret_after(&mut f.ide, main, "    let x = 1;");
    type_text(&mut f.ide, main, "\n    let yy = 2;");
    f.ide.request_semantic_tokens(main).unwrap();
    poll_until(&mut f.ide, "delta", |ide, _| {
        ide.semantic_tokens(main).is_some()
    });
    assert_eq!(f.ide.semantic_token_requests(), (1, 1));
    let tokens = decode_tokens(f.ide.semantic_tokens(main).unwrap());
    assert_eq!(tokens.last().unwrap(), &(2, 8, 2, "variable".into()));
    assert_eq!(tokens.len(), 6);

    // Typing while a request runs cancels it; nothing stale is shown.
    f.ide.request_semantic_tokens(main).unwrap(); // current: nothing sent
    assert_eq!(f.ide.semantic_token_requests(), (1, 1));
    type_text(&mut f.ide, main, " ");
    f.ide.request_semantic_tokens(main).unwrap();
    type_text(&mut f.ide, main, " ");
    assert!(f.ide.semantic_tokens(main).is_none());
    f.ide.request_semantic_tokens(main).unwrap();
    poll_until(&mut f.ide, "after typing", |ide, _| {
        ide.semantic_tokens(main).is_some()
    });

    // A delta that does not fit the kept set is refused: the whole set is
    // asked for instead.
    let (full, _) = f.ide.semantic_token_requests();
    type_text(&mut f.ide, main, " // BAD_DELTA");
    f.ide.request_semantic_tokens(main).unwrap();
    poll_until(&mut f.ide, "full again", |ide, _| {
        ide.semantic_tokens(main).is_some() && ide.semantic_token_requests().0 == full + 1
    });
    assert_eq!(decode_tokens(f.ide.semantic_tokens(main).unwrap()).len(), 6);
}

/// Run `ask` with the caret inside `needle`, then the location list's lines.
fn list_lines(
    f: &mut Fixture,
    id: DocumentId,
    needle: &str,
    ask: impl Fn(&mut Ide) -> Result<(), String>,
) -> (String, Vec<u32>) {
    f.ide.close_locations();
    caret_after(&mut f.ide, id, needle);
    ask(&mut f.ide).unwrap();
    poll_until(&mut f.ide, needle, |ide, _| ide.locations().is_some());
    let list = f.ide.locations().unwrap();
    (
        list.title.clone(),
        list.items.iter().map(|i| i.position.line).collect(),
    )
}

#[test]
fn implementations_and_call_and_type_hierarchies_become_location_lists() {
    use ide_core::semantics::Hierarchy;
    let source = "trait Shape {}\nstruct Circle;\nimpl Shape for Circle {}\nfn helper() {}\nfn main() {\n    helper();\n}\nfn other() {\n    helper();\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    // One implementation navigates.
    caret_after(&mut f.ide, main, "trait Sha");
    poll_until(&mut f.ide, "server ready", |ide, _| {
        ide.go_to_implementations(main).is_ok()
    });
    poll_until(&mut f.ide, "navigated", |ide, _| {
        let d = ide.document(main).unwrap();
        d.text.char_to_utf16(d.selection.head).line == 2
    });

    let (title, lines) = list_lines(&mut f, main, "fn hel", |ide| {
        ide.show_hierarchy(main, Hierarchy::IncomingCalls)
    });
    assert_eq!((title.as_str(), lines), ("2 callers", vec![5, 8]));
    let (title, lines) = list_lines(&mut f, main, "fn ma", |ide| {
        ide.show_hierarchy(main, Hierarchy::OutgoingCalls)
    });
    assert_eq!((title.as_str(), lines), ("1 callees", vec![3]));
    let (title, lines) = list_lines(&mut f, main, "trait Sha", |ide| {
        ide.show_hierarchy(main, Hierarchy::Subtypes)
    });
    assert_eq!((title.as_str(), lines), ("1 subtypes", vec![2]));
    let (title, lines) = list_lines(&mut f, main, "struct Cir", |ide| {
        ide.show_hierarchy(main, Hierarchy::Supertypes)
    });
    assert_eq!((title.as_str(), lines), ("1 supertypes", vec![2]));
}

#[test]
fn code_lenses_resolve_and_only_allowlisted_commands_run() {
    let source = "fn helper() {}\nfn main() {\n    helper();\n    helper();\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "server ready", |ide, _| {
        ide.request_code_lenses(main).is_ok()
    });
    poll_until(&mut f.ide, "resolved lenses", |ide, _| {
        ide.code_lenses(main)
            .is_some_and(|l| l.iter().filter(|l| l.title.is_some()).count() == 3)
    });
    let lenses = f.ide.code_lenses(main).unwrap().to_vec();
    let titles: Vec<(Option<&str>, bool)> = lenses
        .iter()
        .map(|l| (l.title.as_deref(), l.runnable))
        .collect();
    assert_eq!(
        titles,
        [
            (Some("2 references"), true),
            (Some("0 references"), true),
            (Some("Run"), false),
        ]
    );
    // An allowlisted command shows its locations; a server command is refused.
    f.ide.run_code_lens(main, 0).unwrap();
    let list = f.ide.locations().unwrap();
    assert_eq!(list.title, "2 references");
    assert_eq!(
        list.items
            .iter()
            .map(|i| i.position.line)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    let err = f.ide.run_code_lens(main, 2).unwrap_err();
    assert!(
        err.contains("rust-analyzer.runSingle") && err.contains("not run"),
        "{err}"
    );
    // Out of date after an edit.
    caret_after(&mut f.ide, main, "fn main() {");
    type_text(&mut f.ide, main, " ");
    assert!(f.ide.code_lenses(main).is_none());
    assert!(f.ide.run_code_lens(main, 0).is_err());
}

#[test]
fn format_on_save_range_formatting_and_language_indentation() {
    let source = "fn main() {   \n    let x = 1;   \n}   \n// TAB_SIZE\n";
    let mut f = fixture_with_settings(
        &["--semantic"],
        &[("src/main.rs", source)],
        "[editor]\nformat_on_save = true\n[language.rust]\ntab_size = 2\ninsert_spaces = false\n",
    );
    let main = open(&mut f, "src/main.rs");
    let path = f.root.join("src/main.rs");
    // Range formatting touches only the selected lines.
    poll_until(&mut f.ide, "server ready", |ide, _| {
        ide.format_range(main, 0..5).is_ok()
    });
    poll_until(&mut f.ide, "range formatted", |ide, _| {
        text(ide, main).starts_with("fn main() {\n")
    });
    let after_range = text(&f.ide, main);
    assert!(after_range.contains("let x = 1;   \n"), "{after_range}");
    // Saving formats the whole file first, with the language's indentation.
    caret_after(&mut f.ide, main, "fn main() {");
    type_text(&mut f.ide, main, " ");
    f.ide.save_formatted_async(main).unwrap();
    assert!(f.ide.formatting_before_save(main));
    poll_until(&mut f.ide, "saved", |ide, _| {
        !ide.formatting_before_save(main)
            && !ide.is_saving(main)
            && !ide.document(main).unwrap().is_dirty()
    });
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved,
        "fn main() {\n    let x = 1;\n}\n// tab=2 spaces=false\n"
    );
    // The buffer is what was saved.
    assert_eq!(text(&f.ide, main), saved);
}

#[test]
fn references_formatting_rename_and_code_actions() {
    let main_text = "fn helper() {}   \nfn main() {\n    helper();\n    let bad = ERROR;\n}\n";
    let lib_text = "pub fn other() { helper(); }\n";
    let mut f = fixture(
        &["--semantic"],
        &[("src/main.rs", main_text), ("src/lib.rs", lib_text)],
    );
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");

    // References across files, then jump to one.
    caret_after(&mut f.ide, main, "    help");
    f.ide.find_references(main).unwrap();
    poll_until(&mut f.ide, "references", |ide, _| ide.locations().is_some());
    let list = f.ide.locations().unwrap().clone();
    assert_eq!(list.items.len(), 3, "{list:?}");
    let in_lib = list
        .items
        .iter()
        .position(|i| i.path.ends_with("lib.rs"))
        .unwrap();
    assert!(
        list.items[in_lib]
            .preview
            .as_deref()
            .unwrap()
            .contains("helper();")
    );
    let events = f.ide.open_location(in_lib);
    assert!(events.contains(&IdeEvent::Navigate(lib)));

    // Formatting: one undo step.
    f.ide.format_document(main).unwrap();
    poll_until(&mut f.ide, "formatting", |ide, _| {
        text(ide, main).starts_with("fn helper() {}\n")
    });
    f.ide.undo(main);
    assert_eq!(text(&f.ide, main), main_text);

    // Rename: prepared, then proposed for review across both files.
    caret_after(&mut f.ide, main, "    help");
    f.ide.prepare_rename(main).unwrap();
    poll_until(&mut f.ide, "prepare rename", |ide, _| {
        ide.rename_target().is_some()
    });
    assert_eq!(f.ide.rename_target().unwrap().placeholder, "helper");
    // An answer that leaves the chosen name as it is never becomes a
    // proposal (P4H-008).
    f.ide.rename("RENAMES_ANOTHER").unwrap();
    let events = poll_until(&mut f.ide, "the refusal", |_, events| {
        events.iter().any(
            |e| matches!(e, IdeEvent::Notice(Notice::Error(m)) if m.contains("something else")),
        )
    });
    assert!(!events.iter().any(|e| matches!(e, IdeEvent::Review(_))));
    assert_eq!(text(&f.ide, main), main_text);
    f.ide.prepare_rename(main).unwrap();
    poll_until(&mut f.ide, "prepare rename again", |ide, _| {
        ide.rename_target().is_some()
    });
    f.ide.rename("assist").unwrap();
    let events = poll_until(&mut f.ide, "rename proposal", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Review(_)))
    });
    let proposal = events
        .into_iter()
        .find_map(|e| match e {
            IdeEvent::Review(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert_eq!(proposal.changes.len(), 2);
    assert_eq!(
        text(&f.ide, main),
        main_text,
        "nothing changes before review"
    );
    f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert!(text(&f.ide, main).contains("fn assist()"));
    assert!(text(&f.ide, lib).contains("assist();"));
    f.ide.undo(main);
    f.ide.undo(lib);

    // Code actions on the diagnostic.
    poll_until(&mut f.ide, "diagnostics", |ide, _| {
        !ide.document(main).unwrap().diagnostics.is_empty()
    });
    caret_after(&mut f.ide, main, "ERR");
    f.ide.request_code_actions(main).unwrap();
    poll_until(&mut f.ide, "code actions", |ide, _| {
        ide.code_actions().is_some()
    });
    let actions = f.ide.code_actions().unwrap();
    assert_eq!(actions.len(), 4);
    assert!(actions[0].preferred && actions[0].disabled.is_none());
    assert!(
        actions[2]
            .disabled
            .as_deref()
            .unwrap()
            .contains("server command")
    );
    assert_eq!(actions[3].disabled.as_deref(), Some("not applicable here"));
    assert!(
        f.ide
            .choose_code_action(2)
            .unwrap_err()
            .contains("server command")
    );
    assert!(
        f.ide
            .choose_code_action(3)
            .unwrap_err()
            .contains("not applicable")
    );
    // The second needs codeAction/resolve before it has an edit.
    assert!(f.ide.choose_code_action(1).unwrap().is_empty());
    let events = poll_until(&mut f.ide, "resolved action", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Review(_)))
    });
    let proposal = events
        .into_iter()
        .find_map(|e| match e {
            IdeEvent::Review(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert_eq!(proposal.changes[0].edits[0].new_text, "FIXED");
    assert_eq!(proposal.evidence, Vec::<String>::new());
    f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert!(text(&f.ide, main).contains("let bad = FIXED;"));
}

#[test]
fn problems_cover_files_that_are_not_open_and_open_at_their_position() {
    let mut f = fixture(
        &["--semantic"],
        &[
            ("src/main.rs", "fn main() {}\n// PUBLISH_OTHER ERROR\n"),
            ("src/other.rs", "fn x() {\n    oops();\n}\n"),
        ],
    );
    let main = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "problems", |ide, _| ide.problems().len() == 2);
    let problems = f.ide.problems();
    // Errors first: main.rs has an error, other.rs a warning.
    assert_eq!(problems[0].open, Some(main));
    let other = &problems[1];
    assert!(other.path.ends_with("src/other.rs"));
    assert_eq!(other.open, None);
    assert_eq!(other.problems[0].message, "problem in a closed file");
    let position = other.problems[0].position;
    assert_eq!(
        position,
        Utf16Position {
            line: 1,
            character: 4
        }
    );
    let path = other.path.clone();
    f.ide.open_problem(&path, position);
    poll_until(&mut f.ide, "other.rs to open", |ide, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Navigate(_)))
            && ide.documents().any(|d| d.path == path)
    });
    let id = f.ide.documents().find(|d| d.path == path).unwrap().id;
    assert_eq!(f.ide.caret_display(id), Some((2, 5)));
}

/// P4-010: a request the person makes while the server is still starting
/// (first use, or again after an idle unload) is held and answered once
/// the server is ready, instead of being refused.
#[test]
fn a_request_while_the_server_starts_is_answered_when_it_is_ready() {
    let main_text = "fn helper() {}\nfn main() {\n    helper();\n}\n";
    let mut f = fixture(
        &["--semantic", "--delay", "initialize=500"],
        &[("src/main.rs", main_text)],
    );
    let main = f.ide.open_file(&f.root.join("src/main.rs")).unwrap();
    // The server answers `initialize` after 500 ms, so it is starting.
    poll_until(&mut f.ide, "the server to start", |ide, _| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Starting,
                ..
            }
        )
    });
    caret_after(&mut f.ide, main, "    help");
    f.ide.find_references(main).unwrap();
    poll_until(&mut f.ide, "references", |ide, _| ide.locations().is_some());
    assert_eq!(f.ide.locations().unwrap().items.len(), 2);
}

#[test]
fn servers_without_a_capability_are_not_asked() {
    let mut f = fixture(&[], &[("src/main.rs", MAIN)]);
    let main = open(&mut f, "src/main.rs");
    let err = f
        .ide
        .request_completion(main, CompletionTrigger::Invoked)
        .unwrap_err();
    assert!(err.contains("does not support completion"), "{err}");
    assert!(f.ide.request_hover(main, 3).unwrap_err().contains("hover"));
    assert!(f.ide.prepare_rename(main).unwrap_err().contains("rename"));
    // The 012 requests are refused before anything is sent as well.
    use ide_core::semantics::Hierarchy;
    for (err, what) in [
        (f.ide.request_outline(main).unwrap_err(), "outline"),
        (
            f.ide.request_occurrences(main, 3).unwrap_err(),
            "occurrences",
        ),
        (f.ide.request_folds(main).unwrap_err(), "folding"),
        (
            f.ide.request_inlay_hints(main, 0..5).unwrap_err(),
            "inlay hints",
        ),
        (
            f.ide.request_semantic_tokens(main).unwrap_err(),
            "semantic highlighting",
        ),
        (
            f.ide.go_to_implementations(main).unwrap_err(),
            "implementations",
        ),
        (
            f.ide
                .show_hierarchy(main, Hierarchy::IncomingCalls)
                .unwrap_err(),
            "call hierarchy",
        ),
        (
            f.ide.show_hierarchy(main, Hierarchy::Subtypes).unwrap_err(),
            "type hierarchy",
        ),
        (
            f.ide
                .open_hierarchy(main, Hierarchy::IncomingCalls)
                .unwrap_err(),
            "call hierarchy",
        ),
        (
            f.ide
                .open_hierarchy(main, Hierarchy::Supertypes)
                .unwrap_err(),
            "type hierarchy",
        ),
    ] {
        assert!(err.contains(what), "{what}: {err}");
    }
    assert_eq!(f.ide.semantic_token_requests(), (0, 0), "nothing was sent");
    // Typing does not ask either.
    caret_after(&mut f.ide, main, "    hel");
    type_text(&mut f.ide, main, "p");
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        assert!(f.ide.completion().is_none());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn tool_locations_answer_the_caller_without_moving_the_caret_and_go_stale_on_edits() {
    let main_text = "fn helper() {}\nfn main() {\n    helper();\n}\n";
    let lib_text = "pub fn other() { helper(); }\n";
    let mut f = fixture(
        &["--semantic", "--definition-delay-ms", "150"],
        &[("src/main.rs", main_text), ("src/lib.rs", lib_text)],
    );
    let main = open(&mut f, "src/main.rs");
    let caret = f.ide.document(main).unwrap().selection;
    // Line 3, column 6 (zero-based 2, 5): inside `helper();`.
    let at = Utf16Position {
        line: 2,
        character: 5,
    };
    f.ide.request_tool_locations(main, at, false, 41).unwrap();
    poll_until(&mut f.ide, "tool definitions", |ide, _| {
        ide.take_tool_locations(41).is_some_and(|r| {
            let items = r.unwrap();
            assert_eq!(items.len(), 1, "{items:?}");
            assert_eq!(items[0].position.line, 0);
            true
        })
    });
    assert_eq!(
        f.ide.document(main).unwrap().selection,
        caret,
        "the caret stayed"
    );
    assert!(f.ide.locations().is_none(), "no list opened");

    // An edit while the request is pending makes it an error, not a stale answer.
    f.ide.request_tool_locations(main, at, false, 42).unwrap();
    f.ide.edit(main, EditCommand::Type("// ".into()));
    poll_until(&mut f.ide, "stale result", |ide, _| {
        ide.take_tool_locations(42).is_some_and(|r| {
            assert!(r.unwrap_err().contains("cancelled"));
            true
        })
    });
    // Cancelling forgets the call.
    f.ide.request_tool_locations(main, at, true, 43).unwrap();
    f.ide.cancel_tool_locations(43);
    std::thread::sleep(Duration::from_millis(200));
    f.ide.poll(Instant::now());
    assert!(f.ide.take_tool_locations(43).is_none());
}

#[test]
fn workspace_symbols_stream_from_running_servers_and_go_stale() {
    let mut f = fixture(
        &["--semantic"],
        &[
            ("src/main.rs", MAIN),
            ("src/util.rs", "fn util_helper() {}\nfn other() {}\n"),
        ],
    );
    // Nothing runs yet: the query starts nothing and says why.
    f.ide.request_workspace_symbols("help").unwrap();
    let search = f.ide.workspace_symbols().unwrap();
    assert_eq!((search.servers, search.pending), (0, 0));
    assert!(search.errors[0].contains("No running language server"));
    assert_eq!(f.ide.services_spawned(), 0, "symbol search starts nothing");

    open(&mut f, "src/main.rs");
    open(&mut f, "src/util.rs");
    let generation = f.ide.request_workspace_symbols("help").unwrap();
    poll_until(&mut f.ide, "symbols", |ide, _| {
        ide.workspace_symbols().unwrap().pending == 0
    });
    let search = f.ide.workspace_symbols().unwrap();
    assert_eq!(search.generation, generation);
    let names: Vec<_> = search.items.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["helper", "util_helper"]);
    let helper = &search.items[0];
    // The core holds roots canonical (macOS `/private/var`, Windows long
    // names), so results are spelled that way.
    let root = ide_core::workspace::canonicalize(&f.root).unwrap();
    assert_eq!(helper.path, root.join("src/main.rs"));
    assert_eq!(helper.kind, "function");
    assert_eq!(
        helper.position,
        Some(Utf16Position {
            line: 0,
            character: 3
        })
    );
    assert!(!helper.external);
    let util = search
        .items
        .iter()
        .position(|s| s.name == "util_helper")
        .unwrap();
    let opened = f.ide.open_workspace_symbol(generation, util).unwrap();
    let util_doc = match opened.as_slice() {
        [IdeEvent::Navigate(id)] => *id,
        other => panic!("{other:?}"),
    };
    assert_eq!(f.ide.document(util_doc).unwrap().selection.head, 3);
    assert!(
        f.ide.open_workspace_symbol(generation + 1, 0).is_err(),
        "stale list"
    );

    // Dependencies are kept and marked; non-file results are left out.
    f.ide.request_workspace_symbols("dep").unwrap();
    poll_until(&mut f.ide, "dependency symbols", |ide, _| {
        ide.workspace_symbols().unwrap().pending == 0
    });
    let search = f.ide.workspace_symbols().unwrap();
    assert_eq!(search.skipped, 1);
    let dep = search.items.iter().find(|s| s.name == "dep_fn").unwrap();
    assert!(dep.external);
    assert_eq!(
        search.items.last().unwrap().name,
        "dep_fn",
        "workspace first"
    );

    // A newer query replaces an outstanding one: only its answer shows.
    f.ide.request_workspace_symbols("util").unwrap();
    let newer = f.ide.request_workspace_symbols("other").unwrap();
    poll_until(&mut f.ide, "the newer query", |ide, _| {
        ide.workspace_symbols().unwrap().pending == 0
    });
    let search = f.ide.workspace_symbols().unwrap();
    assert_eq!(search.generation, newer);
    let names: Vec<_> = search.items.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["other"]);

    // A permission change drops outstanding answers.
    f.ide.request_workspace_symbols("help").unwrap();
    f.ide.set_workspace_trust(false).unwrap();
    assert!(f.ide.workspace_symbols().is_none());
    poll_until(&mut f.ide, "quiet", |_, _| true);
    std::thread::sleep(Duration::from_millis(50));
    f.ide.poll(Instant::now());
    assert!(f.ide.workspace_symbols().is_none(), "nothing stale appears");
}

#[test]
fn live_and_surround_templates_expand_with_tab_stops_and_undo_as_one_step() {
    // The file is indented by four: detection is off so the setting's two
    // spaces apply.
    let settings = r#"
[editor]
tab_size = 2
detect_indentation = false

[[template]]
prefix = "iflet"
body = """
if let ${1:Some(x)} = ${2:value} {
\t$1$0
}"""
description = "if let"
languages = ["rust"]

[[template]]
prefix = "pyonly"
body = "pass"
languages = ["python"]

[[template]]
prefix = "dbg"
body = "dbg!(${TM_SELECTED_TEXT:expr})"
"#;
    // As an editor on Windows saves it.
    let settings = &settings.replace('\n', "\r\n");
    let source = "fn main() {\n    iflet\n    a + b;\n}\n";
    let mut f = fixture_with_settings(&[], &[("src/main.rs", source)], settings);
    let main = f.ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let list = f.ide.templates_for(main);
    let prefixes: Vec<&str> = list.iter().map(|t| t.prefix.as_str()).collect();
    assert_eq!(
        &prefixes[..2],
        ["iflet", "dbg"],
        "other languages' templates are left out"
    );
    assert!(list[1].surround && !list[0].surround);
    assert!(
        list.iter().any(|t| t.prefix == "(" && t.surround),
        "built-in surrounds"
    );

    // Live: the typed prefix becomes the template, indented like its line,
    // tabs as two spaces; the first stop is selected and linked with `$1`.
    let doc = f.ide.document(main).unwrap();
    let start = doc.text.byte_to_char(source.find("iflet").unwrap());
    f.ide.expand_template(main, 0, start..start + 5).unwrap();
    let after = text(&f.ide, main);
    assert_eq!(
        after,
        "fn main() {\n    if let Some(x) = value {\n      Some(x)\n    }\n    a + b;\n}\n"
    );
    let doc = f.ide.document(main).unwrap();
    let first = doc.text.byte_to_char(after.find("Some(x) =").unwrap());
    let linked = doc
        .text
        .byte_to_char(after.find("      Some(x)").unwrap() + 6);
    assert_eq!(
        (doc.selection.anchor, doc.selection.head),
        (first, first + 7)
    );
    assert_eq!(
        doc.secondary_selections
            .iter()
            .map(|s| (s.anchor, s.head))
            .collect::<Vec<_>>(),
        [(linked, linked + 7)]
    );
    let fields = &f.ide.snippet_fields(main).unwrap().fields;
    assert_eq!(fields.len(), 3, "$1, $2 and the final stop");
    f.ide.undo(main);
    assert_eq!(text(&f.ide, main), source);

    // Surround: the selection becomes the variable's value.
    let doc = f.ide.document(main).unwrap();
    let a = doc.text.byte_to_char(source.find("a + b").unwrap());
    f.ide.expand_template(main, 1, a..a + 5).unwrap();
    assert!(text(&f.ide, main).contains("    dbg!(a + b);\n"));
    let doc = f.ide.document(main).unwrap();
    assert_eq!(doc.selection.head, a + 11, "caret after the template");
    assert!(f.ide.snippet_fields(main).is_none(), "no stops to visit");

    // Bad indexes and ranges are refused without edits.
    let before = text(&f.ide, main);
    assert!(f.ide.expand_template(main, 99, 0..0).is_err());
    assert!(f.ide.expand_template(main, 1, 5..usize::MAX).is_err());
    assert_eq!(text(&f.ide, main), before);
}

#[test]
fn refactorings_and_imports_are_the_servers_code_actions_filtered_by_scope() {
    use ide_core::semantics::ActionScope;
    let source =
        "use zeta;\nuse unused_thing;\nuse alpha;\nfn main() {\n    let total = 1 + 2;\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    let titles = |ide: &Ide| -> Vec<String> {
        ide.code_actions()
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.title)
            .collect()
    };

    // Refactor: every refactoring the server sent, never its quick fix.
    caret_after(&mut f.ide, main, "1 + ");
    f.ide
        .request_code_actions_in(main, ActionScope::Refactor)
        .unwrap();
    poll_until(&mut f.ide, "refactorings", |ide, _| {
        ide.code_actions().is_some()
    });
    assert_eq!(
        titles(&f.ide),
        [
            "Extract into variable",
            "Inline variable",
            "Move to module",
            // The fake server's two grouped entries (`refactoring_ops`).
            "Convert number",
            "Convert oddly",
            "Extract into function",
            "Extract into class"
        ]
    );
    f.ide.close_code_actions();
    // Extract and Move narrow further (the server ignores `only`).
    f.ide
        .request_code_actions_in(main, ActionScope::Extract)
        .unwrap();
    poll_until(&mut f.ide, "extractions", |ide, _| {
        ide.code_actions().is_some()
    });
    // The two that only name server commands are listed, disabled.
    assert_eq!(
        titles(&f.ide),
        [
            "Extract into variable",
            "Extract into function",
            "Extract into class"
        ]
    );
    // Choosing it is a reviewed proposal, as for any code action.
    let events = f.ide.choose_code_action(0).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, IdeEvent::Review(p) if p.title == "Extract into variable")),
        "{events:?}"
    );
    assert_eq!(text(&f.ide, main), source, "nothing applied before review");
    f.ide
        .request_code_actions_in(main, ActionScope::Move)
        .unwrap();
    poll_until(&mut f.ide, "moves", |ide, _| ide.code_actions().is_some());
    assert_eq!(titles(&f.ide), ["Move to module"]);
    f.ide.close_code_actions();

    // Organize imports: one action for the whole file, proposed at once.
    f.ide
        .request_code_actions_in(main, ActionScope::OrganizeImports)
        .unwrap();
    let events = poll_until(&mut f.ide, "organize imports", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Review(_)))
    });
    let Some(IdeEvent::Review(proposal)) = events.iter().find(|e| matches!(e, IdeEvent::Review(_)))
    else {
        unreachable!()
    };
    assert_eq!(proposal.title, "Organize imports");

    // Remove unused imports: only the matching quick fix, at once.
    f.ide
        .request_code_actions_in(main, ActionScope::RemoveUnusedImports)
        .unwrap();
    let events = poll_until(&mut f.ide, "remove unused imports", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Review(_)))
    });
    let Some(IdeEvent::Review(proposal)) = events.iter().find(|e| matches!(e, IdeEvent::Review(_)))
    else {
        unreachable!()
    };
    assert_eq!(proposal.title, "Remove all unused imports");

    // Nothing in scope: a notice, no menu.
    f.ide
        .request_code_actions_in(main, ActionScope::FixAll)
        .unwrap();
    let events = poll_until(&mut f.ide, "fix all", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Notice(_)))
    });
    assert!(
        events.iter().any(|e| matches!(e, IdeEvent::Notice(n) if format!("{n:?}").contains("No fixes for the whole file here"))),
        "{events:?}"
    );
    assert!(f.ide.code_actions().is_none());
}

/// P4-040: rust-analyzer reports a finding once for a crate's library and
/// once for its tests. The editor and the problems list show it once.
#[test]
fn a_finding_reported_for_two_targets_is_listed_once() {
    let mut f = fixture(
        &["--semantic"],
        &[(
            "src/main.rs",
            "fn main() {}\n// ERROR LINT REPEATED\n// LINT\n",
        )],
    );
    let main = open(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "diagnostics", |ide, _| {
        !ide.document(main).unwrap().diagnostics.is_empty()
    });
    // One error, and one warning at each of its two places.
    assert_eq!(f.ide.document(main).unwrap().diagnostics.len(), 3);
    let listed: usize = f.ide.problems().iter().map(|p| p.problems.len()).sum();
    assert_eq!(listed, 3);
}

#[test]
fn inspection_levels_profiles_and_suppressions_follow_the_settings() {
    use ide_core::inspections::Level;
    let mut f = fixture(
        &["--semantic"],
        &[
            ("src/main.rs", "fn main() {}\n// ERROR LINT PUBLISH_OTHER\n"),
            ("src/other.rs", "fn x() {\n    oops();\n}\n"),
        ],
    );
    let main = open(&mut f, "src/main.rs");
    let shown = |ide: &Ide| -> Vec<(String, Severity, Option<String>)> {
        ide.document(main)
            .unwrap()
            .diagnostics
            .iter()
            .map(|d| (d.message.clone(), d.severity, d.code.clone()))
            .collect()
    };
    poll_until(&mut f.ide, "diagnostics", |ide, _| shown(ide).len() == 2);
    assert!(shown(&f.ide).contains(&("lint warning".into(), Severity::Warning, Some("42".into()))));

    // A level for `source/code` changes the severity at once (no new
    // publication needed) and is saved.
    f.ide
        .set_inspection_level("fake-lint/42", Some(Level::Error))
        .unwrap();
    assert!(shown(&f.ide).contains(&("lint warning".into(), Severity::Error, Some("42".into()))));
    let saved = fs::read_to_string(f._dir.path().join("config").join("settings.toml")).unwrap();
    assert!(
        saved.contains("[inspections.rules]") && saved.contains("\"fake-lint/42\" = \"error\""),
        "{saved}"
    );
    f.ide.set_inspection_level("42", Some(Level::Off)).unwrap();
    assert!(
        shown(&f.ide).contains(&("lint warning".into(), Severity::Error, Some("42".into()))),
        "`source/code` wins over `code`"
    );
    f.ide.set_inspection_level("fake-lint/42", None).unwrap();
    assert_eq!(shown(&f.ide).len(), 1, "now `code` decides: off");
    f.ide.set_inspection_level("42", None).unwrap();
    assert_eq!(shown(&f.ide).len(), 2);

    // Suppressing by source for a folder hides them in the editor and the
    // problems list, including files that are not open.
    let problems = |ide: &Ide| {
        ide.problems()
            .iter()
            .map(|p| p.problems.len())
            .sum::<usize>()
    };
    poll_until(&mut f.ide, "problems", |ide, _| problems(ide) == 3);
    f.ide.suppress_inspection("fake-lsp", "src/**").unwrap();
    assert_eq!(shown(&f.ide).len(), 1, "only the lint is left");
    assert_eq!(problems(&f.ide), 1, "{:?}", f.ide.problems());
    f.ide.suppress_inspection("fake-lint", "").unwrap();
    assert!(shown(&f.ide).is_empty());
    assert_eq!(problems(&f.ide), 0);
    assert!(
        f.ide.suppress_inspection("x", "[[").is_err(),
        "invalid globs are refused"
    );

    // Profiles: unknown ones are refused.
    assert!(f.ide.set_inspection_profile("strict").is_err());
    f.ide.set_inspection_profile("").unwrap();
}

/// A folder's `.sorite/inspections.toml` layers over the user's
/// settings: one change alters the editor and the Problems list alike,
/// is read again when the file changes, and the registry names every
/// rule with its level (P4-016).
#[test]
fn folder_inspection_profiles_layer_over_the_user_settings() {
    use ide_core::inspections::Level;
    let mut f = fixture_with_options(
        &["--semantic"],
        &[
            ("src/main.rs", "fn main() {}\n// ERROR LINT PUBLISH_OTHER\n"),
            ("src/other.rs", "fn x() {\n    oops();\n}\n"),
            (
                ".sorite/inspections.toml",
                "[rules]\n\"fake-lint/42\" = \"error\"\n[projects.\"src/deep\"]\n\"fake-lint/42\" = \"off\"\n",
            ),
        ],
        "",
        |o| {
            o.watch.native = false;
            o.watch.poll_interval = std::time::Duration::from_millis(50);
            o.watch.debounce = std::time::Duration::from_millis(10);
        },
    );
    let main = open(&mut f, "src/main.rs");
    let lint = |ide: &Ide| -> Option<Severity> {
        ide.document(main)?
            .diagnostics
            .iter()
            .find(|d| d.code.as_deref() == Some("42"))
            .map(|d| d.severity)
    };
    poll_until(&mut f.ide, "diagnostics", |ide, _| lint(ide).is_some());
    assert_eq!(
        lint(&f.ide),
        Some(Severity::Error),
        "the folder's rule applies"
    );
    let in_problems = |ide: &Ide| -> Option<Severity> {
        ide.problems()
            .iter()
            .flat_map(|p| p.problems.iter())
            .find(|p| p.code.as_deref() == Some("42"))
            .map(|p| p.severity)
    };
    assert_eq!(in_problems(&f.ide), Some(Severity::Error));
    let problem = f
        .ide
        .problems()
        .iter()
        .flat_map(|p| p.problems.clone())
        .find(|p| p.code.as_deref() == Some("42"))
        .unwrap();
    assert_eq!(problem.rule_id().as_deref(), Some("fake-lint/42"));
    assert_eq!(
        problem.certainty, None,
        "no module describes the fake tools"
    );

    // The registry lists the rule with the level that applies.
    let registry = f.ide.inspection_registry();
    let row = registry
        .iter()
        .find(|r| r.info.id == "fake-lint/42")
        .unwrap();
    assert_eq!(row.findings, 1);
    assert_eq!(row.level, Some(Level::Error));
    // The language modules describe real tools.
    let clippy = f
        .ide
        .inspection_info(Some("clippy"), Some("clippy::needless_return"), None);
    assert_eq!(
        clippy.certainty,
        Some(ide_core::languages::inspections::Certainty::Confirmed)
    );
    assert!(clippy.docs.unwrap().ends_with("#needless_return"));
    let ra = f
        .ide
        .inspection_info(Some("rust-analyzer"), Some("unlinked-file"), None);
    assert_eq!(
        ra.certainty,
        Some(ide_core::languages::inspections::Certainty::Heuristic)
    );

    // Export, then import as a named user profile.
    f.ide
        .set_inspection_level("fake-lsp", Some(Level::Hint))
        .unwrap();
    let exported = f._dir.path().join("exported.toml");
    f.ide.export_inspection_profile(&exported).unwrap();
    assert!(
        f.ide.export_inspection_profile(&exported).is_err(),
        "never overwrites"
    );
    let text = fs::read_to_string(&exported).unwrap();
    assert!(text.contains("fake-lsp"), "{text}");
    let folder_file = f.root.join(".sorite/inspections.toml");
    assert_eq!(
        f.ide
            .import_inspection_profile(&folder_file, "shared")
            .unwrap(),
        1
    );
    assert!(
        f.ide
            .inspection_profile_names()
            .contains(&"shared".to_owned())
    );
    f.ide.set_inspection_level("fake-lsp", None).unwrap();

    // Editing the folder file is picked up by the watcher.
    fs::write(&folder_file, "[rules]\n\"fake-lint/42\" = \"hint\"\n").unwrap();
    poll_until(&mut f.ide, "the new folder rule", |ide, _| {
        lint(ide) == Some(Severity::Hint)
    });
    assert_eq!(in_problems(&f.ide), Some(Severity::Hint));
    // An invalid file is reported and not used.
    fs::write(&folder_file, "[rules]\nx = \"loud\"\n").unwrap();
    poll_until(&mut f.ide, "the invalid file", |ide, _| {
        lint(ide) == Some(Severity::Warning)
    });
    let root = f.ide.roots()[0].root().to_path_buf();
    assert!(f.ide.inspection_file_issue(&root).is_some());
}

/// In-source suppressions are written the way each tool defines, as a
/// reviewed edit, and refused where the place is not plain code (P4-016).
#[test]
fn suppressions_are_written_the_tools_way_as_reviewed_edits() {
    use ide_core::inspection_registry::SuppressRefusal;
    let source = "fn main() {\n    let a = 1; DIAG[Ruff|E501]\n    let b = 2;\n    DIAG[eslint|no-unused-vars];\n    DIAG[csharp|CS0168];\n    let c = 3;\n    DIAG[clippy|clippy::needless_return];\n    let s = \"x\nDIAG[Ruff|F401] y\nz\";\n    foo(1,\n        DIAG[clippy|clippy::other]);\n    DIAG[rust-analyzer|unlinked-file];\n    DIAG[clippy|bad code];\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    let find = |ide: &Ide, code: &str| -> Option<usize> {
        ide.document(main)?
            .diagnostics
            .iter()
            .position(|d| d.code.as_deref() == Some(code))
    };
    poll_until(&mut f.ide, "diagnostics", |ide, _| {
        find(ide, "unlinked-file").is_some()
    });
    let attempt = |f: &mut Fixture, code: &str| -> Result<(), SuppressRefusal> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            poll_until(&mut f.ide, "the finding", |ide, _| {
                find(ide, code).is_some()
            });
            let index = find(&f.ide, code).unwrap();
            match f.ide.suppression_edit(main, index) {
                Err(SuppressRefusal::NotReady) if Instant::now() < deadline => {
                    f.ide.poll(Instant::now());
                    f.ide.wait_for_background(Duration::from_millis(20));
                }
                Err(e) => return Err(e),
                Ok(_) => {
                    f.ide.propose_suppression(main, index).unwrap();
                    let preview = f.ide.refactoring().unwrap();
                    assert!(preview.proposal.title.starts_with("Suppress "));
                    f.ide.apply_refactoring(&[]).unwrap();
                    return Ok(());
                }
            }
        }
    };
    attempt(&mut f, "E501").unwrap();
    attempt(&mut f, "no-unused-vars").unwrap();
    attempt(&mut f, "CS0168").unwrap();
    attempt(&mut f, "clippy::needless_return").unwrap();
    assert!(
        matches!(attempt(&mut f, "F401"), Err(SuppressRefusal::Unsafe(_))),
        "inside a string"
    );
    assert!(
        matches!(
            attempt(&mut f, "clippy::other"),
            Err(SuppressRefusal::Unsafe(_))
        ),
        "not the start of a statement"
    );
    assert_eq!(
        attempt(&mut f, "unlinked-file"),
        Err(SuppressRefusal::NoForm),
        "rust-analyzer's own diagnostics have no attribute"
    );
    assert!(
        matches!(attempt(&mut f, "bad code"), Err(SuppressRefusal::Unsafe(_))),
        "codes that could break the attribute are not written"
    );
    let text = f.ide.document(main).unwrap().text.text();
    assert_eq!(
        text,
        "fn main() {\n    let a = 1; DIAG[Ruff|E501]  # noqa: E501\n    let b = 2;\n    // eslint-disable-next-line no-unused-vars\n    DIAG[eslint|no-unused-vars];\n    #pragma warning disable CS0168\n    DIAG[csharp|CS0168];\n    #pragma warning restore CS0168\n    let c = 3;\n    #[allow(clippy::needless_return)]\n    DIAG[clippy|clippy::needless_return];\n    let s = \"x\nDIAG[Ruff|F401] y\nz\";\n    foo(1,\n        DIAG[clippy|clippy::other]);\n    DIAG[rust-analyzer|unlinked-file];\n    DIAG[clippy|bad code];\n}\n"
    );
}

/// The preferred quick fixes of a file come as one reviewed change; a fix
/// that overlaps another, runs a command or is not preferred is left
/// out, and the change applies as one transaction (P4-016).
#[test]
fn safe_fixes_are_batched_without_conflicts() {
    use ide_core::semantics::ActionScope;
    let source = "fn main() {} // SAFE_FIXES\nlet a = ERROR;\nlet b = ERROR;\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    f.ide
        .request_code_actions_in(main, ActionScope::SafeFixes)
        .unwrap();
    let events = poll_until(&mut f.ide, "safe fixes", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Review(_)))
    });
    let Some(IdeEvent::Review(proposal)) = events.iter().find(|e| matches!(e, IdeEvent::Review(_)))
    else {
        unreachable!()
    };
    assert_eq!(proposal.title, "Apply 2 safe fixes");
    assert_eq!(proposal.changes.len(), 1);
    assert_eq!(proposal.changes[0].edits.len(), 2);
    let notes = proposal.evidence.join("\n");
    assert!(notes.contains("Replace ERROR 0 with NO"), "{notes}");
    assert!(
        !notes.contains("Fix with a command") && !notes.contains("Not preferred"),
        "never candidates: {notes}"
    );
    f.ide.apply_proposal(proposal, &|_, _| true).unwrap();
    assert_eq!(
        f.ide.document(main).unwrap().text.text(),
        "fn main() {} // SAFE_FIXES\nlet a = OK;\nlet b = OK;\n"
    );
}

/// A server that is still indexing answers hints, lenses and tokens with
/// nothing, then sends `workspace/*/refresh` (rust-analyzer does). The
/// empty answers are dropped, the refresh is counted and marked, and the
/// next request gets the real results without an edit (NF-R14).
#[test]
fn server_refresh_requests_drop_held_results_so_they_are_asked_again() {
    let source = "fn helper() {}\nfn main() {\n    let x = 1;\n    helper();\n}\n";
    let mut f = fixture(&["--semantic", "--indexing"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    let end = source.chars().count();
    assert_eq!(f.ide.semantic_refreshes(main), SemanticRefreshes::default());
    let once = SemanticRefreshes {
        tokens: 1,
        hints: 1,
        lenses: 1,
        owners: 0,
    };
    f.ide.request_inlay_hints(main, 0..end).unwrap();
    f.ide.request_code_lenses(main).unwrap();
    f.ide.request_semantic_tokens(main).unwrap();
    f.ide.take_invalidations();
    // One refresh each for hints, lenses and tokens.
    poll_until(&mut f.ide, "the refreshes", |ide, _| {
        ide.semantic_refreshes(main) == once
    });
    let marks = f.ide.take_invalidations();
    assert!(
        marks
            .iter()
            .any(|m| matches!(m, ide_core::invalidations::Invalidation::Semantics { .. })),
        "{marks:?}"
    );
    // Whatever was held from the indexing answers is gone.
    assert!(f.ide.inlay_hints(main).is_none());
    assert!(f.ide.code_lenses(main).is_none());
    assert!(f.ide.semantic_tokens(main).is_none());
    // Asked again at the same revision, the real results arrive.
    f.ide.request_inlay_hints(main, 0..end).unwrap();
    f.ide.request_code_lenses(main).unwrap();
    f.ide.request_semantic_tokens(main).unwrap();
    poll_until(&mut f.ide, "real results", |ide, _| {
        ide.inlay_hints(main).is_some_and(|h| !h.hints.is_empty())
            && ide.code_lenses(main).is_some_and(|l| !l.is_empty())
            && ide.semantic_tokens(main).is_some()
    });
    assert_eq!(f.ide.semantic_refreshes(main), once);
}

#[test]
fn the_server_is_told_which_lens_commands_the_editor_carries_out() {
    // rust-analyzer leaves out reference and implementation lenses unless
    // the client lists `rust-analyzer.showReferences`.
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("received.jsonl");
    let record_arg = record.to_string_lossy().into_owned();
    let mut f = fixture(&["--record", &record_arg], &[("src/main.rs", MAIN)]);
    open(&mut f, "src/main.rs");
    let initialize = fs::read_to_string(&record)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|m| m["method"] == "initialize")
        .expect("initialize recorded");
    let commands = &initialize["params"]["capabilities"]["experimental"]["commands"]["commands"];
    assert_eq!(
        *commands,
        serde_json::json!(["rust-analyzer.showReferences"])
    );
}

/// 036 review: the definitions/references list and the hovered symbol's
/// documentation as AI context: what the server answered, with files the
/// person excluded counted, never named.
#[test]
fn references_and_symbol_documentation_are_shared_as_context_within_the_policy() {
    use ide_core::ai::host::{AiHost, ContextRequest};
    let main_text = "fn helper() {}\nfn main() {\n    helper();\n}\n";
    let lib_text = "pub fn other() { helper(); }\n";
    let mut f = fixture_with_settings(
        &["--semantic"],
        &[("src/main.rs", main_text), ("src/lib.rs", lib_text)],
        "[ai]\nexclude = [\"src/lib.rs\"]\n",
    );
    let main = open(&mut f, "src/main.rs");
    let _lib = open(&mut f, "src/lib.rs");
    caret_after(&mut f.ide, main, "    help");
    f.ide.find_references(main).unwrap();
    poll_until(&mut f.ide, "references", |ide, _| ide.locations().is_some());
    let item = f.ide.ai_context(&ContextRequest::Locations).unwrap();
    let text = &item.text;
    assert!(text.starts_with("references: "), "{text}");
    assert!(text.contains("src/main.rs:3:5: helper();"), "{text}");
    assert!(
        !text.contains("lib.rs") && !text.contains("other"),
        "{text}"
    );
    assert!(text.contains("(1 in files that are not shared)"), "{text}");

    let offset = main_text.find("    helper").unwrap() + 6;
    f.ide.request_hover(main, offset).unwrap();
    poll_until(&mut f.ide, "hover", |ide, _| ide.hover().is_some());
    let doc = f
        .ide
        .ai_context(&ContextRequest::SymbolDocumentation)
        .unwrap();
    assert!(doc.text.contains("fn helper()"), "{doc:?}");
    assert_eq!(doc.revision, f.ide.document(main).unwrap().revision().0);
}

/// P4-011: Find References asks the servers of the projects that depend
/// on the document's project too, merges their answers by project, names
/// a dependent whose server is not running as not searched (it is never
/// started for a query), says when a selected configuration is not
/// applied, and goes stale on an edit.
#[test]
fn references_reach_dependent_projects_with_running_servers() {
    let manifest = |name: &str, dep: bool| {
        let deps = if dep {
            "\n[dependencies]\ncore = { path = \"../core\" }\n"
        } else {
            ""
        };
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{deps}")
    };
    let dir_files = [
        ("core/Cargo.toml", manifest("core", false)),
        ("core/src/lib.rs", "pub fn helper() {}\n".to_owned()),
        ("app/Cargo.toml", manifest("app", true)),
        (
            "app/src/main.rs",
            "fn main() {\n    core::helper();\n}\n".to_owned(),
        ),
        ("tools/Cargo.toml", manifest("tools", true)),
        (
            "tools/src/main.rs",
            "fn main() { core::helper(); }\n".to_owned(),
        ),
    ];
    let files: Vec<(&str, &str)> = dir_files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let mut f = fixture(&["--semantic"], &files);
    // Opening a file discovers the projects (one server per project).
    let spawned = |ide: &Ide| ide.services_spawned();
    let app = open(&mut f, "app/src/main.rs");
    let lib = open(&mut f, "core/src/lib.rs");
    assert_eq!(f.ide.project_model().projects.len(), 3);
    assert_ne!(f.ide.service_root_of(lib), f.ide.service_root_of(app));
    let app_id = {
        let model = f.ide.project_model();
        let app = model.projects.iter().find(|p| p.name() == "app").unwrap();
        app.id().to_owned()
    };
    f.ide
        .set_project_setting(&app_id, "project.configuration", Some("release"))
        .unwrap();
    assert!(!f.ide.semantic_context(&app_id).applied);
    let before = spawned(&f.ide);

    caret_after(&mut f.ide, lib, "pub fn help");
    f.ide.find_references(lib).unwrap();
    poll_until(&mut f.ide, "every answer", |ide, _| {
        ide.locations().is_some_and(|l| l.searching == 0)
    });
    let list = f.ide.locations().unwrap().clone();
    assert_eq!(list.title, "2 references in 2 projects", "{list:?}");
    let found: Vec<(Option<&str>, String, u32)> = list
        .items
        .iter()
        .map(|i| {
            (
                i.project.as_deref(),
                i.path.file_name().unwrap().to_string_lossy().into_owned(),
                i.position.line,
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            (Some("app"), "main.rs".to_owned(), 1),
            (Some("core"), "lib.rs".to_owned(), 0),
        ]
    );
    assert!(
        list.partial
            .iter()
            .any(|p| p.starts_with("tools: not searched (its language server is not running")),
        "{:?}",
        list.partial
    );
    assert!(
        list.context
            .iter()
            .any(|c| c.starts_with("app: the selected configuration release is not applied")),
        "{:?}",
        list.context
    );
    // No server was started for the query.
    assert_eq!(spawned(&f.ide), before);

    // An edit while the answers are coming makes the whole query stale:
    // no late answer is merged and nothing is left searching.
    f.ide.find_references(lib).unwrap();
    type_text(&mut f.ide, lib, "x");
    let deadline = Instant::now() + Duration::from_millis(400);
    while Instant::now() < deadline {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    let after = f.ide.locations().unwrap();
    assert_eq!(after.searching, 0, "{after:?}");
    assert_eq!(after.items.len(), 2, "{after:?}");
}

/// P4-012: a hierarchy as a tree: the item at the caret, its first level at
/// once, deeper levels only when expanded, recursion marked, and the other
/// direction from the same item.
#[test]
fn hierarchy_trees_expand_level_by_level_from_the_server() {
    use ide_core::semantics::{Children, Hierarchy, TreeStatus};
    let source = "fn helper() {}\nfn main() {\n    helper();\n}\nfn other() {\n    helper();\n}\nfn rec() {\n    rec();\n}\n";
    let mut f = fixture(&["--semantic"], &[("src/main.rs", source)]);
    let main = open(&mut f, "src/main.rs");
    caret_after(&mut f.ide, main, "fn hel");
    f.ide
        .open_hierarchy(main, Hierarchy::IncomingCalls)
        .unwrap();
    assert_eq!(f.ide.hierarchy().unwrap().status, TreeStatus::Preparing);
    poll_until(&mut f.ide, "the first level", |ide, _| {
        ide.hierarchy().is_some_and(|t| {
            matches!(
                t.nodes.first().map(|n| &n.children),
                Some(Children::Ready(_))
            )
        })
    });
    let tree = f.ide.hierarchy().unwrap().clone();
    assert_eq!(tree.nodes[0].name, "helper");
    let names: Vec<&str> = tree
        .children(0)
        .iter()
        .map(|&i| tree.nodes[i].name.as_str())
        .collect();
    assert_eq!(names, ["main", "other"]);
    let main_node = tree.children(0)[0];
    assert_eq!(tree.nodes[main_node].call_sites.len(), 1);
    // Deeper levels wait for the person.
    assert_eq!(tree.nodes[main_node].children, Children::Unasked);
    f.ide.expand_hierarchy_node(main_node).unwrap();
    assert_eq!(
        f.ide.hierarchy().unwrap().nodes[main_node].children,
        Children::Loading
    );
    poll_until(&mut f.ide, "main's callers", |ide, _| {
        matches!(
            ide.hierarchy().unwrap().nodes[main_node].children,
            Children::Ready(_)
        )
    });
    assert!(f.ide.hierarchy().unwrap().children(main_node).is_empty());

    // Opening a node goes to its place.
    let events = f.ide.open_hierarchy_node(main_node);
    assert!(
        events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))),
        "{events:?}"
    );
    let d = f.ide.document(main).unwrap();
    assert_eq!(d.text.char_to_utf16(d.selection.head).line, 1);

    // A function calling itself is marked, not expanded forever.
    caret_after(&mut f.ide, main, "fn re");
    f.ide
        .open_hierarchy(main, Hierarchy::IncomingCalls)
        .unwrap();
    poll_until(&mut f.ide, "rec's callers", |ide, _| {
        ide.hierarchy().is_some_and(|t| t.nodes.len() > 1)
    });
    let tree = f.ide.hierarchy().unwrap();
    let child = tree.children(0)[0];
    assert!(tree.nodes[child].recursive);
    assert!(!tree.nodes[child].expandable());

    // The other direction, from the same item.
    caret_after(&mut f.ide, main, "fn ma");
    f.ide
        .open_hierarchy(main, Hierarchy::IncomingCalls)
        .unwrap();
    poll_until(&mut f.ide, "main prepared", |ide, _| {
        ide.hierarchy()
            .is_some_and(|t| t.status == TreeStatus::Ready && t.loading() == 0)
    });
    f.ide.reverse_hierarchy().unwrap();
    poll_until(&mut f.ide, "main's callees", |ide, _| {
        ide.hierarchy()
            .is_some_and(|t| t.loading() == 0 && t.nodes.len() > 1)
    });
    let tree = f.ide.hierarchy().unwrap();
    assert_eq!(tree.kind, Hierarchy::OutgoingCalls);
    assert_eq!(tree.nodes[tree.children(0)[0]].name, "helper");

    // Closing cancels and forgets.
    f.ide.close_hierarchy();
    assert!(f.ide.hierarchy().is_none());
    assert!(f.ide.reverse_hierarchy().is_err());
}

/// P4-013: semantic refactorings respect the project's explicitly
/// selected configuration. While a selection is set that the language
/// server does not apply, Rename and code actions are refused when asked
/// for, and a rename proposed before the selection is refused when it is
/// previewed or committed; formatting and navigation still work.
#[test]
fn semantic_refactorings_refuse_an_unapplied_selection() {
    let main_text = "fn helper() {}\nfn main() {\n    helper();\n}\n";
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let mut f = fixture(
        &["--semantic"],
        &[("Cargo.toml", manifest), ("src/main.rs", main_text)],
    );
    let main = open(&mut f, "src/main.rs");
    let app = f.ide.project_model().projects[0].id().to_owned();

    // A rename proposed with no selection.
    caret_after(&mut f.ide, main, "    help");
    f.ide.prepare_rename(main).unwrap();
    poll_until(&mut f.ide, "prepare rename", |ide, _| {
        ide.rename_target().is_some()
    });
    f.ide.rename("assist").unwrap();
    let events = poll_until(&mut f.ide, "rename proposal", |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Review(_)))
    });
    let proposal = events
        .into_iter()
        .find_map(|e| match e {
            IdeEvent::Review(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert_eq!(proposal.kind, ide_core::transaction::ChangeKind::Semantic);

    // The person selects a configuration the server does not apply.
    f.ide
        .set_project_setting(&app, "project.configuration", Some("release"))
        .unwrap();
    let refused = |c: &[ide_core::transaction::Conflict]| {
        c.iter()
            .all(|c| matches!(c, ide_core::transaction::Conflict::Context(note) if note.contains("configuration release")))
    };
    assert!(refused(&f.ide.preview_proposal(&proposal).unwrap_err()));
    assert!(refused(
        &f.ide.apply_proposal(&proposal, &|_, _| true).unwrap_err()
    ));
    assert_eq!(text(&f.ide, main), main_text, "nothing changed");
    let err = f.ide.prepare_rename(main).unwrap_err();
    assert!(
        err.contains("Cannot rename") && err.contains("release"),
        "{err}"
    );
    let err = f.ide.request_code_actions(main).unwrap_err();
    assert!(err.contains("Cannot offer code actions"), "{err}");
    // Navigation still answers, labelled.
    f.ide.find_references(main).unwrap();

    // Cleared again: the same proposal commits.
    f.ide
        .set_project_setting(&app, "project.configuration", None)
        .unwrap();
    f.ide.apply_proposal(&proposal, &|_, _| true).unwrap();
    assert!(text(&f.ide, main).contains("fn assist()"));
}

/// An unused-code finding in a file with conditional compilation is shown
/// as heuristic with the reason; in a plain file it stays confirmed
/// (P4-017).
#[test]
fn unused_code_findings_in_conditional_files_are_heuristic() {
    use ide_core::languages::inspections::Certainty;
    let mut f = fixture(
        &["--semantic"],
        &[
            (
                "src/gated.rs",
                "#[cfg(feature = \"x\")]\nfn a() {}\nfn b() { DIAG[rustc|dead_code] }\n",
            ),
            ("src/plain.rs", "fn b() { DIAG[rustc|dead_code] }\n"),
        ],
    );
    let gated = open(&mut f, "src/gated.rs");
    let plain = open(&mut f, "src/plain.rs");
    let problem = |ide: &Ide, id: DocumentId| {
        ide.problems()
            .into_iter()
            .find(|p| p.open == Some(id))
            .and_then(|p| {
                p.problems
                    .into_iter()
                    .find(|p| p.code.as_deref() == Some("dead_code"))
            })
    };
    poll_until(&mut f.ide, "both findings", |ide, _| {
        problem(ide, gated).is_some() && problem(ide, plain).is_some()
    });
    let g = problem(&f.ide, gated).unwrap();
    assert_eq!(g.certainty, Some(Certainty::Heuristic));
    assert!(
        g.caveat
            .is_some_and(|c| c.contains("conditional compilation")),
        "{g:?}"
    );
    let p = problem(&f.ide, plain).unwrap();
    assert_eq!(p.certainty, Some(Certainty::Confirmed));
    assert_eq!(p.caveat, None);
}

/// P4-023 user template sets: `templates/<set>.toml` files add templates
/// after the settings' own, a set with `enabled = false` is kept but not
/// used, and a set that does not parse is skipped with its error.
#[test]
fn template_sets_from_the_configuration_folder() {
    let settings = "[[template]]\nprefix = \"mine\"\nbody = \"m\"\n";
    let f = fixture_with_options(
        &[],
        &[("src/main.rs", "fn main() {}\ntst")],
        settings,
        |o| {
            let dir = o.config.template_sets();
            fs::create_dir_all(&dir).unwrap();
            fs::write(
            dir.join("rust.toml"),
            "description = \"Rust helpers\"\n[[template]]\nprefix = \"tst\"\nbody = \"#[test]\\nfn ${1:name}() {\\n\\t$0\\n}\"\nlanguages = [\"rust\"]\n",
        )
        .unwrap();
            fs::write(
                dir.join("off.toml"),
                "enabled = false\n[[template]]\nprefix = \"hidden\"\nbody = \"h\"\n",
            )
            .unwrap();
            fs::write(dir.join("broken.toml"), "[[template]\n").unwrap();
            fs::write(dir.join("notes.txt"), "not a set").unwrap();
        },
    );
    let mut f = f;
    let main = f.ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let prefixes: Vec<String> = f
        .ide
        .templates_for(main)
        .into_iter()
        .map(|t| t.prefix)
        .collect();
    assert_eq!(&prefixes[..2], ["mine", "tst"], "settings first, then sets");
    assert!(
        !prefixes.iter().any(|p| p == "hidden"),
        "a disabled set is not used"
    );
    let sets = f.ide.template_sets();
    let names: Vec<&str> = sets.sets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["broken", "off", "rust"], "name order, .toml only");
    assert!(sets.sets[0].error.is_some() && !sets.sets[0].enabled);
    assert!(!sets.sets[1].enabled && sets.sets[1].error.is_none());
    assert_eq!(sets.sets[2].description, "Rust helpers");
    // A set's template expands like any other.
    let end = f.ide.document(main).unwrap().text.len_chars();
    f.ide.expand_template(main, 1, end - 3..end).unwrap();
    assert!(
        text(&f.ide, main).ends_with("#[test]\nfn name() {\n    \n}"),
        "{}",
        text(&f.ide, main)
    );
}

/// P4-023 progressive completion (adaptive hybrid intelligence, fast
/// path): live templates are in the list at once, while the server is
/// still answering; the item the person selected stays selected when the
/// server's items arrive; a template is expanded like Tab expands it.
/// Without a server the templates alone are offered.
#[test]
fn templates_show_at_once_and_the_selection_survives_the_servers_answer() {
    let settings = "[[template]]\nprefix = \"hel_a\"\nbody = \"a($1)\"\ndescription = \"first\"\n\n[[template]]\nprefix = \"hel_b\"\nbody = \"b(${1:x})\"\n";
    let mut f = fixture_with_options(
        &["--semantic", "--delay", "textDocument/completion=300"],
        &[("src/main.rs", MAIN), ("notes.txt", "hel\n")],
        settings,
        |_| {},
    );
    let main = open(&mut f, "src/main.rs");
    caret_after(&mut f.ide, main, "    hel");
    f.ide
        .request_completion(main, CompletionTrigger::Invoked)
        .unwrap();
    let view = f.ide.completion().unwrap();
    assert!(view.loading, "the server has not answered");
    let labels: Vec<&str> = view.entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["hel_a", "hel_b"], "the templates at once");
    assert_eq!(view.entries[0].detail.as_deref(), Some("Template: first"));
    select(&mut f.ide, "hel_b");
    wait_completion(&mut f.ide, "helper");
    let view = f.ide.completion().unwrap();
    assert_eq!(
        view.entries[view.selected].label, "hel_b",
        "the selection is kept: {view:?}"
    );
    assert!(
        view.entries.iter().any(|e| e.label == "hel_a"),
        "templates stay"
    );
    f.ide.completion_accept().unwrap();
    assert!(
        text(&f.ide, main).contains("    b(x)\n"),
        "{}",
        text(&f.ide, main)
    );

    // No server for a text file: the templates alone.
    let notes = f.ide.open_file(&f.root.join("notes.txt")).unwrap();
    caret_after(&mut f.ide, notes, "hel");
    f.ide
        .request_completion(notes, CompletionTrigger::Invoked)
        .unwrap();
    let view = f.ide.completion().unwrap();
    assert!(!view.loading);
    assert_eq!(view.entries.len(), 2);
}

/// A search through a whole project can take half a minute the first time.
/// Asking again, an agent's question or an edit must not start it over.
#[test]
fn a_long_reference_search_is_kept_shown_and_can_be_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("received.jsonl");
    let mut f = fixture(
        &[
            "--semantic",
            "--delay",
            "textDocument/references=700",
            "--record",
            record.to_str().unwrap(),
        ],
        &[(
            "src/main.rs",
            "fn helper() {}\nfn main() {\n    helper();\n}\n",
        )],
    );
    let main = open(&mut f, "src/main.rs");
    let running = |f: &Fixture| -> Vec<_> {
        let page = f.ide.notifications_since(0);
        let found = page.changed.into_iter().filter(|n| !n.finished);
        found.filter(|n| n.title.contains("references")).collect()
    };
    let position = Utf16Position {
        line: 2,
        character: 5,
    };
    caret_after(&mut f.ide, main, "    help");
    f.ide.find_references(main).unwrap();
    let ticket = f
        .ide
        .pending_request(ide_languages::lsp::semantic::SemanticOp::References)
        .unwrap()
        .id;

    // Nothing is said while it is quick, and a way to stop it later on.
    f.ide.poll(Instant::now());
    assert_eq!(running(&f), []);
    f.ide.poll(Instant::now() + Duration::from_secs(11));
    let shown = running(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].progress.as_ref().unwrap().cancellable);

    f.ide.find_references(main).unwrap();
    let refused = f.ide.request_tool_locations(main, position, true, 1);
    assert!(refused.unwrap_err().contains("running for the person"));
    f.ide.edit(main, EditCommand::Type("e".into()));
    let still = f
        .ide
        .pending_request(ide_languages::lsp::semantic::SemanticOp::References)
        .unwrap()
        .id;
    assert_eq!(still, ticket);
    poll_until(&mut f.ide, "references", |ide, _| ide.locations().is_some());
    let list = f.ide.locations().unwrap();
    assert!(
        list.partial.iter().any(|p| p.contains("edited")),
        "{list:?}"
    );
    assert_eq!(running(&f), []);
    let sent = std::fs::read_to_string(&record).unwrap();
    assert_eq!(sent.matches("textDocument/references").count(), 1);
    assert_eq!(sent.matches("$/cancelRequest").count(), 0, "{sent}");

    // Another place is another search, and the person can stop it.
    f.ide.close_locations();
    caret_after(&mut f.ide, main, "fn mai");
    f.ide.find_references(main).unwrap();
    f.ide.poll(Instant::now() + Duration::from_secs(11));
    let id = running(&f)[0].id;
    f.ide.cancel_notification(id).unwrap();
    f.ide.poll(Instant::now());
    assert!(
        f.ide
            .pending_request(ide_languages::lsp::semantic::SemanticOp::References)
            .is_none()
    );
    assert_eq!(running(&f), []);
}
