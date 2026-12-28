//! The C# language server measurements of the .NET intelligence
//! architecture (ADR 0108): csharp-ls, the baseline, and Microsoft's
//! unmodified Roslyn language server, through the core as the product
//! uses each: startup, first semantic result, warm queries, incremental
//! updates, idle overhead, reclamation when the last file closes, and the
//! server's whole process tree (memory and CPU).
//!
//! Opt-in and advisory: needs the .NET SDK, the server on `PATH` and a
//! restored solution named by `SORITE_DOTNET_BASELINE` (a folder),
//! `SORITE_DOTNET_FILE` (a file in it) and `SORITE_DOTNET_SYMBOL` (a name
//! in that file to hover). `SORITE_DOTNET_SERVER=roslyn` measures the
//! Roslyn server, and `SORITE_DOTNET_HOVERS=1` also hovers while the first
//! search runs. Prints one line of results; asserts only that each step
//! answered. Run one at a time on an otherwise idle machine.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::lsp::semantic::{CompletionTrigger, SemanticOp};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions, SemanticStatus};

const IDLE: Duration = Duration::from_secs(30);
const QUERIES: usize = 21;
const SEARCHES: usize = 5;
const EDITS: usize = 7;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// What the server's process tree used: sampled while waiting, so the
/// peak of a load that starts and ends helper processes is seen.
#[derive(Debug, Default)]
struct Tree {
    pid: Option<u32>,
    cpu_ns: u64,
    rss_kib: u64,
    pss_kib: Option<u64>,
    processes: usize,
    peak_rss_kib: u64,
    peak_processes: usize,
    /// CPU of each process seen, by id, so an ended helper still counts.
    cpu_by_pid: std::collections::BTreeMap<u32, u64>,
    sampled: Option<Instant>,
}

impl Tree {
    fn sample(&mut self, ide: &Ide) {
        self.pid = ide.service_statuses().into_iter().find_map(|s| s.pid);
        let Some(pid) = self.pid else { return };
        let (samples, _) = ide_core::metrics::sample_tree(pid, 256).unwrap_or_default();
        for s in &samples {
            if let Some(cpu) = s.cpu_ns {
                self.cpu_by_pid.insert(s.pid, cpu);
            }
        }
        self.cpu_ns = self.cpu_by_pid.values().sum();
        self.rss_kib = samples.iter().filter_map(|s| s.rss_kib).sum();
        self.pss_kib = samples.iter().map(|s| s.pss_kib).sum();
        self.processes = samples.len();
        self.peak_rss_kib = self.peak_rss_kib.max(self.rss_kib);
        self.peak_processes = self.peak_processes.max(self.processes);
        self.sampled = Some(Instant::now());
    }

    fn sample_every(&mut self, ide: &Ide, every: Duration) {
        if self.sampled.is_none_or(|t| t.elapsed() >= every) {
            self.sample(ide);
        }
    }
}

fn ms(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1e3)
}

fn percentile(times: &mut [Duration], p: usize) -> String {
    times.sort();
    ms(times[(times.len() * p / 100).min(times.len() - 1)])
}

/// Poll in a tight loop until `done`; how long it took.
fn timed(
    ide: &mut Ide,
    limit: Duration,
    mut done: impl FnMut(&mut Ide) -> bool,
) -> Option<Duration> {
    let started = Instant::now();
    while started.elapsed() < limit {
        ide.poll(Instant::now());
        if done(ide) {
            return Some(started.elapsed());
        }
        ide.wait_for_background(Duration::from_micros(500));
    }
    None
}

fn state(ide: &Ide, doc: DocumentId) -> Option<ServiceState> {
    match ide.language_status(doc).semantic {
        SemanticStatus::Service { state, .. } => Some(state),
        _ => None,
    }
}

/// Open `path` and wait for a hover naming `symbol` at its first use:
/// when the server was running, and when it answered.
fn first_answer(
    ide: &mut Ide,
    path: &std::path::Path,
    symbol: &str,
    tree: &mut Tree,
) -> (DocumentId, usize, Duration, Duration) {
    let opened = Instant::now();
    let doc = ide.open_file(path).unwrap();
    let mut running = None;
    while running.is_none() {
        assert!(
            opened.elapsed() < Duration::from_secs(900),
            "the server never ran"
        );
        ide.poll(Instant::now());
        match state(ide, doc) {
            Some(ServiceState::Running) => running = Some(opened.elapsed()),
            Some(ServiceState::Failed { message }) => panic!("the server failed: {message}"),
            _ => {}
        }
        tree.sample_every(ide, Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(2));
    }
    let text = ide.document(doc).unwrap().text.text().to_string();
    // The first use outside a comment line.
    let byte = text
        .match_indices(symbol)
        .map(|(i, _)| i)
        .find(|i| {
            let line_start = text[..*i].rfind('\n').map_or(0, |n| n + 1);
            !text[line_start..*i].trim_start().starts_with("//")
        })
        .expect("the symbol in the file, outside a comment");
    let at = ide.document(doc).unwrap().text.byte_to_char(byte) + 1;
    loop {
        assert!(
            opened.elapsed() < Duration::from_secs(900),
            "no hover answered"
        );
        ide.clear_hover();
        let asked = ide.request_hover(doc, at).is_ok();
        let answered = timed(ide, Duration::from_millis(500), |ide| {
            tree.sample_every(ide, Duration::from_millis(200));
            ide.hover().is_some_and(|h| h.text.contains(symbol))
        });
        if asked && answered.is_some() {
            return (doc, at, running.unwrap(), opened.elapsed());
        }
    }
}

/// Search for references until the answer comes: how long, and how many
/// searches the server got. The person asks again every ten seconds. With
/// `hovers`, hovers are asked for at that place meanwhile, one every 100 ms.
fn search_references(
    ide: &mut Ide,
    doc: DocumentId,
    mut hovers: Option<(usize, &mut Vec<Duration>)>,
) -> (Duration, usize) {
    let mut asked: Option<Instant> = None;
    let mut next = Instant::now();
    let started = Instant::now();
    let mut sent = std::collections::BTreeSet::new();
    for _ in 1..=12 {
        ide.close_locations();
        ide.find_references(doc).unwrap();
        sent.extend(ide.pending_request(SemanticOp::References).map(|t| t.id));
        let answered = timed(ide, Duration::from_millis(10_500), |ide| {
            if let Some((at, times)) = &mut hovers {
                match asked {
                    Some(since) if ide.hover().is_some() => {
                        times.push(since.elapsed());
                        asked = None;
                        next = Instant::now() + Duration::from_millis(100);
                    }
                    None if Instant::now() >= next => {
                        ide.clear_hover();
                        asked = ide.request_hover(doc, *at).is_ok().then(Instant::now);
                    }
                    _ => {}
                }
            }
            ide.locations()
                .is_some_and(|l| l.searching == 0 && !l.items.is_empty())
        });
        if answered.is_some() {
            return (started.elapsed(), sent.len());
        }
    }
    panic!("no references after {:?}", started.elapsed());
}

/// Just after the dot of the first `return name.`: where completion lists
/// a type's members.
fn member_access(text: &str) -> usize {
    text.match_indices("return ")
        .find_map(|(i, word)| {
            let rest = &text[i + word.len()..];
            let name = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .filter(|n| *n > 0)?;
            rest[name..]
                .starts_with('.')
                .then_some(i + word.len() + name + 1)
        })
        .expect("a member access in a return statement")
}

#[test]
#[ignore = "requires the .NET SDK, a C# server and a restored solution (SORITE_DOTNET_BASELINE)"]
fn csharp_server_measurements() {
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
    let path = folder.join(&file);
    let config = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.path())));
    if env("SORITE_DOTNET_SERVER").as_deref() == Some("roslyn") {
        ide.set_experimental_server("sorite.csharp/roslyn", true)
            .unwrap();
    }
    ide.open_workspace(&folder).unwrap();
    ide.set_workspace_trust(true).unwrap();
    // Everything but the server is ready: discovery and the symbol index
    // are Sorite's own work, the same for every server.
    ide.request_projects().unwrap();
    timed(&mut ide, Duration::from_secs(120), |ide| {
        matches!(ide.projects(), ide_core::ProjectsState::Ready(_)) && ide.indexing_idle()
    })
    .expect("discovery");

    let mut tree = Tree::default();
    let (doc, at, running, first) = first_answer(&mut ide, &path, &symbol, &mut tree);
    eprintln!("first answer after {first:?}");
    tree.sample(&ide);
    let server = ide.service_statuses()[0].key.server_id.clone();
    let load_cpu = tree.cpu_ns;
    let loaded = (tree.rss_kib, tree.pss_kib);

    // Warm queries.
    let limit = Duration::from_secs(20);
    let mut hover = Vec::new();
    let mut completion = Vec::new();
    let member = {
        let text = &ide.document(doc).unwrap().text;
        text.byte_to_char(member_access(&text.text().to_string()))
    };
    for _ in 0..QUERIES {
        ide.clear_hover();
        ide.request_hover(doc, at).unwrap();
        hover.push(
            timed(&mut ide, limit, |ide| {
                ide.hover().is_some_and(|h| h.text.contains(&symbol))
            })
            .expect("a warm hover"),
        );
        ide.completion_close();
        ide.set_selection(doc, Selection::caret(member));
        ide.request_completion(doc, CompletionTrigger::Invoked)
            .unwrap();
        completion.push(
            timed(&mut ide, limit, |ide| {
                ide.completion().is_some_and(|c| !c.entries.is_empty())
            })
            .expect("a warm completion"),
        );
        ide.completion_close();
    }
    // Every reference in the solution to a widely used type. The first
    // search compiles every project for every target framework and can
    // outlast Sorite's request timeout, so a search is repeated until it
    // is answered and the whole wait counts.
    ide.set_selection(doc, Selection::caret(at));
    tree.sample(&ide);
    let before = tree.cpu_ns;
    let mut meanwhile = Vec::new();
    let hovers = std::env::var_os("SORITE_DOTNET_HOVERS").map(|_| (at, &mut meanwhile));
    let (first_references, searches) = search_references(&mut ide, doc, hovers);
    tree.sample(&ide);
    let searched_ns = tree.cpu_ns - before;
    if !meanwhile.is_empty() {
        eprintln!(
            "hovers_while_searching={} ms={}/{}/{}",
            meanwhile.len(),
            percentile(&mut meanwhile, 50),
            percentile(&mut meanwhile, 95),
            percentile(&mut meanwhile, 100)
        );
    }
    eprintln!("first_references_cpu_s={:.1}", searched_ns as f64 / 1e9);
    let mut references = Vec::new();
    for _ in 0..SEARCHES {
        references.push(search_references(&mut ide, doc, None).0);
    }
    let found = ide.locations().map_or(0, |l| l.items.len());
    ide.close_locations();
    eprintln!("warm queries done");
    // Incremental updates: a type error typed at the end of the file until
    // it is reported, then taken back until it is gone.
    let lines = ide.document(doc).unwrap().text.text().lines().count();
    let end = ide.document(doc).unwrap().text.len_chars();
    let reported = |ide: &Ide| {
        let d = ide.document(doc).unwrap();
        d.diagnostics.iter().any(|x| {
            d.text.char_to_position(x.range.start).line >= lines && x.message.contains("string")
        })
    };
    let mut appears = Vec::new();
    for _ in 0..EDITS {
        ide.set_selection(doc, Selection::new(end, end));
        ide.edit(
            doc,
            EditCommand::Insert("\nclass SoriteProbe { void M() { int x = \"text\"; } }\n".into()),
        );
        appears.push(
            timed(&mut ide, Duration::from_secs(120), |ide| reported(ide))
                .expect("the new diagnostic"),
        );
        let now = ide.document(doc).unwrap().text.len_chars();
        ide.set_selection(doc, Selection::new(end, now));
        ide.edit(doc, EditCommand::Insert(String::new()));
        timed(&mut ide, Duration::from_secs(120), |ide| !reported(ide))
            .expect("the diagnostic gone");
    }

    eprintln!("edits done");
    // Idle: nothing asked. The first seconds may still finish background
    // work; the second half is the steady state.
    let rest = |ide: &mut Ide, tree: &mut Tree, time: Duration| -> f64 {
        tree.sample(ide);
        let (cpu, from) = (tree.cpu_ns, Instant::now());
        while from.elapsed() < time {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(100));
        }
        tree.sample(ide);
        (tree.cpu_ns - cpu) as f64 / from.elapsed().as_nanos() as f64 * 100.0
    };
    let settling = rest(&mut ide, &mut tree, IDLE / 2);
    let idle = rest(&mut ide, &mut tree, IDLE / 2);
    let (rss, pss, processes) = (tree.rss_kib, tree.pss_kib, tree.processes);

    eprintln!("idle done");
    // Reclamation: the last C# file closes, the idle grace passes, and the
    // whole tree is gone. Then the cost of coming back.
    let pids: Vec<u32> = {
        let pid = tree.pid.expect("a server pid");
        let (samples, _) = ide_core::metrics::sample_tree(pid, 256).unwrap_or_default();
        samples.iter().map(|s| s.pid).collect()
    };
    ide.close_document(doc, true).unwrap();
    let released = timed(&mut ide, Duration::from_secs(120), |_| {
        pids.iter().all(|p| {
            // Ended or a zombie waiting to be reaped: no memory either way.
            ide_core::metrics::sample_tree(*p, 1)
                .is_none_or(|(s, _)| s.iter().all(|s| s.rss_kib.unwrap_or(0) == 0))
        })
    })
    .expect("the server's processes end");
    let mut again = Tree::default();
    let (.., back) = first_answer(&mut ide, &path, &symbol, &mut again);
    ide.shutdown();

    println!(
        "server={server} folder={} running_ms={} first_hover_ms={} load_cpu_s={:.1} loaded_rss_mib={} loaded_pss_mib={} peak_rss_mib={} peak_processes={} hover_ms={}/{} completion_ms={}/{} first_references_ms={} first_references_searches={searches} references_ms={}/{} references={found} diagnostic_ms={}/{} settling_cpu_pct={settling:.2} idle_cpu_pct={idle:.2} tree_processes={processes} tree_rss_mib={} tree_pss_mib={} released_after_ms={} first_hover_again_ms={}",
        folder.display(),
        ms(running),
        ms(first),
        load_cpu as f64 / 1e9,
        loaded.0 / 1024,
        loaded.1.map_or("n/a".into(), |p| (p / 1024).to_string()),
        tree.peak_rss_kib / 1024,
        tree.peak_processes,
        percentile(&mut hover, 50),
        percentile(&mut hover, 95),
        percentile(&mut completion, 50),
        percentile(&mut completion, 95),
        ms(first_references),
        percentile(&mut references, 50),
        percentile(&mut references, 95),
        percentile(&mut appears, 50),
        percentile(&mut appears, 95),
        rss / 1024,
        pss.map_or("n/a".into(), |p| (p / 1024).to_string()),
        ms(released),
        ms(back),
    );
}

/// What the LINQ Inspector costs (ADR 0108 stage 2): Sorite's own reading,
/// then the extension inside the running server: loading it, first and
/// warm answers, answers after an edit, an answer no longer wanted, and
/// the server tree's memory and CPU before and after. Without
/// `SORITE_ROSLYN_EXTENSION` (a folder with the built extension) the same
/// steps run with no compiler facts: the control for memory and CPU.
#[test]
#[ignore = "requires the .NET SDK, roslyn-language-server and a restored solution (SORITE_DOTNET_BASELINE)"]
fn csharp_query_measurements() {
    use ide_core::queries::Answer;
    const ASKS: usize = 100;
    let (Some(folder), Some(file), Some(symbol)) = (
        env("SORITE_DOTNET_BASELINE"),
        env("SORITE_DOTNET_FILE"),
        env("SORITE_DOTNET_SYMBOL"),
    ) else {
        eprintln!("SORITE_DOTNET_BASELINE, _FILE or _SYMBOL not set: skipped");
        return;
    };
    let folder = ide_core::workspace::canonicalize(&PathBuf::from(folder)).unwrap();
    let path = folder.join(&file);
    let config = tempfile::tempdir().unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(config.path()));
    let extension = env("SORITE_ROSLYN_EXTENSION");
    if let Some(folder) = &extension {
        options.server_extensions = vec![folder.into()];
    }
    let mut ide = Ide::new(options);
    ide.set_experimental_server("sorite.csharp/roslyn", true)
        .unwrap();
    ide.open_workspace(&folder).unwrap();
    ide.request_projects().unwrap();
    timed(&mut ide, Duration::from_secs(120), |ide| {
        matches!(ide.projects(), ide_core::ProjectsState::Ready(_)) && ide.indexing_idle()
    })
    .expect("discovery");
    let limit = Duration::from_secs(120);

    // Restricted: no server runs, and syntax answers alone.
    let doc = ide.open_file(&path).unwrap();
    let mut native = Vec::new();
    for _ in 0..ASKS {
        ide.inspect_queries(doc).unwrap();
        native.push(
            timed(&mut ide, limit, |ide| {
                ide.query_report()
                    .is_some_and(|r| r.preliminary != Answer::Waiting)
            })
            .expect("a preliminary answer"),
        );
    }
    let first_native = native[0];
    let native_found = ide.query_report().unwrap().facts().len();
    ide.close_document(doc, true).unwrap();
    ide.set_workspace_trust(true).unwrap();

    let mut tree = Tree::default();
    let (doc, at, _, loaded) = first_answer(&mut ide, &path, &symbol, &mut tree);
    // The same warm state in both runs before the first sample.
    for _ in 0..ASKS {
        ide.clear_hover();
        ide.request_hover(doc, at).unwrap();
        timed(&mut ide, limit, |ide| ide.hover().is_some()).expect("a hover");
    }
    let settle = |ide: &mut Ide, tree: &mut Tree| {
        let from = Instant::now();
        while from.elapsed() < Duration::from_secs(10) {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        tree.sample(ide);
        (
            tree.pss_kib.unwrap_or(0) / 1024,
            tree.rss_kib / 1024,
            tree.cpu_ns,
        )
    };
    let before = settle(&mut ide, &mut tree);

    let ask = |ide: &mut Ide| {
        ide.inspect_queries(doc).unwrap();
        timed(ide, limit, |ide| {
            ide.query_report()
                .is_some_and(|r| r.compiler != Answer::Waiting)
        })
        .expect("an answer")
    };
    let first = ask(&mut ide);
    let (found, partial, context) = match &ide.query_report().unwrap().compiler {
        Answer::Ready(c) => (c.facts.len(), c.partial.clone(), c.context.clone()),
        other => {
            assert!(extension.is_none(), "{other:?}");
            (0, None, None)
        }
    };
    let after_first = settle(&mut ide, &mut tree);
    let mut warm: Vec<Duration> = (0..ASKS).map(|_| ask(&mut ide)).collect();
    let after_warm = settle(&mut ide, &mut tree);
    // Each edit makes the server compile the file again.
    let mut edited = Vec::new();
    for _ in 0..21 {
        let end = ide.document(doc).unwrap().text.len_chars();
        ide.set_selection(doc, Selection::caret(end));
        ide.edit(doc, EditCommand::Insert("\n// edited".into()));
        edited.push(ask(&mut ide));
    }
    let after_edits = settle(&mut ide, &mut tree);
    // Asked and at once not wanted: how long Sorite still waits, and what
    // the server spends on it.
    let mut dropped = Vec::new();
    for _ in 0..21 {
        ide.inspect_queries(doc).unwrap();
        let end = ide.document(doc).unwrap().text.len_chars();
        ide.set_selection(doc, Selection::caret(end));
        ide.edit(doc, EditCommand::Insert(" x".into()));
        dropped.push(
            timed(&mut ide, limit, |ide| {
                ide.query_report()
                    .is_some_and(|r| r.compiler != Answer::Waiting)
            })
            .expect("an end"),
        );
    }
    let after_dropped = settle(&mut ide, &mut tree);
    let cpu = |a: (u64, u64, u64), b: (u64, u64, u64)| (b.2 - a.2) as f64 / 1e6;
    println!(
        "extension={} folder={} file={file} first_hover_ms={} native_first_ms={} native_ms={}/{}/{} native_queries={native_found} first_ms={} warm_ms={}/{}/{} queries={found} context={context:?} partial={partial:?} edited_ms={}/{} dropped_ms={}/{} pss_mib={}/{}/{}/{}/{} rss_mib={}/{}/{}/{}/{} cpu_ms_first={:.0} cpu_ms_100_warm={:.0} cpu_ms_21_edited={:.0} cpu_ms_21_dropped={:.0}",
        extension.is_some(),
        folder.display(),
        ms(loaded),
        ms(first_native),
        percentile(&mut native, 50),
        percentile(&mut native, 95),
        percentile(&mut native, 99),
        ms(first),
        percentile(&mut warm, 50),
        percentile(&mut warm, 95),
        percentile(&mut warm, 99),
        percentile(&mut edited, 50),
        percentile(&mut edited, 95),
        percentile(&mut dropped, 50),
        percentile(&mut dropped, 95),
        before.0,
        after_first.0,
        after_warm.0,
        after_edits.0,
        after_dropped.0,
        before.1,
        after_first.1,
        after_warm.1,
        after_edits.1,
        after_dropped.1,
        cpu(before, after_first),
        cpu(after_first, after_warm),
        cpu(after_warm, after_edits),
        cpu(after_edits, after_dropped),
    );
    ide.shutdown();
}
