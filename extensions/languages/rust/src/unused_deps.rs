//! Unused dependencies of a Cargo project with cargo-machete (P4-017).
//!
//! cargo-machete (MIT OR Apache-2.0, maintained by Benjamin Bouvier)
//! searches each crate's sources for the names of its declared
//! dependencies. It reads files only: it does not build, run build
//! scripts or reach the network (without `--with-metadata`, which this
//! plan never passes). It is fast and imprecise by its own description,
//! so every finding is heuristic. cargo-udeps was considered and not
//! adopted: it needs a nightly toolchain and builds the project.

use std::path::{Component, Path, PathBuf};

use ide_language_api::packages::{DependencyFinding, DependencyIssue, PackagePlan, UnusedReport};
use ide_language_api::prelude::{Invocation, ProviderError};

use crate::providers::cargo_env;

/// What cargo-machete cannot know, shown with every report.
const LIMITS: &[&str] = &[
    "cargo-machete matches dependency names in the source text; a crate used only through a macro, a renamed import, a build script or a feature can be reported unused, and a name that only appears in a comment hides an unused one.",
    "Dependencies listed under [package.metadata.cargo-machete] ignored are not reported.",
];

pub(crate) fn plan() -> PackagePlan {
    let mut p = PackagePlan::query(
        "Find unused dependencies with cargo-machete",
        // The binary itself, not `cargo machete`: cargo-machete 0.9 decides
        // whether it runs as a Cargo subcommand from `CARGO` without
        // `CARGO_PKG_NAME`, so `cargo machete` started from a process Cargo
        // launched (Sorite under `cargo run`, the tests) takes `machete`
        // for a path. Run directly it reads the project folder either way.
        Invocation {
            program: PathBuf::from("cargo-machete"),
            args: Vec::new(),
            cwd: PathBuf::new(),
            env: cargo_env(),
        },
        "cargo-machete (cargo install cargo-machete)",
    );
    p.network = false;
    p.notes
        .push("cargo-machete reads the sources only: nothing is built or run".into());
    p
}

/// cargo-machete's report:
///
/// ```text
/// cargo-machete found the following unused dependencies in this directory:
/// fx -- ./Cargo.toml:
///     itoa
/// ```
///
/// It exits 1 when it finds something, 0 when it finds nothing, and 2 on
/// an error.
pub(crate) fn read(text: &str, success: bool) -> Result<UnusedReport, ProviderError> {
    let mut findings = Vec::new();
    let mut manifest: Option<String> = None;
    let mut found_header = false;
    for line in text.lines() {
        if line.starts_with("cargo-machete found the following unused dependencies") {
            found_header = true;
            continue;
        }
        if let Some((_, path)) = line.split_once(" -- ")
            && let Some(path) = path.trim_end().strip_suffix(':')
        {
            manifest = relative(path);
            continue;
        }
        let indented = line.starts_with('\t') || line.starts_with("    ");
        let name = line.trim();
        if !indented || name.is_empty() {
            if !line.starts_with(' ') && !line.starts_with('\t') {
                // A paragraph after the list ends the crate's section.
                if !line.trim().is_empty() && !line.contains(" -- ") {
                    manifest = None;
                }
            }
            continue;
        }
        let Some(file) = manifest.clone() else {
            continue;
        };
        if !plain(name) {
            continue;
        }
        findings.push(DependencyFinding {
            name: name.to_owned(),
            issue: DependencyIssue::Unused,
            member: (file != "Cargo.toml").then(|| file.clone()),
            file: Some(file),
            line: None,
            message: format!(
                "{name} is declared, but its name does not appear in the crate's sources"
            ),
        });
    }
    if !success && !found_header {
        return Err(ProviderError::Failed(
            "cargo-machete failed before it reported anything".into(),
        ));
    }
    Ok(UnusedReport {
        tool: "cargo-machete (matches dependency names in the sources; does not build)".into(),
        findings,
        limits: LIMITS.iter().map(|s| (*s).to_owned()).collect(),
    })
}

/// `./member/Cargo.toml` as `member/Cargo.toml`, when it stays inside.
fn relative(path: &str) -> Option<String> {
    // Windows: `.\Cargo.toml`.
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("./").unwrap_or(&path);
    let p = Path::new(path);
    (p.components().all(|c| matches!(c, Component::Normal(_)))
        && p.file_name().is_some_and(|n| n == "Cargo.toml"))
    .then(|| path.to_owned())
}

fn plain(name: &str) -> bool {
    name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "Analyzing dependencies of crates in this directory...
cargo-machete found the following unused dependencies in this directory:
fx -- ./Cargo.toml:
\titoa
member -- ./crates/member/Cargo.toml:
\tmemchr
\tserde

If you believe cargo-machete has detected an unused dependency incorrectly,
you can add the dependency to the list of dependencies to ignore in the
`[package.metadata.cargo-machete]` section of the appropriate Cargo.toml.
For example:

[package.metadata.cargo-machete]
ignored = [\"prost\"]

Done!
";

    #[test]
    fn machete_reports_name_the_manifest_of_each_crate() {
        let r = read(REPORT, false).unwrap();
        let got: Vec<(&str, Option<&str>)> = r
            .findings
            .iter()
            .map(|f| (f.name.as_str(), f.member.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("itoa", None),
                ("memchr", Some("crates/member/Cargo.toml")),
                ("serde", Some("crates/member/Cargo.toml")),
            ]
        );
        assert!(
            r.findings
                .iter()
                .all(|f| f.issue == DependencyIssue::Unused)
        );
        assert!(!r.limits.is_empty());
        // Windows writes the paths its way.
        let windows = REPORT.replace("./Cargo.toml", ".\\Cargo.toml").replace(
            "./crates/member/Cargo.toml",
            ".\\crates\\member\\Cargo.toml",
        );
        assert_ne!(windows, REPORT);
        assert_eq!(read(&windows, false).unwrap(), r);
    }

    #[test]
    fn a_clean_run_reports_nothing_and_a_broken_one_fails() {
        let clean = "Analyzing dependencies of crates in this directory...\ncargo-machete didn't find any unused dependencies in this directory. Good job!\nDone!\n";
        assert_eq!(read(clean, true).unwrap().findings, []);
        assert!(read("error: could not read Cargo.toml", false).is_err());
    }

    #[test]
    fn plans_read_files_only() {
        let p = plan();
        assert!(!p.network);
        assert_eq!(p.hooks, None);
        assert_eq!(p.steps[0].program, PathBuf::from("cargo-machete"));
        assert!(p.steps[0].args.is_empty());
        assert_eq!(p.check(), Ok(()));
    }

    #[test]
    fn paths_outside_the_project_are_dropped() {
        assert_eq!(relative("./../x/Cargo.toml"), None);
        assert_eq!(relative("/etc/Cargo.toml"), None);
        assert_eq!(relative("./a/Cargo.toml").as_deref(), Some("a/Cargo.toml"));
    }
}
