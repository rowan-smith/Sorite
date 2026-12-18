//! UI-001: the unified UI feature inventory cannot fall behind the
//! registries. Every command (the core's built-ins, the native shell's and
//! the WebView page's), every view, status item and settings section, and
//! every WebView component has a line in
//! `docs/docs/roadmap/data/unified-ui-inventory.json` (where it is reached
//! today, its state, its place in the unified shell and the package that
//! moves it there); the page `docs/docs/roadmap/unified-ui-inventory.md`
//! is generated from both. Regenerate with
//! `UPDATE_UI_INVENTORY=1 cargo test -p ide-workbench --test ui_inventory`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ide_core::commands::{CommandRegistry, MenuLocation};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::shell::SHELL_COMMANDS;
use serde_json::Value;

/// Lines per group the inventory may hold: a bound on the data file and
/// a guard against a runaway generator.
const MAX_LINES: usize = 2_000;

const STATES: &[&str] = &["working", "partial", "missing"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Rows of the Markdown table under `heading` in the parity list whose
/// first cell is code: (first cell, second cell, third cell).
fn parity_rows(heading: &str) -> Vec<(String, String, String)> {
    let doc =
        std::fs::read_to_string(repo().join("docs/docs/roadmap/native-frontend-validation.md"))
            .unwrap();
    let start = doc.find(heading).unwrap_or_else(|| panic!("no {heading}"));
    doc[start..]
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with('#'))
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            let cells: Vec<&str> = l.trim_matches('|').split(" | ").map(str::trim).collect();
            let cell = |i: usize| cells.get(i).copied().unwrap_or("").to_string();
            (cell(0).trim_matches('`').to_string(), cell(1), cell(2))
        })
        .collect()
}

struct Command {
    id: String,
    title: String,
    category: String,
    /// Where the WebView workbench offers it.
    web: String,
}

fn menu_name(m: &MenuLocation) -> &'static str {
    match m {
        MenuLocation::Palette => "palette",
        MenuLocation::MainMenu => "main menu",
        MenuLocation::EditorContext => "editor menu",
        MenuLocation::ExplorerContext => "Explorer menu",
        MenuLocation::TabContext => "tab menu",
        MenuLocation::Toolbar => "toolbar",
        MenuLocation::RecentProjectContext => "recent project menu",
        MenuLocation::SymbolContext => "symbol menu",
        MenuLocation::DiagnosticContext => "problem menu",
        MenuLocation::TestContext => "test menu",
        MenuLocation::ChangeContext => "change menu",
        MenuLocation::StackFrameContext => "stack frame menu",
        MenuLocation::ReferenceContext => "reference menu",
    }
}

/// Every command of both frontends, by id: the core's, then the native
/// shell's, then the WebView page's own.
fn commands() -> Vec<Command> {
    let mut out: BTreeMap<String, Command> = BTreeMap::new();
    let registry = CommandRegistry::with_builtins();
    for c in registry.iter() {
        let mut web: Vec<&str> = c.meta.menus.iter().map(menu_name).collect();
        if c.meta.default_shortcut.is_some() {
            web.push("key");
        }
        out.insert(
            c.id.clone(),
            Command {
                id: c.id.clone(),
                title: c.title.clone(),
                category: c.meta.category.clone(),
                web: web.join(", "),
            },
        );
    }
    let page: BTreeMap<String, (String, String)> = parity_rows("### Commands of the WebView page")
        .into_iter()
        .map(|(id, title, category)| (id, (title, category)))
        .collect();
    for (id, title, category, _) in SHELL_COMMANDS {
        out.entry((*id).to_string()).or_insert_with(|| Command {
            id: (*id).to_string(),
            title: (*title).to_string(),
            category: (*category).to_string(),
            web: if page.contains_key(*id) {
                "page command (palette)".into()
            } else {
                "none (native shell only)".into()
            },
        });
    }
    for (id, (title, category)) in page {
        out.entry(id.clone()).or_insert(Command {
            id,
            title,
            category,
            web: "page command (palette)".into(),
        });
    }
    out.into_values().collect()
}

/// (id, title) of the core's built-in views, status items and settings
/// sections.
/// Views (id, title), status item ids, settings sections (id, title).
type Presentation = (Vec<(String, String)>, Vec<String>, Vec<(String, String)>);

fn presentation() -> Presentation {
    let dir = tempfile::tempdir().unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
    let p = ide.presentation();
    (
        p.views()
            .iter()
            .map(|v| (v.id.clone(), v.title.clone()))
            .collect(),
        p.status_items().iter().map(|s| s.id.clone()).collect(),
        p.settings_sections()
            .iter()
            .map(|s| (s.id.clone(), s.title.clone()))
            .collect(),
    )
}

fn group<'a>(data: &'a Value, name: &str) -> &'a serde_json::Map<String, Value> {
    data[name]
        .as_object()
        .unwrap_or_else(|| panic!("inventory has no `{name}` object"))
}

fn text<'a>(line: &'a Value, field: &str) -> &'a str {
    line[field].as_str().unwrap_or("")
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

/// Check the lines of `name` against `ids`: one line each, nothing stale,
/// fields present and states known.
fn check(data: &Value, name: &str, ids: &BTreeSet<String>, problems: &mut Vec<String>) {
    let lines = group(data, name);
    assert!(lines.len() <= MAX_LINES, "{name}: too many lines");
    for id in ids {
        match lines.get(id) {
            None => problems.push(format!("{name}: `{id}` has no line")),
            Some(line) => {
                for field in ["place", "package"] {
                    if text(line, field).is_empty() {
                        problems.push(format!("{name}: `{id}` has no {field}"));
                    }
                }
                if !STATES.contains(&text(line, "native")) {
                    problems.push(format!("{name}: `{id}` has an unknown state"));
                }
            }
        }
    }
    for id in lines.keys() {
        if !ids.contains(id) {
            problems.push(format!("{name}: `{id}` is not registered any more"));
        }
    }
}

fn page(data: &Value) -> String {
    let commands = commands();
    let (views, status, settings) = presentation();
    let components = parity_rows("### Views and components");
    let component_id = |file: &str| {
        Path::new(file)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };

    let mut problems = Vec::new();
    check(
        data,
        "commands",
        &commands.iter().map(|c| c.id.clone()).collect(),
        &mut problems,
    );
    check(
        data,
        "views",
        &views.iter().map(|v| v.0.clone()).collect(),
        &mut problems,
    );
    check(
        data,
        "status",
        &status.iter().cloned().collect(),
        &mut problems,
    );
    check(
        data,
        "settings",
        &settings.iter().map(|s| s.0.clone()).collect(),
        &mut problems,
    );
    check(
        data,
        "components",
        &components.iter().map(|c| component_id(&c.0)).collect(),
        &mut problems,
    );
    assert!(
        problems.is_empty(),
        "the inventory is behind the registries (edit docs/docs/roadmap/data/unified-ui-inventory.json):\n{}",
        problems.join("\n")
    );

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in ["commands", "views", "components", "status", "settings"] {
        for line in group(data, name).values() {
            *counts.entry(text(line, "native")).or_default() += 1;
        }
    }

    let mut out = String::from(
        "---\ntitle: Unified UI feature inventory\n---\n\n\
         <!-- Generated by crates/ide-workbench/tests/ui_inventory.rs from the registries and docs/docs/roadmap/data/unified-ui-inventory.json; do not edit. -->\n\n\
         # Unified UI feature inventory\n\n\
         Every command, view, status item, settings section and WebView component, where it is reached today, \
         and where it goes in the [unified interface](./unified-ui.md#where-each-tool-lives). \
         Made in UI-001 ([ledger](./unified-ui-validation.md)); a test fails when the registries gain an entry without a line here.\n\n\
         **Native state:** *working* means the native application reaches it from the model or the core; \
         *partial* means it is reached but drawn by the egui application's own older view or only part of it is there; \
         *missing* means the native application has no entry point yet. \
         Every registered command is also reached from the command palette, which becomes Search Everywhere's actions (UI-005).\n\n\
         The states are declared by hand in the data file. The test that generates this page checks that every registered entry has a line, \
         not that it works; the ledger names the tests that exercise each area.\n\n",
    );
    out.push_str(&format!(
        "Totals: {} working, {} partial, {} missing.\n",
        counts.get("working").unwrap_or(&0),
        counts.get("partial").unwrap_or(&0),
        counts.get("missing").unwrap_or(&0)
    ));

    let lines = group(data, "commands");
    let mut by_category: BTreeMap<&str, Vec<&Command>> = BTreeMap::new();
    for c in &commands {
        by_category.entry(&c.category).or_default().push(c);
    }
    out.push_str("\n## Commands\n");
    for (category, list) in by_category {
        out.push_str(&format!(
            "\n### {category}\n\n| Command | Id | Native today | WebView today | State | Unified place | Package |\n|---|---|---|---|---|---|---|\n"
        ));
        for c in list {
            let l = &lines[&c.id];
            out.push_str(&format!(
                "| {} | `{}` | {} | {} | {} | {} | {} |\n",
                cell(&c.title),
                c.id,
                cell(text(l, "native_entry")),
                cell(&c.web),
                text(l, "native"),
                cell(text(l, "place")),
                cell(text(l, "package")),
            ));
        }
    }

    let simple = |out: &mut String, heading: &str, name: &str, rows: &[(String, String)]| {
        let lines = group(data, name);
        out.push_str(&format!(
            "\n## {heading}\n\n| Name | Id | Native today | State | Unified place | Package | Note |\n|---|---|---|---|---|---|---|\n"
        ));
        for (id, title) in rows {
            let l = &lines[id];
            out.push_str(&format!(
                "| {} | `{}` | {} | {} | {} | {} | {} |\n",
                cell(title),
                id,
                cell(text(l, "native_entry")),
                text(l, "native"),
                cell(text(l, "place")),
                cell(text(l, "package")),
                cell(text(l, "note")),
            ));
        }
    };
    simple(&mut out, "Views", "views", &views);
    let status: Vec<(String, String)> = status
        .into_iter()
        .map(|id| {
            (
                id.trim_start_matches("sorite.status.").replace('_', " "),
                id,
            )
        })
        .map(|(title, id)| (id, title))
        .collect();
    simple(&mut out, "Status items", "status", &status);
    simple(&mut out, "Settings sections", "settings", &settings);
    let components: Vec<(String, String)> = components
        .iter()
        .map(|(file, what, _)| (component_id(file), what.clone()))
        .collect();
    let lines = group(data, "components");
    out.push_str(
        "\n## WebView components\n\n| Component | What it is | State | Unified place | Package | Native today |\n|---|---|---|---|---|---|\n",
    );
    for (id, what) in &components {
        let l = &lines[id];
        out.push_str(&format!(
            "| `{id}` | {} | {} | {} | {} | {} |\n",
            cell(what),
            text(l, "native"),
            cell(text(l, "place")),
            cell(text(l, "package")),
            cell(text(l, "note")),
        ));
    }

    let planned = data["planned"].as_array().cloned().unwrap_or_default();
    out.push_str(
        "\n## Planned controls without a service yet\n\nThese appear in the specification or the prototype but nothing in Sorite backs them yet. \
         They stay out of the interface (rule 5) and are listed on the settings Experiments page as not implemented until their package delivers them.\n\n\
         | Control | Where the reference puts it | What is missing | Package |\n|---|---|---|---|\n",
    );
    for p in &planned {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            cell(text(p, "name")),
            cell(text(p, "place")),
            cell(text(p, "missing")),
            cell(text(p, "package")),
        ));
    }
    out
}

#[test]
fn the_inventory_covers_every_registered_entry() {
    let data_path = repo().join("docs/docs/roadmap/data/unified-ui-inventory.json");
    let data: Value = serde_json::from_str(&std::fs::read_to_string(&data_path).unwrap()).unwrap();
    let want = page(&data);
    let path = repo().join("docs/docs/roadmap/unified-ui-inventory.md");
    if std::env::var_os("UPDATE_UI_INVENTORY").is_some() {
        std::fs::write(&path, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        have == want,
        "docs/docs/roadmap/unified-ui-inventory.md is stale: run UPDATE_UI_INVENTORY=1 cargo test -p ide-workbench --test ui_inventory"
    );
}
