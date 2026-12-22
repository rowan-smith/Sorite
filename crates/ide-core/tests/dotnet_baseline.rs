//! The csharp-ls baseline for the .NET intelligence architecture proposal
//! (ADR 0108): startup, first semantic result, warm queries, an
//! incremental update, idle overhead, and the language server's whole
//! process tree (memory and CPU), through the core as the product uses it.
//!
//! Opt-in and advisory: needs the .NET SDK, csharp-ls on `PATH` and a
//! restored solution named by `SORITE_DOTNET_BASELINE` (a folder),
//! `SORITE_DOTNET_FILE` (a file in it) and `SORITE_DOTNET_SYMBOL` (a name
//! in that file to hover). Prints one line of results; asserts only that
//! each step answered.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::lsp::ServiceState;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions, SemanticStatus};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn poll_until(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + limit;
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The server's process tree: CPU nanoseconds, RSS and PSS (KiB), and how
/// many processes.
fn tree(pid: u32) -> (u64, u64, Option<u64>, usize) {
    let (samples, _) = ide_core::metrics::sample_tree(pid, 256).unwrap_or_default();
    let cpu = samples.iter().filter_map(|s| s.cpu_ns).sum();
    let rss = samples.iter().filter_map(|s| s.rss_kib).sum();
    let pss = samples.iter().map(|s| s.pss_kib).sum();
    (cpu, rss, pss, samples.len())
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

fn percentile(sorted: &[Duration], p: usize) -> u128 {
    ms(sorted[(sorted.len() * p / 100).min(sorted.len() - 1)])
}

#[test]
#[ignore = "requires the .NET SDK, csharp-ls and a restored solution (SORITE_DOTNET_BASELINE)"]
fn csharp_ls_baseline() {
    let (Some(folder), Some(file), Some(symbol)) = (
        env("SORITE_DOTNET_BASELINE"),
        env("SORITE_DOTNET_FILE"),
        env("SORITE_DOTNET_SYMBOL"),
    ) else {
        eprintln!(
            "SORITE_DOTNET_BASELINE, SORITE_DOTNET_FILE or SORITE_DOTNET_SYMBOL not set: skipped"
        );
        return;
    };
    let folder = ide_core::workspace::canonicalize(&PathBuf::from(folder)).unwrap();
    let config = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.path())));
    ide.open_workspace(&folder).unwrap();
    ide.set_workspace_trust(true).unwrap();

    let opened = Instant::now();
    let doc = ide.open_file(&folder.join(&file)).unwrap();
    poll_until(
        &mut ide,
        "the server",
        Duration::from_secs(600),
        |ide| match ide.language_status(doc).semantic {
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            } => true,
            SemanticStatus::Service {
                state: ServiceState::Failed { message },
                ..
            } => panic!("csharp-ls failed: {message}"),
            _ => false,
        },
    );
    let running = opened.elapsed();
    let pid = ide
        .service_statuses()
        .into_iter()
        .find(|s| s.state == ServiceState::Running)
        .and_then(|s| s.pid)
        .expect("a server pid");

    // First semantic result: a hover on the symbol that names it.
    let text = ide.document(doc).unwrap().text.text().to_string();
    // The first use outside a comment line.
    let byte = text
        .match_indices(&symbol)
        .map(|(i, _)| i)
        .find(|i| {
            let line_start = text[..*i].rfind('\n').map_or(0, |n| n + 1);
            !text[line_start..*i].trim_start().starts_with("//")
        })
        .expect("the symbol in the file, outside a comment");
    let at = ide.document(doc).unwrap().text.byte_to_char(byte) + 1;
    let hover = |ide: &mut Ide, limit: Duration| -> Option<Duration> {
        ide.clear_hover();
        let started = Instant::now();
        ide.request_hover(doc, at).ok()?;
        while started.elapsed() < limit {
            ide.poll(Instant::now());
            if let Some(h) = ide.hover() {
                if h.text.contains(&symbol) {
                    return Some(started.elapsed());
                }
                if std::env::var_os("SORITE_DOTNET_DEBUG").is_some() {
                    eprintln!("hover without the symbol: {}", h.text);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    };
    let mut first = None;
    while first.is_none() {
        assert!(
            opened.elapsed() < Duration::from_secs(900),
            "no hover answered"
        );
        first = hover(&mut ide, Duration::from_secs(10)).map(|_| opened.elapsed());
    }
    let first = first.unwrap();
    let (load_cpu, ..) = tree(pid);

    // Warm queries.
    let mut warm: Vec<Duration> = (0..21)
        .filter_map(|_| hover(&mut ide, Duration::from_secs(30)))
        .collect();
    assert!(warm.len() >= 15, "warm hovers answered: {}", warm.len());
    warm.sort();

    // An incremental update: a type error added at the end of the file,
    // until the server reports it.
    let lines = ide.document(doc).unwrap().text.text().lines().count();
    let end = ide.document(doc).unwrap().text.len_chars();
    ide.set_selection(doc, Selection::new(end, end));
    let edited = Instant::now();
    ide.edit(
        doc,
        EditCommand::Insert("\nclass SoriteProbe { void M() { int x = \"text\"; } }\n".into()),
    );
    poll_until(
        &mut ide,
        "the new diagnostic",
        Duration::from_secs(120),
        |ide| {
            let d = ide.document(doc).unwrap();
            d.diagnostics
                .iter()
                .any(|x| d.text.char_to_position(x.range.start).line >= lines)
        },
    );
    let incremental = edited.elapsed();

    // Idle: 30 s with nothing asked, then memory.
    let (cpu_before, ..) = tree(pid);
    let idle_from = Instant::now();
    while idle_from.elapsed() < Duration::from_secs(30) {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(100));
    }
    let (cpu_after, rss, pss, processes) = tree(pid);
    let idle_cpu = (cpu_after - cpu_before) as f64 / idle_from.elapsed().as_nanos() as f64 * 100.0;

    println!(
        "csharp-ls baseline: folder={} running_ms={} first_hover_ms={} load_cpu_s={:.1} warm_hover_p50_ms={} warm_hover_p95_ms={} incremental_diagnostic_ms={} idle_cpu_pct={:.2} tree_processes={} tree_rss_mib={} tree_pss_mib={}",
        folder.display(),
        ms(running),
        ms(first),
        load_cpu as f64 / 1e9,
        percentile(&warm, 50),
        percentile(&warm, 95),
        ms(incremental),
        idle_cpu,
        processes,
        rss / 1024,
        pss.map_or("n/a".into(), |p| (p / 1024).to_string()),
    );
}
