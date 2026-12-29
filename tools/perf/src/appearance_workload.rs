//! Icon packs (P4H-002, the figures ADR 0065 asks for): choosing a pack
//! until its tables are built, asking it for the icon of a row, drawing
//! its files, switching between two packs, and what all of it holds.
//!
//! `cargo run --release -p sorite-perf -- --appearance [--iterations N] [--json]`.
//! Two generated packs of 1,000 files each. Core side only: textures belong
//! to the window and are not in here. Advisory numbers.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::appearance::{AppearanceSettings, Item};
use ide_core::contracts::appearance::{AssetRef, PackAsset};
use ide_core::extension_disable::DisableChoice;
use ide_core::extension_packages::PackageState;
use ide_core::extensions::package;
use ide_core::icon_images::IconImage;
use ide_core::icon_packs::Variant;
use serde_json::{Value, json};

use super::{measure, memory_json, new_ide, summarize};

type Report = (Vec<Value>, Vec<Value>, Vec<String>);

const FILES: usize = 1000;
const PACKS: [&str; 2] = ["perf.one/files", "perf.two/files"];

pub fn run(n: usize) -> Result<Report, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let config = dir.path().join("config");
    let root = dir.path().join("work");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let root = ide_core::workspace::canonicalize(&root).map_err(|e| e.to_string())?;
    let mut ide = new_ide(&config, None);
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    // As a person gets them: a file of a pack is drawn only when the
    // package it came from lists its digest.
    for (id, colour) in [("perf.one", "#c00"), ("perf.two", "#00c")] {
        let source = dir.path().join("source").join(id);
        pack(&source, id, colour).map_err(|e| e.to_string())?;
        install(&mut ide, &source, dir.path())?;
    }
    let (mut results, mut memory) = (Vec::new(), Vec::new());
    let paths: Vec<PathBuf> = (0..FILES)
        .map(|i| root.join(format!("file.{}", extension(i))))
        .collect();

    choose(&mut ide, "")?;
    memory.push(memory_json("built-in icons"));
    results.push(resolving(&ide, &paths, n, "builtin_icon_of_1000_rows"));

    let mut built = Vec::new();
    for i in 0..n {
        built.push(choose(&mut ide, PACKS[i % 2])?);
    }
    results.push(summarize("choose_until_tables_built", &mut built));
    choose(&mut ide, PACKS[0])?;
    results.push(resolving(&ide, &paths, n, "pack_icon_of_1000_rows"));
    let tables = ide.appearance().pack_bytes();

    let mut drawn = Vec::new();
    let mut switched = Vec::new();
    for i in 0..n.min(10) {
        let started = Instant::now();
        choose(&mut ide, PACKS[(i + 1) % 2])?;
        // A window full of rows, as a switch has to draw it.
        draw(&mut ide, &paths[..60], &mut Vec::new())?;
        switched.push(started.elapsed());
    }
    results.push(summarize("switch_until_60_rows_drawn", &mut switched));
    choose(&mut ide, PACKS[0])?;
    draw(&mut ide, &paths, &mut drawn)?;
    results.push(summarize("draw_one_file_32px", &mut drawn));
    let held = ide.icon_images().stats();
    memory.push(memory_json("a pack, 1000 icons asked for"));
    choose(&mut ide, "")?;
    memory.push(memory_json("built-in icons again"));
    // Freed memory goes back after a second (ADR 0119).
    std::thread::sleep(std::time::Duration::from_secs(3));
    memory.push(memory_json("built-in icons, 3 s later"));
    let after = ide.icon_images().stats();
    if ide.appearance().pack_bytes() != 0 || after.image_bytes != 0 {
        return Err(format!("a pack that was left holds {after:?}"));
    }
    results.push(json!({
        "name": "pack_holds", "tables_kib": tables as f64 / 1024.0,
        "images_kib": held.image_bytes as f64 / 1024.0, "images": held.images,
    }));
    ide.shutdown();
    let notes = vec![format!("{} of {FILES} images are kept", held.images)];
    Ok((results, memory, notes))
}

fn extension(i: usize) -> String {
    format!("e{i:04}")
}

fn pack(folder: &Path, id: &str, colour: &str) -> std::io::Result<()> {
    fs::create_dir_all(folder.join("icons"))?;
    fs::write(
        folder.join("extension.toml"),
        format!(
            "manifest_version = 6\nid = \"{id}\"\nname = \"Icons\"\nversion = \"1.0.0\"\n\n[host]\napi = \"^0.1\"\n\n[[contributes.icon_packs]]\nid = \"files\"\nlabel = \"Files\"\nslots = [\"file-icons\"]\nmapping = \"icons/files.toml\"\n"
        ),
    )?;
    let (mut assets, mut extensions) = (String::from("[assets]\n"), String::from("[extensions]\n"));
    for i in 0..FILES {
        let name = extension(i);
        assets += &format!("{name} = {{ svg = \"icons/{name}.svg\" }}\n");
        extensions += &format!("{name} = \"{name}\"\n");
        // Each its own picture: equal files are drawn once.
        let (x, y, r) = (i % 10, i / 10 % 10, 20 + i / 100);
        fs::write(
            folder.join(format!("icons/{name}.svg")),
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><path fill=\"{colour}\" d=\"M2 1h8l4 4v10H2z\"/><circle cx=\"{x}\" cy=\"{y}\" r=\"{}.{}\" fill=\"#0{}0\"/></svg>",
                r / 10,
                r % 10,
                i % 10
            ),
        )?;
    }
    fs::write(folder.join("icons/files.toml"), assets + &extensions)
}

fn install(ide: &mut Ide, source: &Path, out: &Path) -> Result<(), String> {
    let (package, _) = package::build(source, out).map_err(|e| e.to_string())?;
    ide.check_extension_package(&package)?;
    until(ide, |ide| Ok(!ide.extension_package().is_busy()))?;
    ide.install_extension_package(DisableChoice {
        disable_dependents: true,
        stop_operations: true,
    })
    .map_err(|e| format!("{e:?}"))?;
    until(ide, |ide| Ok(!ide.extension_package().is_busy()))?;
    match ide.extension_package() {
        PackageState::Done(_) => Ok(()),
        other => Err(format!("a pack was not installed: {other:?}")),
    }
}

/// Chooses a pack (none for the built-in one); how long until its tables
/// answer.
fn choose(ide: &mut Ide, pack: &str) -> Result<Duration, String> {
    let settings = AppearanceSettings {
        file_icons: match pack {
            "" => AppearanceSettings::default().file_icons,
            pack => pack.into(),
        },
        ..ide.appearance().settings().clone()
    };
    let started = Instant::now();
    ide.set_appearance(settings)?;
    until(ide, |ide| Ok(!ide.appearance().is_loading()))?;
    match ide.appearance().diagnostics() {
        [] => Ok(started.elapsed()),
        said => Err(said.join("; ")),
    }
}

fn until(ide: &mut Ide, mut done: impl FnMut(&Ide) -> Result<bool, String>) -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        if done(ide)? {
            return Ok(());
        }
        if Instant::now() > end {
            return Err("an icon pack took more than 30 s".into());
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}

fn asset(ide: &Ide, path: &Path) -> AssetRef {
    let class = ide.classify_path(path, false);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    ide.appearance()
        .resolve(
            &class,
            &Item {
                name,
                ..Item::default()
            },
        )
        .base
}

fn resolving(ide: &Ide, paths: &[PathBuf], n: usize, name: &str) -> Value {
    let mut took = measure(n, || {
        for path in paths {
            std::hint::black_box(asset(ide, path));
        }
    });
    summarize(name, &mut took)
}

/// Asks for the images of these rows until each is drawn, one after the
/// other: the time of one is the drawing and the way there and back.
fn draw(ide: &mut Ide, paths: &[PathBuf], took: &mut Vec<Duration>) -> Result<(), String> {
    for path in paths {
        let AssetRef::Pack(asset) = asset(ide, path) else {
            return Err(format!("{} has no icon of the pack", path.display()));
        };
        let asset: PackAsset = asset;
        let started = Instant::now();
        until(ide, |ide| {
            let images = ide.icon_images();
            images.begin_frame();
            match images.get(asset, 32, Variant::Dark) {
                IconImage::Ready(_) => Ok(true),
                IconImage::Pending => Ok(false),
                IconImage::Failed => Err(images.problems().join("; ")),
            }
        })?;
        took.push(started.elapsed());
    }
    Ok(())
}
