//! `--perf-workload NAME` (Phase 2.5 task 013): the egui side of the
//! frontend comparison. The WebView app runs the same workloads
//! (`apps/desktop-web/src/perf/workloads.ts`); `apps/desktop-web/scripts/
//! workloads.py` generates the folder, samples process-tree memory and CPU
//! at each `progress` line and answers dialogs as a person would.
//!
//! A step's time runs from the frame in which its action was applied to
//! the start of the frame after the one that drew its result, so that the
//! result's frame has been produced. It is not input-to-photon latency.
//! No step bypasses a confirmation: the AI request is sent only through
//! the preview's Send button.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use ide_ai::commands::AiCommand;
use ide_core::conversation_store::{ConversationId, TurnKind};
use ide_core::text::{EditCommand, Selection};
use ide_workbench::model::palette::{Category, Palette};

use super::{Dialog, SoriteApp};

const TIMEOUT: Duration = Duration::from_secs(120);

/// What a step waits for before its result counts as shown.
#[derive(Debug, Clone)]
enum Until {
    /// The tab for this workspace-relative path is active.
    Active(&'static str),
    /// The active tab changed from the one at the start of the step.
    OtherTab,
    /// Nothing beyond the frame itself (caret moves, typing).
    Drawn,
    TerminalShows(&'static str),
    AnswerShows(&'static str),
    PreviewOpen,
    /// The active document has at least this many more diagnostics than
    /// when the step started.
    MoreDiagnostics(usize),
    Elapsed(Duration),
    /// The tab for this path is no longer active (it was closed).
    NotActive(&'static str),
    /// The open folder has this name.
    Folder(&'static str),
    /// The workspace search finished (done or failed).
    SearchDone,
    /// The lines around the caret carry the computed decorations of every
    /// bound decoration provider (EM-006: rainbow extensions measured in
    /// the window); at once when none is bound.
    Decorated,
    /// NF-021: the active document's Markdown preview shows its page.
    PreviewShown,
    /// The project tree has at least this many rows.
    TreeRows(usize),
    /// The files that Search Everywhere looks through are listed.
    FilesListed,
    /// NF-021: no preview tab is left (its host has been told to end).
    NoPreview,
}

#[derive(Debug, Clone)]
enum Action {
    None,
    Mark(&'static str),
    Open(&'static str),
    NextTab,
    /// Caret down by this many lines (from the current line).
    CaretDown(usize),
    CaretToEnd,
    Type(&'static str),
    NewTerminal,
    /// End every terminal, as its close button does.
    CloseTerminals,
    TerminalWrite(&'static str),
    /// Select line 2 and ask for an explanation (opens the preview).
    ExplainLine2,
    CloseActive,
    /// Activate the n-th open tab.
    ActivateTab(usize),
    /// Open the folder with this name next to the current one.
    SwitchFolder(&'static str),
    /// Record frame intervals from now on (`true`) or stop.
    Frames(bool),
    /// NF-021: open the active document's Markdown preview, as the
    /// command does.
    OpenPreview,
    /// NF-021: close every preview tab, as its tab's close button does.
    ClosePreviews,
    /// Show the active document in two panes.
    Split,
    /// Carets at the ends of these lines (0-based), in the focused pane.
    Carets(&'static [usize]),
    /// Type through the editor view (every caret), as a key press would.
    ViewType(&'static str),
    /// Show a view in its dock, as its rail button does (UI-001).
    ShowView(&'static str),
    /// Search the workspace for this text, as the Search view does.
    Search(&'static str),
    /// Post this many notifications at once through the core, as busy
    /// subsystems would (levels in turn; NF-018).
    Notify(usize),
    /// Caret to this many thousandths of the active document's lines, as
    /// Go to Line would.
    GotoLine(usize),
    /// AW-013: keep this many conversations of this many messages each,
    /// as chats and runs do.
    KeepConversations(usize, usize),
    /// AW-013: open the n-th conversation kept, as the Sessions view does.
    OpenConversation(usize),
    /// AW-013: show this many thousandths of the open conversation's text.
    ConversationAt(usize),
    /// Open every folder of the project tree that is not open yet.
    OpenFolders,
    /// Focus the row this many thousandths down the tree, as keys do.
    TreeRow(usize),
    /// Search Everywhere with this text in its field (P4H-002).
    Everywhere(&'static str),
    /// Choose this colour theme, as Settings does.
    Theme(&'static str),
    /// AW-013: type while a message is added to the first conversation.
    TypeAndKeep(&'static str),
}

/// The text of the messages of the `conversations` workload: a line of
/// prose and a line of code.
const MESSAGE: &str = "The parser reads one token at a time and keeps the last good state.\n    let token = lexer.next().ok_or(ParseError::End)?;\n";

/// Go-to-line targets of the `decorations` workload, in thousandths of
/// the file: spread over it, never in order.
const JUMPS: [usize; 12] = [500, 120, 910, 330, 760, 50, 640, 280, 990, 430, 850, 200];

/// Views the `panels` workload switches between, in its order: one per
/// dock change, so each step builds or shows a different view.
const PANELS: [&str; 8] = [
    "search", "problems", "explorer", "terminal", "history", "output", "debug", "tasks",
];

#[derive(Debug, Clone)]
struct Op {
    action: Action,
    until: Until,
    /// Recorded under this label when given.
    label: Option<&'static str>,
}

fn op(action: Action, until: Until, label: Option<&'static str>) -> Op {
    Op {
        action,
        until,
        label,
    }
}

/// A progress mark; the pause lets the driver sample the process tree
/// while it is in this state.
fn mark(name: &'static str) -> Op {
    op(
        Action::Mark(name),
        Until::Elapsed(Duration::from_millis(500)),
        None,
    )
}

fn typing(ops: &mut VecDeque<Op>, count: usize, label: &'static str) {
    for i in 0..count {
        let ch = if i % 6 == 5 { " " } else { "x" };
        ops.push_back(op(Action::Type(ch), Until::Drawn, Some(label)));
    }
}

/// The `files` workload: path and step labels (open, to end, typing).
const FILES: [(&str, &str, &str, &str); 6] = [
    ("files/min.js", "minjs_open", "minjs_to_end", "minjs_type"),
    (
        "files/data.min.json",
        "minjson_open",
        "minjson_to_end",
        "minjson_type",
    ),
    ("files/Cargo.lock", "lock_open", "lock_to_end", "lock_type"),
    ("files/app.log", "log_open", "log_to_end", "log_type"),
    (
        "files/unicode.txt",
        "unicode_open",
        "unicode_to_end",
        "unicode_type",
    ),
    ("files/f50m.txt", "f50m_open", "f50m_to_end", "f50m_type"),
];

const MANY_100: [&str; 100] = [
    "many/f00.rs",
    "many/f01.rs",
    "many/f02.rs",
    "many/f03.rs",
    "many/f04.rs",
    "many/f05.rs",
    "many/f06.rs",
    "many/f07.rs",
    "many/f08.rs",
    "many/f09.rs",
    "many/f10.rs",
    "many/f11.rs",
    "many/f12.rs",
    "many/f13.rs",
    "many/f14.rs",
    "many/f15.rs",
    "many/f16.rs",
    "many/f17.rs",
    "many/f18.rs",
    "many/f19.rs",
    "many/f20.rs",
    "many/f21.rs",
    "many/f22.rs",
    "many/f23.rs",
    "many/f24.rs",
    "many/f25.rs",
    "many/f26.rs",
    "many/f27.rs",
    "many/f28.rs",
    "many/f29.rs",
    "many/f30.rs",
    "many/f31.rs",
    "many/f32.rs",
    "many/f33.rs",
    "many/f34.rs",
    "many/f35.rs",
    "many/f36.rs",
    "many/f37.rs",
    "many/f38.rs",
    "many/f39.rs",
    "many/f40.rs",
    "many/f41.rs",
    "many/f42.rs",
    "many/f43.rs",
    "many/f44.rs",
    "many/f45.rs",
    "many/f46.rs",
    "many/f47.rs",
    "many/f48.rs",
    "many/f49.rs",
    "many/f50.rs",
    "many/f51.rs",
    "many/f52.rs",
    "many/f53.rs",
    "many/f54.rs",
    "many/f55.rs",
    "many/f56.rs",
    "many/f57.rs",
    "many/f58.rs",
    "many/f59.rs",
    "many/f60.rs",
    "many/f61.rs",
    "many/f62.rs",
    "many/f63.rs",
    "many/f64.rs",
    "many/f65.rs",
    "many/f66.rs",
    "many/f67.rs",
    "many/f68.rs",
    "many/f69.rs",
    "many/f70.rs",
    "many/f71.rs",
    "many/f72.rs",
    "many/f73.rs",
    "many/f74.rs",
    "many/f75.rs",
    "many/f76.rs",
    "many/f77.rs",
    "many/f78.rs",
    "many/f79.rs",
    "many/f80.rs",
    "many/f81.rs",
    "many/f82.rs",
    "many/f83.rs",
    "many/f84.rs",
    "many/f85.rs",
    "many/f86.rs",
    "many/f87.rs",
    "many/f88.rs",
    "many/f89.rs",
    "many/f90.rs",
    "many/f91.rs",
    "many/f92.rs",
    "many/f93.rs",
    "many/f94.rs",
    "many/f95.rs",
    "many/f96.rs",
    "many/f97.rs",
    "many/f98.rs",
    "many/f99.rs",
];

/// The same deterministic sequence as the WebView's `random(2026)`
/// (xorshift32), so both apps visit tabs in the same order.
struct XorShift(u32);

impl XorShift {
    fn next(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        f64::from(x) / 4_294_967_296.0
    }
}

/// The `i`th file of the folder `tabs`, as `workloads.py` names it. Kept
/// for the rest of the run: a script's paths live as long as the program.
fn scale_path(i: usize) -> &'static str {
    let ending = ["rs", "ts", "py", "cpp", "java"][i % 5];
    format!("d{:02}/f{i:04}.{ending}", i / 100).leak()
}

const MANY: &[&str] = MANY_100.split_at(50).0;

/// Line ends that take a caret in `multiselect` (as the WebView's: ten
/// carets, 100 lines apart).
const TEN_CARETS: &[usize] = &[0, 100, 200, 300, 400, 500, 600, 700, 800, 900];

/// One round of `soak`: what a person does in a day, again and again, and
/// then a pause in which memory can be given back (ADR 0119). Every round
/// ends as it began, so what grows from one to the next is kept by us.
fn soak_round() -> VecDeque<Op> {
    let mut ops = VecDeque::new();
    ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
    typing(&mut ops, 20, "type_small");
    // Large documents, switched and edited in turn.
    ops.push_back(op(
        Action::Open("big.rs"),
        Until::Active("big.rs"),
        Some("open_big"),
    ));
    ops.push_back(op(
        Action::Open("huge.txt"),
        Until::Active("huge.txt"),
        Some("open_huge"),
    ));
    for _ in 0..5 {
        for file in ["big.rs", "huge.txt"] {
            ops.push_back(op(
                Action::Open(file),
                Until::Active(file),
                Some("switch_large"),
            ));
            typing(&mut ops, 6, "type_large");
            ops.push_back(op(Action::CaretDown(400), Until::Drawn, Some("page")));
        }
    }
    for file in ["big.rs", "huge.txt"] {
        ops.push_back(op(Action::Open(file), Until::Active(file), None));
        ops.push_back(op(Action::CloseActive, Until::NotActive(file), None));
    }
    for (file, ..) in FILES {
        ops.push_back(op(
            Action::Open(file),
            Until::Active(file),
            Some("open_file"),
        ));
        ops.push_back(op(Action::CaretToEnd, Until::Drawn, Some("to_end")));
        typing(&mut ops, 3, "type_file");
        ops.push_back(op(Action::CloseActive, Until::NotActive(file), None));
    }
    for path in &MANY[..30] {
        ops.push_back(op(
            Action::Open(path),
            Until::Active(path),
            Some("open_tab"),
        ));
    }
    for path in MANY[..30].iter().rev() {
        ops.push_back(op(Action::Open(path), Until::Active(path), None));
        ops.push_back(op(Action::CloseActive, Until::NotActive(path), None));
    }
    for query in ["fn ", "value", "zz-no-match"] {
        ops.push_back(op(Action::Search(query), Until::SearchDone, Some("search")));
    }
    // Windows has `cmd`: see the workload `terminal`.
    let flood = if cfg!(windows) {
        "type numbers.txt & echo flo^od-42\r"
    } else {
        "echo rea''dy; seq 1 100000; echo flood-$((40+2))\r"
    };
    ops.push_back(op(Action::NewTerminal, Until::Drawn, None));
    ops.push_back(op(
        Action::TerminalWrite(flood),
        Until::TerminalShows("flood-42"),
        Some("terminal"),
    ));
    ops.push_back(op(Action::CloseTerminals, Until::Drawn, None));
    // Unsaved changes would keep the folder open.
    ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
    ops.push_back(op(Action::CloseActive, Until::NotActive("main.rs"), None));
    // Another folder: its index is opened, and this one's let go.
    for (folder, file) in [("ws2", "f00.rs"), ("ws", "main.rs")] {
        ops.push_back(op(
            Action::SwitchFolder(folder),
            Until::Folder(folder),
            Some("switch_folder"),
        ));
        ops.push_back(op(Action::Open(file), Until::Active(file), None));
        typing(&mut ops, 10, "type_small");
        let wait = Until::Elapsed(Duration::from_secs(2));
        ops.push_back(op(Action::None, wait, None));
        ops.push_back(op(Action::CloseActive, Until::NotActive(file), None));
    }
    let pause = Until::Elapsed(Duration::from_secs(6));
    ops.push_back(op(Action::None, pause, None));
    ops.push_back(mark("round"));
    ops
}

/// The minutes of `soak90`.
fn soak_minutes(name: &str) -> Option<u64> {
    let minutes = name.strip_prefix("soak")?.parse().ok()?;
    (1..=24 * 60).contains(&minutes).then_some(minutes)
}

/// The script of a workload, or `None` if the name is unknown. `lifecycle`
/// and `ipc` measure the WebView page and its bridge and have no native
/// counterpart.
fn script(name: &str) -> Option<VecDeque<Op>> {
    if soak_minutes(name).is_some() {
        return Some(soak_round());
    }
    let mut ops = VecDeque::new();
    match name {
        "open50" => {
            ops.push_back(mark("start"));
            for path in MANY {
                ops.push_back(op(Action::Open(path), Until::Active(path), Some("open")));
            }
            ops.push_back(mark("end"));
        }
        "open100" => {
            ops.push_back(mark("start"));
            for path in MANY_100 {
                ops.push_back(op(Action::Open(path), Until::Active(path), Some("open")));
            }
            ops.push_back(mark("end"));
        }
        "tabsrandom" => {
            for path in MANY {
                ops.push_back(op(Action::Open(path), Until::Active(path), None));
            }
            ops.push_back(mark("start"));
            let mut rng = XorShift(2026);
            let mut current = MANY.len() - 1;
            for _ in 0..100 {
                let mut i = (rng.next() * MANY.len() as f64) as usize;
                if i == current {
                    i = (i + 1) % MANY.len();
                }
                current = i;
                ops.push_back(op(
                    Action::ActivateTab(i),
                    Until::Active(MANY[i]),
                    Some("switch"),
                ));
            }
            ops.push_back(mark("end"));
        }
        "files" => {
            // H04: kinds of large and long-line files.
            ops.push_back(mark("start"));
            for (file, open_l, end_l, type_l) in FILES {
                ops.push_back(op(Action::Open(file), Until::Active(file), Some(open_l)));
                ops.push_back(op(Action::CaretToEnd, Until::Drawn, Some(end_l)));
                typing(&mut ops, 10, type_l);
                ops.push_back(op(Action::CloseActive, Until::NotActive(file), None));
            }
            ops.push_back(mark("end"));
        }
        "cycles" => {
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            ops.push_back(mark("start"));
            for i in 0..30 {
                ops.push_back(op(
                    Action::Open("big.rs"),
                    Until::Active("big.rs"),
                    Some("open"),
                ));
                ops.push_back(op(
                    Action::CloseActive,
                    Until::NotActive("big.rs"),
                    Some("close"),
                ));
                if i == 9 {
                    ops.push_back(mark("after_10"));
                }
            }
            ops.push_back(mark("end"));
        }
        "workspace" => {
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            ops.push_back(mark("start"));
            for i in 0..10 {
                let (folder, file) = if i % 2 == 0 {
                    ("ws2", "f00.rs")
                } else {
                    ("ws", "main.rs")
                };
                ops.push_back(op(
                    Action::SwitchFolder(folder),
                    Until::Folder(folder),
                    Some("switch"),
                ));
                ops.push_back(op(
                    Action::Open(file),
                    Until::Active(file),
                    Some("open_after_switch"),
                ));
                if i == 1 {
                    ops.push_back(mark("after_2"));
                }
            }
            ops.push_back(mark("end"));
        }
        "tabs" => {
            for path in MANY {
                ops.push_back(op(Action::Open(path), Until::Active(path), None));
            }
            ops.push_back(mark("start"));
            for _ in 0..100 {
                ops.push_back(op(Action::NextTab, Until::OtherTab, Some("switch")));
            }
            ops.push_back(mark("end"));
        }
        "scroll" => {
            ops.push_back(op(
                Action::Open("big.rs"),
                Until::Active("big.rs"),
                Some("open"),
            ));
            ops.push_back(mark("start"));
            for _ in 0..100 {
                ops.push_back(op(Action::CaretDown(40), Until::Drawn, Some("page")));
            }
            ops.push_back(mark("end"));
        }
        "large" | "longline" => {
            let file = if name == "large" {
                "huge.txt"
            } else {
                "line.txt"
            };
            ops.push_back(mark("start"));
            ops.push_back(op(Action::Open(file), Until::Active(file), Some("open")));
            ops.push_back(op(Action::CaretToEnd, Until::Drawn, Some("to_end")));
            typing(&mut ops, 50, "type");
            ops.push_back(mark("end"));
        }
        "split" => {
            // Two views of the 900 KB file; typing in one shows in both.
            ops.push_back(op(Action::Open("big.rs"), Until::Active("big.rs"), None));
            ops.push_back(mark("start"));
            ops.push_back(op(Action::Split, Until::Drawn, Some("split")));
            ops.push_back(op(Action::CaretDown(1999), Until::Drawn, None));
            for i in 0..100 {
                let ch = if i % 6 == 5 { " " } else { "x" };
                ops.push_back(op(Action::ViewType(ch), Until::Drawn, Some("type_both")));
            }
            ops.push_back(mark("end"));
        }
        "multiselect" => {
            // Ten carets in the 900 KB file, typing 50 characters at each.
            ops.push_back(op(Action::Open("big.rs"), Until::Active("big.rs"), None));
            ops.push_back(op(Action::Carets(TEN_CARETS), Until::Drawn, None));
            ops.push_back(mark("start"));
            for i in 0..50 {
                let ch = if i % 6 == 5 { " " } else { "x" };
                ops.push_back(op(Action::ViewType(ch), Until::Drawn, Some("type")));
            }
            ops.push_back(mark("end"));
        }
        "panels" => {
            // UI-001: switching tool windows, as the rail buttons do; ten
            // rounds over eight views in the three docks.
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            ops.push_back(mark("start"));
            for _ in 0..10 {
                for view in PANELS {
                    ops.push_back(op(Action::ShowView(view), Until::Drawn, Some("show_view")));
                }
            }
            ops.push_back(mark("end"));
        }
        "search" => {
            // UI-001: find in files over the generated folder, first and
            // repeated, from the request to the frame after it finished.
            ops.push_back(op(Action::ShowView("search"), Until::Drawn, None));
            ops.push_back(mark("start"));
            for query in ["fn ", "value", "fn ", "zz-no-match"] {
                ops.push_back(op(Action::Search(query), Until::SearchDone, Some("search")));
            }
            ops.push_back(mark("end"));
        }
        "tree" => {
            // P4H-002: a project tree of 5,000 files in 50 folders, all
            // open, gone through from top to bottom and in jumps.
            ops.push_back(op(
                Action::SwitchFolder("tree"),
                Until::Folder("tree"),
                None,
            ));
            ops.push_back(op(Action::ShowView("explorer"), Until::TreeRows(50), None));
            ops.push_back(mark("start"));
            ops.push_back(op(
                Action::OpenFolders,
                Until::TreeRows(5_050),
                Some("open_all_folders"),
            ));
            ops.push_back(op(Action::Frames(true), Until::Drawn, None));
            for i in 0..=100 {
                ops.push_back(op(Action::TreeRow(i * 10), Until::Drawn, Some("scroll")));
            }
            for at in JUMPS {
                ops.push_back(op(Action::TreeRow(at), Until::Drawn, Some("jump")));
            }
            ops.push_back(op(Action::Frames(false), Until::Drawn, None));
            ops.push_back(mark("end"));
        }
        "tabs250" | "tabs500" | "tabs1000" => {
            // P4H-007: files of five languages in as many tabs, every
            // hundredth of them large; then tabs far apart, and two tabs
            // beside each other.
            let count: usize = name[4..].parse().ok()?;
            let paths: Vec<&'static str> = (0..count).map(scale_path).collect();
            ops.push_back(op(
                Action::SwitchFolder("tabs"),
                Until::Folder("tabs"),
                None,
            ));
            ops.push_back(mark("start"));
            for path in &paths {
                ops.push_back(op(Action::Open(path), Until::Active(path), Some("open")));
            }
            ops.push_back(mark("opened"));
            let mut rng = XorShift(2026);
            let mut current = count - 1;
            for _ in 0..100 {
                let next = (rng.next() * count as f64) as usize;
                current = if next == current {
                    (next + 1) % count
                } else {
                    next
                };
                ops.push_back(op(
                    Action::ActivateTab(current),
                    Until::Active(paths[current]),
                    Some("switch"),
                ));
            }
            for i in 0..40 {
                ops.push_back(op(
                    Action::ActivateTab(i % 2),
                    Until::Active(paths[i % 2]),
                    Some("pair"),
                ));
            }
            typing(&mut ops, 20, "type");
            ops.push_back(mark("end"));
        }
        "everywhere" => {
            // P4H-002: Search Everywhere over the same 5,000 files, one
            // letter at a time and back.
            ops.push_back(op(
                Action::SwitchFolder("tree"),
                Until::Folder("tree"),
                None,
            ));
            ops.push_back(op(
                Action::Everywhere(""),
                Until::FilesListed,
                Some("first_open"),
            ));
            ops.push_back(mark("start"));
            for _ in 0..10 {
                for text in [
                    "u", "un", "uni", "unit", "unit4", "unit42", "unit4", "unit", "zq", "",
                ] {
                    ops.push_back(op(Action::Everywhere(text), Until::Drawn, Some("letter")));
                }
            }
            ops.push_back(mark("end"));
        }
        "themes" => {
            // P4H-002: the colour theme changed while a large decorated
            // file is on the screen.
            ops.push_back(op(Action::Open("big.rs"), Until::Active("big.rs"), None));
            ops.push_back(op(Action::None, Until::Decorated, None));
            ops.push_back(mark("start"));
            for _ in 0..10 {
                for theme in ["builtin.light", "builtin.dark"] {
                    ops.push_back(op(Action::Theme(theme), Until::Drawn, Some("switch")));
                }
            }
            ops.push_back(mark("end"));
        }
        "decorations" => {
            // EM-006 owner review: the computed decoration providers (the
            // rainbow extensions, as settings enable them) in the window,
            // on the 900 KB Rust file. Steps that move end when the lines
            // around the caret are decorated, so filling counts.
            ops.push_back(op(Action::Open("big.rs"), Until::Active("big.rs"), None));
            ops.push_back(op(Action::None, Until::Decorated, Some("open_decorated")));
            ops.push_back(mark("start"));
            ops.push_back(op(Action::Frames(true), Until::Drawn, None));
            ops.push_back(op(
                Action::CaretToEnd,
                Until::Decorated,
                Some("to_end_cold"),
            ));
            ops.push_back(op(Action::GotoLine(0), Until::Decorated, None));
            for _ in 0..60 {
                ops.push_back(op(
                    Action::CaretDown(40),
                    Until::Decorated,
                    Some("scroll_page"),
                ));
            }
            for at in JUMPS {
                ops.push_back(op(
                    Action::GotoLine(at),
                    Until::Decorated,
                    Some("goto_line"),
                ));
            }
            ops.push_back(op(Action::GotoLine(500), Until::Decorated, None));
            typing(&mut ops, 60, "type");
            for i in 0..100 {
                let ch = if i % 10 == 9 { "\n" } else { "y" };
                ops.push_back(op(
                    Action::ViewType(ch),
                    Until::Decorated,
                    Some("rapid_edit"),
                ));
            }
            ops.push_back(op(Action::Frames(false), Until::Drawn, None));
            ops.push_back(mark("end"));
        }
        "notifications" => {
            // NF-018 (deferred from UI-006): bursts of notifications while
            // typing, 600 in all (past the core's bound of 500, so the
            // oldest are dropped), then the centre opened over them.
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            ops.push_back(op(Action::CaretDown(3), Until::Drawn, None));
            ops.push_back(mark("start"));
            ops.push_back(op(Action::Frames(true), Until::Drawn, None));
            for _ in 0..12 {
                ops.push_back(op(Action::Notify(50), Until::Drawn, Some("burst")));
                typing(&mut ops, 10, "typing_under_load");
            }
            ops.push_back(op(
                Action::ShowView("notifications"),
                Until::Drawn,
                Some("open_centre"),
            ));
            ops.push_back(op(Action::Frames(false), Until::Drawn, None));
            ops.push_back(mark("end"));
        }
        "conversations" => {
            // AW-013: long conversations, 20 conversation tabs, and typing
            // while messages are kept. The conversations are left in the
            // configuration folder, so that a second start restores them.
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            ops.push_back(op(Action::CaretDown(3), Until::Drawn, None));
            typing(&mut ops, 100, "typing");
            // The first use of Sorite AI, which activates it.
            ops.push_back(op(
                Action::ShowView(ide_core::ai_workbench::SESSIONS_VIEW),
                Until::Drawn,
                Some("first_use"),
            ));
            ops.push_back(op(Action::KeepConversations(1, 300), Until::Drawn, None));
            ops.push_back(op(Action::KeepConversations(1, 10_000), Until::Drawn, None));
            ops.push_back(op(Action::KeepConversations(18, 40), Until::Drawn, None));
            for ch in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"].repeat(10) {
                ops.push_back(op(
                    Action::TypeAndKeep(ch),
                    Until::Drawn,
                    Some("typing_while_keeping"),
                ));
            }
            // What was kept is on the disk before the memory is read.
            ops.push_back(op(
                Action::None,
                Until::Elapsed(Duration::from_secs(5)),
                None,
            ));
            ops.push_back(mark("start"));
            for (at, open, scroll) in [
                (0, "open_300_messages", "scroll_300_messages"),
                (1, "open_10000_messages", "scroll_10000_messages"),
            ] {
                ops.push_back(op(Action::OpenConversation(at), Until::Drawn, Some(open)));
                for i in 0..100 {
                    ops.push_back(op(
                        Action::ConversationAt(1000 - i * 10),
                        Until::Drawn,
                        Some(scroll),
                    ));
                }
            }
            ops.push_back(mark("long"));
            for at in 2..20 {
                ops.push_back(op(
                    Action::OpenConversation(at),
                    Until::Drawn,
                    Some("open_40_messages"),
                ));
            }
            ops.push_back(mark("end"));
        }
        "preview" => {
            // NF-021: reclamation. The preview of a Markdown file is opened
            // and closed 100 times; the driver
            // (tools/perf/preview_reclamation.py) samples the process
            // tree's memory before, while open and 30 s after the close of
            // cycles 1, 20 and 100.
            ops.push_back(op(
                Action::Open("README.md"),
                Until::Active("README.md"),
                None,
            ));
            ops.push_back(op(
                Action::None,
                Until::Elapsed(Duration::from_secs(5)),
                None,
            ));
            ops.push_back(mark("before"));
            for cycle in 1..=100 {
                let label = if cycle == 1 { "first_open" } else { "open" };
                ops.push_back(op(Action::OpenPreview, Until::PreviewShown, Some(label)));
                let marks = match cycle {
                    1 => Some(("open_1", "after_1")),
                    20 => Some(("open_20", "after_20")),
                    100 => Some(("open_100", "after_100")),
                    _ => None,
                };
                if let Some((open, _)) = marks {
                    ops.push_back(mark(open));
                }
                ops.push_back(op(Action::ClosePreviews, Until::NoPreview, None));
                if let Some((_, after)) = marks {
                    ops.push_back(op(
                        Action::None,
                        Until::Elapsed(Duration::from_secs(30)),
                        None,
                    ));
                    ops.push_back(mark(after));
                }
            }
            ops.push_back(mark("end"));
        }
        "idle" => {
            // A settled file for 10 s: what still happens (frames drawn).
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            ops.push_back(op(
                Action::None,
                Until::Elapsed(Duration::from_secs(5)),
                None,
            ));
            ops.push_back(mark("start"));
            ops.push_back(op(Action::Frames(true), Until::Drawn, None));
            ops.push_back(op(
                Action::None,
                Until::Elapsed(Duration::from_secs(10)),
                Some("idle_window"),
            ));
            ops.push_back(op(Action::Frames(false), Until::Drawn, None));
            ops.push_back(mark("end"));
        }
        "terminal" => {
            // What is typed is on the screen too, so it never spells the
            // word waited for. Windows has `cmd`, which knows neither `seq`
            // nor these quotes; `numbers.txt` is made with the folder.
            let (ready, flood) = if cfg!(windows) {
                ("echo rea^dy\r", "type numbers.txt & echo flo^od-42\r")
            } else {
                ("echo rea''dy\r", "seq 1 200000; echo flood-$((40+2))\r")
            };
            ops.push_back(op(Action::NewTerminal, Until::Drawn, None));
            ops.push_back(op(
                Action::TerminalWrite(ready),
                Until::TerminalShows("ready"),
                None,
            ));
            ops.push_back(mark("start"));
            ops.push_back(op(Action::Frames(true), Until::Drawn, None));
            ops.push_back(op(
                Action::TerminalWrite(flood),
                Until::TerminalShows("flood-42"),
                Some("flood"),
            ));
            ops.push_back(op(Action::Frames(false), Until::Drawn, None));
            ops.push_back(mark("end"));
        }
        "ai" => {
            ops.push_back(op(Action::Open("main.rs"), Until::Active("main.rs"), None));
            // The question is about the open file, so its tab stays in
            // front: the conversation's tab opens when it is sent.
            ops.push_back(op(Action::ExplainLine2, Until::PreviewOpen, None));
            ops.push_back(mark("start"));
            // The driver presses Send in the preview.
            ops.push_back(mark("approve"));
            ops.push_back(op(Action::None, Until::AnswerShows("chunk-0 "), None));
            ops.push_back(op(Action::Frames(true), Until::Drawn, None));
            ops.push_back(op(
                Action::None,
                Until::AnswerShows("END-OF-STREAM"),
                Some("stream"),
            ));
            ops.push_back(op(Action::Frames(false), Until::Drawn, None));
            ops.push_back(mark("end"));
        }
        "language" => {
            ops.push_back(mark("start"));
            ops.push_back(op(
                Action::Open("lang.rs"),
                Until::MoreDiagnostics(1),
                Some("open_to_diagnostics"),
            ));
            for _ in 0..20 {
                ops.push_back(op(Action::CaretToEnd, Until::Drawn, None));
                ops.push_back(op(
                    Action::Type("\nERROR"),
                    Until::MoreDiagnostics(1),
                    Some("edit_to_diagnostics"),
                ));
            }
            ops.push_back(mark("before_close"));
            ops.push_back(op(Action::CloseActive, Until::Drawn, None));
            ops.push_back(op(
                Action::None,
                Until::Elapsed(Duration::from_secs(12)),
                None,
            ));
            ops.push_back(mark("after_idle"));
        }
        _ => return None,
    }
    Some(ops)
}

pub(super) struct Workload {
    name: String,
    ops: VecDeque<Op>,
    current: Option<Running>,
    samples: BTreeMap<&'static str, Vec<f64>>,
    frames: Option<(Vec<f64>, Option<Instant>)>,
    frame_intervals: Vec<f64>,
    started: Instant,
    error: Option<String>,
    finished: bool,
    /// AW-013: the conversations this workload keeps, oldest first.
    conversations: Vec<ConversationId>,
    /// The AI preview's Send button in window pixels, for the driver.
    pub(super) send_button: Option<egui::Pos2>,
}

struct Running {
    op: Op,
    applied: Instant,
    /// The frame that drew the result; the step ends when the next starts.
    drawn: bool,
    active_before: Option<ide_core::documents::DocumentId>,
    diagnostics_before: usize,
}

impl Workload {
    pub(super) fn new(name: &str) -> Self {
        let (ops, error) = match script(name) {
            Some(ops) => (ops, None),
            None => (
                VecDeque::new(),
                Some(format!(
                    "unknown workload {name} (egui has no split, multiselect or lifecycle)"
                )),
            ),
        };
        Self {
            name: name.to_owned(),
            ops,
            current: None,
            samples: BTreeMap::new(),
            frames: None,
            frame_intervals: Vec::new(),
            started: Instant::now(),
            error,
            finished: false,
            conversations: Vec::new(),
            send_button: None,
        }
    }
}

impl SoriteApp {
    fn relative(&self, path: &str) -> Option<PathBuf> {
        self.ide.workspace().map(|w| w.root().join(path))
    }

    fn diagnostics_of_active(&self) -> usize {
        self.active()
            .and_then(|d| self.ide.document(d))
            .map_or(0, |d| d.diagnostics.len())
    }

    /// Start of a frame: finish the step whose result the previous frame
    /// drew, then apply the next action.
    /// What the Markdown previews were doing, for a timeout report: the
    /// Windows dev build sometimes never shows the first one (tracked to
    /// P4-043), and the stage says where it stopped.
    fn preview_state(&self) -> String {
        let groups = &self.shell.groups;
        let mut parts: Vec<String> = self
            .previews
            .tabs
            .iter()
            .map(|(key, tab)| {
                let group = groups.groups.iter().position(|g| g.tabs.contains(key));
                let active = group.is_some_and(|g| groups.groups[g].active.as_ref() == Some(key));
                format!(
                    "{key:?}: stage {:?}, host {}, group {group:?}, active {active}, window shown {}",
                    tab.model.stage,
                    tab.host.is_some(),
                    tab.window_shown()
                )
            })
            .collect();
        if parts.is_empty() {
            parts.push("no preview tab".into());
        }
        format!("{} group(s); {}", groups.groups.len(), parts.join("; "))
    }

    pub(super) fn workload_before_frame(&mut self) {
        let now = Instant::now();
        let previews = self
            .perf
            .workload
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .filter(|r| {
                !r.drawn
                    && matches!(r.op.until, Until::PreviewShown)
                    && r.applied.elapsed() > TIMEOUT
            })
            .map(|_| self.preview_state());
        let Some(w) = self.perf.workload.as_mut() else {
            return;
        };
        if let Some((_, last)) = &mut w.frames
            && let Some(t) = last.replace(now)
        {
            w.frame_intervals.push((now - t).as_secs_f64() * 1000.0);
        }
        if w.finished || w.error.is_some() {
            return;
        }
        if let Some(running) = &w.current {
            if !running.drawn {
                if running.applied.elapsed() > TIMEOUT {
                    w.error = Some(match &previews {
                        Some(state) => format!("timed out at {:?} ({state})", running.op),
                        None => format!("timed out at {:?}", running.op),
                    });
                }
                return;
            }
            let running = w.current.take().expect("checked");
            if let Some(label) = running.op.label {
                w.samples
                    .entry(label)
                    .or_default()
                    .push((now - running.applied).as_secs_f64() * 1000.0);
            }
        }
        // Leave the first frames to startup (the folder opens on frame 0).
        if self.perf.frames < 3 || self.ide.workspace().is_none() {
            return;
        }
        if w.ops.is_empty()
            && let Some(minutes) = soak_minutes(&w.name)
        {
            // Told and forgotten, so that the figures do not grow with it.
            println!(
                "{{\"metric\":\"soak\",\"seconds\":{:.0},\"steps\":{}}}",
                w.started.elapsed().as_secs_f64(),
                steps_json(&w.samples)
            );
            if w.started.elapsed() < Duration::from_secs(minutes * 60) {
                w.samples.clear();
                w.frame_intervals.clear();
                w.ops = soak_round();
            }
        }
        let Some(op) = w.ops.pop_front() else {
            w.finished = true;
            return;
        };
        let active_before = self.active();
        let diagnostics_before = self.diagnostics_of_active();
        let mut error = None;
        match &op.action {
            Action::None => {}
            Action::Mark(name) => {
                let button = self
                    .perf
                    .workload
                    .as_ref()
                    .and_then(|w| w.send_button)
                    .filter(|_| *name == "approve")
                    .map_or_else(String::new, |p| {
                        format!(",\"click\":[{:.0},{:.0}]", p.x, p.y)
                    });
                // What the kit reads where it cannot sample from outside.
                let own = ide_core::metrics::own_usage()
                    .map_or_else(|| "null".to_owned(), |u| u.measures_json());
                println!(
                    "{{\"progress\":\"{name}\",\"ms\":{:.0},\"own\":{own}{button}}}",
                    self.perf.process_start.elapsed().as_secs_f64() * 1000.0
                );
            }
            Action::Open(path) => match self.relative(path) {
                Some(full) => self.open_file(&full),
                None => error = Some("no workspace".to_owned()),
            },
            Action::NextTab => {
                self.run_shell_command(ide_core::commands::ids::NEXT_TAB);
            }
            Action::CaretDown(lines) => {
                if let Some(id) = self.active()
                    && let Some(doc) = self.ide.document(id)
                {
                    let line = doc.text.char_to_line(doc.selection.head) + lines;
                    let line = line.min(doc.text.len_lines().saturating_sub(1));
                    let at = doc.text.line_to_char(line);
                    self.ide.set_selection(id, Selection::caret(at));
                    self.views.entry(id).or_default().scroll_to_caret = true;
                }
            }
            Action::GotoLine(at) => {
                if let Some(id) = self.active()
                    && let Some(doc) = self.ide.document(id)
                {
                    let lines = doc.text.len_lines();
                    let line = (lines.saturating_sub(1) * at / 1000).min(lines.saturating_sub(1));
                    let at = doc.text.line_to_char(line);
                    self.ide.set_selection(id, Selection::caret(at));
                    self.views.entry(id).or_default().scroll_to_caret = true;
                }
            }
            Action::CaretToEnd => {
                if let Some(id) = self.active()
                    && let Some(doc) = self.ide.document(id)
                {
                    let end = doc.text.len_chars();
                    self.ide.set_selection(id, Selection::caret(end));
                    self.views.entry(id).or_default().scroll_to_caret = true;
                }
            }
            Action::Type(text) => {
                if let Some(id) = self.active() {
                    self.ide.edit(id, EditCommand::Type((*text).into()));
                    self.views.entry(id).or_default().scroll_to_caret = true;
                }
            }
            Action::NewTerminal => self.new_terminal(),
            Action::CloseTerminals => {
                for (id, _) in self.ide.terminals() {
                    self.ide.close_terminal(id);
                }
            }
            Action::TerminalWrite(text) => {
                match self
                    .terminal
                    .model
                    .active
                    .and_then(|id| self.ide.terminal(id))
                {
                    Some(term) => {
                        if let Err(err) = term.write(text.as_bytes()) {
                            error = Some(err.to_string());
                        }
                    }
                    None => error = Some("no terminal".to_owned()),
                }
            }
            Action::ExplainLine2 => {
                if let Some(id) = self.active()
                    && let Some(doc) = self.ide.document(id)
                {
                    let from = doc.text.line_to_char(1);
                    let to = doc.text.line_to_char(2).saturating_sub(1);
                    self.ide.set_selection(id, Selection::new(from, to));
                }
                self.ai_command(AiCommand::ExplainSelection);
            }
            Action::ActivateTab(i) => {
                match self.shell.groups.active_group().tabs.get(*i).copied() {
                    Some(ide_workbench::model::shell::TabKey::Document(id)) => {
                        self.show_document(id)
                    }
                    _ => error = Some(format!("no document tab {i}")),
                }
            }
            Action::SwitchFolder(name) => {
                match self
                    .ide
                    .workspace()
                    .and_then(|w| w.root().parent().map(|p| p.join(name)))
                {
                    Some(folder) => self.open_path(&folder),
                    None => error = Some("no workspace".to_owned()),
                }
            }
            Action::CloseActive => {
                if let Some(id) = self.active() {
                    self.close_document(id, true);
                }
            }
            Action::Split => {
                self.run_shell_command("view.splitEditor");
            }
            Action::Carets(lines) => {
                if let Some(id) = self.active()
                    && let Some(doc) = self.ide.document(id)
                {
                    let last = doc.text.len_lines().saturating_sub(1);
                    let at: Vec<usize> = lines
                        .iter()
                        .map(|l| {
                            let l = (*l).min(last);
                            if l < last {
                                doc.text.line_to_char(l + 1).saturating_sub(1)
                            } else {
                                doc.text.len_chars()
                            }
                        })
                        .collect();
                    self.views.entry(id).or_default().scripted_carets = Some(at);
                }
            }
            Action::ViewType(text) => {
                if let Some(id) = self.active() {
                    let v = self.views.entry(id).or_default();
                    v.scripted
                        .push(ide_editor_view::Action::Text((*text).into()));
                    v.scroll_to_caret = true;
                }
            }
            Action::ShowView(view) => self.show_view(view),
            Action::KeepConversations(count, messages) => {
                for _ in 0..*count {
                    match self.keep_conversation(*messages) {
                        Ok(id) => {
                            let w = self.perf.workload.as_mut().expect("checked");
                            w.conversations.push(id);
                        }
                        Err(err) => error = Some(err),
                    }
                }
            }
            Action::OpenConversation(at) => {
                let w = self.perf.workload.as_ref().expect("checked");
                error = match w.conversations.get(*at).cloned() {
                    Some(id) => self
                        .open_contributed_tab(ide_core::ai_workbench::CONVERSATION_TAB, id.as_str())
                        .err(),
                    None => Some(format!("no conversation {at}")),
                };
            }
            Action::ConversationAt(at) => self.show_conversation_at(*at),
            Action::TypeAndKeep(text) => {
                if let Some(id) = self.active() {
                    self.ide.edit(id, EditCommand::Type((*text).into()));
                }
                let w = self.perf.workload.as_ref().expect("checked");
                if let Some(id) = w.conversations.first().cloned() {
                    error = self
                        .ide
                        .conversation_append(&id, TurnKind::Answer, &MESSAGE.repeat(4))
                        .err();
                }
            }
            Action::Notify(count) => {
                use ide_core::notifications::{
                    NotificationLevel, NotificationSource, NotificationSpec,
                };
                let levels = [
                    NotificationLevel::Info,
                    NotificationLevel::Success,
                    NotificationLevel::Warning,
                    NotificationLevel::Error,
                ];
                for i in 0..*count {
                    self.ide.notify(NotificationSpec::new(
                        levels[i % levels.len()],
                        NotificationSource::Subsystem("perf"),
                        format!("Load notification {i}"),
                        "Posted by the notifications workload.",
                    ));
                }
            }
            Action::OpenFolders => {
                let closed: Vec<_> = (0..self.explorer.len())
                    .filter_map(|i| self.explorer.row(&self.ide, i, None))
                    .filter(|row| row.folder && !row.expanded)
                    .map(|row| row.key)
                    .collect();
                for key in closed {
                    self.explorer.toggle(&key, Some(true));
                }
            }
            Action::TreeRow(at) => {
                let last = self.explorer.len().saturating_sub(1);
                self.explorer.focus_row(&self.ide, last * at / 1000);
                self.explorer.scroll_requested = true;
            }
            Action::Everywhere(text) => {
                if self.shell.palette.is_none() {
                    self.open_palette(Palette::everywhere(Category::All, ""));
                }
                match &mut self.shell.palette {
                    Some(palette) => palette.set_query(text, now),
                    None => error = Some("Search Everywhere did not open".to_owned()),
                }
            }
            Action::Theme(id) => error = self.ide.set_theme(id).err(),
            Action::Search(text) => {
                if let Err(err) = self.search.search_for(&mut self.ide, text) {
                    error = Some(err);
                }
            }
            Action::Frames(on) => {
                let w = self.perf.workload.as_mut().expect("checked");
                w.frames = on.then(|| (Vec::new(), Some(now)));
            }
            Action::OpenPreview => self.open_markdown_preview(),
            Action::ClosePreviews => {
                let open: Vec<(usize, ide_workbench::model::shell::TabKey)> = self
                    .shell
                    .groups
                    .groups
                    .iter()
                    .enumerate()
                    .flat_map(|(g, group)| group.tabs.iter().map(move |t| (g, *t)))
                    .filter(|(_, t)| matches!(t, ide_workbench::model::shell::TabKey::Preview(_)))
                    .collect();
                // Last group first: closing a group's only tab removes it.
                for (group, tab) in open.into_iter().rev() {
                    if let ide_workbench::model::shell::TabKey::Preview(doc) = tab {
                        self.close_preview_tab(group, doc);
                    }
                }
            }
        }
        let w = self.perf.workload.as_mut().expect("checked");
        if error.is_some() {
            w.error = error;
            return;
        }
        w.current = Some(Running {
            op,
            applied: now,
            drawn: false,
            active_before,
            diagnostics_before,
        });
    }

    /// AW-013: one conversation of `messages` messages of about 1 KiB.
    fn keep_conversation(&mut self, messages: usize) -> Result<ConversationId, String> {
        let text = MESSAGE.repeat(8);
        let id = self.ide.conversation_start(&text)?;
        for i in 1..messages {
            let kind = match i % 2 {
                0 => TurnKind::Prompt,
                _ => TurnKind::Answer,
            };
            self.ide.conversation_append(&id, kind, &text)?;
        }
        Ok(id)
    }

    /// Whether the lines around the caret carry each bound provider's
    /// computed decorations (a Rust file has brackets and indented lines
    /// on every screen). Measurement only: the editor draws whatever the
    /// core returns.
    fn decorated_around_caret(&self) -> bool {
        use ide_core::contracts::decorations::ComputedKind;
        use ide_core::decorations::DecorationKind;
        let providers = self.ide.decoration_providers();
        if providers.is_empty() {
            return true;
        }
        let Some(id) = self.active() else {
            return false;
        };
        let Some(doc) = self.ide.document(id) else {
            return false;
        };
        let line = doc
            .text
            .char_to_line(doc.selection.head.min(doc.text.len_chars()));
        let lines = line.saturating_sub(20)..(line + 20).min(doc.text.len_lines());
        let found = self.ide.decorations(id, lines);
        let (mut fg, mut guide) = (false, false);
        for d in &found {
            match &d.kind {
                DecorationKind::Computed(ComputedKind::Foreground(_)) => fg = true,
                DecorationKind::Computed(ComputedKind::Guide { .. }) => guide = true,
                _ => {}
            }
        }
        providers.iter().all(|p| {
            if p.contains("bracket") {
                fg
            } else if p.contains("indent") {
                guide
            } else {
                fg || guide
            }
        })
    }

    fn workload_done(&self, running: &Running) -> bool {
        match &running.op.until {
            Until::Drawn => true,
            Until::Decorated => self.decorated_around_caret(),
            Until::Elapsed(d) => running.applied.elapsed() >= *d,
            Until::Active(path) => {
                let want = self.relative(path);
                self.active()
                    .and_then(|d| self.ide.document(d))
                    .is_some_and(|d| Some(&d.path) == want.as_ref())
            }
            Until::OtherTab => self.active() != running.active_before,
            Until::NotActive(path) => {
                let gone = self.relative(path);
                !self
                    .active()
                    .and_then(|d| self.ide.document(d))
                    .is_some_and(|d| Some(&d.path) == gone.as_ref())
            }
            Until::SearchDone => matches!(
                self.ide.search_state(),
                ide_core::search::SearchState::Done(_) | ide_core::search::SearchState::Failed(_)
            ),
            Until::Folder(name) => self
                .ide
                .workspace()
                .and_then(|w| w.root().file_name().map(|n| n == *name))
                .unwrap_or(false),
            Until::TerminalShows(text) => self
                .terminal
                .model
                .active
                .and_then(|id| self.ide.terminal(id))
                .is_some_and(|t| t.contents().contains(text)),
            Until::AnswerShows(text) => self
                .ide
                .ai()
                .chat
                .turns
                .iter()
                .any(|t| t.text.contains(text)),
            Until::PreviewShown => self.active().is_some_and(|doc| {
                self.previews
                    .tabs
                    .get(&ide_workbench::model::shell::TabKey::Preview(doc))
                    .is_some_and(|t| {
                        t.model.stage == ide_workbench::model::markdown_preview::Stage::Shown
                    })
            }),
            Until::NoPreview => self.previews.tabs.is_empty(),
            Until::TreeRows(n) => self.explorer.len() >= *n,
            Until::FilesListed => self.ide.file_list_ready(),
            Until::PreviewOpen => matches!(self.dialog, Some(Dialog::AiPreview { .. })),
            Until::MoreDiagnostics(n) => {
                self.active().is_some()
                    && self.diagnostics_of_active() >= running.diagnostics_before + n
            }
        }
    }

    /// End of a frame: note whether it drew the current step's result, and
    /// report once the script has finished.
    pub(super) fn workload_after_frame(&mut self, ctx: &egui::Context) {
        let Some(w) = self.perf.workload.as_ref() else {
            return;
        };
        if let Some(running) = &w.current
            && !running.drawn
            && self.workload_done(running)
        {
            self.perf
                .workload
                .as_mut()
                .expect("checked")
                .current
                .as_mut()
                .expect("checked")
                .drawn = true;
        }
        let w = self.perf.workload.as_ref().expect("checked");
        if !(w.finished || w.error.is_some()) {
            // A new frame is needed to apply the next action or to end a
            // step whose result this frame drew. Waits for a file, server,
            // terminal or stream are woken by the core like normal use
            // (with a slow safety net), so the harness adds no busy frames.
            match &w.current {
                Some(r) if !r.drawn => match r.op.until {
                    Until::Elapsed(d) => {
                        ctx.request_repaint_after(d.saturating_sub(r.applied.elapsed()));
                    }
                    // Filling runs in the core's turns, one per frame.
                    Until::Drawn | Until::Decorated => ctx.request_repaint(),
                    _ => ctx.request_repaint_after(Duration::from_millis(100)),
                },
                _ => ctx.request_repaint(),
            }
            return;
        }
        if self.perf.reported {
            return;
        }
        let error = w
            .error
            .as_deref()
            .map_or_else(|| "null".to_owned(), json_string);
        println!(
            "{{\"metric\":\"workload\",\"frontend\":\"egui\",\"name\":{},\"ok\":{},\"error\":{error},\"total_ms\":{:.0},\"steps\":{},\"frame_interval\":{}}}",
            json_string(&w.name),
            w.error.is_none(),
            w.started.elapsed().as_secs_f64() * 1000.0,
            steps_json(&w.samples),
            stats(&w.frame_intervals),
        );
        self.perf.reported = true;
        self.allow_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn steps_json(samples: &BTreeMap<&'static str, Vec<f64>>) -> String {
    let steps: Vec<String> = samples
        .iter()
        .map(|(label, v)| format!("\"{label}\":{}", stats(v)))
        .collect();
    format!("{{{}}}", steps.join(","))
}

fn stats(values: &[f64]) -> String {
    if values.is_empty() {
        return "null".to_owned();
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    let p99 = if v.len() >= 100 {
        format!("{:.3}", q(0.99))
    } else {
        "null".to_owned()
    };
    format!(
        "{{\"median_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{p99},\"max_ms\":{:.3},\"samples\":{}}}",
        q(0.5),
        q(0.95),
        v[v.len() - 1],
        v.len()
    )
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_workload_has_a_script_and_unknown_names_are_refused() {
        for name in [
            "open50",
            "open100",
            "tabs",
            "tabsrandom",
            "tabs250",
            "tabs500",
            "tabs1000",
            "cycles",
            "workspace",
            "scroll",
            "large",
            "longline",
            "files",
            "terminal",
            "ai",
            "language",
        ] {
            let ops = script(name).unwrap_or_else(|| panic!("{name}"));
            assert!(
                ops.iter().any(|o| o.label.is_some()),
                "{name} measures something"
            );
        }
        // NF-009: the native editor has split panes and several carets, so
        // the matrix runs these too.
        // UI-001 and NF-018: native-only workloads.
        for name in [
            "split",
            "multiselect",
            "idle",
            "panels",
            "search",
            "notifications",
            "decorations",
            "conversations",
            "preview",
        ] {
            let ops = script(name).unwrap_or_else(|| panic!("{name}"));
            assert!(
                ops.iter().any(|o| o.label.is_some()),
                "{name} measures something"
            );
        }
        let round = script("soak120").expect("a round of the soak");
        for folder in ["ws2", "ws"] {
            assert!(
                round
                    .iter()
                    .any(|op| matches!(op.action, Action::SwitchFolder(f) if f == folder)),
                "a round goes to {folder}"
            );
        }
        for name in ["nope", "soak", "soak0", "soak9999"] {
            assert!(Workload::new(name).error.is_some(), "{name}");
        }
    }

    #[test]
    fn the_webview_app_runs_the_same_workloads() {
        let web = include_str!("../../desktop-web/src/perf/workloads.ts");
        for name in [
            "open50",
            "open100",
            "tabs",
            "tabsrandom",
            "cycles",
            "workspace",
            "scroll",
            "large",
            "longline",
            "files",
            "split",
            "multiselect",
            "lifecycle",
            "ipc",
            "idle",
            "terminal",
            "ai",
            "language",
        ] {
            assert!(
                web.contains(&format!("async {name}(")),
                "{name} missing in workloads.ts"
            );
            if !matches!(name, "split" | "multiselect" | "lifecycle" | "ipc" | "idle") {
                assert!(script(name).is_some(), "{name} missing here");
            }
        }
    }

    #[test]
    fn report_strings_are_json() {
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
        assert_eq!(stats(&[]), "null");
        assert_eq!(
            stats(&[3.0, 1.0, 2.0]),
            "{\"median_ms\":2.000,\"p95_ms\":3.000,\"p99_ms\":null,\"max_ms\":3.000,\"samples\":3}"
        );
    }
}
