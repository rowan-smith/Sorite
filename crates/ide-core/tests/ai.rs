//! The editor core as AI host: real `Ide` state behind the `AiHost`
//! boundary, driven through `AiService` with an in-memory provider (the
//! HTTP transport has its own tests in `ide-ai`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::ai::host::{AiHost, ContextRequest, HostError};
use ide_core::ai::registry::{
    AiConfig, AiProviderId, AiRegistry, ClientFactory, ModelConfig, ModelId, ModelLimits,
    ProviderConfig, ProviderKind, Purpose, Route,
};
use ide_core::ai::service::{AiJobId, AiService, SchedulerLimits};
use ide_core::ai::{
    AiAction, AiError, AiEvent, AiProvider, CancelToken, ChatMessage, Endpoint, ProviderDescription,
};
use ide_core::config::ConfigPaths;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    other: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {\n    helper();\n}\n").unwrap();
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let config = dir.path().join("config");
    Fixture {
        root,
        other,
        config,
        _dir: dir,
    }
}

fn ide(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide
}

/// A provider that streams one chunk and then holds the request open until
/// it is cancelled, recording that the cancellation reached it.
struct Holding {
    started: Arc<AtomicUsize>,
    saw_cancel: Arc<AtomicBool>,
}

impl AiProvider for Holding {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "holding".into(),
            endpoint: "memory".into(),
            model: "m".into(),
        }
    }
    fn stream(
        &self,
        messages: &[ChatMessage],
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        self.started.fetch_add(1, Ordering::SeqCst);
        assert!(
            messages.iter().any(|m| m.content.contains("helper();")),
            "the shared selection reaches the provider"
        );
        on_chunk("Working");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !cancel.is_cancelled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        if cancel.is_cancelled() {
            self.saw_cancel.store(true, Ordering::SeqCst);
            return Err(AiError::Cancelled);
        }
        Ok(())
    }
}

struct Setup {
    service: AiService,
    started: Arc<AtomicUsize>,
    saw_cancel: Arc<AtomicBool>,
}

fn setup() -> Setup {
    let provider = AiProviderId::new("local").unwrap();
    let config = AiConfig {
        enabled: true,
        providers: vec![ProviderConfig {
            id: provider.clone(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: Endpoint::parse("http://127.0.0.1:9/v1").unwrap(),
            secret: None,
            api_version: None,
            models: vec![ModelConfig {
                id: ModelId::new("m").unwrap(),
                limits: ModelLimits::default(),
                capabilities: ide_core::ai::ModelCapabilities::default(),
                pricing: None,
            }],
        }],
        routes: BTreeMap::from([(
            Purpose::Chat,
            Route {
                provider,
                model: ModelId::new("m").unwrap(),
            },
        )]),
    };
    let started = Arc::new(AtomicUsize::new(0));
    let saw_cancel = Arc::new(AtomicBool::new(false));
    let (s, c) = (Arc::clone(&started), Arc::clone(&saw_cancel));
    let factory: ClientFactory = Arc::new(move |_, _, _| {
        Ok(Arc::new(Holding {
            started: Arc::clone(&s),
            saw_cancel: Arc::clone(&c),
        }) as Arc<dyn AiProvider>)
    });
    let registry = AiRegistry::new(config, factory, Arc::new(|_| None)).unwrap();
    Setup {
        service: AiService::new(registry, SchedulerLimits::default(), Arc::new(|| {})),
        started,
        saw_cancel,
    }
}

fn wait(mut done: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Start an explain-selection job on the whole of `src/main.rs`.
fn start_job(ide: &mut Ide, f: &Fixture, s: &mut Setup) -> AiJobId {
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    ide.select_all(doc);
    let prepared = s
        .service
        .prepare(
            ide,
            Purpose::Chat,
            AiAction::ExplainSelection,
            &ContextRequest::Selection {
                document: doc.as_u64(),
            },
        )
        .unwrap();
    let job = s.service.send(ide, prepared, Instant::now()).unwrap();
    wait(
        || s.started.load(Ordering::SeqCst) == 1,
        "the provider call",
    );
    job
}

/// Poll until `job` reports a terminal event and return it.
fn terminal(s: &mut Setup, ide: &Ide, job: AiJobId) -> AiEvent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        for (id, event) in s.service.poll(ide, Instant::now()) {
            if id == job && event.is_terminal() {
                return event;
            }
        }
        assert!(Instant::now() < deadline, "no terminal event");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn host_answers_from_core_state_and_respects_sharing() {
    let f = fixture();
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();

    let scope = ide.ai_scope().expect("a workspace is open");
    assert_eq!(scope.epoch, ide.permission_epoch());
    assert!(ide.sharing_allowed().is_ok());

    let request = ContextRequest::Selection {
        document: doc.as_u64(),
    };
    assert!(
        matches!(ide.ai_context(&request), Err(HostError::Unavailable(_))),
        "nothing is selected yet"
    );
    ide.set_selection(
        doc,
        Selection {
            anchor: 16,
            head: 24,
        },
    );
    let item = ide.ai_context(&request).unwrap();
    assert_eq!(item.text, "helper()");
    assert_eq!(item.file_name.as_deref(), Some("main.rs"));
    assert_eq!(item.language, "Rust");

    // A closed or unknown document is not readable through the host.
    assert!(matches!(
        ide.ai_context(&ContextRequest::Selection { document: u64::MAX }),
        Err(HostError::Unavailable(_))
    ));

    // Denying sharing changes the epoch and closes the boundary.
    ide.set_workspace_sharing(false).unwrap();
    assert_ne!(ide.ai_scope().unwrap().epoch, scope.epoch);
    assert!(matches!(ide.sharing_allowed(), Err(HostError::Denied(_))));
    assert!(matches!(
        ide.ai_context(&request),
        Err(HostError::Denied(_))
    ));
}

#[test]
fn without_a_workspace_nothing_is_shared() {
    let f = fixture();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    assert!(ide.ai_scope().is_none());
    assert_eq!(ide.sharing_allowed(), Err(HostError::NoWorkspace));
    let s = setup();
    let err = s
        .service
        .prepare(
            &ide,
            Purpose::Chat,
            AiAction::ExplainSelection,
            &ContextRequest::Selection { document: 0 },
        )
        .unwrap_err();
    assert!(matches!(err, AiError::Denied(_)), "{err:?}");
}

#[test]
fn revoking_sharing_cancels_a_running_request() {
    let f = fixture();
    let mut ide = ide(&f);
    let mut s = setup();
    let job = start_job(&mut ide, &f, &mut s);
    assert_eq!(s.service.active_jobs(), 1);

    ide.set_workspace_sharing(false).unwrap();
    assert_eq!(terminal(&mut s, &ide, job), AiEvent::Cancelled);
    assert_eq!(s.service.active_jobs(), 0);
    wait(
        || s.saw_cancel.load(Ordering::SeqCst),
        "the provider to observe cancellation",
    );
    let outcome = s.service.audit().last().unwrap().outcome.clone();
    assert!(outcome.contains("permission"), "{outcome}");
}

#[test]
fn changing_workspace_cancels_running_and_invalidates_prepared_requests() {
    let f = fixture();
    let mut ide = ide(&f);
    let mut s = setup();
    let job = start_job(&mut ide, &f, &mut s);

    // A second request was previewed but not yet sent.
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let prepared = s
        .service
        .prepare(
            &ide,
            Purpose::Chat,
            AiAction::ExplainSelection,
            &ContextRequest::Selection {
                document: doc.as_u64(),
            },
        )
        .unwrap();

    ide.close_document(doc, true).unwrap();
    ide.open_workspace(&f.other).unwrap();
    assert_eq!(terminal(&mut s, &ide, job), AiEvent::Cancelled);
    wait(
        || s.saw_cancel.load(Ordering::SeqCst),
        "the provider to observe cancellation",
    );

    let err = s.service.send(&ide, prepared, Instant::now()).unwrap_err();
    assert!(matches!(err, AiError::Stale(_)), "{err:?}");
    assert_eq!(s.started.load(Ordering::SeqCst), 1, "nothing else was sent");
}

#[test]
fn turning_ai_off_cancels_and_blocks_new_requests() {
    let f = fixture();
    let mut ide = ide(&f);
    let mut s = setup();
    let job = start_job(&mut ide, &f, &mut s);

    s.service.set_enabled(false);
    assert_eq!(terminal(&mut s, &ide, job), AiEvent::Cancelled);
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let err = s
        .service
        .prepare(
            &ide,
            Purpose::Chat,
            AiAction::ExplainSelection,
            &ContextRequest::Selection {
                document: doc.as_u64(),
            },
        )
        .unwrap_err();
    assert_eq!(err, AiError::Disabled);
}

#[test]
fn editing_continues_while_a_request_is_running() {
    let f = fixture();
    let mut ide = ide(&f);
    let mut s = setup();
    let job = start_job(&mut ide, &f, &mut s);
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let before = ide.document(doc).unwrap().revision();

    // The provider is holding its request open on its own thread; the
    // core keeps accepting edits and the service keeps polling.
    ide.set_selection(doc, Selection::caret(0));
    for ch in "// note\n".chars() {
        ide.edit(doc, EditCommand::Type(ch.to_string()));
        let _ = s.service.poll(&ide, Instant::now());
    }
    assert_eq!(s.service.active_jobs(), 1, "the request is still running");
    assert!(ide.document(doc).unwrap().revision() > before);
    assert!(
        ide.document(doc)
            .unwrap()
            .text
            .text()
            .starts_with("// note\nfn main()")
    );

    s.service.cancel(job);
    assert_eq!(terminal(&mut s, &ide, job), AiEvent::Cancelled);
}

#[test]
fn attached_files_stay_inside_the_workspace_and_secret_files_are_refused() {
    let f = fixture();
    fs::write(f.root.join("src/lib.rs"), "pub fn lib() {}\n").unwrap();
    fs::write(f.root.join(".env"), "API_KEY=abcdefghijklmnop\n").unwrap();
    fs::create_dir_all(f.root.join("target/debug")).unwrap();
    fs::write(f.root.join("target/debug/out.txt"), "build output").unwrap();
    fs::write(f.other.join("private.rs"), "outside").unwrap();
    fs::write(f.root.join("big.txt"), "x".repeat(300 * 1024)).unwrap();
    let ide = ide(&f);
    let file = |path: PathBuf| ContextRequest::File { path };

    let item = ide.ai_context(&file(f.root.join("src/lib.rs"))).unwrap();
    assert_eq!(item.text, "pub fn lib() {}\n");
    assert!(item.path.unwrap().starts_with(&f.root));
    assert_eq!(item.language, "rust");

    let refused = |path: PathBuf| match ide.ai_context(&file(path)) {
        Err(HostError::Unavailable(reason)) => reason,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(refused(f.root.join(".env")).contains("secrets"));
    assert!(refused(f.root.join("target/debug/out.txt")).contains("build"));
    assert!(refused(f.other.join("private.rs")).contains("outside"));
    assert!(refused(f.root.join("src/../../other/private.rs")).contains("outside"));
    assert!(refused(f.root.join("big.txt")).contains("larger than"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(f.other.join("private.rs"), f.root.join("src/link.rs")).unwrap();
        assert!(refused(f.root.join("src/link.rs")).contains("link that leads outside"));
        // A link to a secret file is refused by the name it resolves to.
        std::os::unix::fs::symlink(f.root.join(".env"), f.root.join("src/config.txt")).unwrap();
        assert!(refused(f.root.join("src/config.txt")).contains("secrets"));
    }
}

#[test]
fn symbols_windows_and_other_sources_come_from_core_state() {
    let f = fixture();
    let mut ide = ide(&f);
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();

    let symbol = ide
        .ai_context(&ContextRequest::SymbolAt {
            document: doc.as_u64(),
            line: 2,
        })
        .unwrap();
    assert_eq!(symbol.lines, Some((1, 3)));
    assert_eq!(symbol.text, "fn main() {\n    helper();\n}\n");

    let window = ide
        .ai_context(&ContextRequest::Document {
            document: doc.as_u64(),
            around_line: Some(2),
        })
        .unwrap();
    assert_eq!(window.lines, Some((1, 4)));

    for (request, why) in [
        (
            ContextRequest::Diagnostics { document: None },
            "no problems",
        ),
        (ContextRequest::SearchResults, "Find in Files"),
        (ContextRequest::DebugSnapshot, "not paused"),
        (ContextRequest::GitChanges, "version-control"),
    ] {
        assert!(
            matches!(ide.ai_context(&request), Err(HostError::Unavailable(m)) if m.contains(why)),
            "{request:?}"
        );
    }

    // Find in Files results are shared as workspace-relative lines.
    ide.search_workspace(
        &ide_core::search::SearchQuery::literal("helper"),
        ide_core::search::SearchLimits::default(),
    )
    .unwrap();
    wait(
        || {
            ide.poll(Instant::now());
            matches!(ide.search_state(), ide_core::search::SearchState::Done(_))
        },
        "the search",
    );
    let results = ide.ai_context(&ContextRequest::SearchResults).unwrap();
    assert_eq!(results.text, "src/main.rs:2: helper();\n");
}

#[test]
fn an_edit_after_the_preview_stops_the_send() {
    let f = fixture();
    let mut ide = ide(&f);
    let mut s = setup();
    let doc = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    ide.select_all(doc);
    let prepared = s
        .service
        .prepare(
            &ide,
            Purpose::Chat,
            AiAction::ExplainSelection,
            &ContextRequest::Selection {
                document: doc.as_u64(),
            },
        )
        .unwrap();
    assert!(prepared.preview().contains("helper();"));
    ide.edit(doc, EditCommand::Type("x".into()));
    ide.select_all(doc);
    let err = s.service.send(&ide, prepared, Instant::now()).unwrap_err();
    assert!(matches!(err, AiError::Stale(_)), "{err:?}");
    assert_eq!(s.started.load(Ordering::SeqCst), 0, "nothing was sent");
}
