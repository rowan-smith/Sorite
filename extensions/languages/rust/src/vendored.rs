//! Packages Cargo takes from a folder instead of downloading them
//! (`cargo vendor`), for the build an agent may start (ADR 0118).
//!
//! They can lie in the project, where anything can change them. Cargo
//! compares each file with the package's own list when it compiles the
//! package, so that list stands for the files on it. Files that are not on
//! it are compared here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ide_language_api::build_definition::{BuildCode, BuildCodeKind, BuildDefinition};
use ide_language_api::prelude::ProviderError;
use ide_language_api::support::read_small_file;

use crate::agent_build::{Config, MAX_LOCK, Package, Sources, plain, refuse};
use crate::read_small_toml;

/// Files and folders looked at in all.
const MAX_ENTRIES: usize = 200_000;
/// Largest list of one package.
const MAX_LIST: u64 = 4 * 1024 * 1024;
const LIST: &str = ".cargo-checksum.json";

/// Name what decides the code of vendored packages. Returns how many of
/// the lock file's packages from elsewhere they are.
pub(crate) fn add(
    config: &Config,
    local: &BTreeMap<PathBuf, Package>,
    lock: &Path,
    sources: &mut Sources,
    definition: &mut BuildDefinition,
) -> Result<usize, ProviderError> {
    let folders = folders(config)?;
    if folders.is_empty() {
        return Ok(0);
    }
    let wanted = locked(lock)?;
    let mut entries = 0;
    let mut count = 0;
    for folder in folders {
        let Ok(read) = std::fs::read_dir(&folder) else {
            continue;
        };
        for package in read.flatten().map(|e| e.path()) {
            if local.contains_key(&package) {
                continue;
            }
            let manifest = package.join("Cargo.toml");
            if !manifest.is_file() {
                continue;
            }
            let table = read_small_toml(&manifest)
                .ok_or_else(|| refuse(format!("{} cannot be read", manifest.display())))?;
            let fact = |name: &str| table.get("package").and_then(|p| p.get(name));
            let text = |name: &str| fact(name).and_then(toml::Value::as_str);
            let (Some(name), Some(version)) = (text("name"), text("version")) else {
                continue;
            };
            if !wanted.contains(&(name.to_owned(), version.to_owned())) {
                continue;
            }
            count += 1;
            definition.folders.insert(package.clone());
            let mut code = |kind, path| {
                definition.code.insert(BuildCode {
                    kind,
                    name: name.to_owned(),
                    path,
                });
            };
            match fact("build") {
                Some(toml::Value::String(path)) => {
                    code(BuildCodeKind::Script, plain(&package.join(path)));
                }
                Some(toml::Value::Boolean(false)) => {}
                _ if package.join("build.rs").is_file() => {
                    code(BuildCodeKind::Script, package.join("build.rs"));
                }
                _ => {}
            }
            let library = |key: &str| {
                table
                    .get("lib")
                    .and_then(|l| l.get(key))
                    .and_then(toml::Value::as_bool)
                    == Some(true)
            };
            if library("proc-macro") || library("proc_macro") {
                code(BuildCodeKind::CompilerPlugin, package.clone());
            }
            compare(&package, sources, &mut entries)?;
        }
    }
    Ok(count)
}

/// The folders packages are taken from.
fn folders(config: &Config) -> Result<BTreeSet<PathBuf>, ProviderError> {
    let mut folders = BTreeSet::new();
    for (file, base, table) in &config.files {
        for (name, source) in table
            .get("source")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            if source.get("local-registry").is_some() {
                return Err(refuse(format!(
                    "{} takes packages from a local registry (`{name}`), which Sorite cannot compare",
                    file.display()
                )));
            }
            match source.get("directory") {
                None => {}
                Some(toml::Value::String(path)) => {
                    folders.insert(plain(&base.join(path)));
                }
                Some(_) => {
                    return Err(refuse(format!(
                        "the source `{name}` of {} is not understood",
                        file.display()
                    )));
                }
            }
        }
    }
    Ok(folders)
}

/// Names and versions of the lock file's packages from elsewhere.
fn locked(lock: &Path) -> Result<BTreeSet<(String, String)>, ProviderError> {
    let table = read_small_file(lock, MAX_LOCK)
        .and_then(|text| text.parse::<toml::Table>().ok())
        .ok_or_else(|| refuse(format!("{} cannot be read", lock.display())))?;
    let text = |package: &toml::Value, name: &str| {
        package
            .get(name)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    Ok(table
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p.get("source").is_some())
        .filter_map(|p| Some((text(p, "name")?, text(p, "version")?)))
        .collect())
}

/// The package's list, and every file that is not on it.
fn compare(
    package: &Path,
    sources: &mut Sources,
    entries: &mut usize,
) -> Result<(), ProviderError> {
    let list = package.join(LIST);
    let mut listed: BTreeSet<PathBuf> = BTreeSet::new();
    if list.is_file() {
        let files = read_small_file(&list, MAX_LIST)
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|v| Some(v.get("files")?.as_object()?.clone()))
            .ok_or_else(|| refuse(format!("{} cannot be read", list.display())))?;
        listed.extend(
            files
                .iter()
                .filter(|(_, sum)| sum.is_string())
                .map(|(name, _)| plain(&package.join(name))),
        );
        sources.add(list.clone())?;
    }
    let mut waiting = vec![package.to_path_buf()];
    while let Some(folder) = waiting.pop() {
        let read = std::fs::read_dir(&folder)
            .map_err(|e| refuse(format!("{} cannot be read: {e}", folder.display())))?;
        for entry in read.flatten() {
            *entries += 1;
            if *entries > MAX_ENTRIES {
                return Err(refuse(
                    "the vendored packages have too many files for Sorite to compare",
                ));
            }
            let path = entry.path();
            // A link to a folder leads to files Cargo does not list.
            let linked = entry.file_type().is_ok_and(|t| t.is_symlink());
            if linked && path.is_dir() {
                return Err(refuse(format!(
                    "{} is a link to a folder, which Sorite does not compare",
                    path.display()
                )));
            }
            if path.is_dir() {
                waiting.push(path);
            } else if path != list && !listed.contains(&path) {
                sources.add(path)?;
            }
        }
    }
    Ok(())
}
