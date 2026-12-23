//! Predictive debugging through the core with the fake debug adapter: the
//! prediction follows the stop, asks the debugger nothing, hides on
//! resume, respects the adapter's inspection guarantee, unsaved edits,
//! changed sources, settings and limits, and drops stale results.
//!
//! The fake adapter "runs" a Python file line by line and reports one
//! local, `line` (an `int` equal to the current line).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::SessionState;
use ide_core::languages::LanguageId;
use ide_core::languages::predict::{
    PredictEnd, PredictInput, PredictKind, PredictLimits, PredictResult, Value,
};
use ide_core::languages::provider::{
    CancelToken, DebugRequest, Invocation, LanguageProvider, LaunchPlan, ProviderError, ProviderId,
    ProviderRole,
};
use ide_core::prediction::PredictionView;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

fn fake_adapter() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

const PROGRAM: &str = "x = 1
y = line * 10
if y > 20:
    z = y // 0
else:
    z = y
print(z)
";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    program: PathBuf,
    record: PathBuf,
    config: PathBuf,
    ide: Ide,
}

fn fixture(name: &str, text: &str, options: impl FnOnce(&mut IdeOptions)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    fs::create_dir_all(&root).unwrap();
    let program = root.join(name);
    fs::write(&program, text).unwrap();
    let config = dir.path().join("config");
    let mut opts = IdeOptions::new(ConfigPaths::at(&config));
    options(&mut opts);
    let mut ide = Ide::new(opts);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        record: dir.path().join("record.jsonl"),
        _dir: dir,
        root,
        program,
        config,
        ide,
    }
}

fn plan(f: &Fixture, adapter_id: &str, locals_without_side_effects: bool) -> LaunchPlan {
    LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: vec!["--record".into(), f.record.display().to_string()],
            cwd: f.root.clone(),
            env: BTreeMap::new(),
        },
        adapter_id: adapter_id.into(),
        adapter_version: None,
        request: DebugRequest::Launch {
            program: f.program.clone(),
            args: Vec::new(),
        },
        arguments: serde_json::json!({ "program": f.program }),
        cwd: f.root.clone(),
        locals_without_side_effects,
        transport: ide_core::languages::provider::AdapterTransport::Stdio,
    }
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            ide.prediction()
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn paused_at(ide: &Ide, path: &Path, line: u32) -> bool {
    ide.debug_position() == Some((path, line))
        && ide
            .debug_session()
            .is_some_and(|s| *s.state() == SessionState::Stopped)
}

fn ready(ide: &Ide) -> Option<Arc<PredictResult>> {
    match ide.prediction() {
        PredictionView::Ready { result, .. } => Some(Arc::clone(result)),
        _ => None,
    }
}

fn settled(ide: &Ide) -> bool {
    matches!(
        ide.prediction(),
        PredictionView::Ready { .. } | PredictionView::Unavailable(_) | PredictionView::Off
    )
}

/// Commands the adapter received so far.
fn commands(f: &Fixture) -> Vec<String> {
    fs::read_to_string(&f.record)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v["command"].as_str().map(str::to_owned))
        .collect()
}

const INSPECTION_ONLY: &[&str] = &[
    "initialize",
    "launch",
    "setBreakpoints",
    "setExceptionBreakpoints",
    "configurationDone",
    "threads",
    "stackTrace",
    "scopes",
    "variables",
];

fn start_at(f: &mut Fixture, adapter_id: &str, safe: bool, line: u32) {
    f.ide.toggle_breakpoint(&f.program.clone(), line).unwrap();
    let plan = plan(f, adapter_id, safe);
    f.ide.start_debugging(plan, "program").unwrap();
    let program = f.program.clone();
    poll_until(&mut f.ide, "the breakpoint", |ide| {
        paused_at(ide, &program, line)
    });
}

#[test]
fn prediction_follows_the_stop_and_asks_the_debugger_nothing() {
    let mut f = fixture("main.py", PROGRAM, |_| {});
    // Prediction needs no AI: none is configured here.
    assert!(!f.ide.ai_enabled());
    start_at(&mut f, "debugpy", true, 2);
    poll_until(&mut f.ide, "a prediction", |ide| ready(ide).is_some());
    let result = ready(&f.ide).unwrap();
    let PredictionView::Ready { path, .. } = f.ide.prediction() else {
        unreachable!()
    };
    assert_eq!(path, &f.program);
    let kinds: Vec<_> = result
        .items
        .iter()
        .map(|i| (i.line, i.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (
                2,
                PredictKind::Assigned {
                    name: "y".into(),
                    value: "20".into()
                }
            ),
            (3, PredictKind::Condition(false)),
            (4, PredictKind::Unreachable { last_line: 4 }),
            (
                6,
                PredictKind::Assigned {
                    name: "z".into(),
                    value: "20".into()
                }
            ),
            (7, PredictKind::Unknown("calls are not followed".into())),
        ]
    );
    assert_eq!(result.next_line(), Some(3));
    assert!(
        result
            .evidence
            .iter()
            .any(|e| e == "line = 2 (observed, Locals.line)")
    );
    assert!(
        result
            .evidence
            .iter()
            .any(|e| e.contains("matches what was running"))
    );

    // Only inspection reached the adapter: no evaluate, step, resume or
    // write of any kind.
    let sent = commands(&f);
    assert!(sent.iter().any(|c| c == "variables"), "{sent:?}");
    for command in &sent {
        assert!(
            INSPECTION_ONLY.contains(&command.as_str()),
            "{command} in {sent:?}"
        );
    }
    // Nothing moved while predicting.
    assert!(paused_at(&f.ide, &f.program, 2));
    let runs = f.ide.prediction_runs();

    // Resuming hides it at once; the next stop gets its own prediction.
    f.ide.debug_step_over().unwrap();
    assert_eq!(*f.ide.prediction(), PredictionView::Hidden);
    let program = f.program.clone();
    poll_until(&mut f.ide, "the step", |ide| paused_at(ide, &program, 3));
    poll_until(&mut f.ide, "the next prediction", |ide| {
        ready(ide).is_some()
    });
    let result = ready(&f.ide).unwrap();
    // `y` is not one of the frame's locals here: unknown, not guessed.
    assert_eq!(
        result.end,
        PredictEnd::Unknown {
            line: 3,
            reason: "`y` is not a local of this frame".into()
        }
    );
    assert_eq!(f.ide.prediction_runs(), runs + 1);
    // Polling again in the same stop reuses the result.
    for _ in 0..5 {
        f.ide.poll(Instant::now());
    }
    assert_eq!(f.ide.prediction_runs(), runs + 1);

    f.ide.debug_stop();
    assert_eq!(*f.ide.prediction(), PredictionView::Hidden);
}

#[test]
fn locals_are_listed_only_with_the_adapters_guarantee() {
    let mut f = fixture("main.py", PROGRAM, |_| {});
    start_at(&mut f, "debugpy", false, 2);
    poll_until(&mut f.ide, "a verdict", settled);
    let PredictionView::Unavailable(why) = f.ide.prediction().clone() else {
        panic!("{:?}", f.ide.prediction())
    };
    assert!(why.contains("Open Locals"), "{why}");
    assert!(!commands(&f).iter().any(|c| c == "variables"));
    // Opening Locals (the user's request) allows it.
    let reference = f.ide.debug_session().unwrap().scopes()[0].reference;
    f.ide.debug_expand(reference).unwrap();
    poll_until(&mut f.ide, "a prediction", |ide| ready(ide).is_some());
}

#[test]
fn edits_changed_sources_and_settings_hide_predictions() {
    let mut f = fixture("main.py", PROGRAM, |_| {});
    start_at(&mut f, "debugpy", true, 2);
    poll_until(&mut f.ide, "a prediction", |ide| ready(ide).is_some());

    // An unsaved edit: the shown lines may not be what runs.
    let id = f.ide.open_file(&f.program.clone()).unwrap();
    poll_until(&mut f.ide, "the document", |ide| {
        ide.document(id).is_some_and(|d| !d.text.text().is_empty())
    });
    f.ide.edit(id, EditCommand::Insert("#".into()));
    f.ide.poll(Instant::now());
    let PredictionView::Unavailable(why) = f.ide.prediction().clone() else {
        panic!("{:?}", f.ide.prediction())
    };
    assert!(why.contains("unsaved"), "{why}");
    f.ide.undo(id);
    poll_until(&mut f.ide, "the prediction again", |ide| {
        ready(ide).is_some()
    });

    // Global switch, then a per-language override.
    f.ide.set_prediction_enabled(false);
    assert_eq!(*f.ide.prediction(), PredictionView::Hidden);
    f.ide.poll(Instant::now());
    assert_eq!(*f.ide.prediction(), PredictionView::Off);
    f.ide
        .set_prediction_for_language(&LanguageId::new("python"), Some(true));
    poll_until(&mut f.ide, "the override", |ide| ready(ide).is_some());
    let saved = fs::read_to_string(f.config.join("settings.toml")).unwrap();
    assert!(
        saved.contains("[prediction]") && saved.contains("python = true"),
        "{saved}"
    );
    f.ide
        .set_prediction_for_language(&LanguageId::new("python"), None);
    f.ide.set_prediction_enabled(true);

    // The file changes on disk after launch: no prediction from it.
    f.ide.close_document(id, true).unwrap();
    fs::write(&f.program, PROGRAM.replace("10", "11")).unwrap();
    f.ide.debug_step_over().unwrap();
    let program = f.program.clone();
    poll_until(&mut f.ide, "the step", |ide| paused_at(ide, &program, 3));
    poll_until(&mut f.ide, "a verdict", settled);
    let PredictionView::Unavailable(why) = f.ide.prediction().clone() else {
        panic!("{:?}", f.ide.prediction())
    };
    assert!(why.contains("changed after debugging started"), "{why}");
}

#[test]
fn tiny_limits_end_the_prediction_safely() {
    let mut f = fixture("main.py", PROGRAM, |o| {
        o.prediction = PredictLimits {
            max_nodes: 4,
            ..PredictLimits::default()
        };
    });
    start_at(&mut f, "debugpy", true, 2);
    poll_until(&mut f.ide, "a prediction", |ide| ready(ide).is_some());
    assert!(matches!(ready(&f.ide).unwrap().end, PredictEnd::Limit(_)));

    let mut f = fixture("main.py", PROGRAM, |o| {
        o.prediction = PredictLimits {
            max_source_bytes: 8,
            ..PredictLimits::default()
        };
    });
    start_at(&mut f, "debugpy", true, 2);
    poll_until(&mut f.ide, "a verdict", settled);
    assert!(
        matches!(f.ide.prediction(), PredictionView::Unavailable(why) if why.contains("too large")),
        "{:?}",
        f.ide.prediction()
    );
}

/// A prediction provider that waits until cancelled (or 5 s), then
/// answers with the line it was asked about.
#[derive(Debug)]
struct Slow {
    id: ProviderId,
    calls: Arc<AtomicUsize>,
    cancelled: Arc<Mutex<Vec<u32>>>,
}

impl LanguageProvider for Slow {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Prediction]
    }
    fn prediction_value(&self, _: &str, ty: Option<&str>, value: &str) -> Result<Value, String> {
        match ty {
            Some("int") => value
                .parse()
                .map(|v| Value::Int {
                    value: v,
                    ty: ide_core::languages::predict::IntType::Unbounded,
                })
                .map_err(|_| "not a number".into()),
            _ => Err("not analysed".into()),
        }
    }
    fn predict(
        &self,
        input: &PredictInput,
        cancel: &CancelToken,
    ) -> Result<PredictResult, ProviderError> {
        let first = self.calls.fetch_add(1, Ordering::SeqCst) == 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        // The first call blocks until cancelled; later ones answer at once.
        while first && Instant::now() < deadline {
            if cancel.is_cancelled() {
                self.cancelled.lock().unwrap().push(input.line);
                return Err(ProviderError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(PredictResult {
            items: Vec::new(),
            path: vec![input.line],
            end: PredictEnd::EndOfCode { line: input.line },
            evidence: Vec::new(),
            assumptions: Vec::new(),
            truncated: false,
        })
    }
}

#[test]
fn a_superseded_prediction_is_cancelled_and_never_shown() {
    let calls = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(Mutex::new(Vec::new()));
    let provider = Slow {
        id: ProviderId::parse("test.slow/predict").unwrap(),
        calls: Arc::clone(&calls),
        cancelled: Arc::clone(&cancelled),
    };
    let mut f = fixture("main.slow", "a\nb\nc\nd\n", |o| {
        o.providers = vec![Arc::new(provider)];
        o.extra_extensions = vec![
            "manifest_version = 2\nid = \"test.slow\"\nname = \"slow\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n[[contributes.languages]]\nid = \"slow\"\nname = \"Slow\"\nextensions = [\"slow\"]\nprovider_contract = 3\nproviders = { prediction = \"test.slow/predict\" }\n".into(),
        ];
    });
    start_at(&mut f, "fake", true, 2);
    poll_until(&mut f.ide, "the first prediction to start", |ide| {
        calls.load(Ordering::SeqCst) == 1 && *ide.prediction() == PredictionView::Waiting
    });
    // Step while the first prediction runs: it is cancelled, and only the
    // new stop's result appears.
    f.ide.debug_step_over().unwrap();
    let program = f.program.clone();
    poll_until(&mut f.ide, "the step", |ide| paused_at(ide, &program, 3));
    poll_until(&mut f.ide, "the second prediction", |ide| {
        ready(ide).is_some()
    });
    assert_eq!(
        ready(&f.ide).unwrap().end,
        PredictEnd::EndOfCode { line: 3 }
    );
    assert_eq!(*cancelled.lock().unwrap(), [2]);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn a_prediction_explains_its_inputs_and_suggests_a_breakpoint_where_it_stops() {
    use ide_core::prediction_insight::InputClass;
    let text = "x = 1\ny = line * 10\nz = compute(y)\nprint(z)\n";
    let mut f = fixture("main.py", text, |_| {});
    start_at(&mut f, "debugpy", true, 2);
    poll_until(&mut f.ide, "a prediction", |ide| ready(ide).is_some());
    let insight = f.ide.prediction_insight().expect("insight").clone();
    // Line 2: `line` was observed, 10 is written in the source.
    let first = &insight.explanations[0];
    assert_eq!(first.line, 2);
    let classes: Vec<_> = first
        .inputs
        .iter()
        .map(|i| (i.name.as_str(), i.class))
        .collect();
    assert_eq!(
        classes,
        [("line", InputClass::Observed), ("10", InputClass::Static)]
    );
    assert_eq!(insight.state, [("y".to_string(), "20".to_string())]);
    // The call on line 3 is where prediction stops: a breakpoint there is
    // suggested, and setting it is the person's plain breakpoint.
    let suggestion = insight.suggestion.clone().expect("a suggestion");
    assert_eq!(suggestion.line, 3);
    assert!(f.ide.breakpoint(&f.program, 3).is_none());
    let before = commands(&f).len();
    assert_eq!(
        f.ide.set_suggested_breakpoint().unwrap(),
        (f.program.clone(), 3)
    );
    let entry = f.ide.breakpoint(&f.program, 3).expect("set");
    assert!(entry.enabled);
    assert!(
        f.ide
            .set_suggested_breakpoint()
            .unwrap_err()
            .contains("already has a breakpoint")
    );
    // Setting it only sent the file's breakpoints: nothing was evaluated.
    poll_until(&mut f.ide, "breakpoints sent", |_| true);
    let after: Vec<String> = commands(&f).into_iter().skip(before).collect();
    assert!(
        after.iter().all(|c| c == "setBreakpoints"),
        "only breakpoints were sent: {after:?}"
    );
}
