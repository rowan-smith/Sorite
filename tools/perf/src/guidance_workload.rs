//! Agent and skill files (P4-035A): reading a repository's own files and a
//! folder at the limit with malformed ones, previewing, listing
//! capabilities, and opening and closing again and again.
//!
//! `cargo run --release -p sorite-perf -- --guidance DIR [--iterations N] [--json]`.
//! DIR is a repository with agent files. Core side only; advisory numbers.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::guidance::{GuidanceView, MAX_PER_FOLDER};
use serde_json::{Value, json};

use super::{measure, memory_json, new_ide, summarize};

type Report = (Vec<Value>, Vec<Value>, Vec<String>);

pub fn run(n: usize, repository: &Path) -> Result<Report, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let config = dir.path().join("config");
    fs::create_dir_all(&config).map_err(|e| e.to_string())?;
    fs::write(
        config.join("settings.toml"),
        "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"local/m\"\n",
    )
    .map_err(|e| e.to_string())?;
    let limit = dir.path().join("limit");
    malformed(&limit).map_err(|e| e.to_string())?;

    let (mut results, mut memory, mut notes) = (Vec::new(), Vec::new(), Vec::new());
    for (name, root) in [("repository", repository), ("limit", limit.as_path())] {
        let mut ide = new_ide(&config, None);
        ide.open_workspace(root).map_err(|e| e.to_string())?;
        settle(&mut ide);
        memory.push(memory_json(&format!(
            "{name}: workspace open, pages closed"
        )));
        let mut turns = Vec::new();
        let mut scans = Vec::new();
        let mut settled = Vec::new();
        for _ in 0..n {
            let started = Instant::now();
            ide.open_guidance()?;
            until(&mut ide, &mut turns, |ide| {
                matches!(ide.guidance(), GuidanceView::Ready { .. })
            })?;
            scans.push(started.elapsed());
            // Once its folders are watched, they are read a second time.
            until(&mut ide, &mut turns, |ide| {
                matches!(
                    ide.guidance(),
                    GuidanceView::Ready {
                        updating: false,
                        ..
                    }
                )
            })?;
            settled.push(started.elapsed());
            ide.close_guidance();
        }
        results.push(summarize(&format!("{name}_open_to_listed"), &mut scans));
        results.push(summarize(&format!("{name}_open_to_watched"), &mut settled));
        results.push(summarize(
            &format!("{name}_owner_turn_while_reading"),
            &mut turns,
        ));
        memory.push(memory_json(&format!("{name}: after {n} open and close")));

        ide.open_guidance()?;
        until(&mut ide, &mut Vec::new(), |ide| {
            matches!(
                ide.guidance(),
                GuidanceView::Ready {
                    updating: false,
                    ..
                }
            )
        })?;
        let GuidanceView::Ready { catalogue, .. } = ide.guidance() else {
            return Err("the catalogue went away".into());
        };
        notes.push(format!(
            "{name}: {} files listed, {} notices",
            catalogue.entries.len(),
            catalogue.notices.len()
        ));
        memory.push(memory_json(&format!("{name}: page open")));
        let mut previews = Vec::new();
        for i in 0..n {
            let entry = &catalogue.entries[i * 7 % catalogue.entries.len()];
            let started = Instant::now();
            if ide.request_guidance_preview(&entry.id).is_ok() {
                until(&mut ide, &mut Vec::new(), |ide| {
                    match ide.guidance_preview() {
                        Some(Ok(p)) => p.id == entry.id,
                        // Not the last file's: that one could be shown.
                        Some(Err(_)) => true,
                        None => false,
                    }
                })?;
                previews.push(started.elapsed());
            }
        }
        if !previews.is_empty() {
            results.push(summarize(&format!("{name}_preview"), &mut previews));
        }
        let mut idle = measure(n * 10, || {
            ide.poll(Instant::now());
        });
        results.push(summarize(&format!("{name}_idle_turn_page_open"), &mut idle));
        let mut report = measure(n, || {
            std::hint::black_box(ide.with_ai(|ai, ide| ai.capability_report(ide)));
        });
        results.push(summarize(&format!("{name}_capability_report"), &mut report));
        ide.shutdown();
    }
    results.push(json!({"name": "files_per_folder_bound", "files": MAX_PER_FOLDER}));
    Ok((results, memory, notes))
}

/// More skills than the limit: a third fine, a third without the fields a
/// skill needs, a third with metadata that is no YAML and over its limit.
fn malformed(root: &Path) -> std::io::Result<()> {
    for i in 0..MAX_PER_FOLDER * 2 {
        let folder = root.join(format!(".skills/skill-{i:04}"));
        fs::create_dir_all(&folder)?;
        let text = match i % 3 {
            0 => format!("---\nname: skill-{i:04}\ndescription: Fine.\n---\nBody.\n"),
            1 => "---\nlicense: none\n---\nBody.\n".to_owned(),
            _ => format!("---\n{}\n---\n", ": [".repeat(20_000)),
        };
        fs::write(folder.join("SKILL.md"), text)?;
    }
    Ok(())
}

fn settle(ide: &mut Ide) {
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn until(
    ide: &mut Ide,
    turns: &mut Vec<Duration>,
    done: impl Fn(&Ide) -> bool,
) -> Result<(), String> {
    let limit = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        if Instant::now() > limit {
            return Err("timed out".into());
        }
        let started = Instant::now();
        ide.poll(Instant::now());
        turns.push(started.elapsed());
        std::thread::sleep(Duration::from_micros(500));
    }
    Ok(())
}
