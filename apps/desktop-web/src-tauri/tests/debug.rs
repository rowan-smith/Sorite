//! The debugger over the bridge, without an adapter: what can be debugged,
//! trust before starting, and refusals of unknown or malformed requests.
//! Real sessions (breakpoints, stepping, variables, watches, predictions)
//! run in `acceptance.rs` with lldb-dap, debugpy and netcoredbg.

use std::fs;
use std::time::{Duration, Instant};

use sorite_web::debug::{WireDebugAction, WireDebugTarget, WirePrediction};
use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::BridgeError;

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
}

impl Session {
    fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<R, BridgeError> + Send + 'static,
    ) -> Result<R, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(
        ws.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(ws.join("main.py"), "x = 1\nprint(x)\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    Session {
        _dir: dir,
        owner,
        g,
    }
}

#[test]
fn targets_trust_and_refusals() {
    let s = session();
    // Nothing yet: no session, prediction hidden.
    let state = s.call(|o| Ok(o.debug_state())).unwrap();
    assert!(state.session.is_none());
    assert_eq!(state.prediction, WirePrediction::Hidden);
    assert!(state.settings.enabled);

    // The Python file of a discovered project is offered.
    let doc = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("main.py", None, r))
        .unwrap()
        .doc;
    let deadline = Instant::now() + Duration::from_secs(60);
    let target = loop {
        let _ = s.call(|o| o.task_list());
        let d = doc.clone();
        let targets = s.call(move |o| o.debug_targets(Some(&d))).unwrap();
        if let Some(t) = targets.into_iter().next() {
            break t;
        }
        assert!(Instant::now() < deadline, "no debug target");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(target.label, "main.py");
    let WireDebugTarget::Program { project, path } = target.target.clone() else {
        panic!("{target:?}")
    };
    assert_eq!(path, "main.py");

    // An untrusted folder runs nothing.
    let t = target.target.clone();
    let refused = s.call(move |o| o.debug_start(&t)).unwrap_err();
    assert!(matches!(refused, BridgeError::Refused(_)), "{refused:?}");
    assert!(s.call(|o| Ok(o.debug_state())).unwrap().session.is_none());

    // Unknown or malformed targets.
    let p = project.clone();
    let err = s
        .call(move |o| {
            o.debug_start(&WireDebugTarget::Program {
                project: "nope".into(),
                path: p,
            })
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let err = s
        .call(move |o| {
            o.debug_start(&WireDebugTarget::Program {
                project,
                path: "../outside.py".into(),
            })
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let err = s
        .call(|o| {
            o.debug_start(&WireDebugTarget::Artifact {
                run: "7".into(),
                target: "app".into(),
            })
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let err = s
        .call(|o| {
            o.debug_start(&WireDebugTarget::Artifact {
                run: "x".into(),
                target: "app".into(),
            })
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");

    // No session: actions are refused, ids are checked first.
    let err = s
        .call(|o| o.debug_action(WireDebugAction::Continue))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    let err = s.call(|o| o.debug_select_frame("1x")).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let err = s.call(|o| o.debug_children("5")).unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let err = s.call(|o| o.debug_add_watch("  ")).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let long = "a".repeat(1025);
    let err = s.call(move |o| o.debug_add_watch(&long)).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let err = s.call(|o| o.debug_evaluate_watch("-1")).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    // Stop without a session is harmless.
    s.call(|o| o.debug_action(WireDebugAction::Stop)).unwrap();

    // Prediction settings: global switch, and languages the core knows.
    s.call(|o| o.set_prediction(false, None)).unwrap();
    assert!(!s.call(|o| Ok(o.debug_state())).unwrap().settings.enabled);
    let err = s
        .call(|o| o.set_prediction(true, Some(("klingon".into(), Some(true)))))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    s.call(|o| o.set_prediction(true, Some(("python".into(), Some(false)))))
        .unwrap();
    s.call(|o| o.set_prediction(true, None)).unwrap();
    assert!(s.call(|o| Ok(o.debug_state())).unwrap().settings.enabled);
}
