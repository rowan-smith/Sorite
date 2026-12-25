//! What Sorite says an unfamiliar repository needs (P4-037), as JSON for
//! `corpus.py setup`, which compares it with the expectations written by
//! hand in `corpus-setup.toml`. The folder is opened restricted, as a new
//! one is: nothing of it runs, and nothing is downloaded.

use std::path::Path;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions, ProjectsState};
use serde_json::{Value, json};

/// Longest wait for discovery and reading.
const LIMIT: Duration = Duration::from_secs(180);

pub fn run(repository: &Path) -> Result<Value, String> {
    let config = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = ide_core::workspace::canonicalize(repository)
        .map_err(|e| format!("{}: {e}", repository.display()))?;
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config.path())));
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    let started = Instant::now();
    ide.request_projects().map_err(|_| "busy".to_owned())?;
    let setup = loop {
        ide.poll(Instant::now());
        if let ProjectsState::Failed(e) = ide.projects() {
            return Err(e.clone());
        }
        if matches!(ide.projects(), ProjectsState::Ready(_)) {
            let setup = ide.workspace_setup();
            if !setup.reading {
                break setup;
            }
        }
        if started.elapsed() > LIMIT {
            return Err("the folder was not read in time".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let relative = |p: &Path| {
        let p = p.strip_prefix(&root).unwrap_or(p);
        match p.to_string_lossy().replace('\\', "/") {
            here if here.is_empty() => ".".to_owned(),
            inside => inside,
        }
    };
    let languages: Vec<Value> = setup
        .languages
        .iter()
        .map(|l| {
            let needs: Vec<Value> = l
                .needs
                .iter()
                .map(|n| {
                    json!({
                        "for": n.purpose.label(),
                        "tool": n.tool,
                        "wanted": n.wanted,
                        "state": format!("{:?}", n.state).to_lowercase(),
                        "text": n.text,
                        "count": n.count,
                        "projects": n.projects.iter().map(|p| relative(p)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({ "language": l.language, "projects": l.projects, "needs": needs })
        })
        .collect();
    let notes: Vec<Value> = setup
        .notes
        .iter()
        .map(|(p, text)| json!([relative(p), text]))
        .collect();
    Ok(json!({
        "ms": started.elapsed().as_millis() as u64,
        "languages": languages,
        "notes": notes,
    }))
}
