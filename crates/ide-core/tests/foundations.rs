//! PF-016: invariants I-1, I-2, I-3 and I-7 of the platform foundations
//! (performance-budgets.md), in one test so that this binary runs nothing
//! else and its thread and process counts are its own.
//!
//! - I-3: a session with no extension active and no AI run starts only the
//!   threads the editor had before the foundations, and no process.
//! - I-1, I-2: no adapter is called from `Ide::edit`, even with an agent
//!   run in flight and a tool source registered; editing only marks
//!   invalidations. Since F-2 (036) adapters run on their own threads, so
//!   after registration the owner thread calls none at all.
//! - I-7: enabling and disabling an extension many times leaves no
//!   registration, thread or process behind.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::ai::interop::{
    AdapterInfo, AgentReply, AgentRequest, ExternalAgent, ExternalResult, ExternalTool,
    ExternalToolSource,
};
use ide_core::commands::CommandSource;
use ide_core::config::ConfigPaths;
use ide_core::invalidations::Invalidation;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

/// Every call into an adapter, from any trait method, and those made on
/// the owner (test) thread.
struct Calls {
    all: AtomicUsize,
    owner: AtomicUsize,
    owner_thread: std::thread::ThreadId,
}

impl Default for Calls {
    fn default() -> Self {
        Self {
            all: AtomicUsize::new(0),
            owner: AtomicUsize::new(0),
            owner_thread: std::thread::current().id(),
        }
    }
}

impl Calls {
    fn hit(&self) {
        self.all.fetch_add(1, Ordering::SeqCst);
        if std::thread::current().id() == self.owner_thread {
            self.owner.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn get(&self) -> usize {
        self.all.load(Ordering::SeqCst)
    }
    fn on_owner(&self) -> usize {
        self.owner.load(Ordering::SeqCst)
    }
}

struct CountingAgent(Arc<Calls>);

impl ExternalAgent for CountingAgent {
    fn info(&self) -> AdapterInfo {
        self.0.hit();
        AdapterInfo {
            id: "acme.agent/main".into(),
            name: "Acme agent".into(),
        }
    }
    fn start(&mut self, _objective: &str) -> Result<(), String> {
        self.0.hit();
        Ok(())
    }
    fn next_request(&mut self) -> Option<AgentRequest> {
        self.0.hit();
        Some(AgentRequest::Message("working".into()))
    }
    fn reply(&mut self, _reply: AgentReply) {
        self.0.hit();
    }
    fn cancel(&mut self) {
        self.0.hit();
    }
}

struct CountingSource(Arc<Calls>);

impl ExternalToolSource for CountingSource {
    fn info(&self) -> AdapterInfo {
        self.0.hit();
        AdapterInfo {
            id: "acme.tools/main".into(),
            name: "Acme tools".into(),
        }
    }
    fn tools(&mut self) -> Vec<ExternalTool> {
        self.0.hit();
        Vec::new()
    }
    fn start(&mut self, _call: u64, _tool: &str, _args: &serde_json::Value) -> Result<(), String> {
        self.0.hit();
        Ok(())
    }
    fn poll(&mut self) -> Vec<ExternalResult> {
        self.0.hit();
        Vec::new()
    }
    fn cancel(&mut self, _call: u64) {
        self.0.hit();
    }
}

/// Names of this process's threads, the test harness's own excluded.
#[cfg(target_os = "linux")]
fn threads() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|t| fs::read_to_string(t.ok()?.path().join("comm")).ok())
        .map(|name| name.trim().to_owned())
        .collect();
    names.sort();
    names
}

/// Child processes of every thread of this process.
#[cfg(target_os = "linux")]
fn children() -> usize {
    fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|t| fs::read_to_string(t.ok()?.path().join("children")).ok())
        .map(|c| c.split_whitespace().count())
        .sum()
}

fn settle(ide: &mut Ide) {
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

const EXTENSION: &str = r#"manifest_version = 4
id = "acme.zz"
name = "ZZ"
version = "1.0.0"

[host]
api = "^0.1"

[[contributes.languages]]
id = "zz"
name = "ZZ"
extensions = ["zz"]

[[contributes.decorations]]
id = "marks"
pattern = "XXX"
style = "warning"
languages = ["zz"]

[[contributes.commands]]
id = "stamp"
title = "Stamp"
action = { insert_text = "stamp" }
"#;

fn extension_registrations(ide: &Ide) -> usize {
    ide.commands()
        .iter()
        .filter(|c| matches!(&c.source, CommandSource::Extension(e) if e == "acme.zz"))
        .count()
        + ide
            .capability_states()
            .iter()
            .filter(|c| c.extension == "acme.zz")
            .count()
}

#[test]
fn the_foundations_cost_nothing_until_used_and_leave_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("notes.txt"), "notes\n").unwrap();
    fs::write(root.join("main.zz"), "XXX marked\n").unwrap();
    let config = base.join("config");
    let ext = config.join("extensions").join("zz");
    fs::create_dir_all(&ext).unwrap();
    fs::write(ext.join("extension.toml"), EXTENSION).unwrap();
    // AI on with no model provider (external agents follow the setting):
    // turning it on must not start anything either.
    fs::write(config.join("settings.toml"), "[ai]\n").unwrap();

    // I-3: a session with an inactive extension installed and no AI run.
    #[cfg(target_os = "linux")]
    let before = threads();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    let doc = ide.open_file(&root.join("notes.txt")).unwrap();
    settle(&mut ide);
    // Opening the index on disk is one short errand of a thread of its own,
    // as long as the disk takes. It has to end; it is no worker that stays.
    #[cfg(target_os = "linux")]
    {
        let until = Instant::now() + Duration::from_secs(10);
        while threads().iter().any(|t| t == "index-store") && Instant::now() < until {
            settle(&mut ide);
        }
    }
    assert!(!ide.extensions().get("acme.zz").unwrap().is_active());
    assert!(ide.ai().idle());
    #[cfg(target_os = "linux")]
    let started = {
        let now = threads();
        let mut added = now.clone();
        for name in &before {
            if let Some(i) = added.iter().position(|n| n == name) {
                added.remove(i);
            }
        }
        // The workers the editor had before Phase 3A (all at the PF-001
        // baseline `5c05155`): file and scan pools, the file watcher, the
        // structured-format and syntax workers. Names are cut at 15 bytes.
        // Since P4-006 the symbol index is on by default, so an open folder
        // also has the indexing coordinator (one thread, asleep once the
        // workspace is read; ADR 0101).
        const BEFORE: [&str; 6] = [
            "file-work-",
            "scan-",
            "notify-rs",
            "structured",
            "syntax",
            "indexing",
        ];
        let unexpected: Vec<&String> = added
            .iter()
            .filter(|name| !BEFORE.iter().any(|b| name.starts_with(b)))
            .collect();
        assert!(
            unexpected.is_empty(),
            "threads started with nothing active: {added:?}"
        );
        assert_eq!(children(), 0, "no process with nothing active");
        now.len()
    };

    // I-1, I-2: with an agent run in flight and a tool source registered,
    // typing calls no adapter and only marks invalidations.
    let agent_calls = Arc::new(Calls::default());
    let source_calls = Arc::new(Calls::default());
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    let agent = ide
        .with_ai(|ai, _| {
            ai.register_external_agent(Box::new(CountingAgent(Arc::clone(&agent_calls))), "Acme")
        })
        .unwrap();
    ide.with_ai(|ai, _| {
        ai.register_tool_source(Box::new(CountingSource(Arc::clone(&source_calls))))
    })
    .unwrap();
    ide.with_ai(|ai, ide| ai.start_external_agent(ide, &agent, "keep going"))
        .unwrap();
    // Registration reads each adapter's identity on the owner thread;
    // nothing after it does.
    let registered = (agent_calls.on_owner(), source_calls.on_owner());
    for _ in 0..50 {
        ide.poll(Instant::now());
        ide.take_invalidations();
        for _ in 0..10 {
            ide.edit(doc, EditCommand::Insert("x".into()));
        }
        assert_eq!(
            (agent_calls.on_owner(), source_calls.on_owner()),
            registered,
            "an adapter was called on the owner thread"
        );
        let marked = ide.take_invalidations();
        assert!(
            marked.iter().all(|i| matches!(
                i,
                Invalidation::Document { .. }
                    | Invalidation::Diagnostics { .. }
                    | Invalidation::Semantics { .. }
            )),
            "{marked:?}"
        );
    }
    // The run went on beside the edits, on the adapter's own thread.
    let deadline = Instant::now() + Duration::from_secs(10);
    while agent_calls.get() <= registered.0 {
        assert!(Instant::now() < deadline, "the run was never driven");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    ide.with_ai(|ai, _| ai.shutdown());

    // I-7: enabling and disabling an extension many times leaves nothing
    // behind.
    let zz = ide.open_file(&root.join("main.zz")).unwrap();
    assert!(ide.extensions().get("acme.zz").unwrap().is_active());
    let commands = ide.commands().iter().count();
    let registered = extension_registrations(&ide);
    assert!(registered > 0);
    for _ in 0..25 {
        ide.set_extension_enabled("acme.zz", false).unwrap();
        assert_eq!(extension_registrations(&ide), 0);
        assert!(ide.decorations(zz, 0..1).is_empty());
        ide.set_extension_enabled("acme.zz", true).unwrap();
        ide.poll(Instant::now());
        assert!(ide.extensions().get("acme.zz").unwrap().is_active());
        assert_eq!(extension_registrations(&ide), registered);
        assert_eq!(ide.commands().iter().count(), commands);
    }
    settle(&mut ide);
    #[cfg(target_os = "linux")]
    {
        assert!(threads().len() <= started, "{:?}", threads());
        assert_eq!(children(), 0);
    }
}
