//! P4H-019 measurement: an agent's text search in a folder, without and
//! with the text index, as every agent asks it (the shared tool). Prints one
//! JSON line for each query. Linux only; the folder is read, never written.
//! `cargo run --release -p ide-core --features testing --example agent_search -- FOLDER WORD…`
//! A word may be `/pattern/` and `@unsaved` edits a document without saving.

use std::time::{Duration, Instant};

use ide_core::ai::ToolCall;
use ide_core::ai::tools::{ToolHost, ToolOutput, ToolStart};
use ide_core::ai_tools::{AgentTools, ToolSession};
use ide_core::config::ConfigPaths;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use serde_json::{Value, json};

const RUNS: usize = 7;
const UNSAVED: &str = "sorite_measure_unsaved";

fn number(file: &str, name: &str) -> u64 {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let line = text.lines().find_map(|l| l.strip_prefix(name));
    line.and_then(|l| l.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

/// Processor time of this process, in milliseconds: its threads' run time.
fn cpu_ms() -> f64 {
    let tasks = std::fs::read_dir("/proc/self/task").into_iter().flatten();
    let ns: u64 = tasks
        .flatten()
        .map(|t| number(&t.path().join("schedstat").to_string_lossy(), ""))
        .sum();
    ns as f64 / 1e6
}

fn search(s: &mut ToolSession<'_>, id: u64, query: &Value) -> ToolOutput {
    let registry = ide_core::capabilities::builtin_tool_registry();
    let (def, input) = registry
        .parse(&ToolCall {
            id: format!("c{id}"),
            name: "sorite__search_text__v1".into(),
            arguments: query.clone(),
        })
        .expect("the search tool");
    match s.start_tool(id, &input, &def.limits, None) {
        Ok(ToolStart::Done(out)) => return out,
        Ok(_) => {}
        Err(e) => panic!("{e:?}"),
    }
    loop {
        s.ide.wait_for_background(Duration::from_millis(1));
        if let Some(result) = s.poll_tool(id) {
            return result.expect("a result");
        }
    }
}

fn measure(ide: &mut Ide, index: bool, words: &[String]) {
    let mut tools = AgentTools::new("m");
    let mut s = ToolSession {
        ide,
        tools: &mut tools,
    };
    let mut id = 0;
    for word in words {
        let pattern = word.strip_prefix('/').and_then(|w| w.strip_suffix('/'));
        let query = match (word.as_str(), pattern) {
            ("@unsaved", _) => json!({"query": UNSAVED}),
            (_, Some(p)) => json!({"query": p, "regex": true}),
            (w, None) => json!({"query": w}),
        };
        let mut times = Vec::new();
        let (mut cpu, mut read) = (0.0, 0);
        let mut last = None;
        for _ in 0..RUNS {
            id += 1;
            let (c, r) = (cpu_ms(), number("/proc/self/io", "rchar:"));
            let t = Instant::now();
            last = Some(search(&mut s, id, &query));
            times.push(t.elapsed().as_secs_f64() * 1e3);
            cpu += cpu_ms() - c;
            read = number("/proc/self/io", "rchar:") - r;
        }
        times.sort_by(f64::total_cmp);
        let last = last.expect("ran");
        let notes: Vec<&str> = last
            .content
            .lines()
            .filter(|l| l.starts_with('('))
            .collect();
        println!(
            "{}",
            json!({
                "index": index, "query": word, "median_ms": times[RUNS / 2], "max_ms": times[RUNS - 1],
                "cpu_ms": cpu / RUNS as f64, "read_kib": read / 1024, "matches": last.items,
                "bytes_out": last.content.len(), "truncated": last.truncated, "notes": notes,
                "rss_mib": number("/proc/self/status", "VmRSS:") / 1024,
            })
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next().expect("a folder");
    let words: Vec<String> = args.collect();
    let config = tempfile::tempdir().expect("a temporary folder");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.path().to_owned())));
    ide.set_text_index(false).expect("switched off");
    let root = ide_core::workspace::canonicalize(folder.as_ref()).expect("the folder");
    ide.open_workspace(&root).expect("opened");
    let file = std::fs::read_dir(&root)
        .expect("listed")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "md"));
    if let Some(doc) = file.and_then(|f| ide.open_file(&f).ok()) {
        ide.edit(doc, EditCommand::Type(format!("{UNSAVED}\n")));
    }
    let settle = |ide: &mut Ide| {
        while !ide.indexing_idle() {
            ide.wait_for_background(Duration::from_millis(20));
            ide.poll(Instant::now());
        }
    };
    settle(&mut ide);
    measure(&mut ide, false, &words);
    let (c, t) = (cpu_ms(), Instant::now());
    ide.set_text_index(true).expect("switched on");
    settle(&mut ide);
    println!(
        "{}",
        json!({"built_ms": t.elapsed().as_secs_f64() * 1e3, "cpu_ms": cpu_ms() - c})
    );
    measure(&mut ide, true, &words);
}
