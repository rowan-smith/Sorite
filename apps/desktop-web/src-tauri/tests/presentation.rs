//! PF-010 through the host: the page reads the core's view list, a
//! synthetic second registrant's declarative tree arrives through
//! `view_data_request` (at once, or announced with `viewDataChanged` when
//! it answers later), an extension's view is asked for with the
//! extension's grants only, and removing a view tells the page and marks
//! the data of views still shown as stale.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ide_core::access::{AccessClass, Sensitivity};
use ide_core::ai::tools::{
    ExecutionPlan, ToolError, ToolInput, ToolLimits, ToolOutput, ToolStart, validate,
};
use ide_core::ai_tools::ToolSession;
use ide_core::capabilities::{Capability, CapabilityHandler, CostHints, NativeCapability, budget};
use ide_core::contracts::{CapabilityDescriptor, ContractId, ExtensionId, Origin};
use ide_core::presentation::{Dock, Presentation, ViewContent, ViewDescriptor, ViewModelKind};
use serde_json::json;
use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::presentation::{WireDock, WireViewData, WireViewKind};
use sorite_web::protocol::{BridgeError, Event};

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

impl Session {
    fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<T, BridgeError> + Send + 'static,
    ) -> Result<T, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }

    fn event(&self, what: &str, f: impl Fn(&Event) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}");
            if let Ok(e) = self
                .events
                .recv_timeout(left.min(Duration::from_millis(100)))
            {
                if f(&e) {
                    return;
                }
            } else {
                // Let the owner run a turn.
                let _ = self.call(|_| Ok(()));
            }
        }
    }
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    Session {
        _dir: dir,
        owner,
        g,
        events,
    }
}

fn acme() -> Origin {
    Origin::Extension {
        id: ExtensionId::parse("acme.views").unwrap(),
    }
}

fn tree() -> ToolOutput {
    ToolOutput {
        content: json!({"rows": [{"id": "a", "label": "<b>First</b>",
            "children": [{"id": "a1", "label": "Child"}]}], "next": "2"})
        .to_string(),
        items: 1,
        ..ToolOutput::default()
    }
}

fn start_now(
    _: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    Ok(ToolStart::Done(tree()))
}

static RELEASE: AtomicBool = AtomicBool::new(false);

fn start_later(
    s: &mut ToolSession<'_>,
    call: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    s.pend(call, |_, _| {
        RELEASE.load(Ordering::SeqCst).then(|| Ok(tree()))
    });
    Ok(ToolStart::Pending)
}

fn query(id: &str, start: ide_core::capabilities::StartFn) -> Capability {
    Capability {
        descriptor: CapabilityDescriptor {
            id: id.into(),
            version: 1,
            contract: ContractId::parse("sorite.capability.query").unwrap(),
            description: "A synthetic tree.".into(),
            output: "a tree page.".into(),
            input_schema: json!({"type": "object", "properties": {"page": {"type": "string"}}, "additionalProperties": false}),
            class: AccessClass::Query(Sensitivity::Structure),
            cost: CostHints {
                may_block: false,
                expected_bytes: 256,
            },
            limits: budget(64 * 1024, 64 * 1024, 10, Duration::from_secs(5)),
            origin: acme(),
            tool: false,
            context: None,
        },
        handler: CapabilityHandler::Native(NativeCapability::Query {
            owner: "tests",
            validate: validate::page,
            start,
        }),
    }
}

fn view(id: &str, source: &str, origin: Origin) -> Presentation {
    Presentation::View(ViewDescriptor {
        id: id.into(),
        title: "Acme items".into(),
        icon: Some("list-tree".into()),
        default_dock: Dock::Bottom,
        when: Vec::new(),
        content: ViewContent::Declarative {
            model: ViewModelKind::Tree,
            source: source.into(),
        },
        refresh_on: vec!["vcs".into()],
        badge: None,
        origin,
    })
}

#[test]
fn the_page_reads_the_core_list() {
    let s = session();
    let p = s.call(|o| Ok(o.presentation())).unwrap();
    let ids: Vec<&str> = p.views.iter().map(|v| v.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "explorer",
            "search",
            "debug",
            "history",
            // Offered only where the frontend reports the `tests`
            // capability; this page never does (Phase 3 026).
            "tests",
            "outline",
            "toolchains",
            "ai",
            "preview",
            "dependencies",
            // The resource monitor (Phase 3 030) is drawn natively only;
            // this page has no case for it and its layouts never place it.
            "resources",
            // The HTTP client and documentation viewer (Phase 3 034):
            // native only.
            "http",
            "documentation",
            // Pull and merge requests (Phase 3 037): native only.
            "changerequests",
            "problems",
            "locations",
            "tasks",
            "terminal",
            "output",
            // Profiles (Phase 3 031): native only, like the resource monitor.
            "profiler",
            // TODO Explorer (P4E-035): drawn natively only, like the
            // resource monitor.
            "sorite.todo-highlights.explorer",
            // Regex Playground (P4E-009): the same.
            "sorite.regex.playground"
        ]
    );
    assert!(p.views.iter().all(|v| v.kind == WireViewKind::BuiltIn));
    assert_eq!(p.views[0].dock, WireDock::Left);
    assert!(p.views[0].requires_workspace);
    assert_eq!(p.views[3].capabilities, ["localHistory"]);
    assert_eq!(p.status.first().unwrap().id, "sorite.status.trust");
    assert_eq!(p.activities.len(), 3);
}

#[test]
fn a_contributed_tree_arrives_at_once_or_later_and_its_removal_is_announced() {
    let s = session();
    s.call(|o| {
        o.ide
            .register_capability(query("acme.now", start_now))
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        o.ide
            .register_capability(query("acme.later", start_later))
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        o.ide
            .register_presentation(view("test.now", "acme.now", Origin::BuiltIn))
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        o.ide
            .register_presentation(view("test.later", "acme.later", Origin::BuiltIn))
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        o.ide
            .register_presentation(view("acme.views/items", "acme.now", acme()))
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        Ok(())
    })
    .unwrap();
    s.event("presentationChanged", |e| *e == Event::PresentationChanged);
    let p = s.call(|o| Ok(o.presentation())).unwrap();
    let contributed = p.views.iter().find(|v| v.id == "test.now").unwrap();
    assert_eq!(contributed.kind, WireViewKind::Tree);
    assert_eq!(contributed.attribution, "built-in");

    // An extension's view is asked for as the extension, which holds no
    // grants yet: refused, although the person could run the query.
    let refused = s
        .call(|o| o.view_data_request("acme.views/items", None))
        .unwrap_err();
    assert!(
        format!("{refused:?}").contains("holds no grant"),
        "{refused:?}"
    );

    // Nothing asked yet.
    assert_eq!(
        s.call(|o| Ok(o.view_data("test.now"))).unwrap(),
        WireViewData::Idle
    );

    let now = s.call(|o| o.view_data_request("test.now", None)).unwrap();
    let WireViewData::Ready { page } = now else {
        panic!("{now:?}")
    };
    assert_eq!(page.rows[0].label, "<b>First</b>", "text, not markup");
    assert_eq!(page.rows[0].children[0].label, "Child");
    assert_eq!(page.next.as_deref(), Some("2"));
    assert_eq!(page.attribution, "built-in");

    let later = s.call(|o| o.view_data_request("test.later", None)).unwrap();
    assert_eq!(later, WireViewData::Pending);
    assert_eq!(
        s.call(|o| Ok(o.view_data("test.later"))).unwrap(),
        WireViewData::Pending
    );
    RELEASE.store(true, Ordering::SeqCst);
    s.event("the late answer", |e| {
        *e == Event::ViewDataChanged {
            view: "test.later".into(),
            stale: false,
        }
    });
    assert!(matches!(
        s.call(|o| Ok(o.view_data("test.later"))).unwrap(),
        WireViewData::Ready { .. }
    ));

    // Removal: the list changes and views still shown pull their data
    // again.
    s.call(|o| {
        o.ide
            .unregister_presentation("acme.views/items", &acme())
            .map_err(|e| BridgeError::Refused(e.to_string()))
    })
    .unwrap();
    s.event("presentationChanged", |e| *e == Event::PresentationChanged);
    s.event("stale data", |e| {
        *e == Event::ViewDataChanged {
            view: "test.later".into(),
            stale: true,
        }
    });
    let p = s.call(|o| Ok(o.presentation())).unwrap();
    assert!(p.views.iter().all(|v| v.id != "acme.views/items"));
    assert!(
        s.call(|o| o.view_data_request("acme.views/items", None))
            .is_err()
    );
}
