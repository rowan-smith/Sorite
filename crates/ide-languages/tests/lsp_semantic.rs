//! Semantic requests against the deterministic fake server: capability
//! negotiation, decoding of every request kind, Unicode positions,
//! cancellation of superseded queries and malformed answers.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_languages::lsp::lsp_types::{
    CodeActionOrCommand, CompletionTextEdit, Documentation, HoverContents, Position,
    PrepareRenameResponse, Range, Uri,
};
use ide_languages::lsp::semantic::{
    CompletionTrigger, SemanticOp, SemanticRequest, SemanticResponse,
};
use ide_languages::lsp::{
    LanguageServiceManager, ManagerEvent, ResourcePolicy, ServerConfig, ServiceError, ServiceKey,
    path_to_uri,
};
use ide_text::Document;

fn fake_server(args: &[&str]) -> ServerConfig {
    ServerConfig {
        id: "fake".into(),
        command: PathBuf::from(env!("CARGO_BIN_EXE_ide-fake-lsp")),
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
        readiness: ide_languages::lsp::ServerReadiness::Running,
    }
}

struct Service {
    manager: LanguageServiceManager,
    key: ServiceKey,
    uri: Uri,
    doc: Document,
    _dir: tempfile::TempDir,
}

fn start(args: &[&str], text: &str) -> Service {
    let dir = tempfile::tempdir().unwrap();
    let key = ServiceKey {
        root: dir.path().to_path_buf(),
        server_id: "fake".into(),
        target: ide_languages::lsp::ExecutionTarget::Local,
    };
    let uri = path_to_uri(&dir.path().join("a.rs")).unwrap();
    let doc = Document::from_text(text);
    let mut manager = LanguageServiceManager::new(ResourcePolicy::default(), || {});
    manager
        .open_document(&key, &fake_server(args), uri.clone(), "rust", 0, || {
            doc.text()
        })
        .unwrap();
    let mut service = Service {
        manager,
        key,
        uri,
        doc,
        _dir: dir,
    };
    service.wait(|e| matches!(e, ManagerEvent::Ready { .. }).then_some(()));
    service
}

impl Service {
    fn wait<T>(&mut self, mut done: impl FnMut(&ManagerEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            for event in self.manager.poll(Instant::now()) {
                if let ManagerEvent::Ready { key } = &event {
                    for uri in self.manager.documents_awaiting_open(key) {
                        self.manager
                            .send_open(key, &uri, 0, self.doc.text())
                            .unwrap();
                    }
                }
                if let Some(value) = done(&event) {
                    return value;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("timed out");
    }

    fn ask(&mut self, request: SemanticRequest, tag: u64) -> Result<SemanticResponse, String> {
        let op = request.op();
        self.manager
            .request(&self.key, &self.uri, &request, tag)
            .unwrap();
        self.wait(|e| match e {
            ManagerEvent::Semantic {
                tag: t,
                op: o,
                result,
                ..
            } if *t == tag => {
                assert_eq!(*o, op);
                Some(result.clone())
            }
            _ => None,
        })
    }

    /// LSP position of the `nth` char offset of `needle` + `delta` chars.
    fn at(&self, needle: &str, delta: usize) -> Position {
        let byte = self.doc.text().find(needle).expect("needle");
        let p = self.doc.char_to_utf16(self.doc.byte_to_char(byte) + delta);
        Position::new(p.line, p.character)
    }
}

fn shutdown(mut s: Service) {
    s.manager.shutdown_all(Duration::from_secs(2));
}

const TEXT: &str = "fn helper(a: i32, b: &str) {}\nfn heap() {}\nlet 😀é = 1; hel\nhelper(1, x);\nlet bad = ERROR;   \n";

#[test]
fn unadvertised_requests_are_refused_without_sending() {
    let mut s = start(&[], TEXT);
    for op in [
        SemanticOp::Completion,
        SemanticOp::Hover,
        SemanticOp::References,
        SemanticOp::Rename,
        SemanticOp::CodeActions,
        SemanticOp::Formatting,
    ] {
        assert!(!s.manager.supports(&s.key, op), "{op:?}");
    }
    let err = s
        .manager
        .request(
            &s.key,
            &s.uri,
            &SemanticRequest::Hover {
                position: Position::new(0, 4),
            },
            1,
        )
        .unwrap_err();
    assert!(matches!(err, ServiceError::Unsupported("hover")), "{err}");
    assert!(s.manager.supports(&s.key, SemanticOp::Definition));
    shutdown(s);
}

#[test]
fn completion_uses_utf16_ranges_and_resolve_adds_edits() {
    let mut s = start(&["--semantic"], TEXT);
    let triggers = s.manager.trigger_characters(&s.key);
    assert_eq!(triggers.completion, vec!["."]);
    assert_eq!(triggers.signature, vec!["(", ","]);
    // Caret after "hel" on the line with an emoji (2 UTF-16 units).
    let position = s.at(" hel\n", 4);
    assert_eq!(position, Position::new(2, 16));
    let response = s
        .ask(
            SemanticRequest::Completion {
                position,
                trigger: CompletionTrigger::Invoked,
            },
            1,
        )
        .unwrap();
    let SemanticResponse::Completion {
        items,
        is_incomplete,
    } = response
    else {
        panic!("{response:?}");
    };
    assert!(!is_incomplete);
    let helper = items.iter().find(|i| i.label == "helper").expect("helper");
    match &helper.text_edit {
        Some(CompletionTextEdit::Edit(edit)) => {
            assert_eq!(
                edit.range,
                Range::new(Position::new(2, 13), Position::new(2, 16))
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(
        !items.iter().any(|i| i.label == "heap"),
        "filtered by the prefix"
    );
    assert!(
        items
            .iter()
            .all(|i| i.label.to_lowercase().starts_with("hel"))
    );

    // Resolve fills documentation; the import edit comes only from resolve.
    let position = s.at("hel\n", 0);
    let SemanticResponse::Completion { items, .. } = s
        .ask(
            SemanticRequest::Completion {
                position,
                trigger: CompletionTrigger::Invoked,
            },
            2,
        )
        .unwrap()
    else {
        panic!()
    };
    let map = items.into_iter().find(|i| i.label == "HashMap").unwrap();
    assert!(map.additional_text_edits.is_none());
    let SemanticResponse::CompletionItem(resolved) = s
        .ask(SemanticRequest::CompletionResolve(Box::new(map)), 3)
        .unwrap()
    else {
        panic!()
    };
    assert!(matches!(
        resolved.documentation,
        Some(Documentation::MarkupContent(_))
    ));
    assert_eq!(
        resolved.additional_text_edits.as_ref().map(Vec::len),
        Some(1)
    );
    shutdown(s);
}

#[test]
fn hover_signature_references_format_rename_and_actions_decode() {
    let mut s = start(&["--semantic"], TEXT);
    // Hover on the call.
    let call = s.at("helper(1", 2);
    let SemanticResponse::Hover(Some(hover)) =
        s.ask(SemanticRequest::Hover { position: call }, 1).unwrap()
    else {
        panic!()
    };
    let HoverContents::Markup(markup) = hover.contents else {
        panic!()
    };
    assert!(markup.value.contains("fn helper(a: i32, b: &str)"));

    // Signature help after the comma: second parameter active.
    let after_comma = s.at("helper(1, ", 10);
    let SemanticResponse::SignatureHelp(Some(help)) = s
        .ask(
            SemanticRequest::SignatureHelp {
                position: after_comma,
                trigger_character: Some(",".into()),
                is_retrigger: false,
            },
            2,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(help.active_parameter, Some(1));
    assert_eq!(help.signatures[0].label, "fn helper(a: i32, b: &str)");

    // References: declaration and call.
    let SemanticResponse::Locations(refs) = s
        .ask(
            SemanticRequest::References {
                position: call,
                include_declaration: true,
            },
            3,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(refs.len(), 2);

    // Formatting removes the trailing spaces.
    let SemanticResponse::TextEdits(edits) = s
        .ask(
            SemanticRequest::Formatting {
                tab_size: 4,
                insert_spaces: true,
            },
            4,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].range.start, Position::new(4, 16));

    // Prepare rename and rename (versioned document changes).
    let SemanticResponse::PrepareRename(Some(PrepareRenameResponse::RangeWithPlaceholder {
        placeholder,
        ..
    })) = s
        .ask(SemanticRequest::PrepareRename { position: call }, 5)
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(placeholder, "helper");
    let SemanticResponse::WorkspaceEdit(Some(edit)) = s
        .ask(
            SemanticRequest::Rename {
                position: call,
                new_name: "assist".into(),
            },
            6,
        )
        .unwrap()
    else {
        panic!()
    };
    assert!(edit.document_changes.is_some());

    // Code actions on the diagnostic, then resolve the one without an edit.
    let range = Range::new(s.at("ERROR", 0), s.at("ERROR", 5));
    let diagnostic = ide_languages::lsp::lsp_types::Diagnostic {
        range,
        message: "fake error".into(),
        ..Default::default()
    };
    let SemanticResponse::CodeActions(actions) = s
        .ask(
            SemanticRequest::CodeActions {
                range,
                diagnostics: vec![diagnostic],
                only: None,
            },
            7,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(actions.len(), 4);
    assert!(matches!(&actions[2], CodeActionOrCommand::Command(_)));
    let CodeActionOrCommand::CodeAction(unresolved) = actions[1].clone() else {
        panic!()
    };
    assert!(unresolved.edit.is_none());
    let SemanticResponse::CodeAction(resolved) = s
        .ask(SemanticRequest::CodeActionResolve(Box::new(unresolved)), 8)
        .unwrap()
    else {
        panic!()
    };
    assert!(resolved.edit.is_some());
    shutdown(s);
}

#[test]
fn a_superseded_query_completes_once_as_cancelled_and_its_answer_is_dropped() {
    let mut s = start(&["--semantic", "--delay", "textDocument/hover=300"], TEXT);
    let position = s.at("helper(1", 2);
    s.manager
        .request(&s.key, &s.uri, &SemanticRequest::Hover { position }, 1)
        .unwrap();
    // The user moved on: cancel (twice) and ask something else.
    s.manager.cancel(&s.key, 1);
    s.manager.cancel(&s.key, 1);
    s.manager
        .request(
            &s.key,
            &s.uri,
            &SemanticRequest::References {
                position,
                include_declaration: false,
            },
            2,
        )
        .unwrap();
    // Collect until well after the delayed answer was written.
    let mut all = Vec::new();
    let end = Instant::now() + Duration::from_millis(800);
    while Instant::now() < end {
        all.extend(s.manager.poll(Instant::now()));
        std::thread::sleep(Duration::from_millis(5));
    }
    let results = |tag: u64| -> Vec<Result<SemanticResponse, String>> {
        all.iter()
            .filter_map(|e| match e {
                ManagerEvent::Semantic { tag: t, result, .. } if *t == tag => Some(result.clone()),
                _ => None,
            })
            .collect()
    };
    let first = results(1);
    assert_eq!(first.len(), 1, "exactly one completion: {first:?}");
    assert_eq!(first[0].as_ref().unwrap_err(), "cancelled");
    let second = results(2);
    assert!(
        matches!(second.as_slice(), [Ok(SemanticResponse::Locations(_))]),
        "{second:?}"
    );
    shutdown(s);
}

#[test]
fn malformed_and_out_of_range_answers_are_reported_not_guessed() {
    let mut s = start(&["--semantic"], &format!("{TEXT}MALFORMED_EDIT\n"));
    // The decoder accepts a well-formed edit with a bad range: the range is
    // checked against the document by the core (see ide-core tests).
    let position = s.at("hel\n", 3);
    let SemanticResponse::Completion { items, .. } = s
        .ask(
            SemanticRequest::Completion {
                position,
                trigger: CompletionTrigger::Character(".".into()),
            },
            1,
        )
        .unwrap()
    else {
        panic!()
    };
    assert!(items.iter().any(|i| i.label == "malformed"));
    // A wrongly typed answer is an error naming the method.
    let err = ide_languages::lsp::semantic::decode(
        SemanticOp::Rename,
        serde_json::json!({ "changes": 3 }),
    )
    .unwrap_err();
    assert!(err.contains("textDocument/rename"), "{err}");
    shutdown(s);
}
