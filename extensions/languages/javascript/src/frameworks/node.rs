//! Node.js packages: the scripts a package offers and its entry points,
//! from `package.json`. Nothing is run.

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkRun,
    FrameworkSpec, FrameworkStart, MAX_FACTS_PER_FILE, ProjectInput, clip, major_of,
    relative_import,
};
use ide_language_api::prelude::TaskAction;
use ide_language_api::relations::utf16_column;

use crate::tasks::script_action;

/// How a package script is named.
const SCRIPT: &str = "npm run ";

pub const ID: &str = "sorite.javascript.node";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Node.js packages",
    versions: &["22"],
    kinds: &[FactKind::LaunchProfile],
    extensions: &[],
    file_names: &["package.json"],
    project_files: super::PACKAGE_FILES,
    rules: &[],
};

#[derive(Debug)]
pub struct Node;

impl FrameworkModule for Node {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let package = super::package_json(project)?;
        let engines = package
            .get("engines")
            .and_then(|e| e.get("node"))
            .and_then(|n| n.as_str())
            .map(str::to_owned);
        Some(Detected {
            version: engines.as_deref().and_then(major_of),
            evidence: match &engines {
                Some(range) => format!("package.json, engines.node {range}"),
                None => "package.json (no engines.node)".into(),
            },
            needs_facts: false,
        })
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        let Ok(package) = serde_json::from_str::<serde_json::Value>(input.text) else {
            return;
        };
        let text = input.text;
        if let Some(scripts) = package.get("scripts").and_then(|s| s.as_object()) {
            let start = text.find("\"scripts\"").unwrap_or(0);
            for (name, command) in scripts {
                if out.len() >= MAX_FACTS_PER_FILE {
                    return;
                }
                let at = find_key(text, start, name);
                out.push(json_fact(
                    format!("{SCRIPT}{name}"),
                    format!("script: {}", command.as_str().unwrap_or_default()),
                    text,
                    at,
                    None,
                ));
            }
        }
        let mut entries: Vec<(String, String)> = Vec::new();
        if let Some(main) = package.get("main").and_then(|m| m.as_str()) {
            entries.push(("main".into(), main.to_owned()));
        }
        match package.get("bin") {
            Some(serde_json::Value::String(b)) => entries.push(("bin".into(), b.clone())),
            Some(serde_json::Value::Object(bins)) => {
                for (name, b) in bins {
                    if let Some(b) = b.as_str() {
                        entries.push((format!("bin {name}"), b.to_owned()));
                    }
                }
            }
            _ => {}
        }
        for (what, path) in entries.into_iter().take(64) {
            let key = what.split(' ').next().unwrap_or(&what);
            let at = find_key(text, 0, key);
            let spec = if path.starts_with('.') {
                path.clone()
            } else {
                format!("./{path}")
            };
            let link = relative_import(input.rel, &spec).map(|path| FactLink::File { path });
            out.push(json_fact(
                format!("{what}: {path}"),
                "entry point".into(),
                text,
                at,
                link,
            ));
        }
    }

    /// A script is the task `package.json` already gives. Checking and
    /// formatting scripts stay in Tasks.
    fn run(&self, rel: &str, fact: &FrameworkFact) -> Option<FrameworkRun> {
        let script = fact.name.strip_prefix(SCRIPT)?;
        if !fact.detail.starts_with("script: ") || script_action(script) == TaskAction::Check {
            return None;
        }
        let package = rel.rsplit_once('/').map_or(".", |(folder, _)| folder);
        Some(FrameworkRun {
            name: script.to_owned(),
            start: FrameworkStart::Task {
                id: format!("script:{package}:{script}"),
            },
            folder: None,
        })
    }
}

/// The byte offset of `"key"` at or after `from`, or `from`.
fn find_key(text: &str, from: usize, key: &str) -> usize {
    let quoted = format!("\"{key}\"");
    text.get(from..)
        .and_then(|rest| rest.find(&quoted))
        .map_or(from, |i| from + i)
}

fn json_fact(
    name: String,
    detail: String,
    text: &str,
    at: usize,
    link: Option<FactLink>,
) -> FrameworkFact {
    let before = &text[..at.min(text.len())];
    let line = before.matches('\n').count() as u32;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let character = utf16_column(&text[line_start..], at - line_start);
    FrameworkFact {
        kind: FactKind::LaunchProfile,
        name: clip(&name),
        detail: clip(&detail),
        line,
        character,
        link,
        basis: Basis::Convention,
        module: ID,
        group: None,
        wiring: None,
    }
}
