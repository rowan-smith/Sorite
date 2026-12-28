//! `sorite-perf`: reproducible, headless measurements of the IDE core.
//!
//! It generates a deterministic sample workspace in a temporary directory,
//! drives `ide_core::Ide` exactly as the desktop app does (minus painting),
//! and reports timing distributions and process-tree memory. GUI startup
//! and frame timings are measured by the desktop binary itself
//! (`sorite --perf-startup`, `sorite --perf-typing`).
//!
//! Usage: `cargo run --release -p sorite-perf -- [--iterations N] [--json] [--rust-analyzer]`
//!
//! With `--polyglot fixtures/polyglot` it measures the committed polyglot
//! fixture with the real language tools instead (see `polyglot.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::metrics::{own_usage, process_tree_memory};
use ide_core::text::{EditCommand, Movement, Selection, TextPosition};
use ide_core::{Ide, IdeOptions, SemanticStatus};
use serde_json::{Value, json};

mod appearance_workload;
mod conversation_workload;
mod corpus;
mod decoration_workload;
mod extension_baseline;
mod guidance_workload;
mod operations_workload;
mod polyglot;
mod setup_summary;

/// Gives back what a session no longer uses (ADR 0119).
#[cfg(all(target_os = "linux", feature = "jemalloc"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

struct Options {
    iterations: usize,
    json: bool,
    rust_analyzer: bool,
    /// Measure the polyglot fixture with real tools instead.
    polyglot: Option<PathBuf>,
    /// Measure session memory with this many installed, inactive-code
    /// declarative extensions instead (Phase 3A budget B-4).
    extensions: Option<usize>,
    /// The extension management baseline (EM-001) instead.
    extension_baseline: bool,
    /// The rainbow decoration workload (EM-005B) instead.
    decorations: bool,
    /// Agent and skill files of this repository (P4-035A,
    /// `guidance_workload.rs`).
    guidance: Option<PathBuf>,
    /// The AI workbench (AW-013; see `conversation_workload.rs`).
    conversations: bool,
    /// Print what this repository needs (P4-037, `setup_summary.rs`).
    setup: Option<PathBuf>,
    /// Run the dogfooding corpus workflows on this repository instead
    /// (P4-001, `corpus.rs`).
    corpus: Option<corpus::Plan>,
    /// Icon packs instead (P4H-002, `appearance_workload.rs`).
    appearance: bool,
    /// What a person does in this project once it is open (P4H-001).
    operations: Option<operations_workload::Plan>,
}

fn parse_options() -> Result<Options, String> {
    let mut options = Options {
        iterations: 20,
        json: false,
        rust_analyzer: false,
        polyglot: None,
        extensions: None,
        extension_baseline: false,
        decorations: false,
        guidance: None,
        conversations: false,
        setup: None,
        corpus: None,
        operations: None,
        appearance: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--iterations" => {
                options.iterations = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--iterations needs a positive number")?;
            }
            "--json" => options.json = true,
            "--extension-baseline" => options.extension_baseline = true,
            "--decorations" => options.decorations = true,
            "--conversations" => options.conversations = true,
            "--appearance" => options.appearance = true,
            "--operations" => {
                let root = args.next().ok_or("--operations needs a project folder")?;
                options.operations = Some(operations_workload::Plan {
                    root: PathBuf::from(root),
                    annotate: None,
                    name: "new".into(),
                });
            }
            "--annotate" | "--name" => {
                let value = args.next().ok_or(format!("{arg} needs a value"))?;
                let plan = options
                    .operations
                    .as_mut()
                    .ok_or(format!("{arg} comes after --operations"))?;
                if arg == "--name" {
                    plan.name = value;
                } else {
                    plan.annotate = Some(PathBuf::from(value));
                }
            }
            "--guidance" => {
                options.guidance = Some(
                    args.next()
                        .map(PathBuf::from)
                        .ok_or("--guidance needs a repository folder")?,
                );
            }
            "--setup" => {
                let folder = args.next().ok_or("--setup needs a repository folder")?;
                options.setup = Some(PathBuf::from(folder));
            }
            "--rust-analyzer" => options.rust_analyzer = true,
            "--polyglot" => {
                options.polyglot = Some(
                    args.next()
                        .map(PathBuf::from)
                        .ok_or("--polyglot needs the fixture folder (fixtures/polyglot)")?,
                );
            }
            "--extensions" => {
                options.extensions = Some(
                    args.next()
                        .and_then(|v| v.parse().ok())
                        .ok_or("--extensions needs a number")?,
                );
            }
            "--corpus" => {
                let root = args.next().ok_or("--corpus needs a repository folder")?;
                options.corpus = Some(corpus::Plan::new(PathBuf::from(root)));
            }
            "--corpus-root" | "--open" | "--search" | "--file-query" | "--symbol"
            | "--idle-seconds" | "--semantic-limit" => {
                let value = args.next().ok_or(format!("{arg} needs a value"))?;
                let plan = options
                    .corpus
                    .as_mut()
                    .ok_or(format!("{arg} comes after --corpus"))?;
                match arg.as_str() {
                    "--corpus-root" => plan.extra_roots.push(PathBuf::from(value)),
                    "--open" => plan.open.push(PathBuf::from(value)),
                    "--search" => plan.search = Some(value),
                    "--file-query" => plan.file_query = Some(value),
                    "--symbol" => plan.symbol = Some(value),
                    "--idle-seconds" => {
                        plan.idle = Duration::from_secs(
                            value.parse().map_err(|_| "--idle-seconds needs a number")?,
                        );
                    }
                    _ => {
                        plan.semantic_limit = Duration::from_secs(
                            value
                                .parse()
                                .map_err(|_| "--semantic-limit needs a number")?,
                        );
                    }
                }
            }
            "--trust" => {
                options
                    .corpus
                    .as_mut()
                    .ok_or("--trust comes after --corpus")?
                    .trust = true;
            }
            "-h" | "--help" => {
                println!(
                    "sorite-perf [--iterations N] [--json] [--rust-analyzer] [--polyglot fixtures/polyglot] [--extensions N] [--extension-baseline] [--decorations] [--guidance DIR] [--conversations] [--appearance] [--operations DIR [--annotate FILE] [--name NAME]] [--corpus DIR [--corpus-root DIR]... [--open FILE]... [--search TEXT] [--file-query Q] [--symbol NAME] [--idle-seconds N] [--semantic-limit S] [--trust]]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(options)
}

/// Summary statistics in milliseconds.
fn summarize(name: &str, samples: &mut [Duration]) -> Value {
    samples.sort();
    let ms = |d: Duration| (d.as_secs_f64() * 1000.0 * 1000.0).round() / 1000.0;
    let pick = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    json!({
        "name": name,
        "samples": samples.len(),
        "min_ms": ms(samples[0]),
        "median_ms": ms(pick(0.5)),
        "p95_ms": ms(pick(0.95)),
        "max_ms": ms(samples[samples.len() - 1]),
    })
}

fn measure(iterations: usize, mut f: impl FnMut()) -> Vec<Duration> {
    (0..iterations)
        .map(|_| {
            let started = Instant::now();
            f();
            started.elapsed()
        })
        .collect()
}

const RUST_UNIT: &str = r#"
/// Documentation for item {n}.
#[derive(Debug, Clone, PartialEq)]
pub struct Item{n} {
    pub id: u64,
    pub name: String,
    pub tags: Vec<&'static str>,
}

impl Item{n} {
    pub fn new(id: u64) -> Self {
        let name = format!("item-{} {}", id, "é😀");
        Self { id, name, tags: vec!["a", "b"] } // TODO: real tags
    }

    pub fn score(&self, factor: f64) -> f64 {
        match self.id % 3 {
            0 => self.id as f64 * factor,
            1 => (self.id as f64).sqrt() + factor,
            _ => factor.powi(2) - 1.5,
        }
    }
}
"#;

const TS_UNIT: &str = r#"
export interface Shape{n} { kind: "circle" | "square"; size: number; label?: string }

export function area{n}(shape: Shape{n}): number {
  // FIXME: handle more kinds
  if (shape.kind === "circle") {
    return Math.PI * shape.size ** 2;
  }
  return shape.size * shape.size;
}

export const shapes{n}: Shape{n}[] = [{ kind: "circle", size: {n} }, { kind: "square", size: 2 }];
"#;

fn source(unit: &str, target_bytes: usize) -> String {
    let mut out = String::with_capacity(target_bytes + unit.len());
    let mut n = 0;
    while out.len() < target_bytes {
        out.push_str(&unit.replace("{n}", &n.to_string()));
        n += 1;
    }
    out
}

/// Deterministic sample workspace: 20 directories × 25 small files, medium
/// and large files for Rust and TypeScript, and excluded build directories.
fn generate_workspace(root: &Path) -> std::io::Result<Vec<(&'static str, PathBuf)>> {
    // A valid crate root so rust-analyzer loads the project like a real one.
    fs::create_dir_all(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "pub mod medium;\n")?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )?;
    for dir in 0..20 {
        let path = root.join(format!("src/module_{dir:02}"));
        fs::create_dir_all(&path)?;
        for file in 0..25 {
            let (ext, unit) = if file % 2 == 0 {
                ("rs", RUST_UNIT)
            } else {
                ("ts", TS_UNIT)
            };
            fs::write(
                path.join(format!("file_{file:02}.{ext}")),
                source(unit, 2_000),
            )?;
        }
    }
    for excluded in ["target/debug/deps", "node_modules/pkg"] {
        let path = root.join(excluded);
        fs::create_dir_all(&path)?;
        fs::write(path.join("ignored.rs"), "fn ignored() {}")?;
    }
    let files = [
        (
            "rust_small_2KB",
            root.join("src/module_00/file_00.rs"),
            RUST_UNIT,
            0,
        ),
        (
            "rust_medium_100KB",
            root.join("src/medium.rs"),
            RUST_UNIT,
            100_000,
        ),
        (
            "rust_900KB_near_syntax_limit",
            root.join("src/near_limit.rs"),
            RUST_UNIT,
            900_000,
        ),
        (
            "rust_large_2MB",
            root.join("src/large.rs"),
            RUST_UNIT,
            2_000_000,
        ),
        (
            "ts_medium_100KB",
            root.join("src/medium.ts"),
            TS_UNIT,
            100_000,
        ),
        (
            "ts_large_2MB",
            root.join("src/large.ts"),
            TS_UNIT,
            2_000_000,
        ),
        (
            "text_1MB",
            root.join("notes.txt"),
            "plain words for plain text files\n",
            1_000_000,
        ),
    ];
    let mut out = Vec::new();
    for (name, path, unit, size) in files {
        if size > 0 {
            fs::write(&path, source(unit, size))?;
        }
        out.push((name, path));
    }
    Ok(out)
}

fn fake_server() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe
        .parent()?
        .join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    path.exists().then_some(path)
}

fn new_ide(config: &Path, server: Option<ServerConfig>) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.server_overrides = vec![(LanguageId::new("rust"), server)];
    Ide::new(options)
}

fn wait_running(
    ide: &mut Ide,
    doc: ide_core::documents::DocumentId,
    timeout: Duration,
) -> Option<Duration> {
    let started = Instant::now();
    while started.elapsed() < timeout {
        ide.poll(Instant::now());
        if let SemanticStatus::Service {
            state: ServiceState::Running,
            ..
        } = ide.language_status(doc).semantic
        {
            return Some(started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

fn memory_json(label: &str) -> Value {
    match process_tree_memory(std::process::id()) {
        Some(tree) => json!({
            "name": label,
            "processes": tree.processes.len(),
            "rss_mib": tree.total_rss_kib() as f64 / 1024.0,
            "pss_mib": tree.total_pss_kib().map(|k| k as f64 / 1024.0),
            "by_process": tree.processes.iter().map(|p| json!({"name": p.name, "rss_mib": p.rss_kib as f64 / 1024.0, "pss_mib": p.pss_kib.map(|k| k as f64 / 1024.0)})).collect::<Vec<_>>(),
        }),
        // No process table to walk (Windows, macOS): this process alone.
        None => match own_usage() {
            Some(own) => json!({
                "name": label,
                "processes": 1,
                "own": serde_json::from_str::<Value>(&own.measures_json()).unwrap_or_default(),
            }),
            None => json!({ "name": label, "unsupported_platform": true }),
        },
    }
}

fn main() -> Result<(), String> {
    let options = parse_options()?;
    let n = options.iterations;
    if let Some(fixture) = &options.polyglot {
        let mut results = Vec::new();
        let mut memory = Vec::new();
        let mut notes = Vec::new();
        polyglot::run(fixture, n, &mut results, &mut memory, &mut notes)?;
        return report(&options, results, memory, notes);
    }
    if options.extension_baseline {
        let (results, memory, notes) = extension_baseline::run(n)?;
        return report(&options, results, memory, notes);
    }
    if let Some(repository) = &options.setup {
        println!("{}", setup_summary::run(repository)?);
        return Ok(());
    }
    if options.appearance {
        let (results, memory, notes) = appearance_workload::run(n)?;
        return report(&options, results, memory, notes);
    }
    if let Some(plan) = &options.operations {
        let config = tempfile::tempdir().map_err(|e| e.to_string())?;
        let out = operations_workload::run(plan, config.path())?;
        return report(&options, out.results, out.memory, out.notes);
    }
    if let Some(plan) = &options.corpus {
        let config = tempfile::tempdir().map_err(|e| e.to_string())?;
        let out = corpus::run(plan, config.path())?;
        return report(&options, out.results, out.memory, out.notes);
    }
    if options.decorations {
        let (results, memory, notes) = decoration_workload::run(n)?;
        return report(&options, results, memory, notes);
    }
    if options.conversations {
        let (results, memory, notes) = conversation_workload::run(n)?;
        return report(&options, results, memory, notes);
    }
    if let Some(repository) = &options.guidance {
        let (results, memory, notes) = guidance_workload::run(n, repository)?;
        return report(&options, results, memory, notes);
    }
    if let Some(count) = options.extensions {
        return extensions_memory(count);
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path().join("sample");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let config = dir.path().join("config");
    let files = generate_workspace(&root).map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    let mut memory = Vec::new();
    memory.push(memory_json("process baseline (before Ide)"));

    // Workspace open: construct a session and list the root (fresh Ide each time).
    let mut samples = measure(n, || {
        let mut ide = new_ide(&config, None);
        ide.open_workspace(&root).expect("open workspace");
    });
    results.push(summarize("ide_new_plus_workspace_open", &mut samples));

    let mut ide = new_ide(&config, None);
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    memory.push(memory_json("after workspace open (no documents)"));

    // Memory of open documents before any other benchmark churns the allocator.
    {
        let small: Vec<_> = files
            .iter()
            .filter(|(name, _)| !name.contains("2MB") && !name.contains("900KB"))
            .collect();
        let ids: Vec<_> = small
            .iter()
            .map(|(_, path)| ide.open_file(path).expect("open"))
            .collect();
        memory.push(memory_json("small/medium files + 1 MB text open (fresh)"));
        let near = files
            .iter()
            .find(|(name, _)| name.starts_with("rust_900KB"))
            .expect("near limit");
        let near_id = ide.open_file(&near.1).map_err(|e| e.to_string())?;
        memory.push(memory_json("  + one 900 KB Rust file (syntax tree)"));
        let large = files
            .iter()
            .find(|(name, _)| *name == "rust_large_2MB")
            .expect("large");
        let large_id = ide.open_file(&large.1).map_err(|e| e.to_string())?;
        memory.push(memory_json("  + one 2 MB Rust file (over syntax limit)"));
        for id in ids.into_iter().chain([near_id, large_id]) {
            ide.close_document(id, true).map_err(|e| e.to_string())?;
        }
        memory.push(memory_json(
            "after closing them (allocator may retain pages)",
        ));
    }

    // File open: read + decode + language detection + full parse. Close between runs.
    for (name, path) in &files {
        let mut samples = measure(n, || {
            let id = ide.open_file(path).expect("open file");
            ide.close_document(id, true).expect("close");
        });
        results.push(summarize(&format!("open_file_{name}"), &mut samples));
    }

    // Keep everything open for the remaining measurements.
    let ids: Vec<_> = files
        .iter()
        .map(|(name, path)| (*name, ide.open_file(path).expect("open")))
        .collect();
    memory.push(memory_json("all sample files open, no language server"));

    // Typing in the middle of medium and large Rust files (incremental parse included).
    for (name, id) in ids.iter().filter(|(name, _)| {
        name.starts_with("rust_medium")
            || name.starts_with("rust_900KB")
            || name.starts_with("rust_large")
            || name.starts_with("ts_large")
    }) {
        // Type at the end of a comment in the middle of the file: realistic and
        // keeps the code valid. Invalid code (error recovery) is measured below.
        let doc = &ide.document(*id).expect("open").text;
        let middle = doc.len_lines() / 2;
        let comment_line = (middle..doc.len_lines())
            .find(|l| doc.line(*l).is_some_and(|s| s.to_string().contains("// ")))
            .unwrap_or(middle);
        let offset = doc.line_to_char(comment_line) + doc.line_len_chars(comment_line);
        ide.set_selection(*id, Selection::caret(offset));
        let mut samples = Vec::with_capacity(500);
        let mut reparse = Vec::with_capacity(500);
        for i in 0..500 {
            let ch = if i % 7 == 6 { " " } else { "x" };
            let started = Instant::now();
            ide.edit(*id, EditCommand::Type(ch.into()));
            samples.push(started.elapsed());
            // The reparse runs on the syntax worker; wait (outside the
            // measured keystroke) to record how long it took there.
            ide.wait_for_syntax(Duration::from_secs(5));
            if let Some(d) = ide.syntax_parse_time(*id) {
                reparse.push(d);
            }
        }
        results.push(summarize(&format!("type_char_{name}"), &mut samples));
        if !reparse.is_empty() {
            results.push(summarize(
                &format!("  of_which_incremental_reparse_{name}"),
                &mut reparse,
            ));
        }
        let mut samples = measure(n, || {
            ide.edit(*id, EditCommand::Backspace);
        });
        results.push(summarize(&format!("backspace_{name}"), &mut samples));
        for _ in 0..(500 - n) {
            ide.edit(*id, EditCommand::Backspace);
        }
        let mut samples = measure(n, || {
            ide.undo(*id);
            ide.redo(*id);
        });
        results.push(summarize(&format!("undo_plus_redo_{name}"), &mut samples));

        // Typing that breaks the syntax (exercises Tree-sitter error recovery).
        let doc = &ide.document(*id).expect("open").text;
        let line = doc.len_lines() / 3;
        let offset = doc.position_to_char(TextPosition::new(line, 4));
        ide.set_selection(*id, Selection::caret(offset));
        let mut samples = Vec::with_capacity(100);
        for _ in 0..100 {
            let started = Instant::now();
            ide.edit(*id, EditCommand::Type("x".into()));
            samples.push(started.elapsed());
        }
        results.push(summarize(
            &format!("type_char_invalid_code_{name}"),
            &mut samples,
        ));
        for _ in 0..100 {
            ide.undo(*id);
        }
    }

    // What the editor asks for on every frame/tab switch: 60 visible lines of
    // syntax spans and decorations. Alternate between documents. Highlights
    // come from the worker, so this measures mapping and lookup only.
    ide.wait_for_syntax(Duration::from_secs(10));
    let mut samples = Vec::new();
    for i in 0..n * ids.len() {
        let (_, id) = ids[i % ids.len()];
        let lines = ide.document(id).expect("open").text.len_lines();
        let first = (i * 7919) % lines.saturating_sub(60).max(1);
        let started = Instant::now();
        let spans = ide.syntax_spans(id, first..first + 60);
        let decorations = ide.decorations(id, first..first + 60);
        samples.push(started.elapsed());
        std::hint::black_box((spans, decorations));
    }
    results.push(summarize("switch_document_visible_60_lines", &mut samples));

    // Large-file caret movement.
    let (_, large) = ids
        .iter()
        .find(|(name, _)| *name == "rust_large_2MB")
        .expect("large");
    let mut samples = measure(n, || {
        ide.move_caret(*large, Movement::DocumentEnd, false);
        ide.move_caret(*large, Movement::DocumentStart, false);
        ide.move_caret(*large, Movement::PageDown(50), false);
    });
    results.push(summarize("caret_moves_rust_large_2MB", &mut samples));

    // Agent listing and search on the scan pool, start to result
    // (advisory; no threshold).
    for (name, tool, args) in [
        (
            "agent_list_files_workspace",
            "sorite__list_files__v1",
            json!({}),
        ),
        (
            "agent_search_text_no_match",
            "sorite__search_text__v1",
            json!({"query": "no_such_text_anywhere"}),
        ),
    ] {
        let mut samples = measure(n, || {
            agent_scan(&mut ide, tool, args.clone());
        });
        results.push(summarize(name, &mut samples));
    }
    memory.push(memory_json("after agent listing and search"));

    // AW-012: what revision tracking and writer ownership cost a run
    // (advisory). A read notes the file's revision; a state-changing
    // step checks every noted file without reading any; a writer start
    // checks its folders against every other writer.
    {
        // Measures the cost of a call, not the per-minute policy a real
        // run is held to.
        ide.set_capability_caller_limits(ide_core::capabilities::CallerLimits {
            max_in_flight: 4,
            max_per_minute: usize::MAX,
        });
        let mut state = ide_core::ai_tools::AgentTools::new("perf");
        // The 500 generated 2 KB module files.
        let base = root.as_path();
        let readable: Vec<PathBuf> = (0..20)
            .flat_map(|dir| {
                (0..25).map(move |file| {
                    let ext = if file % 2 == 0 { "rs" } else { "ts" };
                    base.join(format!("src/module_{dir:02}/file_{file:02}.{ext}"))
                })
            })
            .collect();
        let mut samples = measure(n, || {
            for path in readable.iter().take(8) {
                agent_read(&mut ide, &mut state, &root, path);
            }
        });
        results.push(summarize(
            "agent_read_range_8_files_with_revisions",
            &mut samples,
        ));
        // Fill the vector past its bound: it keeps 256 files and counts
        // the rest as dropped.
        for path in &readable {
            agent_read(&mut ide, &mut state, &root, path);
        }
        let tracked = state.revisions().files();
        let mut samples = measure(n, || {
            std::hint::black_box(ide.agent_staleness(&[], state.revisions()));
        });
        results.push(summarize(
            &format!("agent_staleness_check_{tracked}_files"),
            &mut samples,
        ));
        let all = ide.agent_ownership_of_all();
        let one = ide
            .agent_ownership(&[root.join("src")])
            .map_err(|e| e.to_string())?;
        let mut samples = measure(n, || {
            std::hint::black_box(ide.agent_overlap(&all, &one));
        });
        results.push(summarize("agent_writer_overlap_check", &mut samples));
        results.push(json!({
            "name": "agent_revision_vector_bound",
            "files_tracked": tracked,
            "files_dropped": state.revisions().dropped(),
        }));
        memory.push(memory_json("after agent revision tracking at its bound"));
    }

    // Language-service activation with the deterministic fake server.
    let mut notes = Vec::new();
    match fake_server() {
        Some(server) => {
            let mut samples = Vec::new();
            for i in 0..n.min(10) {
                let mut ide = new_ide(&config, Some(ServerConfig { id: "rust-analyzer".into(), command: server.clone(), args: Vec::new(), settings: None, inherit_env: Vec::new(), runtimes: Vec::new(), runtime_gap: None, env: Vec::new(), initialization_options: None, approved: None, client_commands: Vec::new(), startup: None, save_check: None, readiness: ide_core::languages::lsp::ServerReadiness::Running }));
                ide.open_workspace(&root).map_err(|e| e.to_string())?;
                ide.set_workspace_trust(true).map_err(|e| e.to_string())?;
                let started = Instant::now();
                let id = ide.open_file(&files[0].1).map_err(|e| e.to_string())?;
                if wait_running(&mut ide, id, Duration::from_secs(10)).is_some() {
                    samples.push(started.elapsed());
                }
                if i == 0 {
                    // Ten more Rust files share the same service.
                    for (_, path) in files.iter().filter(|(name, _)| name.starts_with("rust")) {
                        ide.open_file(path).map_err(|e| e.to_string())?;
                    }
                    notes.push(format!("fake server: {} process(es) for {} open Rust documents", ide.services_spawned(), ide.documents().filter(|d| d.language.as_str() == "rust").count()));
                    memory.push(memory_json("all files open + fake language server"));
                }
                ide.set_workspace_trust(false).map_err(|e| e.to_string())?;
            }
            results.push(summarize("lsp_activation_fake_server_to_running", &mut samples));
        }
        None => notes.push("fake server binary not found next to sorite-perf; build it with `cargo build --release -p ide-languages --bin ide-fake-lsp`".into()),
    }

    if options.rust_analyzer {
        let mut ide = new_ide(
            &config,
            Some(ServerConfig::new("rust-analyzer", "rust-analyzer", &[])),
        );
        ide.open_workspace(&root).map_err(|e| e.to_string())?;
        ide.set_workspace_trust(true).map_err(|e| e.to_string())?;
        let started = Instant::now();
        let id = ide.open_file(&files[1].1).map_err(|e| e.to_string())?;
        match wait_running(&mut ide, id, Duration::from_secs(120)) {
            Some(elapsed) => {
                results.push(json!({"name": "lsp_activation_rust_analyzer_to_running", "samples": 1, "median_ms": elapsed.as_secs_f64() * 1000.0}));
                // Let indexing settle, then measure the whole tree.
                let settle = Instant::now();
                while settle.elapsed() < Duration::from_secs(20) {
                    ide.poll(Instant::now());
                    std::thread::sleep(Duration::from_millis(50));
                }
                memory.push(memory_json("medium file open + rust-analyzer after 20 s"));
                notes.push(format!(
                    "rust-analyzer total wall time measured: {:.1} s",
                    started.elapsed().as_secs_f64()
                ));
            }
            None => notes.push(
                "rust-analyzer did not reach running state within 120 s (is it installed?)".into(),
            ),
        }
        ide.shutdown();
    }

    report(&options, results, memory, notes)
}

/// One `sorite.read_range` call by the run whose state is `state`.
fn agent_read(ide: &mut Ide, state: &mut ide_core::ai_tools::AgentTools, root: &Path, path: &Path) {
    use ide_core::ai::tools::{ToolHost, ToolStart};
    let tools = ide_core::capabilities::builtin_tool_registry();
    let relative = path
        .strip_prefix(root)
        .expect("under the root")
        .to_string_lossy()
        .replace('\\', "/");
    let (def, input) = tools
        .parse(&ide_core::ai::ToolCall {
            id: "perf".into(),
            name: "sorite__read_range__v1".into(),
            arguments: json!({"path": relative, "start_line": 1, "end_line": 40}),
        })
        .expect("valid call");
    let mut session = ide_core::ai_tools::ToolSession { ide, tools: state };
    match session.start_tool(1, &input, &def.limits, None) {
        Ok(ToolStart::Done(_)) => {}
        Ok(ToolStart::Pending) => loop {
            session.ide.wait_for_background(Duration::from_millis(5));
            if session.poll_tool(1).is_some() {
                return;
            }
        },
        Err(err) => panic!("{err:?}"),
    }
}

/// One agent tool call through the core's tool host, waited for.
fn agent_scan(ide: &mut Ide, tool: &str, args: Value) {
    use ide_core::ai::tools::{ToolHost, ToolStart};
    let tools = ide_core::capabilities::builtin_tool_registry();
    let (def, input) = tools
        .parse(&ide_core::ai::ToolCall {
            id: "perf".into(),
            name: tool.into(),
            arguments: args,
        })
        .expect("valid call");
    let mut state = ide_core::ai_tools::AgentTools::new("perf");
    let mut session = ide_core::ai_tools::ToolSession {
        ide,
        tools: &mut state,
    };
    match session.start_tool(1, &input, &def.limits, None) {
        Ok(ToolStart::Pending) => loop {
            session.ide.wait_for_background(Duration::from_millis(5));
            if let Some(result) = session.poll_tool(1) {
                result.expect("scan");
                return;
            }
        },
        Ok(ToolStart::Done(_)) => {}
        Err(err) => panic!("{err:?}"),
    }
}

fn report(
    options: &Options,
    results: Vec<Value>,
    memory: Vec<Value>,
    notes: Vec<String>,
) -> Result<(), String> {
    let n = options.iterations;
    let report = json!({
        "tool": "sorite-perf",
        "version": env!("CARGO_PKG_VERSION"),
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "iterations": n,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "results": results,
        "memory": memory,
        "notes": notes,
    });
    if options.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "sorite-perf {} ({} build, {} iterations, {} CPUs)",
            env!("CARGO_PKG_VERSION"),
            report["build"].as_str().unwrap_or("?"),
            n,
            report["cpus"]
        );
        println!(
            "{:<46} {:>8} {:>10} {:>10} {:>10}",
            "scenario", "samples", "median ms", "p95 ms", "max ms"
        );
        for r in report["results"].as_array().into_iter().flatten() {
            println!(
                "{:<46} {:>8} {:>10.3} {:>10} {:>10}",
                r["name"].as_str().unwrap_or(""),
                r["samples"],
                r["median_ms"].as_f64().unwrap_or(0.0),
                r["p95_ms"]
                    .as_f64()
                    .map_or("-".into(), |v| format!("{v:.3}")),
                r["max_ms"]
                    .as_f64()
                    .map_or("-".into(), |v| format!("{v:.3}")),
            );
        }
        println!("\nmemory (whole process tree):");
        for m in report["memory"].as_array().into_iter().flatten() {
            println!(
                "  {:<46} rss {:>7.1} MiB  pss {:>7} MiB  processes {}",
                m["name"].as_str().unwrap_or(""),
                m["rss_mib"].as_f64().unwrap_or(0.0),
                m["pss_mib"]
                    .as_f64()
                    .map_or("-".into(), |v| format!("{v:.1}")),
                m["processes"]
            );
        }
        for note in report["notes"].as_array().into_iter().flatten() {
            println!("note: {}", note.as_str().unwrap_or(""));
        }
    }
    Ok(())
}

/// Phase 3A budget B-4: whole-tree memory of a session with `count`
/// installed format 4 declarative extensions (one command and one
/// decoration each, like the bundled TODO example) that stay inactive:
/// each activates only on its own command, which nothing runs. Run once per
/// count in a fresh process; the difference between counts is the retained
/// cost per inactive extension.
fn extensions_memory(count: usize) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let config = dir.path().join("config");
    let root = dir.path().join("empty");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for i in 0..count {
        let ext = config.join("extensions").join(format!("synthetic-{i:03}"));
        fs::create_dir_all(&ext).map_err(|e| e.to_string())?;
        fs::write(
            ext.join("extension.toml"),
            format!(
                "manifest_version = 4\nid = \"perf.synthetic-{i:03}\"\nname = \"Synthetic {i}\"\n\
                 version = \"0.1.0\"\npublisher = \"perf\"\n\
                 description = \"Synthetic declarative extension for memory measurement.\"\n\
                 activation = [\"onCommand:insert\"]\n\n[host]\napi = \"^0.1\"\n\n\
                 [[contributes.decorations]]\nid = \"markers\"\npattern = \"\\\\bMARK{i}\\\\b\"\nstyle = \"warning\"\n\n\
                 [[contributes.commands]]\nid = \"insert\"\ntitle = \"Insert marker {i}\"\n\
                 action = {{ insert_text = \"MARK{i}\" }}\n"
            ),
        )
        .map_err(|e| e.to_string())?;
    }
    let before = memory_json("process baseline (before Ide)");
    let mut ide = new_ide(&config, None);
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(500));
    let after = memory_json("session with an empty folder");
    let synthetic =
        |e: &&ide_core::extensions::ExtensionRecord| e.id.starts_with("perf.synthetic-");
    let records = ide.extensions().records();
    let installed = records
        .iter()
        .filter(synthetic)
        .filter(|e| e.is_enabled())
        .count();
    let active = records
        .iter()
        .filter(synthetic)
        .filter(|e| e.is_active())
        .count();
    println!(
        "{}",
        json!({"extensions": count, "installed": installed, "active": active, "memory": [before, after]})
    );
    drop(ide);
    Ok(())
}
