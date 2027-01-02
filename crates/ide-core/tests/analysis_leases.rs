//! P4-034B: files opened for analysis without an editor tab. The lease is
//! an ordinary document on the shared language server; it stays out of the
//! person's way, follows the file on disk, is bounded, and ends with its
//! holder. Internal agents and external ones go through the same registry.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
use ide_core::ai::interop::{AdapterInfo, AgentReply, AgentRequest, ExternalAgent};
use ide_core::ai::tools::{ToolError, ToolErrorKind, ToolOutput};
use ide_core::analysis_leases::{LeaseLimits, SemanticPhase};
use ide_core::capabilities::CallTicket;
use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{SaveCheck, ServerConfig, ServerReadiness};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeEvent, IdeOptions};
use serde_json::{Value, json};

const OPEN: &str = "sorite.open_for_analysis";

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
    ide: Ide,
    /// Everything polled so far.
    events: Vec<IdeEvent>,
}

fn status() -> ServerReadiness {
    ServerReadiness::Status {
        method: "experimental/serverStatus".into(),
        pointer: "/quiescent".into(),
        ready: vec![Value::Bool(true)],
        busy: vec![Value::Bool(false)],
        capability: Some("serverStatusNotification".into()),
    }
}

fn fixture_with(args: &[&str], readiness: ServerReadiness) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {\n    other();\n}\n").unwrap();
    // Mixed line endings: a person's open warns about them.
    fs::write(root.join("src/lib.rs"), "pub fn other() {}\r\n// other\n").unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), "[ai]\n").unwrap();
    let save_check = args.contains(&"--save-check").then(|| SaveCheck {
        name: "fake check".into(),
        progress: "fake/check/".into(),
    });
    let mut args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    args.extend([
        "--record".into(),
        base.join("lsp.log").to_string_lossy().into_owned(),
    ]);
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "fake".into(),
            command: fake_server(),
            args,
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check,
            readiness,
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    Fixture {
        dir,
        root,
        ide,
        events: Vec::new(),
    }
}

fn fixture() -> Fixture {
    fixture_with(&["--semantic"], ServerReadiness::Running)
}

fn agent(run: u64) -> CallContext {
    CallContext::new(
        Caller::Agent {
            run,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
}

impl Fixture {
    fn poll(&mut self) {
        let events = self.ide.poll(Instant::now());
        self.events.extend(events);
        let events = self.ide.wait_for_background(Duration::from_millis(3));
        self.events.extend(events);
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&mut self.ide) {
            assert!(Instant::now() < deadline, "timed out: {what}");
            self.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn start(&mut self, cx: &CallContext, tool: &str, args: Value) -> CallTicket {
        self.ide.call_capability(cx, tool, args).unwrap()
    }

    fn finish(&mut self, ticket: CallTicket) -> Result<ToolOutput, ToolError> {
        let mut result = None;
        self.until("the answer", |ide| {
            result = ide.poll_capability(ticket);
            result.is_some()
        });
        result.unwrap()
    }

    fn call(&mut self, cx: &CallContext, tool: &str, args: Value) -> Result<String, ToolError> {
        let ticket = self.ide.call_capability(cx, tool, args)?;
        self.finish(ticket).map(|o| o.content)
    }

    fn open(&mut self, cx: &CallContext, path: &str) -> String {
        self.call(cx, OPEN, json!({"path": path, "wait": true}))
            .unwrap()
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn is_open(&self, path: &str) -> bool {
        let full = self.at(path);
        self.ide.documents().any(|d| d.path == full)
    }

    /// Messages the language server received with `method`.
    fn sent(&self, method: &str) -> usize {
        let base = self.root.parent().unwrap();
        fs::read_to_string(base.join("lsp.log"))
            .unwrap_or_default()
            .matches(&format!("\"method\":\"{method}\""))
            .count()
    }

    /// Nothing about analysis reached the person.
    fn assert_quiet(&self) {
        for event in &self.events {
            assert!(
                !matches!(event, IdeEvent::Navigate(_) | IdeEvent::Notice(_)),
                "{event:?}"
            );
        }
    }
}

/// P4-035 dogfooding: most uses are in files nobody opened, and a place
/// without its line cost the agent another read.
#[test]
fn references_in_files_that_are_not_open_come_with_their_line() {
    let mut f = fixture();
    fs::write(
        f.root.join("src/closed.rs"),
        "// other\n\nfn uses() {\n    crate::other(); // here\n    other();\n}\n",
    )
    .unwrap();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    let at = json!({"path": "src/lib.rs", "line": 1, "column": 9});
    let found = f.call(&cx, "sorite.references", at.clone()).unwrap();
    let closed: Vec<&str> = found.lines().filter(|l| l.contains("closed.rs")).collect();
    assert_eq!(
        closed,
        [
            "src/closed.rs:1:4: // other",
            "src/closed.rs:4:12: crate::other(); // here",
            "src/closed.rs:5:5: other();",
        ],
        "{found}"
    );
    assert!(
        found.contains("src/lib.rs:1:8: pub fn other() {}"),
        "{found}"
    );
    assert_eq!(f.ide.documents().count(), 1, "reading opened nothing");

    // Too large to read for a line: the places alone.
    let big = format!("fn uses() {{ other(); }}\n{}", "// x\n".repeat(250_000));
    fs::write(f.root.join("src/closed.rs"), big).unwrap();
    let found = f.call(&cx, "sorite.references", at).unwrap();
    assert!(found.lines().any(|l| l == "src/closed.rs:1:13"), "{found}");
}

#[test]
fn a_leased_file_is_answered_by_the_shared_server_and_shows_no_tab() {
    let mut f = fixture();
    let cx = agent(1);
    f.poll();
    f.events.clear();
    let at = json!({"path": "src/lib.rs", "line": 2, "column": 5});

    // Without a lease the refusal names the way.
    let refused = f
        .call(&cx, "sorite.definitions", at.clone())
        .unwrap_err()
        .message;
    assert!(refused.contains(OPEN), "{refused}");
    let unknown = f
        .call(&cx, "sorite.diagnostics", json!({"path": "src/lib.rs"}))
        .unwrap();
    assert!(unknown.contains("has not been checked"), "{unknown}");

    let report = f.open(&cx, "src/lib.rs");
    assert!(report.contains("fake is ready"), "{report}");
    let found = f.call(&cx, "sorite.definitions", at.clone()).unwrap();
    assert!(found.contains("src/lib.rs:1:"), "{found}");
    let found = f.call(&cx, "sorite.references", at).unwrap();
    assert!(found.contains("src/lib.rs:2:"), "{found}");
    let checked = f
        .call(
            &cx,
            "sorite.diagnostics",
            json!({"path": "src/lib.rs", "wait": true}),
        )
        .unwrap();
    assert_eq!(checked, "No problems.");

    // One document, no editor, nothing said to the person.
    assert_eq!(f.ide.documents().count(), 1);
    assert_eq!(f.ide.editor_documents().count(), 0);
    let doc = f.ide.documents().next().unwrap().id;
    assert!(f.ide.is_analysis_only(doc));
    f.assert_quiet();

    // A second caller shares the document and the server.
    let other = agent(2);
    f.open(&other, "src/lib.rs");
    assert_eq!(f.ide.documents().count(), 1);
    assert_eq!(f.ide.analysis_leases()[0].holders.len(), 2);
    let main = f.ide.open_file(&f.at("src/main.rs")).unwrap();
    f.until("the person's file is served", |ide| {
        ide.analysis_state(main).settled
    });
    f.until("both files are opened", |_| true);
    assert_eq!(f.sent("initialize"), 1, "one shared server");

    // Released by one, still open for the other; then closed.
    let release = json!({"path": "src/lib.rs", "release": true});
    f.call(&cx, OPEN, release.clone()).unwrap();
    assert!(f.is_open("src/lib.rs"));
    f.call(&other, OPEN, release.clone()).unwrap();
    assert!(!f.is_open("src/lib.rs"));
    assert!(f.ide.analysis_leases().is_empty());
    let again = f.call(&other, OPEN, release).unwrap();
    assert!(again.contains("did not have"), "{again}");
    let mut closed = 0;
    let base = f.root.parent().unwrap().to_path_buf();
    f.until("the server hears of the close", |_| {
        closed = fs::read_to_string(base.join("lsp.log"))
            .unwrap()
            .matches("\"method\":\"textDocument/didClose\"")
            .count();
        closed > 0
    });
    assert_eq!(closed, 1);
}

#[test]
fn a_file_the_person_opens_is_theirs_and_one_they_close_is_read_again() {
    let mut f = fixture();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    let lib = f.at("src/lib.rs");
    let id = f.ide.open_file(&lib).unwrap();
    assert!(!f.ide.is_analysis_only(id), "the person's now");
    f.poll();
    assert!(
        f.events
            .iter()
            .any(|e| format!("{e:?}").contains("mixed line endings")),
        "the person is told what a person's open tells: {:?}",
        f.events
    );

    // Closed with discarded edits while the lease lives: the lease reads
    // the file, never the edits.
    f.ide.edit(id, EditCommand::Type("garbage".into()));
    f.ide.close_document(id, true).unwrap();
    f.until("the lease has the file again", |ide| {
        ide.analysis_leases()[0].document.is_some()
    });
    let info = f.ide.analysis_leases().remove(0);
    assert!(info.analysis_only);
    let text = f.ide.document(info.document.unwrap()).unwrap().text.text();
    assert!(!text.contains("garbage"), "{text}");

    // Opened by the person in the background: also theirs, and it stays
    // when the lease ends.
    f.ide.open_file_async(&lib).unwrap();
    f.call(&cx, OPEN, json!({"path": "src/lib.rs", "release": true}))
        .unwrap();
    assert!(f.is_open("src/lib.rs"));
    assert_eq!(f.ide.editor_documents().count(), 1);
}

#[test]
fn unsaved_text_in_the_editor_is_what_is_analysed() {
    let mut f = fixture();
    let cx = agent(1);
    let id = f.ide.open_file(&f.at("src/lib.rs")).unwrap();
    f.ide
        .edit(id, EditCommand::Type("fn fresh() {} // fresh\n".into()));
    let report = f.open(&cx, "src/lib.rs");
    assert!(report.contains("unsaved changes"), "{report}");
    let found = f
        .call(
            &cx,
            "sorite.definitions",
            json!({"path": "src/lib.rs", "line": 1, "column": 19}),
        )
        .unwrap();
    assert!(found.contains("src/lib.rs:1:4: fn fresh"), "{found}");
    // The lease ends; the person's unsaved text is untouched.
    f.call(&cx, OPEN, json!({"path": "src/lib.rs", "release": true}))
        .unwrap();
    assert!(f.ide.document(id).unwrap().is_dirty());
}

#[test]
fn an_answer_is_about_the_file_as_it_is_on_disk() {
    let mut f = fixture();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    f.events.clear();
    let lib = f.at("src/lib.rs");
    for n in 0..5 {
        // Another program rewrites it: in place, then by renaming over it.
        let text = format!("{}fn moved{n}() {{}} // moved{n}\n", "\n".repeat(n));
        if n % 2 == 0 {
            fs::write(&lib, text).unwrap();
        } else {
            let temp = f.at("src/lib.tmp");
            fs::write(&temp, text).unwrap();
            fs::rename(&temp, &lib).unwrap();
        }
        // Asked at once, before any watcher could have reported it.
        let line = n + 1;
        let found = f
            .call(
                &cx,
                "sorite.definitions",
                json!({"path": "src/lib.rs", "line": line, "column": 20}),
            )
            .unwrap();
        assert!(
            found.contains(&format!("src/lib.rs:{line}:4: fn moved{n}")),
            "{found}"
        );
    }
    // Problems are those of the new text.
    fs::write(&lib, "fn a() {} // ERROR\n").unwrap();
    let found = f
        .call(
            &cx,
            "sorite.diagnostics",
            json!({"path": "src/lib.rs", "wait": true}),
        )
        .unwrap();
    assert!(found.contains("src/lib.rs:1"), "{found}");
    fs::write(&lib, "fn a() {}\n").unwrap();
    let found = f
        .call(
            &cx,
            "sorite.diagnostics",
            json!({"path": "src/lib.rs", "wait": true}),
        )
        .unwrap();
    assert_eq!(found, "No problems.");
    f.assert_quiet();

    // Deleted: the lease ends and says why.
    fs::remove_file(&lib).unwrap();
    let gone = f
        .call(
            &cx,
            "sorite.definitions",
            json!({"path": "src/lib.rs", "line": 1, "column": 4}),
        )
        .unwrap_err();
    assert!(gone.message.contains("deleted"), "{gone:?}");
    assert!(f.ide.analysis_leases().is_empty());
    assert_eq!(f.ide.documents().count(), 0);
    f.assert_quiet();
}

#[test]
fn a_lease_changes_no_revision_an_agent_read() {
    let mut f = fixture();
    let cx = agent(1);
    let range = json!({"path": "src/lib.rs", "start_line": 1, "end_line": 2});
    let before = f.call(&cx, "sorite.read_range", range.clone()).unwrap();
    f.open(&cx, "src/lib.rs");
    let during = f.call(&cx, "sorite.read_range", range.clone()).unwrap();
    f.call(&cx, OPEN, json!({"path": "src/lib.rs", "release": true}))
        .unwrap();
    let after = f.call(&cx, "sorite.read_range", range).unwrap();
    assert_eq!(before, during);
    assert_eq!(before, after);
}

#[test]
fn leases_are_bounded_in_number_and_size() {
    let mut f = fixture();
    for n in 0..5 {
        fs::write(f.root.join(format!("src/f{n}.rs")), "fn f() {}\n").unwrap();
    }
    f.ide.set_analysis_lease_limits(LeaseLimits {
        per_caller: 2,
        total: 3,
        file_bytes: 64,
        ..LeaseLimits::default()
    });
    let (one, two) = (agent(1), agent(2));
    f.open(&one, "src/f0.rs");
    f.open(&one, "src/f1.rs");
    let refused = f
        .call(&one, OPEN, json!({"path": "src/f2.rs"}))
        .unwrap_err();
    assert!(refused.message.contains("release one first"), "{refused:?}");
    // One it already has is renewed, not refused.
    f.open(&one, "src/f1.rs");
    f.open(&two, "src/f2.rs");
    let refused = f
        .call(&two, OPEN, json!({"path": "src/f3.rs"}))
        .unwrap_err();
    assert!(refused.message.contains("at once"), "{refused:?}");
    // A file already open for someone costs no further document.
    f.open(&two, "src/f0.rs");
    assert_eq!(f.ide.documents().count(), 3);

    f.call(&two, OPEN, json!({"path": "src/f2.rs", "release": true}))
        .unwrap();
    fs::write(f.at("src/big.rs"), "x".repeat(65)).unwrap();
    f.call(&two, OPEN, json!({"path": "src/f0.rs", "release": true}))
        .unwrap();
    let refused = f
        .call(&two, OPEN, json!({"path": "src/big.rs"}))
        .unwrap_err();
    assert!(refused.message.contains("over 64 bytes"), "{refused:?}");
    assert!(
        !refused.message.contains("project"),
        "no full path: {refused:?}"
    );
    // One that grows past the limit is let go.
    f.open(&two, "src/f3.rs");
    fs::write(f.at("src/f3.rs"), "y".repeat(65)).unwrap();
    let gone = f
        .call(
            &two,
            "sorite.definitions",
            json!({"path": "src/f3.rs", "line": 1, "column": 1}),
        )
        .unwrap_err();
    assert!(gone.message.contains("over 64 bytes"), "{gone:?}");
    assert!(!f.is_open("src/f3.rs"));
}

#[test]
fn leases_expire_unused_and_after_their_longest_duration() {
    let mut f = fixture();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    let limits = f.ide.analysis_lease_limits();
    let now = Instant::now();
    // The host is woken for it.
    assert!(
        f.ide
            .next_wakeup()
            .is_some_and(|at| at <= now + limits.idle)
    );
    f.ide.poll(now + limits.idle - Duration::from_secs(5));
    assert!(f.is_open("src/lib.rs"));
    f.ide.poll(now + limits.idle + Duration::from_secs(1));
    assert!(!f.is_open("src/lib.rs"));
    let ended = f
        .call(
            &cx,
            "sorite.definitions",
            json!({"path": "src/lib.rs", "line": 1, "column": 9}),
        )
        .unwrap_err();
    assert!(ended.message.contains("not used for a while"), "{ended:?}");

    // Use renews the idle time, never the longest duration.
    f.ide.set_analysis_lease_limits(LeaseLimits {
        idle: Duration::from_secs(3600),
        lifetime: Duration::from_secs(60),
        ..limits
    });
    f.open(&cx, "src/lib.rs");
    let later = Instant::now() + Duration::from_secs(61);
    f.open(&cx, "src/lib.rs");
    f.ide.poll(later);
    assert!(!f.is_open("src/lib.rs"));
}

#[test]
fn cancelling_the_holder_closes_its_files() {
    let mut f = fixture();
    let (one, two) = (agent(1), agent(2));
    f.open(&one, "src/lib.rs");
    f.open(&one, "src/main.rs");
    f.open(&two, "src/main.rs");
    one.cancel().cancel();
    f.poll();
    assert!(!f.is_open("src/lib.rs"));
    assert!(f.is_open("src/main.rs"), "another holder keeps its file");
    // Cancelled while the file is still being read: never opened.
    let three = agent(3);
    let ticket = f.start(&three, OPEN, json!({"path": "src/lib.rs"}));
    three.cancel().cancel();
    let err = f.finish(ticket).unwrap_err();
    assert_eq!(err.kind, ToolErrorKind::Cancelled);
    f.poll();
    f.poll();
    assert!(!f.is_open("src/lib.rs"));
    assert_eq!(f.ide.analysis_leases().len(), 1);
}

#[test]
fn trust_and_sharing_are_needed_and_withdrawing_either_closes_the_files() {
    let mut f = fixture();
    let cx = agent(1);
    fs::write(f.at(".env"), "SECRET=1\n").unwrap();
    fs::write(f.root.parent().unwrap().join("outside.rs"), "fn x() {}\n").unwrap();
    for path in [".env", "../outside.rs", "src/missing.rs", "src"] {
        let refused = f.call(&cx, OPEN, json!({ "path": path }));
        assert!(refused.is_err(), "{path}: {refused:?}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(f.at("src/lib.rs"), f.at("src/link.rs")).unwrap();
        assert!(f.call(&cx, OPEN, json!({"path": "src/link.rs"})).is_err());
    }
    assert!(f.ide.analysis_leases().is_empty());

    f.open(&cx, "src/lib.rs");
    f.ide.set_workspace_sharing(false).unwrap();
    assert_eq!(f.ide.documents().count(), 0);
    let refused = f
        .call(&cx, OPEN, json!({"path": "src/lib.rs"}))
        .unwrap_err();
    assert!(refused.message.contains("shar"), "{refused:?}");
    f.ide.set_workspace_sharing(true).unwrap();

    f.open(&cx, "src/lib.rs");
    f.ide.set_workspace_trust(false).unwrap();
    assert_eq!(f.ide.documents().count(), 0);
    let refused = f
        .call(&cx, OPEN, json!({"path": "src/lib.rs"}))
        .unwrap_err();
    assert_eq!(refused.kind, ToolErrorKind::Denied, "{refused:?}");
    f.ide.set_workspace_trust(true).unwrap();

    // Closing the folder closes them too.
    f.open(&cx, "src/lib.rs");
    let root = f.ide.roots()[0].id();
    f.ide.remove_root(root).unwrap();
    assert!(f.ide.analysis_leases().is_empty());
    assert_eq!(f.ide.documents().count(), 0);
}

/// A server still reading its project: the caller can wait for it, is told
/// when an answer may be incomplete, and a wait ends by itself.
#[test]
fn waiting_ends_when_the_server_is_ready_or_the_bound_is_reached() {
    let mut f = fixture_with(&["--semantic", "--loading", "status"], status());
    let cx = agent(1);
    let ticket = f.start(&cx, OPEN, json!({"path": "src/lib.rs", "wait": true}));
    f.until("the file is open", |ide| ide.documents().count() == 1);
    for _ in 0..20 {
        f.poll();
        assert!(f.ide.poll_capability(ticket).is_none(), "still loading");
    }
    let other = agent(2);
    f.open_without_waiting(&other, "src/lib.rs");
    let partial = f
        .call(
            &other,
            "sorite.references",
            json!({"path": "src/lib.rs", "line": 2, "column": 5}),
        )
        .unwrap();
    assert!(partial.contains("incomplete"), "{partial}");

    // The bound: an answer that says it is not ready, not an error.
    f.ide.set_tool_wait_bound(Duration::from_millis(50));
    let bounded = f
        .call(&other, OPEN, json!({"path": "src/lib.rs", "wait": true}))
        .unwrap();
    assert!(bounded.contains("still loading"), "{bounded}");

    // Loading ends: the first caller is answered.
    fs::write(f.at("src/main.rs"), "// FINISH_LOADING\n").unwrap();
    f.ide.open_file(&f.at("src/main.rs")).unwrap();
    let ready = f.finish(ticket).unwrap().content;
    assert!(ready.contains("is ready"), "{ready}");
    let whole = f
        .call(
            &other,
            "sorite.references",
            json!({"path": "src/lib.rs", "line": 2, "column": 5}),
        )
        .unwrap();
    assert!(!whole.contains("incomplete"), "{whole}");
    assert!(whole.contains("(authoritative as far as"), "{whole}");
}

/// P4H-019, the owner's second correction: what Sorite can say from its own
/// index and parser starts no language server, and a caller sees what each
/// server is doing without asking it anything.
#[test]
fn an_outline_and_the_project_summary_start_no_language_server() {
    let mut f = fixture_with(&["--semantic", "--loading", "status"], status());
    let cx = agent(1);
    fs::write(
        f.at("Cargo.toml"),
        "[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    f.call(&cx, "sorite.project_info", json!({"wait": true}))
        .unwrap();
    let servers = |f: &mut Fixture| {
        // The manifest was written after the folder was opened, so its
        // change may start one more search for projects at any moment.
        // That is waited for; no server is.
        let asked = json!({"summary": true, "wait": true});
        let text = f.call(&agent(9), "sorite.project_info", asked).unwrap();
        let line = text.lines().find(|l| l.starts_with("Language servers:"));
        line.unwrap_or_else(|| panic!("{text}")).to_owned()
    };
    let outline = json!({"path": "src/lib.rs"});
    let closed = f.call(&cx, "sorite.outline", outline.clone()).unwrap();
    assert!(closed.contains("function other :1"), "{closed}");
    assert!(
        closed.contains("no language server was started"),
        "{closed}"
    );
    assert_eq!(servers(&mut f), "Language servers: fake inactive");
    assert_eq!(f.ide.documents().count(), 0);
    assert_eq!(f.sent("initialize"), 0);

    // It is not waited for either, and the text is the one being edited.
    let opened = f.open_without_waiting(&cx, "src/lib.rs");
    assert!(opened.contains("Language server: "), "{opened}");
    f.until("the server reads the project", |ide| {
        let doc = ide.documents().next().map(|d| d.id);
        doc.is_some_and(|d| ide.analysis_state(d).phase == SemanticPhase::Indexing)
    });
    assert_eq!(servers(&mut f), "Language servers: fake indexing");
    let id = f.ide.open_file(&f.at("src/lib.rs")).unwrap();
    f.ide.edit(id, EditCommand::Type("fn typed() {}\n".into()));
    let meanwhile = f.call(&cx, "sorite.outline", outline.clone()).unwrap();
    assert!(meanwhile.contains("function typed :1"), "{meanwhile}");
    assert!(meanwhile.contains("still loading"), "{meanwhile}");
    assert_eq!(f.sent("textDocument/documentSymbol"), 0);

    fs::write(f.at("src/main.rs"), "// FINISH_LOADING\n").unwrap();
    f.ide.open_file(&f.at("src/main.rs")).unwrap();
    f.until("the server is ready", |ide| {
        ide.analysis_state(id).phase == SemanticPhase::Ready
    });
    assert_eq!(servers(&mut f), "Language servers: fake ready");
    let served = f.call(&cx, "sorite.outline", outline).unwrap();
    assert!(!served.contains("from its syntax"), "{served}");
}

impl Fixture {
    fn open_without_waiting(&mut self, cx: &CallContext, path: &str) -> String {
        self.call(cx, OPEN, json!({ "path": path })).unwrap()
    }
}

// ---- an external agent (the MCP projection's path) ------------------------

#[derive(Default)]
struct Script {
    queue: Vec<AgentRequest>,
    replies: Vec<AgentReply>,
    offered: Vec<String>,
}

struct FakeAgent(Arc<Mutex<Script>>);

impl ExternalAgent for FakeAgent {
    fn info(&self) -> AdapterInfo {
        AdapterInfo {
            id: "acme.agent/main".into(),
            name: "Acme agent".into(),
        }
    }
    fn start(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn next_request(&mut self) -> Option<AgentRequest> {
        let mut s = self.0.lock().unwrap();
        (!s.queue.is_empty()).then(|| s.queue.remove(0))
    }
    fn reply(&mut self, reply: AgentReply) {
        self.0.lock().unwrap().replies.push(reply);
    }
    fn offer_tools(&mut self, tools: Vec<ide_core::ai::interop::ExternalTool>) {
        self.0.lock().unwrap().offered = tools.into_iter().map(|t| t.name).collect();
    }
    fn cancel(&mut self) {}
}

#[test]
fn an_external_agent_gets_the_same_leases_and_its_end_releases_them() {
    let mut f = fixture();
    let script = Arc::new(Mutex::new(Script::default()));
    let id = f
        .ide
        .ai_mut()
        .register_external_agent(Box::new(FakeAgent(script.clone())), "Acme")
        .unwrap();
    for end in ["finish", "stop"] {
        let run = f
            .ide
            .with_ai(|ai, ide| ai.start_external_agent(ide, &id, "look"))
            .unwrap();
        let wire = |name: &str| {
            let name = name.to_owned();
            move |offered: &[String]| {
                offered
                    .iter()
                    .find(|t| t.contains(&name))
                    .cloned()
                    .unwrap_or_else(|| panic!("{name} not in {offered:?}"))
            }
        };
        f.until("the tools are offered", |_| {
            !script.lock().unwrap().offered.is_empty()
        });
        let ask = |f: &mut Fixture, id: u64, tool: &str, args: Value| -> String {
            let tool = wire(tool)(&script.lock().unwrap().offered);
            script
                .lock()
                .unwrap()
                .queue
                .push(AgentRequest::ToolCall { id, tool, args });
            let mut answer = None;
            f.until("the external answer", |_| {
                answer = script.lock().unwrap().replies.pop();
                answer.is_some()
            });
            match answer.unwrap() {
                AgentReply::ToolResult { output, .. } => output.unwrap(),
                other => panic!("{other:?}"),
            }
        };
        let external = ask(
            &mut f,
            1,
            "open_for_analysis",
            json!({"path": "src/lib.rs", "wait": true}),
        );
        // The same handler, so the same words as for Sorite's own agent.
        let internal = f.open(&agent(run.0), "src/lib.rs");
        assert!(external.contains(internal.trim()), "{external}\n{internal}");
        assert_eq!(f.ide.analysis_leases()[0].holders.len(), 2, "told apart");
        let found = ask(
            &mut f,
            2,
            "definitions",
            json!({"path": "src/lib.rs", "line": 2, "column": 5}),
        );
        assert!(found.contains("src/lib.rs:1:"), "{found}");
        f.call(
            &agent(run.0),
            OPEN,
            json!({"path": "src/lib.rs", "release": true}),
        )
        .unwrap();
        assert!(f.is_open("src/lib.rs"));
        if end == "finish" {
            script.lock().unwrap().queue.push(AgentRequest::Finish {
                summary: "done".into(),
            });
        } else {
            f.ide
                .with_ai(|ai, ide| ai.cancel_external_agent(ide, run, "stopped"));
        }
        let lib = f.at("src/lib.rs");
        f.until("its file closes", |ide| {
            !ide.documents().any(|d| d.path == lib)
        });
        assert!(f.ide.analysis_leases().is_empty());
    }
    assert!(Path::new(f.dir.path()).exists());
}

/// P4-034B dogfooding with rust-analyzer: an agent renamed a function on
/// disk and was told "No problems.", because the server leaves such errors
/// to a check it only starts after a save.
#[test]
fn no_problems_is_only_said_once_the_servers_check_covers_the_text() {
    let mut f = fixture_with(
        &["--semantic", "--save-check", "--delay", "save-check=150"],
        ServerReadiness::Running,
    );
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    let ask = json!({"path": "src/lib.rs", "wait": true});
    assert_eq!(
        f.call(&cx, "sorite.diagnostics", ask.clone()).unwrap(),
        "No problems."
    );
    let saves = f.sent("textDocument/didSave");
    assert_eq!(saves, 1, "one check for one waiting question");

    // Broken by another program: the waiting answer has the check's result.
    fs::write(f.at("src/lib.rs"), "pub fn other() { UNBUILDABLE }\n").unwrap();
    let found = f.call(&cx, "sorite.diagnostics", ask.clone()).unwrap();
    assert!(found.contains("does not build"), "{found}");
    assert!(!found.contains("Note:"), "{found}");

    // Changed again and not waited for: said to be unchecked, and no check
    // is started by it.
    let saves = f.sent("textDocument/didSave");
    fs::write(f.at("src/lib.rs"), "pub fn other() { UNBUILDABLE; }\n").unwrap();
    // First the server has not looked at the text at all, then it has and
    // only its check is missing.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let quick = f
            .call(&cx, "sorite.diagnostics", json!({"path": "src/lib.rs"}))
            .unwrap();
        assert!(!quick.contains("No problems."), "{quick}");
        if quick.contains("`fake check` has not run") {
            break;
        }
        assert!(quick.contains("has not been checked"), "{quick}");
        assert!(Instant::now() < deadline, "{quick}");
        f.poll();
    }
    assert_eq!(f.sent("textDocument/didSave"), saves);

    // Fixed: gone again.
    fs::write(f.at("src/lib.rs"), "pub fn other() {}\n").unwrap();
    assert_eq!(
        f.call(&cx, "sorite.diagnostics", ask.clone()).unwrap(),
        "No problems."
    );

    // The person's unsaved text is not what the check reads: no save is
    // claimed for it, and the answer says so.
    let doc = f.ide.open_file(&f.at("src/lib.rs")).unwrap();
    f.ide.edit(doc, EditCommand::Type("// draft\n".into()));
    let saves = f.sent("textDocument/didSave");
    let draft = f.call(&cx, "sorite.diagnostics", ask).unwrap();
    assert!(draft.contains("unsaved changes"), "{draft}");
    assert_eq!(f.sent("textDocument/didSave"), saves);
}

/// A check that outlasts the wait is reported as running, never as clean.
#[test]
fn a_check_still_running_at_the_bound_is_said_to_be_running() {
    let mut f = fixture_with(
        &["--semantic", "--save-check", "--delay", "save-check=60000"],
        ServerReadiness::Running,
    );
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    f.ide.set_tool_wait_bound(Duration::from_millis(60));
    // Within the same bound the files are compared with disk first. On a
    // busy machine that alone can take it, and the tool says to ask again;
    // or the server has not taken up the text yet, and the tool says that
    // it has not been checked. The check outlasts every such answer, and
    // none of them may say that there are no problems.
    let deadline = Instant::now() + Duration::from_secs(20);
    let answer = loop {
        let asked = f.call(
            &cx,
            "sorite.diagnostics",
            json!({"path": "src/lib.rs", "wait": true}),
        );
        match asked {
            Err(e) if e.message.contains("compared with disk in time") => {
                assert!(Instant::now() < deadline, "{e:?}");
            }
            Ok(early) if early.contains("has not been checked yet") => {
                assert!(!early.contains("No problems."), "{early}");
                assert!(Instant::now() < deadline, "{early}");
            }
            other => break other.unwrap(),
        }
    };
    assert!(answer.contains("still running"), "{answer}");
    assert!(!answer.contains("No problems."), "{answer}");
}

/// An agent that changed the project files on disk and asks with `wait` is
/// answered from the new ones, whether or not the change was noticed yet.
#[test]
fn a_waiting_project_question_reads_the_project_files_again() {
    let mut f = fixture();
    let cx = agent(1);
    let manifest = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
    };
    for name in ["before", "after", "later"] {
        fs::write(f.at("Cargo.toml"), manifest(name)).unwrap();
        let answer = f
            .call(&cx, "sorite.project_info", json!({"wait": true}))
            .unwrap();
        assert!(
            answer.contains(&format!("Package {name} in")),
            "{name}: {answer}"
        );
    }
    // A cancelled question leaves discovery to finish.
    let ticket = f
        .ide
        .call_capability(&cx, "sorite.project_info", json!({"wait": true}))
        .unwrap();
    f.ide.cancel_capability(ticket);
    assert!(
        matches!(f.ide.projects(), ide_core::ProjectsState::Discovering),
        "cancelling the question does not stop the read"
    );
    f.until("the projects", |ide| {
        // The watcher may report the last edit only now. Discovery is then
        // dropped and asked for again, as a frontend does.
        if matches!(ide.projects(), ide_core::ProjectsState::NotRequested) {
            ide.request_projects().unwrap();
        }
        matches!(ide.projects(), ide_core::ProjectsState::Ready(_))
    });
}

/// A question about one project, or for one line each, gets a small answer;
/// a workspace too large for one answer gets the lines rather than a list
/// cut in the middle.
#[test]
fn a_project_question_can_be_narrowed() {
    let mut f = fixture();
    let cx = agent(1);
    let package = |f: &Fixture, folder: &str, bins: usize| {
        fs::create_dir_all(f.at(folder).join("src/bin")).unwrap();
        let name = folder.replace('/', "-");
        fs::write(
            f.at(folder).join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        )
        .unwrap();
        for n in 0..bins {
            let file = format!("src/bin/{name}_program_with_a_long_name_{n}.rs");
            fs::write(f.at(folder).join(file), "fn main() {}\n").unwrap();
        }
    };
    package(&f, "one", 2);
    package(&f, "one/inner", 1);
    package(&f, "two", 1);
    let ask = |f: &mut Fixture, asked: serde_json::Value| f.call(&cx, "sorite.project_info", asked);

    let all = ask(&mut f, json!({"wait": true})).unwrap();
    let short = ask(&mut f, json!({"summary": true})).unwrap();
    for at in ["at one:", "at one/inner:", "at two:"] {
        assert!(short.contains(at), "{at}: {short}");
    }
    assert!(!short.contains("program_with_a_long_name"), "{short}");
    assert!(
        short.len() < all.len() / 2,
        "{} of {}",
        short.len(),
        all.len()
    );

    // By a path in it: the innermost project. By its id: the same.
    let inner = ask(&mut f, json!({"project": "one/inner/src/bin/x.rs"})).unwrap();
    assert!(
        inner.contains("one-inner_program") && !inner.contains("two_program"),
        "{inner}"
    );
    assert!(!inner.contains("target Bin one_program"), "{inner}");
    let id = short.lines().find(|l| l.contains("at one/inner:")).unwrap();
    let id = id.split(" (").next().unwrap();
    assert_eq!(ask(&mut f, json!({"project": id})).unwrap(), inner);
    // A neighbour with the same beginning is another folder.
    let near = ask(&mut f, json!({"project": "twofold/x.rs"}));
    assert!(near.is_err() || !near.unwrap().contains("two_program"));
    assert!(ask(&mut f, json!({"project": "two", "summary": true})).is_err());

    // A path in one package of a workspace: that package, with its tasks.
    fs::create_dir_all(f.at("both")).unwrap();
    fs::write(
        f.at("both/Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"a\", \"b\"]\n",
    )
    .unwrap();
    package(&f, "both/a", 1);
    package(&f, "both/b", 1);
    let both = ask(&mut f, json!({"project": "both", "wait": true})).unwrap();
    assert!(
        both.contains("both-a_program") && both.contains("both-b_program"),
        "{both}"
    );
    for at in ["both/a", "both/a/Cargo.toml", "both/a/src/bin/x.rs"] {
        let part = ask(&mut f, json!({"project": at})).unwrap();
        assert!(part.contains("Only both-a of this project"), "{part}");
        assert!(part.contains("both-a_program"), "{part}");
        assert!(!part.contains("both-b"), "{part}");
        assert!(part.contains("cargo") && part.len() < both.len(), "{part}");
    }

    for n in 0..12 {
        package(&f, &format!("many{n}"), 40);
    }
    let large = ask(&mut f, json!({"wait": true})).unwrap();
    assert!(
        large.starts_with("Too much for one answer"),
        "{}",
        &large[..200]
    );
    assert!(large.contains("at many11:") && !large.contains("many11_program"));
}

/// The watcher reports a project file while the question waits, which drops
/// the read under way: the question waits for the next one instead of
/// answering without a report.
#[test]
fn a_waiting_project_question_survives_a_dropped_read() {
    let mut f = fixture();
    let cx = agent(1);
    fs::write(
        f.at("Cargo.toml"),
        "[package]\nname = \"seen\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let ticket = f.start(&cx, "sorite.project_info", json!({"wait": true}));
    f.ide.drop_project_discovery_for_test();
    assert!(matches!(
        f.ide.projects(),
        ide_core::ProjectsState::NotRequested
    ));
    let answer = f.finish(ticket).unwrap().content;
    assert!(answer.contains("Package seen in"), "{answer}");
}

/// One document whatever the file is called: a link is refused, another
/// spelling is the same file, and overlapping folders share it.
#[test]
fn a_file_has_one_identity_whatever_it_is_called() {
    let mut f = fixture();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    f.open(&agent(2), "src/./lib.rs");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(f.at("src/lib.rs"), f.at("src/alias.rs")).unwrap();
        std::os::unix::fs::symlink(f.at("src"), f.at("other")).unwrap();
        for link in ["src/alias.rs", "other/lib.rs"] {
            let refused = f.call(&cx, OPEN, json!({"path": link})).unwrap_err();
            assert_eq!(refused.kind, ToolErrorKind::Denied, "{refused:?}");
        }
    }
    // The nested folder is opened too: still one document and one lease.
    f.ide.add_roots(vec![f.at("src")]).unwrap();
    f.open(&agent(3), "src/lib.rs");
    assert_eq!(f.ide.documents().count(), 1);
    assert_eq!(f.ide.analysis_leases().len(), 1);
}

/// The person has unsaved edits, an agent changes the same file on disk and
/// gives its lease up: neither version is lost, the document stays open on
/// the server, and the usual conflict is shown.
#[test]
fn releasing_a_lease_leaves_the_persons_document_and_conflict_alone() {
    let mut f = fixture();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    f.open(&agent(2), "src/lib.rs");
    let id = f.ide.open_file(&f.at("src/lib.rs")).unwrap();
    f.ide.edit(id, EditCommand::Type("// mine\n".into()));
    let closed = f.sent("textDocument/didClose");
    fs::write(f.at("src/lib.rs"), "// theirs\n").unwrap();
    let ask = json!({"path": "src/lib.rs"});
    f.call(&cx, "sorite.diagnostics", ask).unwrap();
    for run in [1, 2] {
        let give_up = json!({"path": "src/lib.rs", "release": true});
        f.call(&agent(run), OPEN, give_up).unwrap();
    }
    f.ide.check_external_changes();
    for _ in 0..20 {
        f.poll();
    }
    let doc = f.ide.document(id).unwrap();
    assert!(doc.is_dirty() && doc.text.text().starts_with("// mine"));
    assert_eq!(
        doc.disk_state,
        ide_core::documents::DiskState::ModifiedOnDisk
    );
    assert_eq!(
        fs::read_to_string(f.at("src/lib.rs")).unwrap(),
        "// theirs\n"
    );
    assert_eq!(f.sent("textDocument/didClose"), closed);
}

/// The question is about one file, the change is in another the server also
/// has: the answer waits for that one too, and for the check of both.
#[test]
fn an_answer_waits_for_the_other_files_the_server_has() {
    let mut f = fixture_with(
        &["--semantic", "--save-check", "--delay", "save-check=100"],
        ServerReadiness::Running,
    );
    let cx = agent(1);
    fs::write(f.at("src/other.rs"), "pub fn other() {}\n").unwrap();
    f.open(&cx, "src/lib.rs");
    f.open(&cx, "src/other.rs");
    let text = |f: &Fixture, name: &str| {
        let path = f.at(name);
        let doc = f.ide.documents().find(|d| d.path == path).unwrap();
        doc.text.text()
    };
    for (n, wait) in [(1, true), (2, false), (3, true)] {
        let new = format!("pub fn other{n}() {{}}\n");
        fs::write(f.at("src/other.rs"), &new).unwrap();
        let ask = json!({"path": "src/lib.rs", "wait": wait});
        let answer = f.call(&cx, "sorite.diagnostics", ask).unwrap();
        assert_eq!(text(&f, "src/other.rs"), new);
        assert_eq!(answer == "No problems.", wait, "{answer}");
    }
}

/// The server dies while a call waits, and comes back: the lease stays and
/// the next answers are about the current text.
#[test]
fn a_lease_survives_its_server_restarting() {
    let mut f = fixture();
    let cx = agent(1);
    f.open(&cx, "src/lib.rs");
    fs::write(f.at("src/lib.rs"), "// CRASH_NOW\n").unwrap();
    f.ide.set_tool_wait_bound(Duration::from_millis(300));
    let ask = json!({"path": "src/lib.rs", "wait": true});
    let down = f.call(&cx, "sorite.diagnostics", ask.clone()).unwrap();
    assert!(!down.contains("No problems."), "{down}");
    fs::write(f.at("src/lib.rs"), "pub fn back() {} // ERROR\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = f.call(&cx, "sorite.diagnostics", ask.clone()).unwrap();
        if now.contains("fake error") {
            break;
        }
        assert!(!now.contains("No problems."), "{now}");
        assert!(Instant::now() < deadline, "{now}");
    }
    assert_eq!(f.ide.analysis_leases().len(), 1);
}
