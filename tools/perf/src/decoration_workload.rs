//! Decoration workload (EM-005B, ADR 0073 clarification 7): a 900 KB
//! Rust file with neither, either and both rainbow extensions enabled,
//! and a 900 KB SQL file, coloured by its lexer (P4-035).
//! Measures the visible-range decoration request while scrolling through
//! the file, the same request right after an edit above the view, the
//! owner turns that fill checkpoints, rapid edits a key a frame,
//! go-to-line navigation, and the checkpoints kept.
//!
//! `cargo run --release -p sorite-perf -- --decorations [--iterations N] [--json]`.
//! Memory is per process: set `SORITE_DECORATIONS_ONLY` to one of
//! `neither`, `brackets`, `indents`, `both` or `sql` to run one configuration.
//! Core side only; drawing is the frontends'. Advisory numbers.

use std::fs;
use std::time::{Duration, Instant};

use ide_core::text::{EditCommand, Selection};
use serde_json::Value;

use super::{RUST_UNIT, memory_json, new_ide, summarize};

const CONFIGS: &[(&str, &[&str])] = &[
    ("neither", &[]),
    ("brackets", &["sorite.rainbow-brackets"]),
    ("indents", &["sorite.rainbow-indents"]),
    (
        "both",
        &["sorite.rainbow-brackets", "sorite.rainbow-indents"],
    ),
    (SQL, &[]),
];

/// The configuration that opens the SQL file.
const SQL: &str = "sql";

const SQL_UNIT: &str = "-- Report {n}: orders per customer
/* Counts every order that is not cancelled,
   in the customer's own currency. */
SELECT c.name, count(*) AS orders, sum(o.total * 1.2) AS total
FROM app.customers AS c
LEFT JOIN app.orders AS o ON o.customer_id = c.id AND o.status <> 'cancelled'
WHERE c.since >= DATE '2024-01-01' AND c.region = :region
GROUP BY c.name
HAVING count(*) > {n}
ORDER BY total DESC, c.name;

";

/// Lines a frontend shows at once.
const VIEW: usize = 60;

/// Whether the view at `start` has computed decorations.
fn computed(ide: &ide_core::Ide, doc: ide_core::documents::DocumentId, start: usize) -> bool {
    ide.decorations(doc, start..start + VIEW)
        .iter()
        .any(|d| matches!(d.kind, ide_core::decorations::DecorationKind::Computed(_)))
}

type Workload = (Vec<Value>, Vec<Value>, Vec<String>);

pub fn run(iterations: usize) -> Result<Workload, String> {
    let mut results = Vec::new();
    let mut memory = Vec::new();
    let mut notes = Vec::new();
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path().join("work");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut text = String::new();
    let mut n = 0;
    while text.len() < 900 * 1024 {
        text.push_str(&RUST_UNIT.replace("{n}", &n.to_string()));
        n += 1;
    }
    let rust = root.join("big.rs");
    fs::write(&rust, &text).map_err(|e| e.to_string())?;
    let sql = root.join("big.sql");
    let units = 900 * 1024 / SQL_UNIT.len() + 1;
    let sql_text: String = (0..units)
        .map(|n| SQL_UNIT.replace("{n}", &n.to_string()))
        .collect();
    fs::write(&sql, &sql_text).map_err(|e| e.to_string())?;
    notes.push(format!(
        "file: {} KB, {} lines",
        text.len() / 1024,
        text.lines().count()
    ));
    notes.push(format!(
        "SQL file: {} KB, {} lines",
        sql_text.len() / 1024,
        sql_text.lines().count()
    ));
    memory.push(memory_json("before any session"));
    let only = std::env::var("SORITE_DECORATIONS_ONLY").ok();
    for (name, enabled) in CONFIGS
        .iter()
        .filter(|(name, _)| only.as_deref().is_none_or(|o| o == *name))
    {
        let path = if *name == SQL { &sql } else { &rust };
        // Whether this configuration has anything to wait for.
        let draws = *name == SQL || !enabled.is_empty();
        let config = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut ide = new_ide(config.path(), None);
        ide.open_workspace(&root).map_err(|e| e.to_string())?;
        for id in *enabled {
            ide.set_extension_enabled(id, true)?;
        }
        let doc = ide.open_file(path).map_err(|e| format!("{e:?}"))?;
        let lines = ide.document(doc).map_or(0, |d| d.text.len_lines());
        // Let the syntax worker's parse of the file finish first: it is the
        // same in every configuration and would otherwise land in one.
        let parse = Instant::now();
        while *name != SQL
            && ide.syntax_parse_time(doc).is_none()
            && parse.elapsed() < Duration::from_secs(20)
        {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        memory.push(memory_json(&format!("{name}: file open, nothing drawn")));

        // Scrolling: a screen at a time from the top, each request then
        // the owner turn a frontend runs before the next frame.
        let mut requests = Vec::new();
        let mut turns = Vec::new();
        let mut drawn = 0usize;
        for _ in 0..iterations.clamp(1, 3) {
            let mut start = 0;
            while start < lines {
                let t = Instant::now();
                drawn += ide.decorations(doc, start..start + VIEW).len();
                requests.push(t.elapsed());
                let t = Instant::now();
                ide.poll(Instant::now());
                turns.push(t.elapsed());
                start += VIEW;
            }
        }
        results.push(summarize(&format!("{name}_scroll_request"), &mut requests));
        results.push(summarize(&format!("{name}_scroll_owner_turn"), &mut turns));
        memory.push(memory_json(&format!("{name}: after scrolling")));

        // A jump to the end with nothing cached near it: requests until the
        // decorations come back (filled over owner turns).
        let far = lines.saturating_sub(VIEW);
        let mut jumps = Vec::new();
        for _ in 0..iterations.clamp(1, 5) {
            ide.set_selection(doc, Selection::caret(0));
            ide.edit(doc, EditCommand::Insert(" ".into()));
            let t = Instant::now();
            let mut rounds = 0;
            while rounds < 1_000 {
                let got = computed(&ide, doc, far);
                ide.poll(Instant::now());
                rounds += 1;
                if !draws || got {
                    break;
                }
            }
            jumps.push(t.elapsed());
        }
        results.push(summarize(
            &format!("{name}_jump_to_end_until_drawn"),
            &mut jumps,
        ));

        // Typing above the view: an edit, then the view's request, with the
        // checkpoints before the view filled (as after scrolling there).
        let middle = lines / 2;
        let mut rounds = 0;
        while rounds < 1_000 && draws && !computed(&ide, doc, middle) {
            ide.poll(Instant::now());
            rounds += 1;
        }
        let mut edits = Vec::new();
        for _ in 0..iterations.max(20) {
            let offset = ide
                .document(doc)
                .map_or(0, |d| d.text.line_to_char(middle - 5));
            ide.set_selection(doc, Selection::caret(offset));
            let t = Instant::now();
            ide.edit(doc, EditCommand::Insert("x".into()));
            std::hint::black_box(ide.decorations(doc, middle..middle + VIEW));
            edits.push(t.elapsed());
        }
        results.push(summarize(&format!("{name}_edit_then_request"), &mut edits));

        // Rapid edits (EM-006 owner amendment): typing in the view a key a
        // frame, with new lines, each keystroke then the view's request
        // then the owner turn, as a frontend runs them.
        let mut keys = Vec::new();
        for i in 0..iterations.max(60) {
            let offset = ide
                .document(doc)
                .map_or(0, |d| d.text.line_to_char(middle + 3));
            ide.set_selection(doc, Selection::caret(offset));
            let typed = if i % 10 == 9 { "\n" } else { "(" };
            let t = Instant::now();
            ide.edit(doc, EditCommand::Insert(typed.into()));
            std::hint::black_box(ide.decorations(doc, middle..middle + VIEW));
            ide.poll(Instant::now());
            keys.push(t.elapsed());
        }
        results.push(summarize(&format!("{name}_rapid_edit_frame"), &mut keys));

        // Large-document navigation: go-to-line jumps around the file with
        // nothing edited, until each target is drawn.
        let mut gotos = Vec::new();
        for k in 0..iterations.clamp(4, 12) {
            let target = (lines / 13 * (k * 7 % 13 + 1)).min(lines.saturating_sub(VIEW));
            let t = Instant::now();
            let mut rounds = 0;
            while rounds < 1_000 {
                let got = computed(&ide, doc, target);
                ide.poll(Instant::now());
                rounds += 1;
                if !draws || got {
                    break;
                }
            }
            gotos.push(t.elapsed());
        }
        results.push(summarize(
            &format!("{name}_goto_line_until_drawn"),
            &mut gotos,
        ));
        let checkpoints: usize = ide.decoration_caches().iter().map(|c| c.2).sum();
        notes.push(format!(
            "{name}: {} providers bound, {checkpoints} checkpoints cached, {drawn} decorations drawn while scrolling",
            ide.decoration_providers().len()
        ));
        memory.push(memory_json(&format!("{name}: session with the file open")));
        drop(ide);
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok((results, memory, notes))
}
