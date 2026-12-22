//! Unused and unlisted dependencies of a JavaScript or TypeScript project
//! with knip (P4-017).
//!
//! knip (ISC, actively maintained, webpro-nl/knip) follows the project's
//! entry files and imports and compares the packages they use with
//! `package.json`. It loads the project's tool configuration through its
//! plugins (for example `vite.config.ts`, `jest.config.js`), which runs
//! that code, so the plan says so and needs consent to run project code.
//! depcheck was considered and not adopted: it is no longer maintained.
//! Every finding is heuristic.

use std::path::{Component, Path, PathBuf};

use ide_language_api::packages::{
    DependencyFinding, DependencyIssue, PackagePlan, Unavailable, UnusedReport,
};
use ide_language_api::prelude::{Invocation, ProviderError};
use serde_json::Value;

const LIMITS: &[&str] = &[
    "knip finds use through entry files, imports and its plugins for known tools; a package used only by an unknown tool, a script or code loaded at run time can be reported unused.",
    "Packages listed in knip's ignoreDependencies setting are not reported.",
];

/// knip from the project's own `node_modules/.bin`, else from the PATH.
pub(crate) fn plan(root: &Path) -> PackagePlan {
    let local =
        root.join("node_modules/.bin")
            .join(if cfg!(windows) { "knip.cmd" } else { "knip" });
    let program = if local.is_file() {
        local
    } else {
        PathBuf::from("knip")
    };
    let mut p = PackagePlan::query(
        "Find unused dependencies with knip",
        Invocation {
            program,
            args: [
                "--reporter",
                "json",
                "--no-progress",
                "--no-exit-code",
                "--include",
                "dependencies,unlisted",
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
            cwd: PathBuf::new(),
            env: [("NO_COLOR".to_owned(), "1".to_owned())].into(),
        },
        "knip (npm install --save-dev knip, or on the PATH)",
    );
    p.network = false;
    p.hooks = Some(
        "knip loads the project's tool configuration files through its plugins (vite.config.ts, jest.config.js and the like), which runs their code".into(),
    );
    p.unavailable.push(Unavailable {
        marker: "Unable to find package.json".into(),
        reason: "the project has no package.json where knip runs".into(),
    });
    p
}

/// knip's JSON reporter: `{issues: [{file, dependencies: [{name, line,
/// col}], devDependencies, optionalPeerDependencies, unlisted}]}`.
pub(crate) fn read(text: &str) -> Result<UnusedReport, ProviderError> {
    let start = text
        .find('{')
        .ok_or_else(|| ProviderError::Failed("knip printed no report".into()))?;
    let value: Value = serde_json::from_str(text[start..].trim_end())
        .map_err(|e| ProviderError::Failed(format!("knip printed no readable report: {e}")))?;
    let issues = value["issues"]
        .as_array()
        .ok_or_else(|| ProviderError::Failed("knip's report has no issues list".into()))?;
    let mut findings = Vec::new();
    for issue in issues {
        let Some(file) = issue["file"].as_str().and_then(relative) else {
            continue;
        };
        for (key, kind, what) in [
            (
                "dependencies",
                DependencyIssue::Unused,
                "is listed in dependencies but not imported",
            ),
            (
                "devDependencies",
                DependencyIssue::Unused,
                "is listed in devDependencies but not used",
            ),
            (
                "optionalPeerDependencies",
                DependencyIssue::Unused,
                "is listed in optional peer dependencies but not used",
            ),
            (
                "unlisted",
                DependencyIssue::Undeclared,
                "is imported but not listed in package.json",
            ),
        ] {
            for item in issue[key].as_array().into_iter().flatten() {
                let Some(name) = item["name"].as_str().filter(|n| plain(n)) else {
                    continue;
                };
                let manifest = file.ends_with("package.json");
                findings.push(DependencyFinding {
                    name: name.to_owned(),
                    issue: kind,
                    member: (manifest && file != "package.json").then(|| file.clone()),
                    file: Some(file.clone()),
                    line: item["line"]
                        .as_u64()
                        .and_then(|l| u32::try_from(l.saturating_sub(1)).ok()),
                    message: format!("{name} {what}"),
                });
            }
        }
    }
    Ok(UnusedReport {
        tool: "knip (follows entry files and imports; loads tool configuration)".into(),
        findings,
        limits: LIMITS.iter().map(|s| (*s).to_owned()).collect(),
    })
}

fn relative(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    Path::new(&path)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then_some(path)
}

/// A package name (`left-pad`, `@scope/name`).
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 214
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knip_issues_become_dependency_findings() {
        let text = r#"{"issues":[{"file":"package.json","dependencies":[{"name":"left-pad","line":6,"col":6,"pos":92}],"devDependencies":[],"optionalPeerDependencies":[],"unlisted":[]},{"file":"packages/a/package.json","dependencies":[],"devDependencies":[{"name":"@types/x","line":9,"col":6}],"optionalPeerDependencies":[],"unlisted":[]},{"file":"src/index.js","dependencies":[],"devDependencies":[],"optionalPeerDependencies":[],"unlisted":[{"name":"chalk","line":1,"col":45,"pos":44}]}],"suppressed":[]}"#;
        let r = read(text).unwrap();
        let got: Vec<_> = r
            .findings
            .iter()
            .map(|f| (f.name.as_str(), f.issue, f.member.as_deref(), f.line))
            .collect();
        assert_eq!(
            got,
            [
                ("left-pad", DependencyIssue::Unused, None, Some(5)),
                (
                    "@types/x",
                    DependencyIssue::Unused,
                    Some("packages/a/package.json"),
                    Some(8)
                ),
                ("chalk", DependencyIssue::Undeclared, None, Some(0)),
            ]
        );
        assert!(read("Error: something").is_err());
    }

    #[test]
    fn plans_say_that_configuration_code_runs() {
        let p = plan(Path::new("/nowhere"));
        assert_eq!(p.steps[0].program, PathBuf::from("knip"));
        assert!(p.hooks.is_some());
        assert!(!p.network);
        assert_eq!(p.check(), Ok(()));
    }
}
