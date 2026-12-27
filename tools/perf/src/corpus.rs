//! `--corpus DIR`: the dogfooding corpus runner (P4-001).
//!
//! Opens one checked-out corpus repository (and any extra roots) in a
//! headless session, exactly as the desktop app does minus painting, runs
//! the scripted workflows below and reports timings, process-tree memory
//! and CPU as the usual `sorite-perf` report. `tools/perf/corpus.py` fetches
//! the pinned repositories from `tools/perf/corpus.toml` and calls this once
//! per entry.
//!
//! Workflows, in order:
//!
//! 1. open the workspace (and extra roots);
//! 2. list its files (the quick-open list);
//! 3. discover projects (static reading, no build tool runs);
//! 4. quick open a file name;
//! 5. search the text of every file for a literal;
//! 6. open the given files and wait for their syntax;
//! 7. with `--trust` only: wait for each file's language service and for a
//!    workspace-symbol answer that contains the given symbol (semantic
//!    readiness);
//! 8. idle: CPU time of the whole process tree while nothing happens,
//!    after background work started by the earlier steps has settled
//!    (that settling time and CPU are reported as `settle`);
//! 9. close every document and measure what is reclaimed.
//!
//! Corpus repositories are untrusted. Without `--trust` the workspace stays
//! restricted: no language server, build tool or other workspace-controlled
//! program starts. `--trust` is for isolated runners only (the extended CI
//! tier or a throwaway VM). Every wait has a time limit and every result
//! is advisory: no value here is a pass or fail threshold.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::{Readiness, ServiceState};
use ide_core::metrics::{own_usage, sample_tree};
use ide_core::search::{SearchLimits, SearchQuery, SearchState};
use ide_core::symbols::SYNTAX_SOURCE;
use ide_core::text::Selection;
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};
use serde_json::{Value, json};

use super::memory_json;

/// What one run does. Built from the command line (`main.rs`).
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub root: PathBuf,
    pub extra_roots: Vec<PathBuf>,
    /// Files to open, relative to `root`.
    pub open: Vec<PathBuf>,
    pub search: Option<String>,
    pub file_query: Option<String>,
    pub symbol: Option<String>,
    pub trust: bool,
    pub idle: Duration,
    /// Limit for each wait on the core (file list, projects, search, syntax).
    pub step_limit: Duration,
    /// Limit for each language service and the symbol answer.
    pub semantic_limit: Duration,
    /// How long after closing the documents memory is measured.
    pub reclaim_wait: Duration,
}

impl Plan {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            idle: Duration::from_secs(10),
            step_limit: Duration::from_secs(120),
            semantic_limit: Duration::from_secs(300),
            reclaim_wait: Duration::from_secs(5),
            ..Self::default()
        }
    }
}

pub struct Outcome {
    pub results: Vec<Value>,
    pub memory: Vec<Value>,
    pub notes: Vec<String>,
}

fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1_000_000.0).round() / 1000.0
}

pub fn step(name: &str, d: Duration, extra: Value) -> Value {
    let mut v = json!({"name": name, "samples": 1, "median_ms": ms(d)});
    if let (Some(obj), Value::Object(more)) = (v.as_object_mut(), extra) {
        obj.extend(more);
    }
    v
}

pub fn wait(
    ide: &mut Ide,
    limit: Duration,
    mut done: impl FnMut(&Ide) -> bool,
) -> Option<Duration> {
    let started = Instant::now();
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return Some(started.elapsed());
        }
        if started.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// CPU nanoseconds of this process and its descendants, where the platform
/// gives a process table (Linux).
/// Settling before the idle window: windows of this length…
const SETTLE_WINDOW: Duration = Duration::from_secs(1);
/// …until one uses less CPU than this…
const SETTLE_QUIET: Duration = Duration::from_millis(20);
/// …or this long has passed.
const SETTLE_LIMIT: Duration = Duration::from_secs(30);

pub fn tree_cpu_ns() -> Option<u64> {
    let Some((samples, _)) = sample_tree(std::process::id(), 512) else {
        // Windows, macOS: this process alone.
        return own_usage()?.cpu_ns;
    };
    Some(samples.iter().filter_map(|s| s.cpu_ns).sum())
}

fn semantic_state(ide: &Ide, doc: DocumentId) -> String {
    match ide.language_status(doc).semantic {
        SemanticStatus::NoServer => "no server".into(),
        SemanticStatus::DisabledByProfile { .. } => "disabled by profile".into(),
        SemanticStatus::RestrictedWorkspace { .. } => "restricted workspace".into(),
        SemanticStatus::OutsideWorkspace => "outside workspace".into(),
        SemanticStatus::LargeDocument { .. } => "large document".into(),
        SemanticStatus::Service { state, .. } => format!("{state:?}"),
    }
}

/// Whether the server of `doc` has been started.
fn has_process(ide: &Ide, doc: DocumentId) -> bool {
    matches!(
        ide.language_status(doc).semantic,
        SemanticStatus::Service {
            state: ServiceState::Starting | ServiceState::Running,
            ..
        }
    )
}

fn running(ide: &Ide, doc: DocumentId) -> bool {
    matches!(
        ide.language_status(doc).semantic,
        SemanticStatus::Service {
            state: ServiceState::Running,
            ..
        }
    )
}

/// The service will not come up without a change: no server, refused, or
/// failed for good. Waiting longer would only spend the limit.
fn hopeless(ide: &Ide, doc: DocumentId) -> bool {
    match ide.language_status(doc).semantic {
        SemanticStatus::Service { state, .. } => matches!(state, ServiceState::Failed { .. }),
        _ => true,
    }
}

pub fn run(plan: &Plan, config: &Path) -> Result<Outcome, String> {
    let mut results = Vec::new();
    let mut memory = Vec::new();
    let mut notes = Vec::new();
    let root = ide_core::workspace::canonicalize(&plan.root)
        .map_err(|e| format!("{}: {e}", plan.root.display()))?;
    memory.push(memory_json("before open"));

    // 1. Open. Semantic steps also report the time since this moment.
    let started = Instant::now();
    let session_start = started;
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    if !plan.extra_roots.is_empty() {
        let extra = plan
            .extra_roots
            .iter()
            .map(|p| {
                ide_core::workspace::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        ide.add_roots(extra).map_err(|e| e.to_string())?;
        if wait(&mut ide, plan.step_limit, |ide| !ide.roots_pending()).is_none() {
            notes.push("extra roots still pending at the step limit".into());
        }
    }
    if plan.trust {
        ide.set_workspace_trust(true)?;
    }
    results.push(step(
        "open workspace",
        started.elapsed(),
        json!({"roots": 1 + plan.extra_roots.len(), "trusted": plan.trust}),
    ));

    // 2. File list.
    match ide.request_file_list() {
        Ok(()) => match wait(&mut ide, plan.step_limit, Ide::file_list_ready) {
            Some(d) => results.push(step("file list", d, json!({}))),
            None => notes.push("file list: not ready at the step limit".into()),
        },
        Err(_) => notes.push("file list: refused (busy)".into()),
    }

    // 3. Projects.
    match ide.request_projects() {
        Ok(()) => {
            let done = wait(&mut ide, plan.step_limit, |ide| {
                matches!(
                    ide.projects(),
                    ProjectsState::Ready(_) | ProjectsState::Failed(_)
                )
            });
            match (done, ide.projects()) {
                (Some(d), ProjectsState::Ready(report)) => results.push(step(
                    "discover projects",
                    d,
                    json!({
                        "projects": report.projects.len(),
                        "tasks": report.tasks.len(),
                        "failures": report.failures.len(),
                        "truncated": report.truncated,
                    }),
                )),
                (Some(_), ProjectsState::Failed(e)) => notes.push(format!("projects: failed: {e}")),
                _ => notes.push("projects: not ready at the step limit".into()),
            }
        }
        Err(_) => notes.push("projects: refused (busy)".into()),
    }

    // 4. Quick open.
    if let Some(q) = &plan.file_query {
        let started = Instant::now();
        let hits = ide.quick_open(q, 50);
        results.push(step(
            "quick open",
            started.elapsed(),
            json!({"query": q, "hits": hits.len()}),
        ));
    }

    // 5. Text search.
    if let Some(pattern) = &plan.search {
        let started = Instant::now();
        ide.search_workspace(
            &SearchQuery::literal(pattern.clone()),
            SearchLimits::default(),
        )?;
        let done = wait(&mut ide, plan.step_limit, |ide| {
            !matches!(ide.search_state(), SearchState::Running | SearchState::Idle)
        });
        match (done, ide.search_state()) {
            (Some(_), SearchState::Done(r)) => results.push(step(
                "text search",
                started.elapsed(),
                json!({
                    "pattern": pattern,
                    "hits": r.hits.len(),
                    "files_searched": r.files_searched,
                    "truncated": r.truncated,
                }),
            )),
            (Some(_), SearchState::Failed(e)) => notes.push(format!("search: failed: {e}")),
            _ => {
                ide.cancel_search();
                notes.push("search: not done at the step limit (cancelled)".into());
            }
        }
    }

    // 6. Open files.
    let mut docs = Vec::new();
    for rel in &plan.open {
        let path = root.join(rel);
        let started = Instant::now();
        match ide.open_file(&path) {
            Ok(doc) => {
                let opened = started.elapsed();
                let syntax = ide.wait_for_syntax(plan.step_limit);
                results.push(step(
                    "open file",
                    started.elapsed(),
                    json!({"file": rel, "read_ms": ms(opened), "syntax_ready": syntax}),
                ));
                docs.push((rel.clone(), doc));
            }
            Err(e) => notes.push(format!("open {}: {e}", rel.display())),
        }
    }
    memory.push(memory_json("files open"));

    // 7. Semantic readiness (trusted runs only).
    if plan.trust {
        let mut any_running = false;
        for (rel, doc) in &docs {
            let started = Instant::now();
            // When its process was there: what comes before is Sorite's
            // (discovery, trust, attaching), what follows is the server's.
            let mut process = None;
            let _ = wait(&mut ide, plan.semantic_limit, |ide| {
                if process.is_none() && has_process(ide, *doc) {
                    process = Some(started.elapsed());
                }
                running(ide, *doc) || hopeless(ide, *doc)
            });
            if running(&ide, *doc) {
                any_running = true;
                let run = started.elapsed();
                results.push(step(
                    "language service running",
                    run,
                    json!({"file": rel, "since_open_ms": ms(session_start.elapsed())}),
                ));
                let ready = wait(&mut ide, plan.semantic_limit, |ide| {
                    ide.document_readiness(*doc)
                        .is_some_and(|r| !matches!(r.state, Readiness::Loading(_)))
                });
                let state = ide.document_readiness(*doc).map(|r| r.state);
                match (ready, state) {
                    (Some(_), Some(Readiness::Ready)) => results.push(step(
                        "semantic readiness (the server's own signal)",
                        started.elapsed(),
                        json!({
                            "file": rel,
                            "until_process_ms": process.map(ms),
                            "until_running_ms": ms(run),
                            "server_ms": process.map(|p| ms(started.elapsed().saturating_sub(p))),
                        }),
                    )),
                    (_, state) => notes.push(format!(
                        "{}: the server did not say it was ready ({state:?})",
                        rel.display()
                    )),
                }
            } else {
                notes.push(format!(
                    "{}: language service not running ({})",
                    rel.display(),
                    semantic_state(&ide, *doc)
                ));
            }
        }
        if let Some(symbol) = plan.symbol.as_ref().filter(|_| any_running) {
            let started = Instant::now();
            let found = (|| {
                // Ask until a server's answer names the symbol: servers that
                // index first answer an empty list before they are ready.
                let deadline = Instant::now() + plan.semantic_limit;
                while Instant::now() < deadline {
                    if ide.request_workspace_symbols(symbol).is_err() {
                        return None;
                    }
                    let answered = wait(&mut ide, Duration::from_secs(30), |ide| {
                        ide.workspace_symbols().is_some_and(|s| s.pending == 0)
                    });
                    let items = ide.workspace_symbols().map_or(0, |s| {
                        s.items
                            .iter()
                            .filter(|i| i.name.contains(symbol.as_str()))
                            .count()
                    });
                    if answered.is_some() && items > 0 {
                        return Some(items);
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                None
            })();
            match found {
                Some(items) => results.push(step(
                    "semantic readiness (workspace symbol)",
                    started.elapsed(),
                    json!({
                        "symbol": symbol,
                        "matches": items,
                        "since_open_ms": ms(session_start.elapsed()),
                    }),
                )),
                None => notes.push(format!(
                    "symbol {symbol}: no answer naming it within the limit"
                )),
            }
        }
        memory.push(memory_json("semantic ready"));
        if let Some(symbol) = plan.symbol.as_ref().filter(|_| any_running) {
            navigate(
                &mut ide,
                symbol,
                plan.semantic_limit,
                &mut results,
                &mut notes,
            );
        }
    } else {
        notes.push(
            "restricted workspace: no language service, build or workspace program was started; \
             machine toolchain version probes ran outside the workspace"
                .into(),
        );
    }

    // 8. Idle CPU. Background work the earlier steps started (scans, test
    // discovery, project reads) finishes first: measured apart as
    // `settle`, so `idle` is the steady state (P4-004 found the P4-001
    // idle figures were this tail, not a recurring cost).
    if !plan.idle.is_zero() {
        let settle_started = Instant::now();
        let settle_before = tree_cpu_ns();
        let mut window = tree_cpu_ns();
        loop {
            let t = Instant::now();
            while t.elapsed() < SETTLE_WINDOW {
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(100));
            }
            let now = tree_cpu_ns();
            let quiet = match (window, now) {
                (Some(a), Some(b)) => b.saturating_sub(a) < SETTLE_QUIET.as_nanos() as u64,
                _ => true,
            };
            window = now;
            if quiet || settle_started.elapsed() >= SETTLE_LIMIT {
                break;
            }
        }
        if let (Some(a), Some(b)) = (settle_before, window) {
            results.push(step(
                "settle",
                settle_started.elapsed(),
                json!({
                    "cpu_ms": ms(Duration::from_nanos(b.saturating_sub(a))),
                    "note": "background work of the earlier steps finishing, until a 1 s window used under 20 ms of CPU (at most 30 s)",
                }),
            ));
        }
        let before = tree_cpu_ns();
        let started = Instant::now();
        while started.elapsed() < plan.idle {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(100));
        }
        let elapsed = started.elapsed();
        match (before, tree_cpu_ns()) {
            (Some(a), Some(b)) => results.push(step(
                "idle",
                elapsed,
                json!({
                    "cpu_ms": ms(Duration::from_nanos(b.saturating_sub(a))),
                    "note": "whole process tree, polled every 100 ms",
                }),
            )),
            _ => notes.push("idle CPU: no process table on this platform".into()),
        }
        memory.push(memory_json("idle"));
    }

    // 9. Close and reclaim.
    let started = Instant::now();
    for (_, doc) in &docs {
        let _ = ide.close_document(*doc, true);
    }
    results.push(step(
        "close documents",
        started.elapsed(),
        json!({"documents": docs.len()}),
    ));
    // Give idle services and caches their chance to let go, then measure.
    let _ = wait(&mut ide, plan.reclaim_wait, |_| false);
    memory.push(memory_json(&format!(
        "closed, {} s later",
        plan.reclaim_wait.as_secs()
    )));
    ide.shutdown();
    Ok(Outcome {
        results,
        memory,
        notes,
    })
}

/// The references of the plan's symbol and a rename of it, asked of the
/// language server at the place its answer named (P4H-001). The rename is
/// only proposed: no file changes.
fn navigate(
    ide: &mut Ide,
    symbol: &str,
    limit: Duration,
    results: &mut Vec<Value>,
    notes: &mut Vec<String>,
) {
    let place = ide.workspace_symbols().and_then(|s| {
        s.items
            .iter()
            .filter(|i| !i.external && i.server != SYNTAX_SOURCE)
            .find(|i| i.name == symbol || i.name.starts_with(&format!("{symbol}(")))
            .and_then(|i| Some((i.path.clone(), i.position?)))
    });
    let Some((path, at)) = place else {
        notes.push(format!("{symbol}: no place to ask for references at"));
        return;
    };
    let Ok(doc) = ide.open_file(&path) else {
        notes.push(format!("{}: could not be opened", path.display()));
        return;
    };
    // The place may be the whole declaration: the name is in its line.
    let Some(text) = ide.document(doc).map(|d| &d.text) else {
        return;
    };
    let start = text.utf16_to_char(at);
    let line = text.slice_to_string(start..text.len_chars().min(start + 400));
    let offset = line
        .find(symbol)
        .map_or(0, |bytes| line[..bytes].chars().count());
    ide.set_selection(doc, Selection::caret(start + offset));

    let mut samples = Vec::new();
    let mut found = 0;
    for _ in 0..5 {
        ide.close_locations();
        let started = Instant::now();
        if let Err(e) = ide.find_references(doc) {
            notes.push(format!("references of {symbol}: {e}"));
            return;
        }
        if wait(ide, limit, |ide| {
            ide.locations().is_some_and(|l| l.searching == 0)
        })
        .is_none()
        {
            notes.push(format!("references of {symbol}: no answer in time"));
            return;
        }
        samples.push(started.elapsed());
        found = ide.locations().map_or(0, |l| l.items.len());
    }
    let mut row = crate::summarize("references (language server)", &mut samples);
    row["found"] = found.into();
    results.push(row);

    let started = Instant::now();
    if let Err(e) = ide.prepare_rename(doc) {
        notes.push(format!("rename of {symbol}: {e}"));
        return;
    }
    if wait(ide, limit, |ide| ide.rename_target().is_some()).is_none() {
        notes.push(format!("rename of {symbol}: not offered"));
        return;
    }
    if let Err(e) = ide.rename("sorite_perf_renamed") {
        notes.push(format!("rename of {symbol}: {e}"));
        return;
    }
    while started.elapsed() < limit {
        let proposed = ide.poll(Instant::now()).into_iter().find_map(|e| match e {
            IdeEvent::Review(p) => Some(p),
            _ => None,
        });
        if let Some(p) = proposed {
            results.push(step(
                "rename, until its changes can be reviewed",
                started.elapsed(),
                json!({"files": p.changes.len()}),
            ));
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    notes.push(format!("rename of {symbol}: no proposal in time"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runner self-test on a tiny local repository (fast tier).
    #[test]
    fn corpus_runner_self_test() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("tiny");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(
            repo.join("src/lib.rs"),
            "pub fn needle_here() -> u32 { 42 }\n",
        )
        .unwrap();
        std::fs::write(repo.join("src/other.rs"), "// needle_here again\n").unwrap();
        let config = dir.path().join("config");
        std::fs::create_dir_all(&config).unwrap();

        let mut plan = Plan::new(repo);
        plan.open = vec![PathBuf::from("src/lib.rs")];
        plan.search = Some("needle_here".into());
        plan.file_query = Some("other".into());
        plan.idle = Duration::from_millis(200);
        plan.step_limit = Duration::from_secs(60);
        plan.reclaim_wait = Duration::from_millis(100);
        let out = run(&plan, &config).unwrap();

        let get = |name: &str| out.results.iter().find(|r| r["name"] == name).cloned();
        assert!(get("open workspace").is_some(), "{:?}", out.results);
        assert!(
            get("file list").is_some(),
            "{:?} {:?}",
            out.results,
            out.notes
        );
        let search = get("text search").expect("search ran");
        assert_eq!(search["hits"], 2, "{search}");
        assert_eq!(get("quick open").unwrap()["hits"], 1);
        let opened = get("open file").expect("file opened");
        assert_eq!(opened["syntax_ready"], true);
        let projects = get("discover projects").expect("projects discovered");
        assert!(projects["projects"].as_u64().unwrap() >= 1, "{projects}");
        assert!(get("close documents").is_some());
        if cfg!(target_os = "linux") {
            // Settling comes before the idle window (P4-004).
            assert!(get("settle").is_some() && get("idle").is_some());
        }
        // Restricted by default: nothing workspace-controlled was started.
        assert!(
            out.notes
                .iter()
                .any(|n| n.starts_with("restricted workspace"))
        );
        assert!(
            !out.results
                .iter()
                .any(|r| r["name"] == "language service running")
        );
    }
}
