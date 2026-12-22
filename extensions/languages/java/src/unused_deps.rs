//! Unused and undeclared dependencies of a Maven project with the Maven
//! Dependency Plugin's `dependency:analyze` goal (P4-017).
//!
//! The plugin (Apache-2.0, an Apache Maven project) compiles the project
//! (it runs the lifecycle to `test-compile` first) and compares the
//! classes the bytecode references with the declared dependencies. It runs
//! the build, so its plugins and annotation processors run: the plan says
//! so. Gradle has no built-in equivalent; the dependency-analysis plugin
//! would have to be added to the build, so Gradle is not offered. Every
//! finding is heuristic: constants inlined by the compiler, reflection,
//! service loading and runtime-only use are not seen in the bytecode.

use std::path::Path;

use ide_language_api::packages::{
    DependencyFinding, DependencyIssue, PackagePlan, Unavailable, UnusedReport,
};
use ide_language_api::prelude::{Invocation, ProviderError};

use crate::tasks::{maven_args, program};

const LIMITS: &[&str] = &[
    "dependency:analyze reads the compiled bytecode; compile-time constants the compiler inlined, annotations, reflection, ServiceLoader and runtime-only dependencies are not seen, so such a dependency can be reported unused.",
    "Only the compile and test classpaths of the current build are analysed; profiles that are not active are not.",
];

pub(crate) fn plan(root: &Path, hooks: Option<String>) -> PackagePlan {
    let mut p = PackagePlan::query(
        "Find unused dependencies with dependency:analyze",
        Invocation {
            program: program(root, "mvnw", "mvn"),
            args: maven_args(&["dependency:analyze", "-DfailOnWarning=false"]),
            cwd: root.to_path_buf(),
            env: Default::default(),
        },
        "Maven and the project's repositories (the dependency plugin is fetched once)",
    );
    let build = "dependency:analyze compiles the project first, which runs its build plugins and annotation processors";
    p.hooks = Some(match hooks {
        Some(h) => format!("{build}, and {h}"),
        None => build.to_owned(),
    });
    p.unavailable.push(Unavailable {
        marker: "No plugin found for prefix 'dependency'".into(),
        reason:
            "the Maven Dependency Plugin could not be resolved from the configured repositories"
                .into(),
    });
    p
}

/// Maven's log:
///
/// ```text
/// [WARNING] Used undeclared dependencies found:
/// [WARNING]    org.slf4j:slf4j-api:jar:2.0.9:compile
/// [WARNING] Unused declared dependencies found:
/// [WARNING]    com.google.guava:guava:jar:33.0-jre:compile
/// ```
///
/// In a multi-module build each module's section follows its
/// `--- dependency:...:analyze ... @ module ---` line.
pub(crate) fn read(text: &str, success: bool) -> Result<UnusedReport, ProviderError> {
    let mut findings = Vec::new();
    let mut section: Option<DependencyIssue> = None;
    let mut module: Option<String> = None;
    let mut analysed = false;
    for line in text.lines() {
        let body = line
            .trim_start_matches("[WARNING]")
            .trim_start_matches("[INFO]");
        if line.contains("analyze") && line.contains(" @ ") && line.contains("---") {
            analysed = true;
            module = line
                .split(" @ ")
                .nth(1)
                .map(|m| m.trim_end_matches('-').trim().to_owned());
            section = None;
            continue;
        }
        if body.contains("Used undeclared dependencies found:") {
            section = Some(DependencyIssue::Undeclared);
            continue;
        }
        if body.contains("Unused declared dependencies found:") {
            section = Some(DependencyIssue::Unused);
            continue;
        }
        if body.contains("Non-test scoped test only dependencies found:") {
            section = Some(DependencyIssue::Misplaced);
            continue;
        }
        let Some(issue) = section else {
            continue;
        };
        // Entries are indented; anything else ends the section.
        if !body.starts_with("    ") {
            section = None;
            continue;
        }
        let parts: Vec<&str> = body.trim().split(':').collect();
        if parts.len() < 4 || !parts[..2].iter().all(|p| plain(p)) {
            continue;
        }
        let name = format!("{}:{}", parts[0], parts[1]);
        findings.push(DependencyFinding {
            message: format!(
                "{name} ({}): {}",
                parts.get(4).unwrap_or(&"compile"),
                issue.label()
            ),
            name,
            issue,
            // The module's own pom is found by the removal from all build
            // files; the module name is shown in the message.
            file: None,
            line: None,
            member: None,
        });
        if let (Some(m), Some(f)) = (&module, findings.last_mut()) {
            f.message.push_str(&format!(" in module {m}"));
        }
    }
    if !success && !analysed {
        return Err(ProviderError::Failed(
            "Maven failed before dependency:analyze ran (see the output)".into(),
        ));
    }
    Ok(UnusedReport {
        tool: "Maven dependency:analyze (compares compiled bytecode with declared dependencies)"
            .into(),
        findings,
        limits: LIMITS.iter().map(|s| (*s).to_owned()).collect(),
    })
}

fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "[INFO] --- dependency:3.7.0:analyze (default-cli) @ app ---
[WARNING] Used undeclared dependencies found:
[WARNING]    org.slf4j:slf4j-api:jar:2.0.9:compile
[WARNING] Unused declared dependencies found:
[WARNING]    com.google.guava:guava:jar:33.0-jre:compile
[WARNING]    commons-io:commons-io:jar:2.15.1:compile
[INFO] ------------------------------------------------------------------------
[INFO] BUILD SUCCESS
";

    #[test]
    fn analyze_sections_become_findings() {
        let r = read(LOG, true).unwrap();
        let got: Vec<_> = r
            .findings
            .iter()
            .map(|f| (f.name.as_str(), f.issue))
            .collect();
        assert_eq!(
            got,
            [
                ("org.slf4j:slf4j-api", DependencyIssue::Undeclared),
                ("com.google.guava:guava", DependencyIssue::Unused),
                ("commons-io:commons-io", DependencyIssue::Unused),
            ]
        );
        assert!(r.findings[1].message.contains("module app"));
    }

    #[test]
    fn a_failed_build_is_not_a_clean_report() {
        assert!(read("[ERROR] COMPILATION ERROR", false).is_err());
        let clean = "[INFO] --- dependency:3.7.0:analyze (default-cli) @ app ---\n[INFO] No dependency problems found\n";
        assert_eq!(read(clean, true).unwrap().findings, []);
    }

    #[test]
    fn plans_say_the_build_runs() {
        let p = plan(Path::new("/nowhere"), None);
        assert!(p.hooks.as_deref().unwrap().contains("compiles"));
        assert!(p.steps[0].args.contains(&"dependency:analyze".to_owned()));
        assert_eq!(p.check(), Ok(()));
    }
}
