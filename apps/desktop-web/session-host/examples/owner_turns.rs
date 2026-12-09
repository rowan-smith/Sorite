//! Phase 3A baseline driver (PF-001): owner-thread work per job as the
//! WebView sees it, with 0, 10 and 100 open documents that carry
//! diagnostics. Advisory measurement only; never a gate.
//!
//! Every job on the owner thread is followed by `Owner::pump`, which
//! recomputes the session host's change fingerprints. A reply is sent
//! before that pump, so a loop of back-to-back calls measures job plus
//! pump plus channel hand-off per iteration. Two kinds of job:
//!
//! - `noop`: a job that does nothing (the core reports no change);
//! - `edit`: one typed character in the first document (the core reports
//!   `Changed`, so the diagnostics fingerprint walks every open document).
//!
//! Run: `cargo run --release --example owner_turns -- [--runs N] [--json]`
//! from apps/desktop-web/session-host.

use std::fs;
use std::time::{Duration, Instant};

use sorite_session_host::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_session_host::owner::{OwnerHandle, OwnerOptions};

const TURNS: usize = 500;

fn main() {
    let mut runs = 5usize;
    let mut json = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--runs" => runs = args.next().and_then(|v| v.parse().ok()).expect("--runs N"),
            "--json" => json = true,
            other => panic!("unknown argument {other}"),
        }
    }
    let mut rows = Vec::new();
    for documents in [0usize, 10, 100] {
        for run in 0..runs {
            let (noop, edit) = measure(documents);
            rows.push((documents, run, "noop", noop));
            if let Some(edit) = edit {
                rows.push((documents, run, "edit", edit));
            }
        }
    }
    if json {
        let items: Vec<String> = rows
            .iter()
            .map(|(docs, run, kind, s)| {
                format!(
                    "{{\"documents\":{docs},\"run\":{run},\"job\":\"{kind}\",\"p50_us\":{:.1},\"p95_us\":{:.1},\"p99_us\":{:.1},\"max_us\":{:.1}}}",
                    s[0], s[1], s[2], s[3]
                )
            })
            .collect();
        println!("[{}]", items.join(","));
    } else {
        println!("documents run job  p50_us  p95_us  p99_us  max_us");
        for (docs, run, kind, s) in rows {
            println!(
                "{docs:>9} {run:>3} {kind:<4} {:>7.1} {:>7.1} {:>7.1} {:>7.1}",
                s[0], s[1], s[2], s[3]
            );
        }
    }
}

/// p50, p95, p99 and max in microseconds.
fn stats(mut samples: Vec<Duration>) -> [f64; 4] {
    samples.sort();
    let at = |q: f64| {
        let i = ((samples.len() as f64 * q).ceil() as usize).clamp(1, samples.len()) - 1;
        samples[i].as_secs_f64() * 1e6
    };
    [at(0.50), at(0.95), at(0.99), at(1.0)]
}

fn measure(documents: usize) -> ([f64; 4], Option<[f64; 4]>) {
    let dir = std::env::temp_dir().join(format!("owner-turns-{}-{documents}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ws = dir.join("ws");
    fs::create_dir_all(&ws).expect("workspace");
    // Broken JSON: the structured service reports a problem for each file
    // without any language server.
    for i in 0..documents.max(1) {
        fs::write(
            ws.join(format!("f{i:03}.json")),
            format!("{{\"key{i}\": [1, 2,, 3}}\n"),
        )
        .expect("write");
    }
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.join("config")),
        workspace: Some(ws),
        capacity: None,
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let mut docs = Vec::new();
    for i in 0..documents {
        let path = format!("f{i:03}.json");
        let opened = owner
            .call_deferred_blocking(&g, move |o, r| o.open_document(&path, None, r))
            .expect("open");
        docs.push((opened.doc, opened.state.revision));
    }
    // Wait until every document shows its diagnostics.
    let deadline = Instant::now() + Duration::from_secs(60);
    for (doc, _) in &docs {
        loop {
            let d = doc.clone();
            let n = owner
                .call_blocking(&g, move |o| o.document_diagnostics(&d))
                .expect("diagnostics")
                .items
                .len();
            if n > 0 {
                break;
            }
            assert!(Instant::now() < deadline, "diagnostics did not arrive");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // Settle background work before measuring.
    std::thread::sleep(Duration::from_millis(300));

    let mut noop = Vec::with_capacity(TURNS);
    for _ in 0..TURNS {
        let t = Instant::now();
        owner.call_blocking(&g, |_| Ok(())).expect("noop");
        noop.push(t.elapsed());
    }
    // Drain the last pump before the next series.
    owner.call_blocking(&g, |_| Ok(())).expect("noop");

    let edit = docs.first().cloned().map(|(doc, mut base)| {
        let mut samples = Vec::with_capacity(TURNS);
        for i in 0..TURNS {
            let (d, b) = (doc.clone(), base.clone());
            let update = WireUpdate {
                changes: vec![WireChange {
                    from: i,
                    to: i,
                    insert: " ".into(),
                }],
                hint: WireHint::Typing,
                seal: false,
                selection: None,
                secondary: None,
            };
            let t = Instant::now();
            let reply = owner
                .call_blocking(&g, move |o| o.sync_document(&d, &b, None, vec![update]))
                .expect("edit");
            samples.push(t.elapsed());
            match reply {
                SyncReply::Applied { state } => base = state.revision,
                other => panic!("unexpected reply {other:?}"),
            }
        }
        owner.call_blocking(&g, |_| Ok(())).expect("noop");
        stats(samples)
    });
    drop(owner);
    let _ = fs::remove_dir_all(&dir);
    (stats(noop), edit)
}
