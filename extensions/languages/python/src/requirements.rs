//! What a Python project needs from the toolchain service, read
//! statically from `.python-version`, `pyproject.toml`, a `.venv` and a
//! conda `environment.yml`. Python is never run.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
use ide_toolchains::requirements::read::{
    Parsed, ProjectReader, first_line, project, version_or_prefix,
};
use ide_toolchains::requirements::{Comparator, Constraint, Op};

/// Files whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File(".python-version"),
    RootMarker::File("pyproject.toml"),
    RootMarker::File("setup.py"),
    RootMarker::File("pyvenv.cfg"),
    RootMarker::File("environment.yml"),
];

/// pyenv's `.python-version` (nearest first).
pub fn read_version_files(reader: &mut ProjectReader) {
    reader.nearest(&[".python-version"], python_version);
}

/// `requires-python`, the project's `.venv` and its conda environment.
pub fn read_manifests(reader: &mut ProjectReader) {
    reader.here("pyproject.toml", pyproject);
    reader.here("setup.py", setup_py);
    reader.here(".venv/pyvenv.cfg", pyvenv);
    reader.here("environment.yml", conda_environment);
}

/// pyenv's `.python-version`: the first version listed. Names that are
/// not versions (`pypy3.10`, a virtualenv name) are unresolved.
fn python_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let first = line.split_whitespace().next().unwrap_or(line);
    let constraint = version_or_prefix(first).unwrap_or_else(|| {
        Constraint::Unresolved(format!("`{first}` is a pyenv name, not a version"))
    });
    Ok(vec![project("python", constraint, file, text, first)])
}

/// `requires-python` of `[project]` (PEP 621).
fn pyproject(file: &Path, text: &str) -> Parsed {
    let doc: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let Some(spec) = doc
        .get("project")
        .and_then(|p| p.get("requires-python"))
        .and_then(|v| v.as_str())
    else {
        return Ok(Vec::new());
    };
    let constraint = pep440(spec).ok_or_else(|| format!("`{spec}` is not a version specifier"))?;
    Ok(vec![project("python", constraint, file, text, spec)])
}

/// `python_requires="…"` in `setup.py`, when it is written as text; the
/// script is never run.
fn setup_py(file: &Path, text: &str) -> Parsed {
    let code = |l: &&str| !l.trim_start().starts_with('#');
    let spec = text.lines().filter(code).find_map(|line| {
        let (_, after) = line.split_once("python_requires")?;
        let value = after.trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        value[1..].split_once(quote).map(|(spec, _)| spec)
    });
    // A specifier this cannot read is no reason to refuse the file.
    let constraint = spec.and_then(|s| Some((s, pep440(s)?)));
    Ok(constraint
        .map(|(spec, c)| project("python", c, file, text, spec))
        .into_iter()
        .collect())
}

/// A `.venv` made by `python -m venv`: the version it was made with.
fn pyvenv(file: &Path, text: &str) -> Parsed {
    let version = text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        matches!(k.trim(), "version" | "version_info").then(|| v.trim().to_owned())
    });
    let Some(version) = version else {
        return Ok(Vec::new());
    };
    let constraint =
        version_or_prefix(&version).ok_or_else(|| format!("`{version}` is not a version"))?;
    Ok(vec![project("python", constraint, file, text, &version)])
}

/// A conda `environment.yml` dependency `python=3.11` (or `python>=3.10`).
fn conda_environment(file: &Path, text: &str) -> Parsed {
    let Some(entry) = text.lines().map(str::trim).find_map(|l| {
        let item = l.strip_prefix('-')?.trim().trim_matches(['"', '\'']);
        let rest = item.strip_prefix("python")?;
        rest.starts_with(['=', '<', '>', '!', '~']).then_some(item)
    }) else {
        return Ok(Vec::new());
    };
    let spec = &entry["python".len()..];
    // conda's `=3.11` is a prefix match; `==3.11.4` exact.
    let constraint = if let Some(v) = spec.strip_prefix("==") {
        version_or_prefix(v)
    } else if let Some(v) = spec.strip_prefix('=') {
        Some(Constraint::Prefix(v.trim_end_matches(".*").into()))
    } else {
        pep440(spec)
    }
    .ok_or_else(|| format!("`{entry}` is not a version"))?;
    Ok(vec![project("python", constraint, file, text, entry)])
}

/// PEP 440 specifiers: `>=3.9,<3.13`, `~=3.10`, `==3.12.*`, `!=3.11.0`.
pub fn pep440(spec: &str) -> Option<Constraint> {
    let mut all = Vec::new();
    for clause in spec.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let (op, version) = ["===", "~=", "==", "!=", ">=", "<=", ">", "<"]
            .iter()
            .find_map(|op| clause.strip_prefix(op).map(|v| (*op, v.trim())))?;
        if version.is_empty() {
            return None;
        }
        match (op, version.strip_suffix(".*")) {
            ("==", Some(prefix)) => all.push(Comparator::new(Op::Prefix, prefix)),
            ("!=", Some(prefix)) => all.push(Comparator::new(Op::NotPrefix, prefix)),
            (_, Some(_)) => return None,
            ("~=", None) => {
                // `~=3.10` is `>=3.10, ==3.*`; `~=3.10.2` is `>=3.10.2, ==3.10.*`.
                let parts: Vec<&str> = version.split('.').collect();
                if parts.len() < 2 {
                    return None;
                }
                all.push(Comparator::new(Op::Ge, version));
                all.push(Comparator::new(
                    Op::Prefix,
                    parts[..parts.len() - 1].join("."),
                ));
            }
            ("==" | "===", None) => all.push(Comparator::new(Op::Eq, version)),
            ("!=", None) => all.push(Comparator::new(Op::Ne, version)),
            (">=", None) => all.push(Comparator::new(Op::Ge, version)),
            ("<=", None) => all.push(Comparator::new(Op::Le, version)),
            (">", None) => all.push(Comparator::new(Op::Gt, version)),
            ("<", None) => all.push(Comparator::new(Op::Lt, version)),
            _ => return None,
        }
    }
    (!all.is_empty()).then(|| Constraint::Range(vec![all]))
}
