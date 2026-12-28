//! The Cargo build an agent may start, and what decides which code it runs
//! (AG-020, ADR 0118).
//!
//! `--frozen` keeps Cargo from the network and from the lock file. Build
//! scripts and procedural macros are ordinary programs and are not kept
//! from anything: they are named here, so that the person approves them and
//! a change to them asks again.
//!
//! Everything is read from files, as Cargo reads them. Where a setting is
//! not understood the build is refused, because what it does would not be
//! in the approval.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ide_language_api::build_definition::{
    AgentBuild, AgentTests, BuildBlocked, BuildCode, BuildCodeKind, BuildDefinition, BuildInputs,
    BuildVariables, MAX_DEFINITION_FILES,
};
use ide_language_api::prelude::{
    Invocation, ProjectDescriptor, ProviderError, TargetKind, TaskPlan, TestRequest,
};
use ide_language_api::support::read_small_file;

use crate::build_results::CargoResults;
use crate::providers::{CargoParser, cargo_env};
use crate::script_sources::{self, Included};
use crate::{cargo_programs, read_small_toml, vendored};

/// Largest file scanned for the files it names.
const MAX_SCANNED: u64 = 1024 * 1024;
/// Largest lock file read.
pub(crate) const MAX_LOCK: u64 = 16 * 1024 * 1024;
/// Folders looked through for the sources of build-time packages.
const MAX_FOLDERS: usize = 2_000;
/// Configuration files that include one another.
const MAX_CONFIGS: usize = 64;

pub(crate) fn refuse(why: impl Into<String>) -> ProviderError {
    ProviderError::Invalid(why.into())
}

// ---- paths -------------------------------------------------------------

/// `path` with `.` and `..` taken out by name.
pub(crate) fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn on_path(program: &str, path: Option<&str>) -> Option<PathBuf> {
    let name = if program.ends_with(std::env::consts::EXE_SUFFIX) {
        program.to_owned()
    } else {
        format!("{program}{}", std::env::consts::EXE_SUFFIX)
    };
    std::env::split_paths(path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&name))
        .find(|p| p.is_file())
}

/// The package `name` in `folder`, as `cargo -p` takes it. Cargo escapes
/// what it reads the way it escaped its own; only what would end the path or
/// is an escape already has to be written here.
fn spec(folder: &Path, name: &str) -> Option<String> {
    let folder = ide_language_api::uri::strip_verbatim_prefix(folder.to_str()?);
    if folder.contains(char::is_control) {
        return None;
    }
    let mut url = String::from("file://");
    if !folder.starts_with('/') {
        // `C:/…`, or a server's name.
        url.push_str(if folder.starts_with(r"\\") { "" } else { "/" });
    }
    for c in folder.trim_start_matches(r"\\").chars() {
        match c {
            '%' => url.push_str("%25"),
            '#' => url.push_str("%23"),
            '?' => url.push_str("%3F"),
            '\\' if cfg!(windows) => url.push('/'),
            '\\' => url.push_str("%5C"),
            c => url.push(c),
        }
    }
    Some(format!("{url}#{name}"))
}

/// A program as a setting names it: with a separator it is relative to
/// `base`, otherwise it is looked up on `PATH`.
pub(crate) fn program(value: &str, base: &Path, path: Option<&str>) -> Option<PathBuf> {
    if value.contains(['/', '\\']) {
        Some(plain(&base.join(value))).filter(|p| p.is_file())
    } else {
        on_path(value, path)
    }
}

// ---- toolchain ----------------------------------------------------------

/// The toolchain's own programs, past rustup's launchers: a launcher reads
/// its settings again when it starts, and can install what is missing.
#[derive(Debug)]
struct Tools {
    cargo: PathBuf,
    rustc: PathBuf,
    /// Settings that chose them.
    files: Vec<PathBuf>,
    /// Settings that would choose others if they were there.
    absent: Vec<PathBuf>,
}

fn sibling(tool: &Path, name: &str) -> Option<PathBuf> {
    let path = tool
        .parent()?
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    path.is_file().then_some(path)
}

/// rustup's launchers lie beside rustup.
fn is_launcher(tool: &Path) -> bool {
    sibling(tool, "rustup").is_some()
}

/// The nearest toolchain file, with what is in it.
fn toolchain_file(root: &Path) -> Option<(PathBuf, String)> {
    root.ancestors()
        .flat_map(|dir| ["rust-toolchain", "rust-toolchain.toml"].map(|n| dir.join(n)))
        .find(|file| file.is_file())
        .map(|file| {
            let text = read_small_file(&file, 64 * 1024).unwrap_or_default();
            (file, text)
        })
}

/// Refuse a toolchain file that asks for what the chosen compiler, which
/// Sorite found among the installed ones, cannot be known to be: a folder,
/// or the nightly of one day.
fn as_asked(root: &Path, chosen: &Path) -> Result<(), ProviderError> {
    let Some((file, text)) = toolchain_file(root) else {
        return Ok(());
    };
    let table = text.parse::<toml::Table>().ok();
    let entry = |name: &str| {
        let entry = table.as_ref()?.get("toolchain")?.get(name)?;
        entry.as_str().map(str::to_owned)
    };
    let asks = |what: &str| {
        refuse(format!(
            "{} asks for {what}, and Sorite cannot tell that {} is that one",
            file.display(),
            chosen.display()
        ))
    };
    if let Some(folder) = entry("path") {
        let folder = plain(&file.parent().unwrap_or(root).join(&folder));
        return if chosen.starts_with(&folder) {
            Ok(())
        } else {
            Err(asks(&format!("the toolchain in {}", folder.display())))
        };
    }
    let channel = match &table {
        Some(_) => entry("channel"),
        None => text.lines().next().map(|line| line.trim().to_owned()),
    };
    // `nightly-2024-01-01`; rustup's folder is called the same.
    let dated = channel.filter(|c| c.split('-').skip(1).any(|part| part.parse::<u16>().is_ok()));
    match dated {
        Some(channel)
            if !chosen
                .iter()
                .any(|part| part.to_string_lossy().starts_with(&channel)) =>
        {
            Err(asks(&format!("`{channel}`")))
        }
        _ => Ok(()),
    }
}

fn tools(project: &ProjectDescriptor, vars: &BuildVariables<'_>) -> Result<Tools, ProviderError> {
    if let Some(chosen) = project.toolchain.as_deref().filter(|p| !is_launcher(p)) {
        as_asked(&project.root, chosen)?;
        let cargo = sibling(chosen, "cargo").ok_or_else(|| {
            refuse(format!(
                "the chosen compiler {} has no Cargo beside it",
                chosen.display()
            ))
        })?;
        return Ok(Tools {
            cargo,
            rustc: chosen.to_path_buf(),
            files: Vec::new(),
            absent: Vec::new(),
        });
    }
    let path = vars.get("PATH");
    let cargo = on_path("cargo", path.as_deref())
        .ok_or_else(|| refuse("Cargo was not found; install Rust first"))?;
    if !is_launcher(&cargo) {
        let rustc = sibling(&cargo, "rustc")
            .or_else(|| on_path("rustc", path.as_deref()))
            .ok_or_else(|| refuse("the Rust compiler was not found; install Rust first"))?;
        as_asked(&project.root, &rustc)?;
        return Ok(Tools {
            cargo,
            rustc,
            files: Vec::new(),
            absent: Vec::new(),
        });
    }
    let home = vars
        .get("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| user_home(vars).map(|h| h.join(".rustup")))
        .ok_or_else(|| refuse("rustup's folder was not found"))?;
    let mut files = Vec::new();
    let folder = rustup_toolchain(&project.root, &home, vars, &mut files)?;
    let absent = project
        .root
        .ancestors()
        .flat_map(|dir| ["rust-toolchain", "rust-toolchain.toml"].map(|n| dir.join(n)))
        .filter(|f| !f.exists())
        .collect();
    let bin = folder.join("bin");
    let tool = |name: &str| {
        let path = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        path.is_file().then_some(path).ok_or_else(|| {
            refuse(format!(
                "the toolchain in {} has no `{name}`; install it with rustup first",
                folder.display()
            ))
        })
    };
    Ok(Tools {
        cargo: tool("cargo")?,
        rustc: tool("rustc")?,
        files,
        absent,
    })
}

fn user_home(vars: &BuildVariables<'_>) -> Option<PathBuf> {
    vars.get(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The toolchain folder rustup would use in `root`, in its order: the
/// variable, then the nearest folder with an override or a toolchain file,
/// then the default.
fn rustup_toolchain(
    root: &Path,
    home: &Path,
    vars: &BuildVariables<'_>,
    files: &mut Vec<PathBuf>,
) -> Result<PathBuf, ProviderError> {
    let settings_file = home.join("settings.toml");
    let settings = read_small_toml(&settings_file);
    if settings.is_some() {
        files.push(settings_file);
    }
    let setting = |name: &str| {
        settings
            .as_ref()
            .and_then(|s| s.get(name))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    let mut chosen = vars.get("RUSTUP_TOOLCHAIN");
    if chosen.is_none() {
        let overrides = settings
            .as_ref()
            .and_then(|s| s.get("overrides"))
            .and_then(toml::Value::as_table);
        for dir in root.ancestors() {
            if let Some(name) = overrides
                .and_then(|o| o.get(&*dir.to_string_lossy()))
                .and_then(toml::Value::as_str)
            {
                chosen = Some(name.to_owned());
                break;
            }
            let legacy = dir.join("rust-toolchain");
            let current = dir.join("rust-toolchain.toml");
            let Some(file) = [legacy, current].into_iter().find(|f| f.is_file()) else {
                continue;
            };
            let text = read_small_file(&file, 64 * 1024)
                .ok_or_else(|| refuse(format!("{} cannot be read", file.display())))?;
            files.push(file.clone());
            let table = text.parse::<toml::Table>().ok();
            let entry = table.as_ref().and_then(|t| t.get("toolchain"));
            if let Some(path) = entry
                .and_then(|t| t.get("path"))
                .and_then(toml::Value::as_str)
            {
                return Ok(plain(&dir.join(path)));
            }
            let channel = match entry {
                Some(entry) => entry
                    .get("channel")
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned),
                None if table.is_some() => None,
                None => text.lines().next().map(|l| l.trim().to_owned()),
            };
            // A file without a channel only lists components.
            if let Some(channel) = channel.filter(|c| !c.is_empty()) {
                chosen = Some(channel);
                break;
            }
        }
    }
    let name = chosen
        .or_else(|| setting("default_toolchain"))
        .ok_or_else(|| refuse("rustup has no default toolchain; choose one first"))?;
    if name.contains(['/', '\\']) {
        let path = PathBuf::from(&name);
        return if path.is_absolute() {
            Ok(path)
        } else {
            Err(refuse("the toolchain's name is not one of rustup's"))
        };
    }
    let base = home.join("toolchains");
    if base.join(&name).is_dir() {
        return Ok(base.join(name));
    }
    if let Some(host) = setting("default_host_triple") {
        let folder = base.join(format!("{name}-{host}"));
        if folder.is_dir() {
            return Ok(folder);
        }
    }
    let os = match std::env::consts::OS {
        "macos" => "apple-darwin",
        other => other,
    };
    let mut found = std::fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .take(500)
        .filter(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix(&name)?.strip_prefix('-'))
                .is_some_and(|host| {
                    host.starts_with(std::env::consts::ARCH)
                        && host.contains(os)
                        && host.split('-').count() <= 4
                })
        })
        .map(|e| e.path());
    match (found.next(), found.next()) {
        (Some(folder), None) => Ok(folder),
        (None, _) => Err(refuse(format!(
            "the toolchain `{name}` is not installed; install it with `rustup toolchain install {name}` first"
        ))),
        _ => Err(refuse(format!(
            "several installed toolchains fit `{name}`; choose one for the project"
        ))),
    }
}

// ---- Cargo's configuration -------------------------------------------------

/// Cargo's configuration files, the one that wins first.
#[derive(Debug, Default)]
pub(crate) struct Config {
    /// The file, the folder its relative paths start from, its content.
    pub(crate) files: Vec<(PathBuf, PathBuf, toml::Table)>,
    /// Files it would read if they were there.
    absent: Vec<PathBuf>,
}

impl Config {
    fn read(root: &Path, vars: &BuildVariables<'_>) -> Result<Self, ProviderError> {
        let mut config = Self::default();
        let mut folders: Vec<PathBuf> = root.ancestors().map(|d| d.join(".cargo")).collect();
        if let Some(home) = cargo_home(vars)
            && !folders.contains(&home)
        {
            folders.push(home);
        }
        for folder in folders {
            // Without the extension wins when both exist, as in Cargo.
            let files = ["config", "config.toml"].map(|n| folder.join(n));
            let found = files.iter().find(|f| f.is_file());
            config
                .absent
                .extend(files.iter().filter(|f| !f.exists()).cloned());
            if let Some(file) = found {
                config.add(file)?;
            }
        }
        Ok(config)
    }

    fn add(&mut self, file: &Path) -> Result<(), ProviderError> {
        if self.files.iter().any(|(f, ..)| f == file) {
            return Ok(());
        }
        if self.files.len() >= MAX_CONFIGS {
            return Err(refuse("Cargo's configuration has too many files"));
        }
        let table = read_small_toml(file)
            .ok_or_else(|| refuse(format!("{} cannot be read", file.display())))?;
        let folder = file.parent().unwrap_or(file).to_path_buf();
        let base = folder.parent().unwrap_or(&folder).to_path_buf();
        let includes: Vec<(String, bool)> = match table.get("include") {
            None => Vec::new(),
            Some(toml::Value::String(one)) => vec![(one.clone(), false)],
            Some(toml::Value::Array(several)) => several
                .iter()
                .map(|entry| {
                    let optional = entry.get("optional").and_then(toml::Value::as_bool);
                    entry
                        .as_str()
                        .or_else(|| entry.get("path").and_then(toml::Value::as_str))
                        .map(|p| (p.to_owned(), optional == Some(true)))
                        .ok_or_else(|| {
                            refuse(format!("`include` of {} is not understood", file.display()))
                        })
                })
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(refuse(format!(
                    "`include` of {} is not understood",
                    file.display()
                )));
            }
        };
        self.files.push((file.to_path_buf(), base, table));
        for (path, optional) in includes {
            let path = plain(&folder.join(path));
            if optional && !path.exists() {
                self.absent.push(path);
                continue;
            }
            self.add(&path)?;
        }
        Ok(())
    }

    /// The value of `keys` that wins, with the folder it is relative to.
    fn get(&self, keys: &[&str]) -> Option<(&toml::Value, &Path)> {
        self.files.iter().find_map(|(_, base, table)| {
            let (first, rest) = keys.split_first()?;
            let mut value = table.get(*first)?;
            for key in rest {
                value = value.get(key)?;
            }
            Some((value, base.as_path()))
        })
    }

    fn text(&self, keys: &[&str]) -> Option<(&str, &Path)> {
        let (value, base) = self.get(keys)?;
        // A program can be a list of itself and its first arguments.
        let text = value
            .as_str()
            .or_else(|| value.as_array()?.first()?.as_str())?;
        Some((text, base))
    }
}

fn cargo_home(vars: &BuildVariables<'_>) -> Option<PathBuf> {
    vars.get("CARGO_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| user_home(vars).map(|h| h.join(".cargo")))
}

/// A build setting, from its variables or the configuration.
fn setting<'a>(
    vars: &BuildVariables<'_>,
    config: &'a Config,
    root: &'a Path,
    names: &[&str],
    key: &str,
) -> Option<(String, &'a Path, String)> {
    for name in names {
        if let Some(value) = vars.get(name) {
            return Some((value, root, (*name).to_owned()));
        }
    }
    config
        .text(&["build", key])
        // Cargo's way to say that there is none.
        .filter(|(value, _)| !value.is_empty())
        .map(|(value, base)| (value.to_owned(), base, format!("build.{key}")))
}

// ---- packages ------------------------------------------------------------

#[derive(Debug, Default)]
pub(crate) struct Package {
    name: String,
    /// Folders of the local packages it needs to run or to be built.
    needs: Vec<PathBuf>,
    /// Folders of local packages its build script needs.
    build_needs: Vec<PathBuf>,
    compiler_plugin: bool,
    script: Option<PathBuf>,
}

/// The local packages of a workspace and what they need, read as Cargo
/// finds them: members, path dependencies and patches, wherever they lie.
struct Packages {
    by_folder: BTreeMap<PathBuf, Package>,
    manifests: BTreeSet<PathBuf>,
    /// Local packages in place of downloaded ones: anything can need them,
    /// build-time code included.
    patches: Vec<PathBuf>,
}

/// One component of a `members` pattern: `*` and `?`.
fn fits(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern.first(), name.first()) {
        (None, None) => true,
        (Some(b'*'), _) => {
            fits(&pattern[1..], name) || (!name.is_empty() && fits(pattern, &name[1..]))
        }
        (Some(b'?'), Some(_)) => fits(&pattern[1..], &name[1..]),
        (Some(a), Some(b)) if a == b => fits(&pattern[1..], &name[1..]),
        _ => false,
    }
}

fn members(root: &Path, pattern: &str) -> Result<Vec<PathBuf>, ProviderError> {
    if pattern.contains("**") || pattern.contains('[') {
        return Err(refuse(format!(
            "the workspace member pattern `{pattern}` is not understood"
        )));
    }
    let mut found = vec![root.to_path_buf()];
    for part in pattern.split('/').filter(|p| !p.is_empty() && *p != ".") {
        found = if part.contains(['*', '?']) {
            found
                .iter()
                .filter_map(|dir| std::fs::read_dir(dir).ok())
                .flat_map(|read| read.flatten().take(MAX_FOLDERS))
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| fits(part.as_bytes(), n.as_bytes()))
                })
                .map(|e| e.path())
                .collect()
        } else {
            found.iter().map(|dir| dir.join(part)).collect()
        };
    }
    Ok(found
        .iter()
        .map(|dir| plain(dir))
        .filter(|dir| dir.join("Cargo.toml").is_file())
        .collect())
}

const NORMAL: [&str; 3] = ["dependencies", "dev-dependencies", "dev_dependencies"];
const BUILD: [&str; 2] = ["build-dependencies", "build_dependencies"];

impl Packages {
    fn read(root: &Path, config: &Config) -> Result<Self, ProviderError> {
        let mut all = Self {
            by_folder: BTreeMap::new(),
            manifests: BTreeSet::new(),
            patches: Vec::new(),
        };
        let top = all.manifest(root)?;
        let mut queue = Vec::new();
        if top.contains_key("package") {
            queue.push(root.to_path_buf());
        }
        for pattern in top
            .get("workspace")
            .and_then(|w| w.get("members"))
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            let pattern = pattern
                .as_str()
                .ok_or_else(|| refuse("the workspace's members are not understood"))?;
            queue.extend(members(root, pattern)?);
        }
        let mut patches = Vec::new();
        let patched = |out: &mut Vec<PathBuf>, table: &toml::Table, base: &Path| {
            for name in ["patch", "replace"] {
                let Some(group) = table.get(name).and_then(toml::Value::as_table) else {
                    continue;
                };
                // `[replace]` has no level for the source.
                let specs = group.values().flat_map(|v| {
                    let inner = v.as_table().into_iter().flat_map(toml::Table::values);
                    std::iter::once(v).chain(inner)
                });
                for spec in specs {
                    if let Some(path) = spec.get("path").and_then(toml::Value::as_str) {
                        out.push(plain(&base.join(path)));
                    }
                }
            }
        };
        patched(&mut patches, &top, root);
        for (_, base, table) in &config.files {
            patched(&mut patches, table, base);
            for path in table
                .get("paths")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
            {
                patches.push(plain(&base.join(path)));
            }
        }
        queue.extend(patches.iter().cloned());
        all.patches = patches;
        while let Some(folder) = queue.pop() {
            if all.by_folder.contains_key(&folder) {
                continue;
            }
            let package = all.package(&folder)?;
            queue.extend(package.needs.iter().cloned());
            queue.extend(package.build_needs.iter().cloned());
            all.by_folder.insert(folder, package);
        }
        Ok(all)
    }

    fn manifest(&mut self, folder: &Path) -> Result<toml::Table, ProviderError> {
        let file = folder.join("Cargo.toml");
        let table = read_small_toml(&file)
            .ok_or_else(|| refuse(format!("{} cannot be read", file.display())))?;
        self.manifests.insert(file);
        if self.manifests.len() > MAX_DEFINITION_FILES {
            return Err(refuse("the project has too many packages"));
        }
        Ok(table)
    }

    fn package(&mut self, folder: &Path) -> Result<Package, ProviderError> {
        let table = self.manifest(folder)?;
        let facts = table.get("package").or_else(|| table.get("project"));
        let fact = |name: &str| facts.and_then(|p| p.get(name));
        let mut package = Package {
            name: fact("name")
                .and_then(toml::Value::as_str)
                .unwrap_or("?")
                .to_owned(),
            ..Package::default()
        };
        package.script = match fact("build") {
            None => Some(folder.join("build.rs")).filter(|f| f.is_file()),
            Some(toml::Value::Boolean(false)) => None,
            Some(toml::Value::Boolean(true)) => Some(folder.join("build.rs")),
            Some(toml::Value::String(path)) => Some(plain(&folder.join(path))),
            Some(_) => {
                return Err(refuse(format!(
                    "the build script of `{}` is not understood",
                    package.name
                )));
            }
        };
        if let Some(lib) = table.get("lib") {
            let marked = ["proc-macro", "proc_macro", "plugin"]
                .iter()
                .any(|k| lib.get(k).and_then(toml::Value::as_bool) == Some(true));
            let typed = ["crate-type", "crate_type"].iter().any(|k| {
                lib.get(k)
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|t| matches!(t.as_str(), Some("proc-macro" | "dylib-plugin")))
            });
            package.compiler_plugin = marked || typed;
        }
        let mut shared: Option<(PathBuf, toml::Table)> = None;
        let targets = table
            .get("target")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::values)
            .filter_map(toml::Value::as_table);
        for tables in std::iter::once(&table).chain(targets) {
            for (names, build) in [(&NORMAL[..], false), (&BUILD[..], true)] {
                for deps in names
                    .iter()
                    .filter_map(|n| tables.get(*n).and_then(toml::Value::as_table))
                {
                    for (name, spec) in deps {
                        let path = if let Some(path) =
                            spec.get("path").and_then(toml::Value::as_str)
                        {
                            Some(folder.join(path))
                        } else if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true)
                        {
                            if shared.is_none() {
                                shared = Some(self.workspace_of(folder, &table)?);
                            }
                            shared.as_ref().and_then(|(root, top)| {
                                top.get("workspace")?
                                    .get("dependencies")?
                                    .get(name)?
                                    .get("path")?
                                    .as_str()
                                    .map(|p| root.join(p))
                            })
                        } else {
                            None
                        };
                        if let Some(path) = path {
                            let list = if build {
                                &mut package.build_needs
                            } else {
                                &mut package.needs
                            };
                            list.push(plain(&path));
                        }
                    }
                }
            }
        }
        Ok(package)
    }

    /// The workspace a package inherits from.
    fn workspace_of(
        &mut self,
        folder: &Path,
        table: &toml::Table,
    ) -> Result<(PathBuf, toml::Table), ProviderError> {
        if table.contains_key("workspace") {
            return Ok((folder.to_path_buf(), table.clone()));
        }
        if let Some(named) = table
            .get("package")
            .and_then(|p| p.get("workspace"))
            .and_then(toml::Value::as_str)
        {
            let root = plain(&folder.join(named));
            let top = self.manifest(&root)?;
            return Ok((root, top));
        }
        for dir in folder.ancestors().skip(1) {
            if dir.join("Cargo.toml").is_file()
                && let Some(top) = read_small_toml(&dir.join("Cargo.toml"))
                && top.contains_key("workspace")
            {
                self.manifests.insert(dir.join("Cargo.toml"));
                return Ok((dir.to_path_buf(), top));
            }
        }
        Err(refuse(format!(
            "the workspace of {} was not found",
            folder.display()
        )))
    }

    /// Packages whose code runs while others are compiled: procedural
    /// macros, what build scripts need, patches, and what those need.
    fn at_build_time(&self) -> BTreeSet<PathBuf> {
        let mut queue: Vec<&PathBuf> = self.patches.iter().collect();
        for (folder, package) in &self.by_folder {
            if package.compiler_plugin {
                queue.push(folder);
            }
            queue.extend(&package.build_needs);
        }
        let mut found = BTreeSet::new();
        while let Some(folder) = queue.pop() {
            if found.insert(folder.clone())
                && let Some(package) = self.by_folder.get(folder)
            {
                queue.extend(&package.needs);
            }
        }
        found
    }
}

// ---- files of build-time code ------------------------------------------------

#[derive(Default)]
pub(crate) struct Sources {
    files: BTreeSet<PathBuf>,
    folders: BTreeSet<PathBuf>,
    /// Sources whose own text was looked through.
    scanned: BTreeSet<PathBuf>,
    /// Files that would count if they were there.
    absent: BTreeSet<PathBuf>,
}

impl Sources {
    pub(crate) fn add(&mut self, file: PathBuf) -> Result<bool, ProviderError> {
        let new = self.files.insert(file);
        if self.files.len() > MAX_DEFINITION_FILES {
            return Err(refuse(format!(
                "more than {MAX_DEFINITION_FILES} files decide what this build runs"
            )));
        }
        Ok(new)
    }

    /// Every file of the package at `folder`, and what its sources name.
    /// Packages below it answer for themselves.
    fn package(&mut self, folder: &Path) -> Result<(), ProviderError> {
        let mut queue = vec![folder.to_path_buf()];
        while let Some(dir) = queue.pop() {
            // By its real place, so that a link to a folder ends.
            let real = dir.canonicalize().unwrap_or_else(|_| dir.clone());
            if !self.folders.insert(real) {
                continue;
            }
            if self.folders.len() > MAX_FOLDERS {
                return Err(refuse("the build-time packages have too many folders"));
            }
            let read = std::fs::read_dir(&dir)
                .map_err(|e| refuse(format!("{} cannot be read: {e}", dir.display())))?;
            for entry in read.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let name = entry.file_name();
                    let made = path.join("CACHEDIR.TAG").is_file() || name == "target";
                    if !made && name != ".git" && !path.join("Cargo.toml").is_file() {
                        queue.push(path);
                    }
                } else {
                    self.add(path.clone())?;
                    if path.extension().is_some_and(|e| e == "rs")
                        && self.scanned.insert(path.clone())
                    {
                        self.named(&path, folder)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The files the source `file` names: modules, included files, and text
    /// that is the path of a file beside it or in its package.
    fn named(&mut self, file: &Path, package: &Path) -> Result<(), ProviderError> {
        let mut queue = vec![file.to_path_buf()];
        while let Some(file) = queue.pop() {
            let Some(text) = read_small_file(&file, MAX_SCANNED) else {
                return Err(refuse(format!("{} cannot be read", file.display())));
            };
            let names = script_sources::named(&text);
            if names.unknown {
                return Err(refuse(format!(
                    "{} includes code from a place Sorite cannot tell",
                    file.display()
                )));
            }
            let dir = file.parent().unwrap_or(package);
            let below = dir.join(file.file_stem().unwrap_or_default());
            let bases = [dir, below.as_path()];
            // Code, whatever its name ends with.
            let mut code: Vec<PathBuf> = Vec::new();
            for (around, name) in &names.modules {
                let candidates = bases.iter().flat_map(|base| {
                    let base = around.iter().fold(base.to_path_buf(), |b, m| b.join(m));
                    [
                        base.join(format!("{name}.rs")),
                        base.join(name).join("mod.rs"),
                    ]
                });
                for path in candidates {
                    if path.is_file() {
                        code.push(path);
                    } else {
                        self.absent.insert(plain(&path));
                    }
                }
            }
            for place in &names.included {
                let path = match place {
                    Included::Beside(path) => dir.join(path),
                    Included::InPackage(path) => package.join(path),
                };
                if path.is_file() {
                    code.push(path);
                } else {
                    self.absent.insert(plain(&path));
                }
            }
            if names.texts.len() * names.inside.len() > MAX_DEFINITION_FILES * 10 {
                return Err(refuse(format!("{} names too many files", file.display())));
            }
            let mut other = Vec::new();
            for text in &names.texts {
                other.push(package.join(text));
                for around in &names.inside {
                    other.extend(bases.iter().map(|base| {
                        around
                            .iter()
                            .fold(base.to_path_buf(), |b, m| b.join(m))
                            .join(text)
                    }));
                }
            }
            for path in other.into_iter().filter(|p| p.is_file()) {
                if path.extension().is_some_and(|e| e == "rs") {
                    code.push(path);
                } else {
                    self.add(plain(&path))?;
                }
            }
            for path in code {
                let path = plain(&path);
                self.add(path.clone())?;
                // A file of data that is included can be no text at all.
                let text = path.extension().is_some_and(|e| e == "rs")
                    || read_small_file(&path, MAX_SCANNED).is_some();
                if self.scanned.insert(path.clone()) && text {
                    queue.push(path);
                }
            }
            if names.any_of_package {
                self.package(package)?;
            }
        }
        Ok(())
    }
}

// ---- the definition --------------------------------------------------------

/// What Cargo, the compiler and the usual build scripts read.
const VARIABLES: &[&str] = &[
    "CARGO",
    "RUST",
    "CC",
    "CXX",
    "CFLAGS",
    "CXXFLAGS",
    "CPPFLAGS",
    "LDFLAGS",
    "AR",
    "LD",
    "TARGET_",
    "HOST_",
    "PKG_CONFIG",
    "CMAKE",
    "PROTOC",
    "OPENSSL",
    "LIBCLANG",
    "CLANG",
    "LLVM",
    "BINDGEN",
    "SDKROOT",
    "MACOSX_DEPLOYMENT_TARGET",
    "INCLUDE",
    "LIB",
    "COMPILER_PATH",
    "GCC_EXEC_PREFIX",
    "CPATH",
    "C_INCLUDE_PATH",
    "CPLUS_INCLUDE_PATH",
    "CCC_OVERRIDE_OPTIONS",
    "LINK",
    "_LINK_",
    "CL",
    "_CL_",
    "VC",
    "VS",
    "WINDOWSSDK",
];

struct Resolved {
    tools: Tools,
    config: Config,
    /// Names and folders of the project's own packages.
    packages: Vec<(String, PathBuf)>,
    definition: BuildDefinition,
    /// The compiler is chosen by the person's settings, not by the
    /// toolchain.
    rustc_is_set: bool,
    /// What takes part in the build and can bring back an earlier result.
    earlier: Option<String>,
}

/// Settings that put a program around the compiler.
const WRAPPERS: [(&str, &[&str]); 3] = [
    ("rustdoc", &["RUSTDOC", "CARGO_BUILD_RUSTDOC"]),
    (
        "rustc-wrapper",
        &["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"],
    ),
    (
        "rustc-workspace-wrapper",
        &[
            "RUSTC_WORKSPACE_WRAPPER",
            "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
        ],
    ),
];

fn resolve(
    project: &ProjectDescriptor,
    vars: &BuildVariables<'_>,
) -> Result<Resolved, ProviderError> {
    let root = project.root.as_path();
    let lock = root.join("Cargo.lock");
    if !lock.is_file() {
        return Err(refuse(
            "the project has no Cargo.lock; restore its dependencies first",
        ));
    }
    let tools = tools(project, vars)?;
    let config = Config::read(root, vars)?;
    let packages = Packages::read(root, &config)?;
    let path = vars.get("PATH");
    let mut definition = BuildDefinition {
        variables: VARIABLES,
        ..BuildDefinition::default()
    };
    let mut sources = Sources {
        files: packages.manifests.clone(),
        absent: config.absent.iter().chain(&tools.absent).cloned().collect(),
        ..Sources::default()
    };
    for (folder, package) in &packages.by_folder {
        // It can be there and be switched off (`build = false`).
        let usual = folder.join("build.rs");
        if package.script.is_none() && !usual.exists() {
            sources.absent.insert(usual);
        }
        if let Some(script) = &package.script {
            sources.add(script.clone())?;
            if sources.scanned.insert(script.clone()) {
                sources.named(script, folder)?;
            }
            definition.code.insert(BuildCode {
                kind: BuildCodeKind::Script,
                name: package.name.clone(),
                path: script.clone(),
            });
        }
        if package.compiler_plugin {
            definition.code.insert(BuildCode {
                kind: BuildCodeKind::CompilerPlugin,
                name: package.name.clone(),
                path: folder.clone(),
            });
        }
    }
    for folder in packages.at_build_time() {
        sources.package(&folder)?;
    }
    sources.add(lock.clone())?;
    for (file, ..) in &config.files {
        sources.add(file.clone())?;
    }
    for file in &tools.files {
        sources.add(file.clone())?;
    }
    definition.external_packages = read_small_file(&lock, MAX_LOCK)
        .map(|text| text.lines().filter(|l| l.starts_with("source = ")).count());
    let external = vendored::add(
        &config,
        &packages.by_folder,
        &lock,
        &mut sources,
        &mut definition,
    )?;
    if let Some(count) = &mut definition.external_packages {
        *count = count.saturating_sub(external);
    }
    definition.settings = [root.join("Cargo.toml"), lock.clone()]
        .into_iter()
        .chain(config.files.iter().map(|(file, ..)| file.clone()))
        .chain(tools.files.iter().cloned())
        .chain(toolchain_file(root).map(|(file, _)| file))
        .collect();
    definition.files = sources.files;
    definition.absent = sources
        .absent
        .into_iter()
        .filter(|p| !definition.files.contains(p))
        .collect();
    definition
        .folders
        .extend(packages.by_folder.keys().cloned());
    let own = packages.by_folder.iter();
    let own = own.map(|(folder, p)| (p.name.clone(), folder.clone()));
    let own = own.collect();

    let mut add = |role: String, value: &str, base: &Path, chosen: bool| {
        let found = program(value, base, path.as_deref())
            .ok_or_else(|| refuse(format!("`{value}` of {role} was not found")))?;
        if chosen {
            definition.code.insert(BuildCode {
                kind: BuildCodeKind::Wrapper,
                name: role.clone(),
                path: found.clone(),
            });
        }
        definition.programs.insert(role, found);
        Ok::<(), ProviderError>(())
    };
    let rustc = setting(
        vars,
        &config,
        root,
        &["RUSTC", "CARGO_BUILD_RUSTC"],
        "rustc",
    );
    let rustc_is_set = rustc.is_some();
    let mut wrapper = None;
    if let Some((value, base, role)) = rustc {
        wrapper = Some(role.clone());
        add(role, &value, base, true)?;
    }
    for (key, names) in WRAPPERS {
        if let Some((value, base, role)) = setting(vars, &config, root, names, key) {
            // No program is made with `rustdoc`.
            if key != "rustdoc" {
                wrapper = Some(role.clone());
            }
            add(role, &value, base, true)?;
        }
    }
    for (_, base, table) in &config.files {
        let targets = ["target", "host"]
            .into_iter()
            .filter_map(|key| table.get(key).and_then(toml::Value::as_table))
            .flatten();
        for (target, spec) in targets {
            for key in ["linker", "runner"] {
                let Some(value) = spec.get(key) else {
                    continue;
                };
                // A runner can be one text with arguments.
                let named = value
                    .as_array()
                    .and_then(|a| a.first())
                    .unwrap_or(value)
                    .as_str()
                    .and_then(|v| {
                        if value.is_str() && key == "runner" {
                            v.split_whitespace().next()
                        } else {
                            Some(v)
                        }
                    })
                    .ok_or_else(|| refuse(format!("target.{target}.{key} is not understood")))?;
                let found = program(named, base, path.as_deref());
                // One for another system need not exist here.
                if found.is_some() {
                    add(format!("target.{target}.{key}"), named, base, true)?;
                }
            }
        }
    }
    for triple in cargo_programs::triples() {
        let triple = triple.to_uppercase().replace('-', "_");
        for key in ["LINKER", "RUNNER"] {
            let name = format!("CARGO_TARGET_{triple}_{key}");
            if let Some(value) = vars.get(&name) {
                let value = if key == "RUNNER" {
                    value
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    value
                };
                add(name, &value, root, true)?;
            }
        }
    }
    let manifest = read_small_toml(&root.join("Cargo.toml"));
    let named = cargo_programs::find(root, &config, manifest.as_ref(), vars)?;
    definition.files.extend(named.files);
    let mut earlier = wrapper
        .map(|role| format!("`{role}` puts another program between Cargo and the compiler, which"));
    if let Some(setting) = named.store {
        earlier.get_or_insert(format!(
            "{setting} has the compiler keep incremental results outside the build's folder, which"
        ));
    }
    for (role, path) in named.programs {
        definition.code.insert(BuildCode {
            kind: BuildCodeKind::Wrapper,
            name: role.clone(),
            path: path.clone(),
        });
        definition.programs.insert(role, path);
    }
    for (role, path) in &definition.programs {
        if role.to_lowercase().contains("linker") && !cargo_programs::is_linker(root, path) {
            earlier.get_or_insert(format!(
                "the linker {} of `{role}` is none that Sorite knows, and it",
                path.display()
            ));
        }
    }
    // What the compiler links with when nothing says otherwise.
    if cfg!(unix)
        && let Some(cc) = on_path("cc", path.as_deref())
    {
        definition.programs.insert("cc".into(), cc);
    }
    definition
        .programs
        .insert("cargo".into(), tools.cargo.clone());
    definition
        .programs
        .insert("rustc".into(), tools.rustc.clone());
    // The compiler proper is a library beside the small `rustc`.
    if let Some(lib) = tools
        .rustc
        .parent()
        .and_then(Path::parent)
        .map(|t| t.join(if cfg!(windows) { "bin" } else { "lib" }))
    {
        for entry in std::fs::read_dir(lib).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains("rustc_driver") {
                definition.programs.insert(name, entry.path());
            }
        }
    }
    Ok(Resolved {
        tools,
        config,
        packages: own,
        earlier: earlier.map(|what| format!("{what} can bring back an earlier result")),
        definition,
        rustc_is_set,
    })
}

/// The variables of an agent's Cargo: the toolchain's own programs come
/// first, for Cargo and for scripts that start one.
fn environment(
    resolved: &Resolved,
    vars: &BuildVariables<'_>,
) -> Result<BTreeMap<String, String>, ProviderError> {
    let mut env = cargo_env();
    let text = |p: &Path| {
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| refuse("the toolchain's path is not plain text"))
    };
    if !resolved.rustc_is_set {
        env.insert("RUSTC".into(), text(&resolved.tools.rustc)?);
    }
    let bin = resolved.tools.cargo.parent().map(Path::to_path_buf);
    let path = vars.get("PATH").unwrap_or_default();
    let joined = std::env::join_paths(
        bin.into_iter()
            .chain(std::env::split_paths(&path))
            .collect::<Vec<_>>(),
    )
    .map_err(|_| refuse("the toolchain's path cannot be put on PATH"))?;
    env.insert("PATH".into(), text(Path::new(&joined))?);
    Ok(env)
}

/// Where the build writes, and the target it builds for if the
/// configuration names one.
fn output(
    root: &Path,
    config: &Config,
    vars: &BuildVariables<'_>,
) -> Result<(PathBuf, Option<String>), ProviderError> {
    let folder = setting(
        vars,
        config,
        root,
        &["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"],
        "target-dir",
    )
    .map_or_else(
        || root.join("target"),
        |(value, base, _)| plain(&base.join(value)),
    );
    let target = match vars.get("CARGO_BUILD_TARGET") {
        Some(target) => Some(target),
        None => match config.get(&["build", "target"]) {
            None => None,
            Some((toml::Value::String(one), _)) => Some(one.clone()),
            Some(_) => {
                return Err(refuse(
                    "the project is built for several targets; an agent builds one program",
                ));
            }
        },
    };
    Ok((folder, target))
}

pub(crate) fn build(
    project: &ProjectDescriptor,
    program: &Path,
    own: &Path,
    vars: &BuildVariables<'_>,
) -> Result<AgentBuild, ProviderError> {
    let resolved = resolve(project, vars)?;
    let (output, triple) = output(&project.root, &resolved.config, vars)?;
    let elsewhere = || {
        refuse(format!(
            "{} is not where this project's build puts its programs ({})",
            program.display(),
            output.display()
        ))
    };
    let relative = plain(program);
    let relative = relative.strip_prefix(&output).map_err(|_| elsewhere())?;
    let made = own.join(relative);
    let mut parts: Vec<&str> = relative
        .iter()
        .map(|p| p.to_str().ok_or_else(elsewhere))
        .collect::<Result<_, _>>()?;
    if let Some(triple) = &triple {
        if parts.first() != Some(&triple.as_str()) {
            return Err(elsewhere());
        }
        parts.remove(0);
    }
    let (folder, kind, file) = match parts.as_slice() {
        [folder, file] => (*folder, TargetKind::Binary, *file),
        [folder, "examples", file] => (*folder, TargetKind::Example, *file),
        _ => return Err(elsewhere()),
    };
    let name = file
        .strip_suffix(std::env::consts::EXE_SUFFIX)
        .ok_or_else(elsewhere)?;
    let mut owners = project
        .targets
        .iter()
        .filter(|t| t.kind == kind && t.name == name)
        .filter_map(|t| t.package.as_deref());
    let package = match (owners.next(), owners.next()) {
        (Some(one), None) => one,
        (None, _) => return Err(refuse(format!("no package of the project makes `{name}`"))),
        _ => {
            return Err(refuse(format!(
                "several packages of the project make `{name}`"
            )));
        }
    };
    let word = |w: &str| {
        !w.is_empty()
            && !w.starts_with('-')
            && w.chars().all(|c| c.is_alphanumeric() || "-_".contains(c))
    };
    if ![package, name, folder].into_iter().all(word) {
        return Err(elsewhere());
    }
    let (flag, kind) = match kind {
        TargetKind::Example => ("--example", "example"),
        _ => ("--bin", "bin"),
    };
    // By its place: a package from elsewhere can have the same name.
    let mut places = resolved.packages.iter().filter(|(n, _)| n == package);
    let (Some((_, place)), None) = (places.next(), places.next()) else {
        return Err(refuse(format!(
            "`{package}` is not the name of one package of the project"
        )));
    };
    let spec = spec(place, package)
        .ok_or_else(|| refuse(format!("{} cannot be named to Cargo", place.display())))?;
    let mut args: Vec<String> = ["build", "--frozen", "-p", &spec, flag, name]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    if folder != "debug" {
        args.extend(["--profile".to_owned(), folder.to_owned()]);
    }
    args.push("--message-format=json".to_owned());
    args.extend([
        "--target-dir".to_owned(),
        own.to_str()
            .ok_or_else(|| refuse("the output folder's path is not plain text"))?
            .to_owned(),
    ]);
    let mut env = environment(&resolved, vars)?;
    // Its own files would be most of what has to be compared.
    env.insert("CARGO_INCREMENTAL".into(), "0".into());
    // `target` is not always marked as a cache: rust-analyzer can be first.
    // No other folder of that name is: a script can read what is in it.
    let packages = &resolved.definition.folders;
    let passed_over = std::iter::once(output)
        .filter(|made| !packages.iter().any(|folder| folder.starts_with(made)))
        .collect();
    // A setting can put what is made on the way somewhere else.
    env.insert(
        "CARGO_BUILD_BUILD_DIR".into(),
        own.to_string_lossy().into_owned(),
    );
    // The project can have the names of the sources written relative to a
    // folder. Nothing lies in this one, so they stay whole.
    env.insert(
        "CARGO_BUILD_DEP_INFO_BASEDIR".into(),
        own.join("none").to_string_lossy().into_owned(),
    );
    Ok(AgentBuild {
        plan: TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: resolved.tools.cargo,
                args,
                cwd: project.root.clone(),
                env,
            },
            parser: Box::new(CargoParser::default()),
        },
        target: name.to_owned(),
        kind: kind.to_owned(),
        program: made,
        output: own.to_path_buf(),
        results: Arc::new(CargoResults {
            profile: folder.to_owned(),
            earlier: resolved.earlier,
        }),
        passed_over,
        definition: resolved.definition,
    })
}

pub(crate) fn test_run(
    project: &ProjectDescriptor,
    request: Option<&TestRequest>,
    vars: &BuildVariables<'_>,
) -> Result<AgentTests, ProviderError> {
    let mut args = match request {
        Some(request) => crate::testing::args(project, request)?,
        None => vec!["test".to_owned()],
    };
    let mut resolved = resolve(project, vars)?;
    // Also when no coverage is asked for: the person approves test runs,
    // not one with it and one without.
    resolved
        .definition
        .programs
        .extend(coverage_programs(&resolved.tools, vars));
    // After the subcommand; `cargo llvm-cov` passes it on.
    args.insert(1, "--frozen".to_owned());
    let env = environment(&resolved, vars)?;
    Ok(AgentTests {
        builds: true,
        plan: TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: resolved.tools.cargo,
                args,
                cwd: project.root.clone(),
                env,
            },
            parser: Box::new(CargoParser::for_tests(
                &project.root,
                matches!(request, Some(TestRequest::List)),
            )),
        },
        definition: resolved.definition,
    })
}

/// `cargo llvm-cov` and what it starts, as far as they are installed. Cargo
/// looks for its additions in its own folder and on the `PATH`.
fn coverage_programs(tools: &Tools, vars: &BuildVariables<'_>) -> Vec<(String, PathBuf)> {
    let name = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut found = Vec::new();
    let home = vars
        .get("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| user_home(vars).map(|h| h.join(".cargo")));
    let own = home.map(|h| h.join("bin").join(name("cargo-llvm-cov")));
    let other = on_path("cargo-llvm-cov", vars.get("PATH").as_deref());
    let own = own.filter(|p| p.is_file());
    for (role, path) in [
        ("cargo-llvm-cov", own),
        ("cargo-llvm-cov on PATH", other),
        ("LLVM_COV", vars.get("LLVM_COV").map(PathBuf::from)),
        (
            "LLVM_PROFDATA",
            vars.get("LLVM_PROFDATA").map(PathBuf::from),
        ),
    ] {
        if let Some(path) = path.filter(|p| p.is_file()) {
            found.push((role.to_owned(), path));
        }
    }
    let library = tools
        .rustc
        .parent()
        .and_then(Path::parent)
        .map(|sysroot| sysroot.join("lib").join("rustlib"));
    for host in library
        .and_then(|l| std::fs::read_dir(l).ok())
        .into_iter()
        .flatten()
        .flatten()
        .take(100)
    {
        for tool in ["llvm-cov", "llvm-profdata"] {
            let path = host.path().join("bin").join(name(tool));
            if path.is_file() {
                found.push((
                    format!("{tool} ({})", host.file_name().to_string_lossy()),
                    path,
                ));
            }
        }
    }
    found
}

/// The inputs Cargo wrote beside `program` (`<name>.d`): make's form, one
/// line, a space in a name escaped.
pub(crate) fn inputs(program: &Path) -> Option<BuildInputs> {
    let list = program.with_extension("d");
    let text = read_small_file(&list, MAX_LOCK)?;
    let line = text.lines().next()?;
    let output = program.to_str()?.replace(' ', "\\ ");
    let rest = line.strip_prefix(&output)?.strip_prefix(':')?;
    let mut found = Vec::new();
    let mut name = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&' ') => {
                name.push(' ');
                chars.next();
            }
            ' ' => {
                if !name.is_empty() {
                    found.push(PathBuf::from(std::mem::take(&mut name)));
                }
            }
            other => name.push(other),
        }
    }
    if !name.is_empty() {
        found.push(PathBuf::from(name));
    }
    // Relative to a folder that the project chose and this file does not
    // name (`build.dep-info-basedir`).
    if found.iter().any(|file| !file.has_root()) {
        return None;
    }
    (!found.is_empty()).then(|| BuildInputs {
        definition: definition_of(&found),
        manifests: packages_of(&found)
            .into_iter()
            .map(|package| package.join("Cargo.toml"))
            .collect(),
        files: found,
    })
}

/// The folders of the packages that `sources` are in.
fn packages_of(sources: &[PathBuf]) -> BTreeSet<&Path> {
    let manifest = |dir: &&Path| dir.join("Cargo.toml").is_file();
    sources
        .iter()
        .filter_map(|file| file.ancestors().skip(1).find(manifest))
        .collect()
}

/// Where Cargo looks for the manifests, the lock file and the settings of
/// the packages `sources` belong to.
fn definition_of(sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for package in packages_of(sources) {
        found.insert(package.join("build.rs"));
        for dir in package.ancestors() {
            for name in [
                "Cargo.toml",
                "Cargo.lock",
                ".cargo/config",
                ".cargo/config.toml",
                "rust-toolchain",
                "rust-toolchain.toml",
            ] {
                found.insert(dir.join(name));
            }
        }
    }
    found.into_iter().collect()
}

/// Why Cargo stopped, from its own words.
pub(crate) fn blocked(errors: &str) -> Option<BuildBlocked> {
    let has = |words: &[&str]| words.iter().any(|w| errors.contains(w));
    if has(&[
        "lock file needs to be updated",
        "cannot update the lock file",
        "cannot create the lock file",
    ]) {
        Some(BuildBlocked::LockFileOutdated)
    } else if has(&[
        "but --offline was specified",
        "but --frozen was specified",
        "you're using offline mode",
        "you may wish to retry without the offline flag",
        "offline mode (via `--offline`)",
        "offline mode (via `--frozen`)",
    ]) {
        Some(BuildBlocked::DependenciesMissing)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "agent_build_tests.rs"]
mod tests;
