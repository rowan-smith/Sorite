//! What a Rust project needs from the toolchain service, read statically
//! from `rust-toolchain.toml` or `rust-toolchain`.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
use ide_toolchains::requirements::Constraint;
use ide_toolchains::requirements::read::{
    Parsed, ProjectReader, first_line, project, version_or_prefix,
};

/// Files whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File("rust-toolchain"),
    RootMarker::File("rust-toolchain.toml"),
];

/// Dedicated version files (nearest first, up to the workspace folder).
pub fn read_version_files(reader: &mut ProjectReader) {
    reader.nearest(&["rust-toolchain.toml", "rust-toolchain"], rust_toolchain);
}

/// `rust-toolchain.toml` (`[toolchain] channel`) or the legacy one-line
/// `rust-toolchain`.
fn rust_toolchain(file: &Path, text: &str) -> Parsed {
    let mut components = Vec::new();
    let channel = if file.extension().is_some_and(|e| e == "toml") {
        let doc: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let table = doc
            .get("toolchain")
            .and_then(|t| t.as_table())
            .ok_or("no [toolchain] table")?;
        if table.contains_key("path") {
            return Err(
                "`path` is not followed: a project file cannot name the tools to run".into(),
            );
        }
        components = asked_components(table);
        match table.get("channel") {
            Some(c) => c.as_str().ok_or("`channel` is not a string")?.to_owned(),
            None if components.is_empty() => return Ok(Vec::new()),
            // Any toolchain, with these components.
            None => {
                let mut any = project("rustc", Constraint::Any, file, text, "[toolchain]");
                any.components = components;
                return Ok(vec![any]);
            }
        }
    } else {
        first_line(text).ok_or("empty")?.to_owned()
    };
    let constraint =
        rust_channel(&channel).ok_or_else(|| format!("`{channel}` is not a toolchain"))?;
    let mut rustc = project("rustc", constraint, file, text, &channel);
    rustc.components = components;
    Ok(vec![rustc])
}

/// Most components and targets read of one file.
const MAX_COMPONENTS: usize = 32;

/// `components` and `targets` as the probes name them: rustup's older
/// `-preview` names are the same components.
fn asked_components(table: &toml::Table) -> Vec<String> {
    let list = |key: &str| {
        let items = table.get(key).and_then(|v| v.as_array());
        items
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .filter(|n| ide_toolchains::components::plain(n))
            .take(MAX_COMPONENTS)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let mut out: Vec<String> = list("components")
        .iter()
        .map(|c| c.strip_suffix("-preview").unwrap_or(c).to_owned())
        // Part of every toolchain.
        .filter(|c| !matches!(c.as_str(), "rustc" | "cargo" | "rust-std"))
        .collect();
    out.extend(list("targets").iter().map(|t| format!("target:{t}")));
    out
}

fn rust_channel(channel: &str) -> Option<Constraint> {
    let name = channel.split('-').next()?;
    match name {
        "stable" | "beta" | "nightly" => Some(Constraint::Channel(name.into())),
        // `1.83.0-x86_64-unknown-linux-gnu`: the version part.
        _ => version_or_prefix(name),
    }
}
