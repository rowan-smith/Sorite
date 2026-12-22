//! Unused, undeclared and misplaced dependencies of a Python project with
//! deptry (P4-017).
//!
//! deptry (MIT, maintained by its authors on GitHub, fpgmaas/deptry)
//! reads the project's declared dependencies (PEP 621, Poetry, uv,
//! requirements files) and the imports in its sources, and maps imports to
//! distributions through the metadata of the environment it runs in. It
//! imports none of the project's modules. With an interpreter selected it
//! runs as `python -m deptry` in that interpreter, so the mapping uses the
//! project's own environment. Every finding is heuristic.

use std::path::{Component, Path, PathBuf};

use ide_language_api::packages::{
    DependencyFinding, DependencyIssue, PackagePlan, Unavailable, UnusedReport,
};
use ide_language_api::prelude::{Invocation, ProjectDescriptor, ProviderError};
use serde_json::Value;

const REPORT: &str = "deptry.json";

const LIMITS: &[&str] = &[
    "deptry maps imports to distributions with the metadata of the environment it runs in; a package not installed there can be reported unused or undeclared.",
    "Imports made at run time (importlib, plugins, entry points) and dependencies used only by tools or configuration are not seen.",
];

pub(crate) fn plan(project: &ProjectDescriptor, folder: &Path) -> PackagePlan {
    let out = folder.join(REPORT).display().to_string();
    let tail = [".".to_owned(), "--json-output".to_owned(), out];
    let (program, args): (PathBuf, Vec<String>) = match &project.toolchain {
        Some(python) => (
            python.clone(),
            ["-m", "deptry"]
                .iter()
                .map(|s| (*s).to_owned())
                .chain(tail)
                .collect(),
        ),
        None => (PathBuf::from("deptry"), tail.to_vec()),
    };
    let mut p = PackagePlan::query(
        "Find unused dependencies with deptry",
        Invocation {
            program,
            args,
            cwd: PathBuf::new(),
            env: [("NO_COLOR".to_owned(), "1".to_owned())].into(),
        },
        "deptry (pip install deptry), in the selected interpreter when one is selected",
    );
    p.network = false;
    p.output_file = Some(REPORT.into());
    p.unavailable.push(Unavailable {
        marker: "No module named deptry".into(),
        reason: "deptry is not installed in the selected interpreter: install it there with pip install deptry".into(),
    });
    p.notes
        .push("deptry reads the sources and the environment's package metadata; it imports none of the project's modules".into());
    p
}

/// deptry's JSON report: a list of `{error: {code, message}, module,
/// location: {file, line, column}}`.
pub(crate) fn read(text: &str) -> Result<UnusedReport, ProviderError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| ProviderError::Failed(format!("deptry wrote no readable report: {e}")))?;
    let items = value
        .as_array()
        .ok_or_else(|| ProviderError::Failed("deptry's report is not a list".into()))?;
    let mut findings = Vec::new();
    for item in items {
        let code = item["error"]["code"].as_str().unwrap_or_default();
        let issue = match code {
            "DEP002" => DependencyIssue::Unused,
            // Missing, or arriving only through another package.
            "DEP001" | "DEP003" => DependencyIssue::Undeclared,
            "DEP004" => DependencyIssue::Misplaced,
            // DEP005 (a standard library module declared) and newer codes.
            _ => continue,
        };
        let Some(name) = item["module"].as_str().filter(|n| plain(n)) else {
            continue;
        };
        let file = item["location"]["file"].as_str().and_then(relative);
        let line = item["location"]["line"]
            .as_u64()
            .and_then(|l| u32::try_from(l.saturating_sub(1)).ok());
        let member = file
            .as_ref()
            .filter(|f| issue == DependencyIssue::Unused && f.contains('/'));
        findings.push(DependencyFinding {
            name: name.to_owned(),
            issue,
            member: member.cloned(),
            file,
            line,
            message: format!(
                "{code}: {}",
                item["error"]["message"].as_str().unwrap_or_default()
            ),
        });
    }
    Ok(UnusedReport {
        tool: "deptry (matches imports with declared dependencies; imports nothing)".into(),
        findings,
        limits: LIMITS.iter().map(|s| (*s).to_owned()).collect(),
    })
}

fn relative(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("./").unwrap_or(&path).to_owned();
    Path::new(&path)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then_some(path)
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"error": {"code": "DEP002", "message": "'six' defined as a dependency but not used in the codebase"},
       "module": "six", "location": {"file": "pyproject.toml", "line": null, "column": null}},
      {"error": {"code": "DEP003", "message": "'yaml' imported but it is a transitive dependency"},
       "module": "yaml", "location": {"file": "src/app/__init__.py", "line": 2, "column": 8}},
      {"error": {"code": "DEP002", "message": "'x' defined as a dependency but not used in the codebase"},
       "module": "x", "location": {"file": "../elsewhere/pyproject.toml", "line": null, "column": null}}
    ]"#;

    #[test]
    fn deptry_codes_become_dependency_findings() {
        let r = read(SAMPLE).unwrap();
        assert_eq!(r.findings.len(), 3);
        assert_eq!(r.findings[0].name, "six");
        assert_eq!(r.findings[0].issue, DependencyIssue::Unused);
        assert_eq!(r.findings[0].member, None);
        assert_eq!(r.findings[1].issue, DependencyIssue::Undeclared);
        assert_eq!(r.findings[1].line, Some(1));
        assert_eq!(r.findings[2].file, None, "outside the project");
        assert!(read("not json").is_err());
    }

    #[test]
    fn the_selected_interpreter_runs_deptry() {
        let mut project = ProjectDescriptor {
            id: "p".into(),
            provider: ide_language_api::prelude::ProviderId::parse("sorite.python/dependencies")
                .unwrap(),
            root: PathBuf::from("/p"),
            language: ide_language_api::prelude::LanguageId::new("python"),
            model: Default::default(),
            toolchain: None,
            targets: Vec::new(),
        };
        let p = plan(&project, Path::new("/tmp/f"));
        assert_eq!(p.steps[0].program, PathBuf::from("deptry"));
        project.toolchain = Some(PathBuf::from("/p/.venv/bin/python"));
        let p = plan(&project, Path::new("/tmp/f"));
        assert_eq!(p.steps[0].program, PathBuf::from("/p/.venv/bin/python"));
        assert_eq!(&p.steps[0].args[..2], ["-m", "deptry"]);
        assert!(!p.network);
        assert_eq!(p.check(), Ok(()));
    }
}
