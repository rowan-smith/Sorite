//! What a person does in a large project once it is open (P4H-001): the
//! first indexing and what one changed file costs after it, searches for
//! symbols and references, version control with a long history, and the
//! packages of each project.
//!
//! The folder is restricted: no language server, build or program of the
//! project starts. The incremental step writes a file of its own into the
//! folder, so the caller passes a copy.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::dependencies::ReadState;
use ide_core::symbols::SymbolScope;
use ide_core::vcs::RepoStatus;
use ide_core::vcs::history::AnnotationState;
use ide_core::{Ide, IdeOptions, ProjectsState};
use serde_json::{Value, json};

use crate::corpus::{Outcome, step, tree_cpu_ns, wait};
use crate::{memory_json, summarize};

const LIMIT: Duration = Duration::from_secs(300);
const REPEATS: usize = 20;
/// Changed files, each waited for before the next.
const CHANGES: usize = 10;
/// Pages of history read after the first.
const PAGES: usize = 5;
/// Projects whose packages are read.
const PROJECTS: usize = 20;

pub struct Plan {
    pub root: PathBuf,
    /// The file whose lines are annotated.
    pub annotate: Option<PathBuf>,
    /// A name many files use.
    pub name: String,
}

pub fn run(plan: &Plan, config: &Path) -> Result<Outcome, String> {
    let root = ide_core::workspace::canonicalize(&plan.root)
        .map_err(|e| format!("{}: {e}", plan.root.display()))?;
    let mut out = Outcome {
        results: Vec::new(),
        memory: vec![memory_json("before open")],
        notes: Vec::new(),
    };
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    index(&mut ide, &root, &mut out)?;
    find(&mut ide, &plan.name, &mut out)?;
    version_control(&mut ide, &root, plan.annotate.as_deref(), &mut out)?;
    packages(&mut ide, &mut out);
    out.memory.push(memory_json("after all steps"));
    ide.shutdown();
    Ok(out)
}

fn index(ide: &mut Ide, root: &Path, out: &mut Outcome) -> Result<(), String> {
    let cpu = tree_cpu_ns();
    let started = Instant::now();
    ide.open_workspace(root).map_err(|e| e.to_string())?;
    let idle = |ide: &Ide| ide.indexing_status().is_some() && ide.indexing_idle();
    if wait(ide, LIMIT, idle).is_none() {
        return Err("the first indexing did not finish".into());
    }
    let took = started.elapsed();
    let files = ide.indexing_status().map_or(0, |s| s.indexed);
    let cpu_ms = cpu
        .zip(tree_cpu_ns())
        .map(|(a, b)| b.saturating_sub(a) as f64 / 1e6);
    out.results.push(step(
        "first indexing",
        took,
        json!({
            "files": files,
            "files_per_s": files as f64 / took.as_secs_f64(),
            "cpu_ms": cpu_ms,
        }),
    ));
    out.memory.push(memory_json("indexed"));

    // From the write on disk until the changed file is indexed: the
    // watcher's delay is part of what a person waits for.
    let changed = root.join("sorite_perf_changed.rs");
    let mut samples = Vec::new();
    for i in 0..CHANGES {
        let before = ide.indexing_status().map_or(0, |s| s.indexed);
        let started = Instant::now();
        fs::write(&changed, format!("pub fn sorite_perf_changed_{i}() {{}}\n"))
            .map_err(|e| e.to_string())?;
        let done = wait(ide, Duration::from_secs(30), |ide| {
            ide.indexing_idle() && ide.indexing_status().is_some_and(|s| s.indexed > before)
        });
        if done.is_none() {
            out.notes
                .push(format!("changed file {i}: not indexed in 30 s"));
            break;
        }
        samples.push(started.elapsed());
    }
    fs::remove_file(&changed).map_err(|e| e.to_string())?;
    let _ = wait(ide, Duration::from_secs(30), idle);
    if !samples.is_empty() {
        out.results
            .push(summarize("changed file until indexed", &mut samples));
    }
    Ok(())
}

fn find(ide: &mut Ide, name: &str, out: &mut Outcome) -> Result<(), String> {
    let mut samples = Vec::new();
    let mut found = 0;
    for _ in 0..REPEATS {
        let started = Instant::now();
        ide.request_symbols(name, SymbolScope::All)?;
        if wait(ide, LIMIT, |ide| {
            ide.workspace_symbols()
                .is_some_and(|s| !s.index_pending && s.pending == 0)
        })
        .is_none()
        {
            return Err("the symbol search did not finish".into());
        }
        samples.push(started.elapsed());
        found = ide.workspace_symbols().map_or(0, |s| s.items.len());
    }
    out.results.push(with(
        summarize("symbol by name", &mut samples),
        json!({"found": found}),
    ));

    let mut samples = Vec::new();
    for _ in 0..REPEATS {
        let started = Instant::now();
        ide.request_references_by_name(name)?;
        if wait(ide, LIMIT, |ide| {
            ide.references_by_name().is_some_and(|r| !r.pending)
        })
        .is_none()
        {
            return Err("the reference search did not finish".into());
        }
        samples.push(started.elapsed());
        found = ide.references_by_name().map_or(0, |r| r.items.len());
    }
    out.results.push(with(
        summarize("references by name, whole project", &mut samples),
        json!({"found": found}),
    ));
    Ok(())
}

fn version_control(
    ide: &mut Ide,
    root: &Path,
    annotate: Option<&Path>,
    out: &mut Outcome,
) -> Result<(), String> {
    let started = Instant::now();
    ide.vcs_activate();
    let ready = wait(ide, LIMIT, |ide| {
        let repositories = ide.vcs_repositories();
        !ide.vcs_discovering()
            && repositories
                .iter()
                .all(|r| !matches!(r.status, RepoStatus::Loading) && !r.refreshing)
    });
    if ready.is_none() || ide.vcs_repositories().is_empty() {
        out.notes.push("no repository: no version control".into());
        return Ok(());
    }
    out.results.push(step(
        "version control until the first status",
        started.elapsed(),
        json!({}),
    ));

    let started = Instant::now();
    let view = ide.vcs_open_history(root, true)?;
    let loaded = |ide: &Ide| {
        ide.vcs_history(view)
            .is_some_and(|h| !h.loading && !h.revisions.is_empty())
    };
    if wait(ide, LIMIT, loaded).is_none() {
        return Err("the history was not read".into());
    }
    out.results
        .push(step("first page of history", started.elapsed(), json!({})));
    let mut samples = Vec::new();
    for _ in 0..PAGES {
        if !ide.vcs_history(view).is_some_and(|h| h.more && !h.capped) {
            break;
        }
        let started = Instant::now();
        ide.vcs_history_more(view);
        if wait(ide, LIMIT, loaded).is_none() {
            return Err("a further page of history was not read".into());
        }
        samples.push(started.elapsed());
    }
    if !samples.is_empty() {
        out.results
            .push(summarize("further page of history", &mut samples));
    }
    ide.vcs_close_history(view);

    if let Some(file) = annotate {
        let doc = ide.open_file(&root.join(file)).map_err(|e| e.to_string())?;
        let started = Instant::now();
        ide.vcs_set_annotate(doc, true)?;
        match wait(ide, LIMIT, |ide| {
            !matches!(
                ide.vcs_document_annotation(doc),
                None | Some(AnnotationState::Loading)
            )
        }) {
            Some(_)
                if matches!(
                    ide.vcs_document_annotation(doc),
                    Some(AnnotationState::Ready(_))
                ) =>
            {
                out.results
                    .push(step("who changed each line", started.elapsed(), json!({})))
            }
            _ => out.notes.push("the lines were not annotated".into()),
        }
    }
    out.memory.push(memory_json("history read"));
    Ok(())
}

fn packages(ide: &mut Ide, out: &mut Outcome) {
    let started = Instant::now();
    if ide.request_projects().is_err()
        || wait(ide, LIMIT, |ide| {
            matches!(
                ide.projects(),
                ProjectsState::Ready(_) | ProjectsState::Failed(_)
            )
        })
        .is_none()
    {
        out.notes.push("the projects were not read".into());
        return;
    }
    out.results
        .push(step("discover projects", started.elapsed(), json!({})));
    let ids: Vec<String> = ide
        .dependency_projects()
        .into_iter()
        .take(PROJECTS)
        .map(|p| p.id)
        .collect();
    let (mut samples, mut packages, mut failed) = (Vec::new(), 0, 0);
    for id in &ids {
        let started = Instant::now();
        if ide.request_dependencies(id).is_err() {
            failed += 1;
            continue;
        }
        let state = |ide: &Ide| {
            ide.dependency_projects()
                .into_iter()
                .find(|p| p.id == *id)
                .map(|p| (p.state, p.packages))
        };
        let done = wait(ide, LIMIT, |ide| {
            !matches!(
                state(ide),
                Some((ReadState::NotRead | ReadState::Reading, _))
            )
        });
        match (done, state(ide)) {
            (Some(_), Some((ReadState::Ready, n))) => {
                samples.push(started.elapsed());
                packages += n;
            }
            _ => failed += 1,
        }
    }
    if samples.is_empty() {
        out.notes.push("no project with readable packages".into());
    } else {
        let projects = samples.len();
        out.results.push(with(
            summarize("packages of a project", &mut samples),
            json!({"projects": projects, "packages": packages, "not_read": failed}),
        ));
    }
}

fn with(mut value: Value, more: Value) -> Value {
    if let (Some(object), Value::Object(more)) = (value.as_object_mut(), more) {
        object.extend(more);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every step on a tiny folder without a repository (fast tier).
    #[test]
    fn operations_run_on_a_tiny_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tiny");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "pub fn needle_here() {}\npub fn other() { needle_here() }\n",
        )
        .unwrap();
        let plan = Plan {
            root: root.clone(),
            annotate: None,
            name: "needle_here".into(),
        };
        let out = run(&plan, &dir.path().join("config")).unwrap();
        let get = |name: &str| {
            out.results
                .iter()
                .find(|r| r["name"] == name)
                .unwrap_or_else(|| panic!("no {name}: {:?} {:?}", out.results, out.notes))
        };
        assert!(get("first indexing")["files"].as_u64().unwrap() >= 1);
        assert_eq!(get("changed file until indexed")["samples"], CHANGES);
        assert!(get("symbol by name")["found"].as_u64().unwrap() >= 1);
        assert!(
            get("references by name, whole project")["found"]
                .as_u64()
                .unwrap()
                >= 1
        );
        assert_eq!(get("packages of a project")["projects"], 1);
        assert!(out.notes.iter().any(|n| n.starts_with("no repository")));
        // The folder is left as it was.
        assert!(!root.join("sorite_perf_changed.rs").exists());
    }
}
