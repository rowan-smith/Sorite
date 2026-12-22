//! npm, pnpm and Yarn package operations (Phase 3 029). Changes rewrite
//! `package.json` and the lockfile without running lifecycle scripts
//! (`npm --package-lock-only --ignore-scripts`, `pnpm --lockfile-only`,
//! Yarn 2+ `--mode=update-lockfile`; Yarn 1 has no lockfile-only mode,
//! so it installs into the preview copy with `--ignore-scripts`).
//! Restores run the lifecycle scripts and say so. Audits read the npm
//! registry's advisories (the GitHub Advisory Database). Plans only; the
//! host runs them.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use ide_language_api::dependencies::{DependencyKind, DependencySource, FileRole};
use ide_language_api::packages::{
    Advisory, AuditReport, FoundPackage, OutdatedPackage, PackageAnswer, PackageOutput,
    PackagePlan, PackageRequest, Severity, Unavailable, not_offered,
};
use ide_language_api::prelude::{Invocation, ProviderError};
use serde_json::Value;

use crate::model::Manager;

/// The package manager a plan runs, with Yarn 2+ told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Npm,
    Pnpm,
    Yarn1,
    Berry,
}

impl Tool {
    /// Yarn 2+ writes `__metadata:` at the top of `yarn.lock`.
    pub(crate) fn of(manager: Manager, files: &[DependencySource<'_>]) -> Tool {
        match manager {
            Manager::Npm => Tool::Npm,
            Manager::Pnpm => Tool::Pnpm,
            Manager::Yarn => {
                let berry = files.iter().any(|f| {
                    f.path.rsplit('/').next() == Some("yarn.lock") && f.text.contains("__metadata:")
                });
                if berry { Tool::Berry } else { Tool::Yarn1 }
            }
        }
    }

    fn program(self) -> &'static str {
        match self {
            Tool::Npm => "npm",
            Tool::Pnpm => "pnpm",
            Tool::Yarn1 | Tool::Berry => "yarn",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Tool::Npm => "npm",
            Tool::Pnpm => "pnpm",
            Tool::Yarn1 => "Yarn 1",
            Tool::Berry => "Yarn 2+",
        }
    }
}

fn run(program: &str, args: &[String], cwd: PathBuf) -> Invocation {
    Invocation {
        program: PathBuf::from(program),
        args: args.to_vec(),
        cwd,
        env: [("NO_COLOR".to_owned(), "1".to_owned())].into(),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// A package name as the npm registry accepts it (lower case, an
/// optional `@scope/`), so it cannot pass for an option or a path. A
/// leading `-` is refused too: npm still serves a few such old names, but
/// on a command line they read as options.
fn package_name(name: &str) -> Result<&str, ProviderError> {
    let bad = || ProviderError::Invalid(format!("{name:?} is not an npm package name"));
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && !p.starts_with('_')
            && !p.starts_with('-')
            && p.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-._~".contains(c))
    };
    let ok = name.len() <= 214
        && match name.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(scope, pkg)| part(scope) && part(pkg)),
            None => part(name),
        };
    ok.then_some(name).ok_or_else(bad)
}

/// A version, range or dist-tag; never an option, a URL or a path.
fn version_text(version: &str) -> Result<&str, ProviderError> {
    let ok = !version.is_empty()
        && version.len() <= 256
        && !version.starts_with('-')
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+-^~=<>*|, ".contains(c));
    ok.then_some(version)
        .ok_or_else(|| ProviderError::Invalid(format!("{version:?} is not a version")))
}

fn spec(name: &str, version: &Option<String>) -> Result<String, ProviderError> {
    Ok(match version {
        Some(v) => format!("{}@{}", package_name(name)?, version_text(v)?),
        None => package_name(name)?.to_owned(),
    })
}

/// The folder of a member's `package.json`, relative to the project
/// root; `None` for the root's own manifest.
fn member_dir(member: &Option<String>) -> Result<Option<PathBuf>, ProviderError> {
    let Some(member) = member else {
        return Ok(None);
    };
    let path = Path::new(member);
    let inside = path.components().all(|c| matches!(c, Component::Normal(_)));
    if !inside || path.file_name().is_none_or(|n| n != "package.json") {
        return Err(ProviderError::Invalid(format!(
            "{member:?} is not a package.json inside the project"
        )));
    }
    let dir = path.parent().unwrap_or(Path::new(""));
    Ok((!dir.as_os_str().is_empty()).then(|| dir.to_path_buf()))
}

/// Whether the root `package.json` declares workspaces (Yarn 1 then wants
/// `-W` to change the root's own dependencies).
fn root_has_workspaces(files: &[DependencySource<'_>]) -> bool {
    files
        .iter()
        .filter(|f| f.path == "package.json" && f.role == FileRole::Manifest)
        .filter_map(|f| serde_json::from_str::<Value>(f.text).ok())
        .any(|json| json.get("workspaces").is_some())
}

fn has_lockfile(files: &[DependencySource<'_>], names: &[&str]) -> bool {
    files.iter().any(|f| names.contains(&f.path))
}

const SCRIPTS: &str = "lifecycle scripts (preinstall, install, postinstall, prepare) of the project and of the packages it installs";

pub(crate) fn plan(
    manager: Manager,
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let tool = Tool::of(manager, files);
    let program = tool.program();
    let requires = format!(
        "{} and the npm registry (or the project's registries)",
        tool.name()
    );
    let root = PathBuf::new();
    let refuse = |why: &str| {
        Err(ProviderError::Invalid(not_offered(
            tool.name(),
            request,
            why,
        )))
    };
    Ok(match request {
        PackageRequest::Unused => return refuse("unused dependencies are found by knip"),
        PackageRequest::Search { query } => {
            let query = query.trim();
            if query.is_empty() || query.starts_with('-') || query.len() > 214 {
                return Err(ProviderError::Invalid(
                    "search for a package name or words".into(),
                ));
            }
            let mut p = PackagePlan::query(
                format!("Search the npm registry for {query}"),
                run(
                    "npm",
                    &strings(&["search", "--json", "--searchlimit", "100", query]),
                    root,
                ),
                "npm and the npm registry's search",
            );
            p.notes
                .push("npm searches the registry npm is configured for".into());
            p
        }
        PackageRequest::Versions { name } => {
            let name = package_name(name)?;
            let args = match tool {
                Tool::Npm | Tool::Pnpm => strings(&["view", name, "versions", "--json"]),
                Tool::Yarn1 => strings(&["info", name, "versions", "--json"]),
                Tool::Berry => strings(&["npm", "info", name, "--fields", "versions", "--json"]),
            };
            PackagePlan::query(
                format!("Versions of {name}"),
                run(program, &args, root),
                requires,
            )
        }
        PackageRequest::Outdated => {
            let args = match tool {
                Tool::Npm => strings(&["outdated", "--json", "--all"]),
                Tool::Pnpm => strings(&["outdated", "--format", "json", "--recursive"]),
                Tool::Yarn1 => strings(&["outdated", "--json"]),
                Tool::Berry => {
                    return refuse(
                        "Yarn 2+ has no outdated report (yarn upgrade-interactive is interactive)",
                    );
                }
            };
            let mut p = PackagePlan::query(
                format!("Outdated packages ({program} outdated)"),
                run(program, &args, root),
                requires,
            );
            p.notes.push(
                "The current version is what node_modules holds; without an install it is blank"
                    .into(),
            );
            p
        }
        PackageRequest::Audit => {
            let args = match tool {
                Tool::Npm => strings(&["audit", "--json"]),
                Tool::Pnpm => strings(&["audit", "--json"]),
                Tool::Yarn1 => strings(&["audit", "--json"]),
                Tool::Berry => strings(&["npm", "audit", "--all", "--recursive", "--json"]),
            };
            let mut p = PackagePlan::query(
                format!("Audit with {program} audit (npm registry advisories)"),
                run(program, &args, root),
                format!("{} and the npm registry's audit endpoint", tool.name()),
            );
            p.notes
                .push("The audit reads the lockfile: run it after the lockfile is current".into());
            // Without a lockfile there is nothing to check: unavailable,
            // never clean (codes as npm 10 and pnpm 10 print them).
            p.unavailable = vec![
                Unavailable {
                    marker: "\"ENOLOCK\"".into(),
                    reason: "npm audit needs package-lock.json: run a restore (or npm install --package-lock-only) first".into(),
                },
                Unavailable {
                    marker: "ERR_PNPM_AUDIT_NO_LOCKFILE".into(),
                    reason: "pnpm audit needs pnpm-lock.yaml: run a restore (pnpm install) first".into(),
                },
            ];
            p
        }
        PackageRequest::Add {
            name,
            version,
            kind,
            member,
        } => {
            let spec = spec(name, version)?;
            let dir = member_dir(member)?;
            let kind_flag = |dev: &'static str, opt: &'static str, peer: &'static str| match kind {
                DependencyKind::Normal => None,
                DependencyKind::Dev => Some(dev),
                DependencyKind::Optional => Some(opt),
                DependencyKind::Peer => Some(peer),
                DependencyKind::Build => None,
            };
            if *kind == DependencyKind::Build {
                return Err(ProviderError::Invalid(
                    "npm packages have no build dependencies".into(),
                ));
            }
            let (args, cwd) = match tool {
                Tool::Npm => {
                    let mut a = strings(&["install", &spec]);
                    a.extend(strings(&npm_quiet()));
                    a.extend(
                        kind_flag("--save-dev", "--save-optional", "--save-peer").map(String::from),
                    );
                    if let Some(d) = &dir {
                        a.push("--workspace".into());
                        a.push(d.to_string_lossy().into_owned());
                    }
                    (a, root)
                }
                Tool::Pnpm => {
                    let mut a = strings(&["add", &spec, "--lockfile-only", "--ignore-scripts"]);
                    a.extend(
                        kind_flag("--save-dev", "--save-optional", "--save-peer").map(String::from),
                    );
                    (a, dir.unwrap_or_default())
                }
                Tool::Yarn1 => {
                    let mut a = strings(&["add", &spec, "--ignore-scripts", "--non-interactive"]);
                    a.extend(kind_flag("--dev", "--optional", "--peer").map(String::from));
                    if dir.is_none() && root_has_workspaces(files) {
                        a.push("-W".into());
                    }
                    (a, dir.unwrap_or_default())
                }
                Tool::Berry => {
                    let mut a = strings(&["add", &spec, "--mode=update-lockfile"]);
                    a.extend(kind_flag("--dev", "--optional", "--peer").map(String::from));
                    (a, dir.unwrap_or_default())
                }
            };
            let mut p = PackagePlan::change(
                format!("Add {name} with {program}"),
                vec![run(program, &args, cwd)],
                requires,
            );
            change_notes(tool, &mut p);
            p
        }
        PackageRequest::Update { name, version } => {
            let target = spec(name, version)?;
            let args = match tool {
                Tool::Npm if version.is_some() => {
                    let mut a = strings(&["install", &target]);
                    a.extend(strings(&npm_quiet()));
                    a
                }
                Tool::Npm => {
                    let mut a = strings(&["update", &target]);
                    a.extend(strings(&npm_quiet()));
                    a
                }
                Tool::Pnpm => strings(&[
                    "update",
                    &target,
                    "--recursive",
                    "--lockfile-only",
                    "--ignore-scripts",
                ]),
                Tool::Yarn1 => {
                    strings(&["upgrade", &target, "--ignore-scripts", "--non-interactive"])
                }
                Tool::Berry => strings(&["up", &target, "--mode=update-lockfile"]),
            };
            let mut p = PackagePlan::change(
                format!("Update {name} with {program}"),
                vec![run(program, &args, root)],
                requires,
            );
            if version.is_some() {
                p.notes.push(format!(
                    "{} also writes the new version into package.json",
                    tool.name()
                ));
            } else {
                p.notes
                    .push("Moves within the requirement package.json states".into());
            }
            change_notes(tool, &mut p);
            p
        }
        PackageRequest::Remove { name, member } => {
            let name = package_name(name)?;
            let dir = member_dir(member)?;
            let (args, cwd) = match tool {
                Tool::Npm => {
                    let mut a = strings(&["uninstall", name]);
                    a.extend(strings(&npm_quiet()));
                    if let Some(d) = &dir {
                        a.push("--workspace".into());
                        a.push(d.to_string_lossy().into_owned());
                    }
                    (a, root)
                }
                Tool::Pnpm => (
                    strings(&["remove", name, "--lockfile-only"]),
                    dir.unwrap_or_default(),
                ),
                Tool::Yarn1 => {
                    let mut a = strings(&["remove", name, "--ignore-scripts", "--non-interactive"]);
                    if dir.is_none() && root_has_workspaces(files) {
                        a.push("-W".into());
                    }
                    (a, dir.unwrap_or_default())
                }
                Tool::Berry => (
                    strings(&["remove", name, "--mode=update-lockfile"]),
                    dir.unwrap_or_default(),
                ),
            };
            let mut p = PackagePlan::change(
                format!("Remove {name} with {program}"),
                vec![run(program, &args, cwd)],
                requires,
            );
            change_notes(tool, &mut p);
            p
        }
        PackageRequest::Restore => {
            let (args, lock): (&[&str], &[&str]) = match tool {
                Tool::Npm => (
                    &["ci", "--no-audit", "--no-fund"],
                    &["package-lock.json", "npm-shrinkwrap.json"],
                ),
                Tool::Pnpm => (&["install", "--frozen-lockfile"], &["pnpm-lock.yaml"]),
                Tool::Yarn1 => (
                    &["install", "--frozen-lockfile", "--non-interactive"],
                    &["yarn.lock"],
                ),
                Tool::Berry => (&["install", "--immutable"], &["yarn.lock"]),
            };
            if !has_lockfile(files, lock) {
                return refuse(&format!(
                    "a restore installs what {} pins, and the project has none; add a package first",
                    lock[0]
                ));
            }
            let hooks = match tool {
                Tool::Berry => "build scripts (postinstall and the like) of the packages it installs, unless enableScripts is off".to_owned(),
                _ => SCRIPTS.to_owned(),
            };
            PackagePlan::restore(
                format!("Install packages with {program} {}", args[0]),
                run(program, &strings(args), root),
                Some(hooks),
                format!("{}, {} and the npm registry", tool.name(), lock[0]),
            )
        }
    })
}

fn npm_quiet() -> [&'static str; 4] {
    [
        "--package-lock-only",
        "--ignore-scripts",
        "--no-audit",
        "--no-fund",
    ]
}

fn change_notes(tool: Tool, p: &mut PackagePlan) {
    p.notes.push(match tool {
        Tool::Yarn1 => "Yarn 1 has no lockfile-only mode: it installs into the preview copy with --ignore-scripts; run a restore to install in the project".into(),
        _ => "Only package.json and the lockfile change; nothing is installed and no script runs".into(),
    });
}

pub(crate) fn read(
    manager: Manager,
    request: &PackageRequest,
    output: &PackageOutput<'_>,
) -> Result<PackageAnswer, ProviderError> {
    let tool = Tool::of(manager, output.files);
    let text = output.text;
    match request {
        PackageRequest::Search { .. } => search(text).map(PackageAnswer::Found),
        PackageRequest::Versions { .. } => versions(tool, text).map(PackageAnswer::Versions),
        PackageRequest::Outdated => match tool {
            Tool::Npm | Tool::Pnpm => outdated_map(text).map(PackageAnswer::Outdated),
            Tool::Yarn1 => Ok(PackageAnswer::Outdated(yarn_outdated(text))),
            Tool::Berry => Err(ProviderError::Invalid(
                "Yarn 2+ has no outdated report".into(),
            )),
        },
        PackageRequest::Audit => match tool {
            Tool::Npm => npm_audit(text, output.files),
            Tool::Pnpm => pnpm_audit(text),
            Tool::Yarn1 => yarn_audit(text),
            Tool::Berry => berry_audit(text),
        }
        .map(PackageAnswer::Audit),
        _ => Ok(PackageAnswer::Done),
    }
}

fn json(text: &str, what: &str) -> Result<Value, ProviderError> {
    serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("{what} printed no JSON ({e})")))
}

/// npm prints `{"error": {"code", "summary"}}` when it cannot answer.
fn npm_error(json: &Value) -> Option<String> {
    let error = json.get("error")?;
    let summary = error
        .get("summary")
        .and_then(Value::as_str)
        .or_else(|| error.get("code").and_then(Value::as_str))
        .unwrap_or("an error");
    Some(summary.lines().next().unwrap_or(summary).to_owned())
}

fn text_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// `npm search --json`: an array of `{name, version, description}`.
fn search(text: &str) -> Result<Vec<FoundPackage>, ProviderError> {
    let json = json(text, "npm search")?;
    if let Some(e) = npm_error(&json) {
        return Err(ProviderError::Failed(e));
    }
    Ok(json
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some(FoundPackage {
                name: text_of(p, "name")?,
                version: text_of(p, "version"),
                description: text_of(p, "description"),
            })
        })
        .collect())
}

/// `npm view x versions --json` (an array, or a string for one version),
/// Yarn 1's `{"type":"inspect","data":[...]}` line, Yarn 2+'s
/// `{"versions":[...]}`.
fn versions(tool: Tool, text: &str) -> Result<Vec<String>, ProviderError> {
    let list = |v: &Value| -> Vec<String> {
        match v {
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            Value::String(s) => vec![s.clone()],
            _ => Vec::new(),
        }
    };
    match tool {
        Tool::Npm | Tool::Pnpm => {
            let json = json(text, "npm view")?;
            if let Some(e) = npm_error(&json) {
                return Err(ProviderError::Failed(e));
            }
            Ok(list(&json))
        }
        Tool::Yarn1 => ndjson(text)
            .find(|l| l.get("type").and_then(Value::as_str) == Some("inspect"))
            .map(|l| list(&l["data"]))
            .ok_or_else(|| ProviderError::Failed("yarn info printed no versions".into())),
        Tool::Berry => ndjson(text)
            .find_map(|l| l.get("versions").map(list))
            .ok_or_else(|| ProviderError::Failed("yarn npm info printed no versions".into())),
    }
}

fn ndjson(text: &str) -> impl Iterator<Item = Value> + '_ {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
}

/// `npm outdated --json` and `pnpm outdated --format json`: a map from
/// name to `{current, wanted, latest, dependent}` (npm gives an array
/// when several members depend on one package).
fn outdated_map(text: &str) -> Result<Vec<OutdatedPackage>, ProviderError> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let json = json(text, "outdated")?;
    if let Some(e) = npm_error(&json) {
        return Err(ProviderError::Failed(e));
    }
    let map = json
        .as_object()
        .ok_or_else(|| ProviderError::Failed("outdated printed no package map".into()))?;
    let mut out = Vec::new();
    for (name, entry) in map {
        let entries: Vec<&Value> = match entry {
            Value::Array(a) => a.iter().collect(),
            other => vec![other],
        };
        for e in entries {
            out.push(OutdatedPackage {
                name: name.clone(),
                current: text_of(e, "current"),
                wanted: text_of(e, "wanted"),
                latest: text_of(e, "latest"),
                dependent: text_of(e, "dependent").or_else(|| {
                    e.get("dependentPackages")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(|d| text_of(d, "name"))
                }),
            });
        }
    }
    Ok(out)
}

/// Yarn 1's `{"type":"table","data":{"head":[...],"body":[[...]]}}`.
fn yarn_outdated(text: &str) -> Vec<OutdatedPackage> {
    let Some(table) = ndjson(text).find(|l| l.get("type").and_then(Value::as_str) == Some("table"))
    else {
        return Vec::new();
    };
    let head: Vec<&str> = table["data"]["head"]
        .as_array()
        .map(|h| h.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let col = |name: &str| head.iter().position(|h| *h == name);
    let (Some(package), current, wanted, latest, workspace) = (
        col("Package"),
        col("Current"),
        col("Wanted"),
        col("Latest"),
        col("Workspace"),
    ) else {
        return Vec::new();
    };
    table["data"]["body"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let cell = |i: Option<usize>| {
                i.and_then(|i| row.get(i))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && *s != "exotic")
                    .map(str::to_owned)
            };
            Some(OutdatedPackage {
                name: cell(Some(package))?,
                current: cell(current),
                wanted: cell(wanted),
                latest: cell(latest),
                dependent: cell(workspace),
            })
        })
        .collect()
}

/// The advisory id: the GHSA id when the URL or record names one.
fn advisory_id(v: &Value) -> Option<String> {
    if let Some(id) = text_of(v, "github_advisory_id") {
        return Some(id);
    }
    if let Some(url) = text_of(v, "url")
        && let Some(last) = url.rsplit('/').next()
        && last.starts_with("GHSA-")
    {
        return Some(last.to_owned());
    }
    v.get("source")
        .or_else(|| v.get("id"))
        .and_then(Value::as_u64)
        .map(|n| format!("npm-{n}"))
}

/// `npm audit --json` (report version 2): `vulnerabilities` maps a
/// package to `via` advisories (objects) or the packages it reaches them
/// through (strings).
fn npm_audit(text: &str, files: &[DependencySource<'_>]) -> Result<AuditReport, ProviderError> {
    let json = json(text, "npm audit")?;
    if let Some(e) = npm_error(&json) {
        return Err(ProviderError::Failed(e));
    }
    let vulns = json
        .get("vulnerabilities")
        .and_then(Value::as_object)
        .ok_or_else(|| ProviderError::Failed("npm audit printed no vulnerability report".into()))?;
    let lock = files
        .iter()
        .find(|f| f.path == "package-lock.json" || f.path == "npm-shrinkwrap.json")
        .and_then(|f| serde_json::from_str::<Value>(f.text).ok());
    let mut seen = HashSet::new();
    let mut findings = Vec::new();
    for (key, entry) in vulns {
        let version = entry
            .get("nodes")
            .and_then(Value::as_array)
            .and_then(|n| n.first())
            .and_then(Value::as_str)
            .and_then(|node| lock.as_ref()?.get("packages")?.get(node)?.get("version"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let fix = entry.get("fixAvailable");
        for via in entry
            .get("via")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if !via.is_object() {
                continue;
            }
            let package = text_of(via, "name").unwrap_or_else(|| key.clone());
            let Some(id) = advisory_id(via) else { continue };
            if !seen.insert((id.clone(), package.clone())) {
                continue;
            }
            let fixed = fix.and_then(|f| {
                let version = text_of(f, "version")?;
                match text_of(f, "name") {
                    Some(n) if n != package => Some(format!("{n} {version}")),
                    _ => Some(version),
                }
            });
            findings.push(Advisory {
                package,
                version: version.clone(),
                id,
                severity: via
                    .get("severity")
                    .and_then(Value::as_str)
                    .map_or(Severity::Unknown, Severity::parse),
                title: text_of(via, "title").unwrap_or_default(),
                affected: text_of(via, "range"),
                fixed,
                url: text_of(via, "url"),
            });
        }
    }
    Ok(AuditReport::new(
        "npm audit (npm registry advisories: GitHub Advisory Database)",
        findings,
    ))
}

/// An advisory in the npm audit v1 shape that pnpm and Yarn 1 print.
fn v1_advisory(a: &Value) -> Option<Advisory> {
    let versions: Vec<&str> = a
        .get("findings")
        .and_then(Value::as_array)
        .map(|f| {
            f.iter()
                .filter_map(|x| x.get("version")?.as_str())
                .collect()
        })
        .unwrap_or_default();
    let patched = text_of(a, "patched_versions").filter(|p| p != "<0.0.0");
    Some(Advisory {
        package: text_of(a, "module_name")?,
        version: (!versions.is_empty()).then(|| versions.join(", ")),
        id: advisory_id(a)?,
        severity: a
            .get("severity")
            .and_then(Value::as_str)
            .map_or(Severity::Unknown, Severity::parse),
        title: text_of(a, "title").unwrap_or_default(),
        affected: text_of(a, "vulnerable_versions"),
        fixed: patched,
        url: text_of(a, "url"),
    })
}

/// `pnpm audit --json`: `advisories` maps an id to a v1 advisory.
fn pnpm_audit(text: &str) -> Result<AuditReport, ProviderError> {
    let json = json(text, "pnpm audit")?;
    if let Some(e) = npm_error(&json) {
        return Err(ProviderError::Failed(e));
    }
    let advisories = json
        .get("advisories")
        .and_then(Value::as_object)
        .ok_or_else(|| ProviderError::Failed("pnpm audit printed no advisories".into()))?;
    Ok(AuditReport::new(
        "pnpm audit (npm registry advisories: GitHub Advisory Database)",
        advisories.values().filter_map(v1_advisory).collect(),
    ))
}

/// `yarn audit --json` (Yarn 1): `auditAdvisory` lines, then an
/// `auditSummary` line; without the summary the audit did not run.
fn yarn_audit(text: &str) -> Result<AuditReport, ProviderError> {
    let mut summary = false;
    let mut seen = HashSet::new();
    let mut findings = Vec::new();
    for line in ndjson(text) {
        match line.get("type").and_then(Value::as_str) {
            Some("auditSummary") => summary = true,
            Some("auditAdvisory") => {
                if let Some(a) = line["data"].get("advisory").and_then(v1_advisory)
                    && seen.insert(a.id.clone())
                {
                    findings.push(a);
                }
            }
            Some("error") => {
                return Err(ProviderError::Failed(
                    text_of(&line, "data").unwrap_or_else(|| "yarn audit failed".into()),
                ));
            }
            _ => {}
        }
    }
    if !summary {
        return Err(ProviderError::Failed(
            "yarn audit printed no summary".into(),
        ));
    }
    Ok(AuditReport::new(
        "yarn audit (npm registry advisories: GitHub Advisory Database)",
        findings,
    ))
}

/// `yarn npm audit --json` (Yarn 4): one line per package,
/// `{"value": name, "children": {"ID", "Issue", "URL", "Severity",
/// "Vulnerable Versions", "Tree Versions"}}`; no output means no advisory.
fn berry_audit(text: &str) -> Result<AuditReport, ProviderError> {
    let mut findings = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line.trim()).map_err(|_| {
            ProviderError::Failed(format!(
                "yarn npm audit printed something other than its report: {}",
                line.chars().take(200).collect::<String>()
            ))
        })?;
        let (Some(package), Some(c)) = (text_of(&v, "value"), v.get("children")) else {
            continue;
        };
        let id = match c.get("ID") {
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::String(s)) => s.clone(),
            _ => continue,
        };
        let id = text_of(c, "URL")
            .and_then(|u| u.rsplit('/').next().map(str::to_owned))
            .filter(|l| l.starts_with("GHSA-"))
            .unwrap_or(id);
        let versions: Vec<&str> = c
            .get("Tree Versions")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        findings.push(Advisory {
            package,
            version: (!versions.is_empty()).then(|| versions.join(", ")),
            id,
            severity: c
                .get("Severity")
                .and_then(Value::as_str)
                .map_or(Severity::Unknown, Severity::parse),
            title: text_of(c, "Issue").unwrap_or_default(),
            affected: text_of(c, "Vulnerable Versions"),
            fixed: None,
            url: text_of(c, "URL"),
        });
    }
    Ok(AuditReport::new(
        "yarn npm audit (npm registry advisories: GitHub Advisory Database)",
        findings,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(path: &'static str, text: &'static str) -> DependencySource<'static> {
        DependencySource {
            path,
            role: FileRole::Lockfile,
            text,
        }
    }

    #[test]
    fn names_and_versions_cannot_pass_for_options() {
        assert!(package_name("left-pad").is_ok());
        assert!(package_name("@types/node").is_ok());
        for bad in [
            "-g",
            "--global",
            "../x",
            "Left",
            "@scope",
            "a b",
            "git+https://x",
            "",
        ] {
            assert!(package_name(bad).is_err(), "{bad}");
        }
        assert!(version_text("^1.2.0 || 2").is_ok());
        assert!(version_text("--force").is_err());
        assert!(version_text("file:../x").is_err());
        assert!(member_dir(&Some("../package.json".into())).is_err());
        assert!(member_dir(&Some("/abs/package.json".into())).is_err());
        assert_eq!(
            member_dir(&Some("packages/a/package.json".into())).unwrap(),
            Some(PathBuf::from("packages/a"))
        );
        assert_eq!(member_dir(&Some("package.json".into())).unwrap(), None);
    }

    #[test]
    fn changes_never_run_scripts_and_restores_say_they_do() {
        let add = PackageRequest::Add {
            name: "left-pad".into(),
            version: Some("1.2.0".into()),
            kind: DependencyKind::Dev,
            member: Some("packages/a/package.json".into()),
        };
        let npm = plan(Manager::Npm, &add, &[]).unwrap();
        assert_eq!(
            npm.steps[0].args,
            [
                "install",
                "left-pad@1.2.0",
                "--package-lock-only",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--save-dev",
                "--workspace",
                "packages/a"
            ]
        );
        assert!(npm.hooks.is_none());
        let pnpm = plan(Manager::Pnpm, &add, &[]).unwrap();
        assert_eq!(pnpm.steps[0].cwd, PathBuf::from("packages/a"));
        assert!(pnpm.steps[0].args.contains(&"--lockfile-only".to_owned()));
        let berry_files = [lock("yarn.lock", "__metadata:\n  version: 8\n")];
        let berry = plan(Manager::Yarn, &add, &berry_files).unwrap();
        assert!(
            berry.steps[0]
                .args
                .contains(&"--mode=update-lockfile".to_owned())
        );

        // No lockfile: nothing to restore from.
        assert!(plan(Manager::Npm, &PackageRequest::Restore, &[]).is_err());
        let restore = plan(
            Manager::Npm,
            &PackageRequest::Restore,
            &[lock("package-lock.json", "{}")],
        )
        .unwrap();
        assert_eq!(restore.steps[0].args[0], "ci");
        assert!(restore.hooks.as_deref().unwrap().contains("postinstall"));
        assert!(plan(Manager::Yarn, &PackageRequest::Outdated, &berry_files).is_err());
    }

    // The samples below are written by hand in the shape each tool's
    // `--json` output has.

    #[test]
    fn npm_audit_reads_via_advisories_and_the_locked_version() {
        let report = r#"{"auditReportVersion":2,"vulnerabilities":{
          "minimist":{"name":"minimist","severity":"critical","via":[
            {"source":1,"name":"minimist","title":"Prototype Pollution","url":"https://github.com/advisories/GHSA-aaaa-bbbb-cccc","severity":"moderate","range":"<0.2.1"}],
            "nodes":["node_modules/minimist"],"fixAvailable":{"name":"minimist","version":"1.2.8","isSemVerMajor":true}},
          "mkdirp":{"name":"mkdirp","severity":"critical","via":["minimist"],"nodes":["node_modules/mkdirp"],"fixAvailable":true}}}"#;
        let files = [lock(
            "package-lock.json",
            r#"{"packages":{"node_modules/minimist":{"version":"0.0.8"}}}"#,
        )];
        let r = npm_audit(report, &files).unwrap();
        assert_eq!(r.findings.len(), 1);
        let a = &r.findings[0];
        assert_eq!(a.id, "GHSA-aaaa-bbbb-cccc");
        assert_eq!(a.severity, Severity::Moderate);
        assert_eq!(a.version.as_deref(), Some("0.0.8"));
        assert_eq!(a.affected.as_deref(), Some("<0.2.1"));
        assert_eq!(a.fixed.as_deref(), Some("1.2.8"));

        let clean = npm_audit(r#"{"auditReportVersion":2,"vulnerabilities":{}}"#, &[]).unwrap();
        assert!(clean.findings.is_empty());
        let unavailable = npm_audit(
            r#"{"error":{"code":"ENOLOCK","summary":"This command requires an existing lockfile."}}"#,
            &[],
        );
        assert!(unavailable.is_err());
    }

    #[test]
    fn pnpm_and_yarn_audits_read_v1_advisories() {
        let pnpm = r#"{"advisories":{"7":{"module_name":"minimist","findings":[{"version":"0.0.8"}],
          "github_advisory_id":"GHSA-aaaa-bbbb-cccc","severity":"high","title":"T","vulnerable_versions":"<0.2.1",
          "patched_versions":">=0.2.1","url":"https://github.com/advisories/GHSA-aaaa-bbbb-cccc"}}}"#;
        let r = pnpm_audit(pnpm).unwrap();
        assert_eq!(r.findings[0].severity, Severity::High);
        assert_eq!(r.findings[0].fixed.as_deref(), Some(">=0.2.1"));
        assert!(
            pnpm_audit(r#"{"advisories":{}}"#)
                .unwrap()
                .findings
                .is_empty()
        );

        let yarn = r#"{"type":"warning","data":"No license field"}
{"type":"auditAdvisory","data":{"advisory":{"module_name":"minimist","id":7,"findings":[{"version":"0.0.8"}],"severity":"low","title":"T","vulnerable_versions":"<0.2.1","patched_versions":"<0.0.0","url":"https://www.npmjs.com/advisories/7"}}}
{"type":"auditSummary","data":{"vulnerabilities":{"low":1}}}"#;
        let r = yarn_audit(yarn).unwrap();
        assert_eq!(r.findings[0].id, "npm-7");
        assert_eq!(r.findings[0].fixed, None);
        // No summary: the audit did not run, which is not "clean".
        assert!(yarn_audit(r#"{"type":"warning","data":"x"}"#).is_err());
    }

    #[test]
    fn outdated_reports_read_maps_arrays_and_tables() {
        let npm = r#"{"left-pad":{"current":"1.1.0","wanted":"1.1.0","latest":"1.3.0","dependent":"app"},
          "lodash":[{"wanted":"4.0.1","latest":"4.17.21","dependent":"a"},{"wanted":"4.0.1","latest":"4.17.21","dependent":"b"}]}"#;
        let o = outdated_map(npm).unwrap();
        assert_eq!(o.len(), 3);
        assert!(outdated_map("").unwrap().is_empty());
        let yarn = r#"{"type":"table","data":{"head":["Package","Current","Wanted","Latest","Package Type","URL"],"body":[["left-pad","1.1.0","1.1.0","1.3.0","dependencies","u"]]}}"#;
        let o = yarn_outdated(yarn);
        assert_eq!(o[0].latest.as_deref(), Some("1.3.0"));
        assert_eq!(o[0].dependent, None);
    }

    #[test]
    fn versions_read_each_tools_shape() {
        assert_eq!(
            versions(Tool::Npm, r#"["1.0.0","1.1.0"]"#).unwrap(),
            ["1.0.0", "1.1.0"]
        );
        assert_eq!(versions(Tool::Npm, r#""1.0.0""#).unwrap(), ["1.0.0"]);
        assert_eq!(
            versions(Tool::Yarn1, "{\"type\":\"inspect\",\"data\":[\"0.1.0\"]}").unwrap(),
            ["0.1.0"]
        );
        assert_eq!(
            versions(Tool::Berry, r#"{"name":"x","versions":["2.0.0"]}"#).unwrap(),
            ["2.0.0"]
        );
    }
}
