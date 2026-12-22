//! Python package operations (Phase 3 029). uv projects use `uv add`,
//! `uv lock --upgrade-package`, `uv remove` (all `--no-sync`: nothing is
//! installed), `uv tree --outdated`, `uv audit` and `uv sync --frozen`.
//! Poetry projects use `poetry add/update/remove --lock`, `poetry show
//! --outdated` and `poetry install --no-root`. Projects with only
//! `requirements*.txt` are edited as text, audited by `pip-audit` and
//! restored with `pip install -r` into the project's own environment.
//! Available versions come from `pip index versions`. PyPI has no search
//! API, so search is refused. Plans only; the host runs them.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use ide_language_api::dependencies::{DependencyKind, DependencySource};
use ide_language_api::packages::{
    Advisory, AuditReport, FileEdit, OutdatedPackage, PackageAnswer, PackageOutput, PackagePlan,
    PackageRequest, Preview, Severity, Unchecked, not_offered,
};
use ide_language_api::prelude::{Invocation, ProjectDescriptor, ProviderError};
use serde_json::Value;

use crate::dependencies::normalise;

/// How the project manages its packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Uv,
    Poetry,
    Requirements,
}

impl Tool {
    /// `uv.lock`, else Poetry (`poetry.lock` or `[tool.poetry]`), else uv
    /// for a `pyproject.toml` with a `[project]` table, else requirements
    /// files.
    pub(crate) fn of(files: &[DependencySource<'_>]) -> Option<Tool> {
        let has = |p: &str| files.iter().any(|f| f.path == p);
        let pyproject = files
            .iter()
            .find(|f| f.path == "pyproject.toml")
            .map(|f| f.text);
        if has("uv.lock") {
            return Some(Tool::Uv);
        }
        if has("poetry.lock") || pyproject.is_some_and(|t| t.contains("[tool.poetry")) {
            return Some(Tool::Poetry);
        }
        if pyproject.is_some_and(|t| t.contains("[project]") || t.contains("[tool.uv")) {
            return Some(Tool::Uv);
        }
        files
            .iter()
            .any(|f| is_requirements(f.path))
            .then_some(Tool::Requirements)
    }

    fn name(self) -> &'static str {
        match self {
            Tool::Uv => "uv",
            Tool::Poetry => "Poetry",
            Tool::Requirements => "a requirements file",
        }
    }
}

fn is_requirements(path: &str) -> bool {
    !path.contains('/') && path.ends_with(".txt") && path.contains("requirements")
}

fn run(program: impl Into<PathBuf>, args: &[&str], cwd: PathBuf) -> Invocation {
    Invocation {
        program: program.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd,
        // uv and Poetry print colour and progress to a terminal only.
        env: [("NO_COLOR".to_owned(), "1".to_owned())].into(),
    }
}

/// A distribution name (PEP 508), so it cannot pass for an option.
fn dist_name(name: &str) -> Result<&str, ProviderError> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    ok.then_some(name)
        .ok_or_else(|| ProviderError::Invalid(format!("{name:?} is not a Python package name")))
}

/// A requirement for `name` at `version`: a bare version pins it
/// (`==1.2`), a specifier is used as given (`>=1.2,<2`).
fn requirement(name: &str, version: &Option<String>) -> Result<String, ProviderError> {
    let name = dist_name(name)?;
    let Some(v) = version else {
        return Ok(name.to_owned());
    };
    let v = v.trim();
    let ok = !v.is_empty()
        && v.len() <= 256
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".*+!=<>~, ".contains(c));
    if !ok {
        return Err(ProviderError::Invalid(format!("{v:?} is not a version")));
    }
    Ok(if v.starts_with(|c: char| c.is_ascii_digit()) {
        format!("{name}=={v}")
    } else {
        format!("{name}{}", v.replace(' ', ""))
    })
}

/// The folder of a member's `pyproject.toml`, relative to the root.
fn member_dir(member: &Option<String>) -> Result<PathBuf, ProviderError> {
    let Some(member) = member else {
        return Ok(PathBuf::new());
    };
    let path = Path::new(member);
    if !path.components().all(|c| matches!(c, Component::Normal(_)))
        || path.file_name().is_none_or(|n| n != "pyproject.toml")
    {
        return Err(ProviderError::Invalid(format!(
            "{member:?} is not a pyproject.toml inside the project"
        )));
    }
    Ok(path.parent().map(Path::to_path_buf).unwrap_or_default())
}

/// Which interpreter a pip command may install into: one the person
/// selected, or the project's `.venv`; never the system's.
fn environment(project: &ProjectDescriptor) -> Option<PathBuf> {
    if let Some(selected) = &project.toolchain {
        return Some(selected.clone());
    }
    let venv = if cfg!(windows) {
        project.root.join(".venv/Scripts/python.exe")
    } else {
        project.root.join(".venv/bin/python")
    };
    venv.is_file().then_some(venv)
}

const BUILDS: &str = "build backends of source distributions that publish no static metadata (setup.py and the like), which the resolver runs to read their requirements";

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let tool = Tool::of(files).ok_or_else(|| {
        ProviderError::Invalid("the project has no pyproject.toml or requirements file".into())
    })?;
    let refuse = |why: &str| {
        Err(ProviderError::Invalid(not_offered(
            tool.name(),
            request,
            why,
        )))
    };
    let root = PathBuf::new();
    let requires = match tool {
        Tool::Uv => "uv and PyPI (or the project's indexes)",
        Tool::Poetry => "Poetry and PyPI (or the project's sources)",
        Tool::Requirements => "pip and PyPI (or pip's configured index)",
    };
    match request {
        PackageRequest::Search { .. } => {
            return refuse("PyPI offers no search API (pip search was retired); search pypi.org");
        }
        PackageRequest::Versions { name } => {
            let mut p = PackagePlan::query(
                format!("Versions of {name}"),
                run(
                    crate::providers::default_python(),
                    &["-I", "-m", "pip", "index", "versions", dist_name(name)?],
                    root,
                ),
                "pip (pip index versions, experimental in pip) and PyPI or pip's configured index",
            );
            p.notes.push(
                "Versions come from pip's index, which may differ from uv's or Poetry's sources"
                    .into(),
            );
            return Ok(p);
        }
        _ => {}
    }
    if tool == Tool::Requirements {
        return requirements_plan(project, request, files);
    }
    let program = if tool == Tool::Uv { "uv" } else { "poetry" };
    Ok(match request {
        PackageRequest::Unused => return refuse("unused dependencies are found by deptry"),
        PackageRequest::Search { .. } | PackageRequest::Versions { .. } => unreachable!(),
        PackageRequest::Outdated => {
            let args: &[&str] = match tool {
                Tool::Uv => &["tree", "--outdated", "--frozen"],
                _ => &["show", "--outdated", "--format", "json", "--no-ansi"],
            };
            let mut p = PackagePlan::query(
                format!("Outdated packages ({program})"),
                run(program, args, root),
                requires,
            );
            p.notes
                .push("Read from the lockfile; nothing is locked or installed".into());
            p
        }
        PackageRequest::Audit => match tool {
            Tool::Uv => {
                let mut p = PackagePlan::query(
                    "Audit with uv audit (OSV advisories)",
                    run(
                        "uv",
                        &[
                            "audit",
                            "--frozen",
                            "--preview-features",
                            "audit-command",
                            "--output-format",
                            "json",
                        ],
                        root,
                    ),
                    "uv 0.11 or newer (uv audit, a preview command) and the OSV service",
                );
                p.notes
                    .push("uv audit reads uv.lock; OSV records carry no severity here".into());
                p
            }
            _ => {
                return refuse(
                    "Poetry has no audit command, and pip-audit cannot read poetry.lock",
                );
            }
        },
        PackageRequest::Add {
            name,
            version,
            kind,
            member,
        } => {
            let spec = requirement(name, version)?;
            let cwd = member_dir(member)?;
            let mut args = vec!["add", spec.as_str()];
            match (tool, kind) {
                (_, DependencyKind::Normal) => {}
                (Tool::Uv, DependencyKind::Dev) => args.push("--dev"),
                (_, DependencyKind::Dev) => args.extend(["--group", "dev"]),
                (_, DependencyKind::Optional) => {
                    return refuse(
                        "an optional dependency belongs to a named extra; add it to [project.optional-dependencies] by hand",
                    );
                }
                _ => return refuse("Python packages have no build or peer dependencies"),
            }
            args.push(if tool == Tool::Uv {
                "--no-sync"
            } else {
                "--lock"
            });
            let mut p = PackagePlan::change(
                format!("Add {name} with {program}"),
                vec![run(program, &args, cwd)],
                requires,
            );
            p.hooks = Some(BUILDS.into());
            p.notes
                .push("pyproject.toml and the lockfile change; nothing is installed".into());
            p
        }
        PackageRequest::Update { name, version } => {
            let spec = requirement(name, version)?;
            let args: Vec<&str> = match (tool, version) {
                (Tool::Uv, _) => vec!["lock", "--upgrade-package", spec.as_str()],
                (_, Some(_)) => vec!["add", spec.as_str(), "--lock"],
                (_, None) => vec!["update", spec.as_str(), "--lock"],
            };
            let mut p = PackagePlan::change(
                format!("Update {name} with {program}"),
                vec![run(program, &args, root)],
                requires,
            );
            p.hooks = Some(BUILDS.into());
            p.notes.push(match (tool, version) {
                (Tool::Uv, _) => {
                    "Moves the locked version within pyproject.toml's requirement".into()
                }
                (_, Some(_)) => "Poetry writes the new requirement into pyproject.toml".into(),
                _ => "Moves the locked version within pyproject.toml's requirement".into(),
            });
            p
        }
        PackageRequest::Remove { name, member } => {
            let name = dist_name(name)?;
            let cwd = member_dir(member)?;
            let last = if tool == Tool::Uv {
                "--no-sync"
            } else {
                "--lock"
            };
            let mut p = PackagePlan::change(
                format!("Remove {name} with {program}"),
                vec![run(program, &["remove", name, last], cwd)],
                requires,
            );
            p.hooks = Some(BUILDS.into());
            p
        }
        PackageRequest::Restore => {
            let args: &[&str] = match tool {
                Tool::Uv => &["sync", "--frozen"],
                _ => &["install", "--no-root", "--no-ansi"],
            };
            PackagePlan::restore(
                format!("Install packages with {program} {}", args[0]),
                run(program, args, root),
                Some(BUILDS.into()),
                match tool {
                    Tool::Uv => "uv, uv.lock and PyPI; uv creates .venv",
                    _ => "Poetry, poetry.lock and PyPI; Poetry chooses the environment",
                },
            )
        }
    })
}

/// The requirements file a request edits: the member when named, else
/// `requirements.txt`, else the only requirements file.
fn requirements_file<'a>(
    files: &'a [DependencySource<'a>],
    member: &Option<String>,
) -> Result<&'a DependencySource<'a>, ProviderError> {
    let reqs: Vec<&DependencySource<'_>> =
        files.iter().filter(|f| is_requirements(f.path)).collect();
    let found = match member {
        Some(m) => reqs.iter().find(|f| f.path == m),
        None => reqs
            .iter()
            .find(|f| f.path == "requirements.txt")
            .or(if reqs.len() == 1 { reqs.first() } else { None }),
    };
    found.copied().ok_or_else(|| {
        ProviderError::Invalid(match member {
            Some(m) => format!("{m} is not one of the project's requirements files"),
            None => "name the requirements file to change".into(),
        })
    })
}

/// The distribution a requirements line names, normalised; `None` for
/// comments, options (`-r`, `--index-url`) and blank lines.
fn line_name(line: &str) -> Option<String> {
    let line = line.split('#').next()?.trim();
    if line.is_empty() || line.starts_with('-') {
        return None;
    }
    let end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
        .unwrap_or(line.len());
    (end > 0).then(|| normalise(&line[..end]))
}

/// The file's text with the lines naming `name` given the specifier
/// `edit` (`None` drops them), keeping its line endings.
fn rewrite(text: &str, name: &str, edit: Option<&str>) -> (String, usize) {
    let want = normalise(name);
    let crlf = text.contains("\r\n");
    let mut hits = 0;
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.split_inclusive('\n') {
        if line_name(line).as_deref() == Some(want.as_str()) {
            hits += 1;
            if let Some(new) = edit {
                // Keep a trailing comment and the environment marker.
                let body = line.trim_end_matches(['\r', '\n']);
                let marker = body.find(';').map(|i| &body[i..]).unwrap_or("");
                // The name as the file spells it, then the new specifier.
                let start = body.len() - body.trim_start().len();
                let rest = &body[start..];
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
                    .unwrap_or(rest.len());
                out.push_str(&body[..start + end]);
                out.push_str(new);
                if !marker.is_empty() {
                    out.push(' ');
                    out.push_str(marker.trim());
                }
                out.push_str(if crlf { "\r\n" } else { "\n" });
            }
        } else {
            out.push_str(line);
        }
    }
    (out, hits)
}

fn requirements_plan(
    project: &ProjectDescriptor,
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let edit = |label: String, path: &str, text: String| {
        let mut p = PackagePlan::change(label, Vec::new(), "nothing: a text edit");
        p.network = false;
        p.preview = Preview::Files;
        p.edits.push(FileEdit {
            path: path.to_owned(),
            text,
        });
        p.notes
            .push("A text edit of the requirements file; nothing is resolved or installed".into());
        p
    };
    let refuse = |why: &str| {
        Err(ProviderError::Invalid(not_offered(
            "A requirements file",
            request,
            why,
        )))
    };
    match request {
        PackageRequest::Unused => refuse("unused dependencies are found by deptry"),
        PackageRequest::Add {
            name,
            version,
            kind,
            member,
        } => {
            if *kind != DependencyKind::Normal {
                return refuse(
                    "requirements files have no kinds; name the file (requirements-dev.txt) instead",
                );
            }
            let file = requirements_file(files, member)?;
            let line = requirement(name, version)?;
            if rewrite(file.text, name, None).1 > 0 {
                return refuse(&format!("{name} is already in {}", file.path));
            }
            let mut text = file.text.to_owned();
            let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
            if !text.is_empty() && !text.ends_with('\n') {
                text.push_str(nl);
            }
            text.push_str(&line);
            text.push_str(nl);
            Ok(edit(
                format!("Add {name} to {}", file.path),
                file.path,
                text,
            ))
        }
        PackageRequest::Update { name, version } => {
            if version.is_none() {
                return refuse(
                    "a requirements file has no lockfile to move within; give a version",
                );
            }
            let line = requirement(name, version)?;
            let file = files
                .iter()
                .filter(|f| is_requirements(f.path))
                .find(|f| rewrite(f.text, name, None).1 > 0)
                .ok_or_else(|| {
                    ProviderError::Invalid(format!("no requirements file lists {name}"))
                })?;
            let spec = &line[name.len()..];
            let (text, _) = rewrite(file.text, name, Some(spec));
            Ok(edit(
                format!("Update {name} in {}", file.path),
                file.path,
                text,
            ))
        }
        PackageRequest::Remove { name, member } => {
            dist_name(name)?;
            let file = match member {
                Some(_) => requirements_file(files, member)?,
                None => files
                    .iter()
                    .filter(|f| is_requirements(f.path))
                    .find(|f| rewrite(f.text, name, None).1 > 0)
                    .ok_or_else(|| {
                        ProviderError::Invalid(format!("no requirements file lists {name}"))
                    })?,
            };
            let (text, hits) = rewrite(file.text, name, None);
            if hits == 0 {
                return refuse(&format!("{} does not list {name}", file.path));
            }
            Ok(edit(
                format!("Remove {name} from {}", file.path),
                file.path,
                text,
            ))
        }
        PackageRequest::Outdated => {
            let Some(python) = environment(project) else {
                return refuse(
                    "there is no project environment to compare (select an interpreter or create .venv)",
                );
            };
            let mut p = PackagePlan::query(
                "Outdated packages (pip list --outdated)",
                run(
                    python,
                    &["-I", "-m", "pip", "list", "--outdated", "--format", "json"],
                    PathBuf::new(),
                ),
                "the project's environment with pip, and PyPI",
            );
            p.notes
                .push("Compares what the project's environment has installed".into());
            Ok(p)
        }
        PackageRequest::Audit => {
            let file = requirements_file(files, &None)?;
            let mut p = PackagePlan::query(
                format!("Audit {} with pip-audit (PyPI advisories)", file.path),
                run(
                    "pip-audit",
                    &[
                        "--requirement",
                        file.path,
                        "--no-deps",
                        "--disable-pip",
                        "--format",
                        "json",
                        "--progress-spinner",
                        "off",
                    ],
                    PathBuf::new(),
                ),
                "pip-audit and PyPI's vulnerability data",
            );
            p.notes.push(
                "Audits the versions the file pins (==), without resolving or installing; unpinned lines are not checked"
                    .into(),
            );
            Ok(p)
        }
        PackageRequest::Restore => {
            let Some(python) = environment(project) else {
                return refuse(
                    "packages are never installed into the system interpreter; select an interpreter or create .venv",
                );
            };
            let file = requirements_file(files, &None)?;
            Ok(PackagePlan::restore(
                format!("Install {} with pip", file.path),
                run(
                    python,
                    &["-I", "-m", "pip", "install", "--requirement", file.path],
                    PathBuf::new(),
                ),
                Some(BUILDS.into()),
                "the project's environment with pip, and PyPI",
            ))
        }
        PackageRequest::Search { .. } | PackageRequest::Versions { .. } => unreachable!(),
    }
}

pub(crate) fn read(
    request: &PackageRequest,
    output: &PackageOutput<'_>,
) -> Result<PackageAnswer, ProviderError> {
    let tool = Tool::of(output.files);
    match request {
        PackageRequest::Versions { .. } => pip_versions(output.text).map(PackageAnswer::Versions),
        PackageRequest::Outdated => match tool {
            Some(Tool::Uv) => Ok(PackageAnswer::Outdated(uv_outdated(output.text))),
            Some(Tool::Poetry) => {
                listed_outdated(output.text, "version").map(PackageAnswer::Outdated)
            }
            _ => listed_outdated(output.text, "version").map(PackageAnswer::Outdated),
        },
        PackageRequest::Audit => match tool {
            Some(Tool::Uv) => uv_audit(output.text),
            _ => pip_audit(output.text),
        }
        .map(PackageAnswer::Audit),
        _ => Ok(PackageAnswer::Done),
    }
}

/// `pip index versions`: `Available versions: 2.1, 2.0, ...`, newest
/// first; returned oldest first.
fn pip_versions(text: &str) -> Result<Vec<String>, ProviderError> {
    let line = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("Available versions:"))
        .ok_or_else(|| ProviderError::Failed("pip index printed no versions".into()))?;
    let mut v: Vec<String> = line
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    v.reverse();
    Ok(v)
}

/// `uv tree --outdated`: `├── requests v2.19.0 (latest: v2.32.5)` lines,
/// once per package.
fn uv_outdated(text: &str) -> Vec<OutdatedPackage> {
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|line| {
            let (head, rest) = line.split_once("(latest: ")?;
            let latest = rest.split(')').next()?.trim().trim_start_matches('v');
            let mut words = head
                .trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
                .split_whitespace();
            let name = words.next()?;
            let current = words.next()?.trim_start_matches('v');
            seen.insert(normalise(name)).then(|| OutdatedPackage {
                name: name.to_owned(),
                current: Some(current.to_owned()),
                wanted: None,
                latest: Some(latest.to_owned()),
                dependent: None,
            })
        })
        .collect()
}

/// `pip list --outdated --format json` and `poetry show --outdated
/// --format json`: `[{name, version, latest_version}]`.
fn listed_outdated(text: &str, current: &str) -> Result<Vec<OutdatedPackage>, ProviderError> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("the outdated list is not JSON ({e})")))?;
    let field = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    Ok(json
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some(OutdatedPackage {
                name: field(p, "name")?,
                current: field(p, current),
                wanted: None,
                latest: field(p, "latest_version"),
                dependent: None,
            })
        })
        .collect())
}

/// The first sentence of a description, bounded, for a title.
fn title_of(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or("");
    let end = first.find(". ").map_or(first.len(), |i| i + 1);
    first[..end].chars().take(200).collect()
}

/// `uv audit --output-format json` (schema "preview"): `vulnerabilities`
/// of `{dependency {name, version}, id, summary, link, fix_versions}`.
fn uv_audit(text: &str) -> Result<AuditReport, ProviderError> {
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("uv audit printed no report ({e})")))?;
    let list = json
        .get("vulnerabilities")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Failed("uv audit printed no vulnerability list".into()))?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let mut seen = HashSet::new();
    let findings = list
        .iter()
        .filter_map(|v| {
            let dep = v.get("dependency")?;
            let package = s(dep, "name")?;
            let id = s(v, "display_id").or_else(|| s(v, "id"))?;
            seen.insert((package.clone(), id.clone())).then_some(())?;
            Some(Advisory {
                version: s(dep, "version"),
                severity: Severity::Unknown,
                title: s(v, "summary")
                    .unwrap_or_else(|| title_of(&s(v, "description").unwrap_or_default())),
                affected: None,
                fixed: fixes(v),
                url: s(v, "link"),
                package,
                id,
            })
        })
        .collect();
    Ok(AuditReport::new(
        "uv audit (OSV vulnerability database)",
        findings,
    ))
}

fn fixes(v: &Value) -> Option<String> {
    let f: Vec<&str> = v
        .get("fix_versions")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    (!f.is_empty()).then(|| f.join(", "))
}

/// `pip-audit --format json`: `dependencies` of `{name, version, vulns
/// [{id, fix_versions, aliases, description}]}`; a dependency pip-audit
/// skipped carries `skip_reason`.
fn pip_audit(text: &str) -> Result<AuditReport, ProviderError> {
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("pip-audit printed no report ({e})")))?;
    let deps = json
        .get("dependencies")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Failed("pip-audit printed no dependency list".into()))?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let mut seen = HashSet::new();
    let mut findings = Vec::new();
    let mut unchecked = Vec::new();
    for dep in deps {
        let Some(package) = s(dep, "name") else {
            continue;
        };
        if let Some(reason) = s(dep, "skip_reason") {
            unchecked.push(Unchecked { package, reason });
            continue;
        }
        for v in dep
            .get("vulns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = s(v, "id") else { continue };
            if !seen.insert((package.clone(), id.clone())) {
                continue;
            }
            let ghsa = v.get("aliases").and_then(Value::as_array).and_then(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .find(|x| x.starts_with("GHSA-"))
            });
            findings.push(Advisory {
                package: package.clone(),
                version: s(dep, "version"),
                severity: Severity::Unknown,
                title: title_of(&s(v, "description").unwrap_or_default()),
                affected: None,
                fixed: fixes(v),
                url: ghsa.map(|g| format!("https://github.com/advisories/{g}")),
                id,
            });
        }
    }
    Ok(AuditReport {
        source: "pip-audit (PyPI vulnerability data)".into(),
        findings,
        unchecked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::dependencies::FileRole;

    fn file(path: &'static str, text: &'static str) -> DependencySource<'static> {
        DependencySource {
            path,
            role: FileRole::Manifest,
            text,
        }
    }

    fn project() -> ProjectDescriptor {
        ProjectDescriptor {
            id: "p".into(),
            provider: ide_language_api::prelude::ProviderId::parse("sorite.python/dependencies")
                .unwrap(),
            root: PathBuf::from("/nowhere"),
            language: ide_language_api::prelude::LanguageId::new("python"),
            model: Default::default(),
            toolchain: None,
            targets: Vec::new(),
        }
    }

    #[test]
    fn the_tool_follows_the_lockfile_then_the_tables() {
        assert_eq!(
            Tool::of(&[file("uv.lock", ""), file("pyproject.toml", "[tool.poetry]")]),
            Some(Tool::Uv)
        );
        assert_eq!(
            Tool::of(&[file("pyproject.toml", "[tool.poetry]\n")]),
            Some(Tool::Poetry)
        );
        assert_eq!(
            Tool::of(&[file("pyproject.toml", "[project]\n")]),
            Some(Tool::Uv)
        );
        assert_eq!(
            Tool::of(&[file("requirements.txt", "")]),
            Some(Tool::Requirements)
        );
        assert_eq!(Tool::of(&[]), None);
    }

    #[test]
    fn requirements_and_names_cannot_pass_for_options() {
        assert_eq!(
            requirement("Requests", &Some("2.19".into())).unwrap(),
            "Requests==2.19"
        );
        assert_eq!(
            requirement("a", &Some(">=1, <2".into())).unwrap(),
            "a>=1,<2"
        );
        for bad in ["-r", "--index-url", "a b", "x;", "git+https://h/x", ""] {
            assert!(dist_name(bad).is_err(), "{bad}");
        }
        assert!(requirement("a", &Some("@ file:///x".into())).is_err());
        assert!(member_dir(&Some("../pyproject.toml".into())).is_err());
    }

    #[test]
    fn requirements_files_are_edited_as_text() {
        let files = [file(
            "requirements.txt",
            "# pinned\r\nrequests==2.19.0 ; python_version >= \"3.8\"\r\n-r base.txt\r\nidna==2.7\r\n",
        )];
        let up = plan(
            &project(),
            &PackageRequest::Update {
                name: "REQUESTS".into(),
                version: Some("2.32.0".into()),
            },
            &files,
        )
        .unwrap();
        assert!(!up.network);
        assert!(up.steps.is_empty());
        assert_eq!(
            up.edits[0].text,
            "# pinned\r\nrequests==2.32.0 ; python_version >= \"3.8\"\r\n-r base.txt\r\nidna==2.7\r\n"
        );
        let rm = plan(
            &project(),
            &PackageRequest::Remove {
                name: "idna".into(),
                member: None,
            },
            &files,
        )
        .unwrap();
        assert_eq!(
            rm.edits[0].text,
            "# pinned\r\nrequests==2.19.0 ; python_version >= \"3.8\"\r\n-r base.txt\r\n"
        );
        let add = plan(
            &project(),
            &PackageRequest::Add {
                name: "six".into(),
                version: None,
                kind: DependencyKind::Normal,
                member: None,
            },
            &files,
        )
        .unwrap();
        assert!(add.edits[0].text.ends_with("idna==2.7\r\nsix\r\n"));
        // Already listed, no version to move to, no environment.
        let again = PackageRequest::Add {
            name: "idna".into(),
            version: None,
            kind: DependencyKind::Normal,
            member: None,
        };
        assert!(plan(&project(), &again, &files).is_err());
        assert!(
            plan(
                &project(),
                &PackageRequest::Update {
                    name: "idna".into(),
                    version: None
                },
                &files
            )
            .is_err()
        );
        assert!(plan(&project(), &PackageRequest::Restore, &files).is_err());
        assert!(
            plan(
                &project(),
                &PackageRequest::Search { query: "x".into() },
                &files
            )
            .is_err()
        );
    }

    #[test]
    fn uv_plans_never_install() {
        let files = [file("pyproject.toml", "[project]\nname = \"p\"\n")];
        let p = plan(
            &project(),
            &PackageRequest::Add {
                name: "six".into(),
                version: Some("1.16".into()),
                kind: DependencyKind::Dev,
                member: None,
            },
            &files,
        )
        .unwrap();
        assert_eq!(p.steps[0].args, ["add", "six==1.16", "--dev", "--no-sync"]);
        assert!(p.hooks.is_some());
    }

    // Samples written by hand in each tool's output shape.

    #[test]
    fn outputs_read_into_answers() {
        assert_eq!(
            pip_versions("x (2.1)\nAvailable versions: 2.1, 2.0, 1.0\n").unwrap(),
            ["1.0", "2.0", "2.1"]
        );
        let tree = "p v0.1.0\n├── requests v2.19.0 (latest: v2.32.5)\n│   └── idna v2.7 (latest: v3.10)\n└── other v1.0 (latest: v2.0)\n    └── idna v2.7 (latest: v3.10)\n";
        let o = uv_outdated(tree);
        assert_eq!(o.len(), 3);
        assert_eq!(
            (
                o[1].name.as_str(),
                o[1].current.as_deref(),
                o[1].latest.as_deref()
            ),
            ("idna", Some("2.7"), Some("3.10"))
        );
        let poetry = r#"[{"name":"idna","installed_status":"not-installed","version":"2.7","latest_version":"3.10","description":"d"}]"#;
        assert_eq!(
            listed_outdated(poetry, "version").unwrap()[0]
                .latest
                .as_deref(),
            Some("3.10")
        );

        let uv = r#"{"schema":{"version":"preview"},"vulnerabilities":[{"dependency":{"name":"idna","version":"2.7"},"id":"GHSA-x","display_id":"GHSA-x","summary":"S","link":"https://l","fix_versions":["3.7"]}]}"#;
        let r = uv_audit(uv).unwrap();
        assert_eq!(r.findings[0].fixed.as_deref(), Some("3.7"));
        assert!(
            uv_audit(r#"{"vulnerabilities":[]}"#)
                .unwrap()
                .findings
                .is_empty()
        );
        assert!(uv_audit("error: failed to fetch").is_err());

        let pa = r#"{"dependencies":[{"name":"requests","version":"2.19.0","vulns":[{"id":"PYSEC-1","fix_versions":["2.20.0"],"aliases":["GHSA-a"],"description":"Leaks. More."},{"id":"PYSEC-1","fix_versions":["2.20.0"],"aliases":[],"description":"again"}]},{"name":"x","skip_reason":"not on PyPI"}],"fixes":[]}"#;
        let r = pip_audit(pa).unwrap();
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].title, "Leaks.");
        assert_eq!(
            r.findings[0].url.as_deref(),
            Some("https://github.com/advisories/GHSA-a")
        );
    }
}
