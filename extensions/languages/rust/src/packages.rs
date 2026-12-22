//! Cargo package operations (Phase 3 029): `cargo search`, `cargo add`,
//! `cargo remove`, `cargo update`, `cargo fetch`, outdated packages from
//! `cargo update --dry-run --verbose`, and audits from `cargo audit`
//! (RustSec). Plans only; the host runs them.

use std::path::{Path, PathBuf};

use ide_language_api::dependencies::{DependencyKind, DependencySource};
use ide_language_api::packages::{
    Advisory, AuditReport, FoundPackage, OutdatedPackage, PackageAnswer, PackageOutput,
    PackagePlan, PackageRequest, Severity, not_offered,
};
use ide_language_api::prelude::{Invocation, ProviderError};
use serde_json::Value;

use crate::providers::cargo_env;

const CARGO: &str = "Cargo";

fn cargo(args: &[&str]) -> Invocation {
    Invocation {
        program: PathBuf::from("cargo"),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: PathBuf::new(),
        env: cargo_env(),
    }
}

/// `--manifest-path` for a member's manifest, when one is named.
fn manifest_args(member: &Option<String>) -> Vec<String> {
    match member {
        Some(m) => vec!["--manifest-path".into(), m.clone()],
        None => Vec::new(),
    }
}

/// A crate name as Cargo accepts it, so it cannot pass for an option.
fn crate_name(name: &str) -> Result<&str, ProviderError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(name)
        .ok_or_else(|| ProviderError::Invalid(format!("{name:?} is not a crate name")))
}

fn version_text(version: &str) -> Result<&str, ProviderError> {
    let ok = !version.is_empty()
        && !version.starts_with('-')
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+-^~=<>*, ".contains(c));
    ok.then_some(version)
        .ok_or_else(|| ProviderError::Invalid(format!("{version:?} is not a version")))
}

pub(crate) fn plan(
    request: &PackageRequest,
    _files: &[DependencySource<'_>],
    _folder: &Path,
) -> Result<PackagePlan, ProviderError> {
    let requires = "Cargo and crates.io (or the project's registries)";
    Ok(match request {
        PackageRequest::Unused => crate::unused_deps::plan(),
        PackageRequest::Search { query } => {
            let query = query.trim();
            if query.is_empty() || query.starts_with('-') {
                return Err(ProviderError::Invalid("search for a crate name".into()));
            }
            PackagePlan::query(
                format!("Search crates.io for {query}"),
                cargo(&["search", query, "--limit", "100"]),
                requires,
            )
        }
        PackageRequest::Versions { .. } => {
            return Err(ProviderError::Invalid(not_offered(
                CARGO,
                request,
                "Cargo prints only a crate's newest version (cargo search, cargo info); crates.io lists the others",
            )));
        }
        PackageRequest::Outdated => {
            let mut p = PackagePlan::query(
                "Outdated crates (cargo update --dry-run)",
                cargo(&["update", "--dry-run", "--verbose"]),
                requires,
            );
            p.answer_on_stderr = true;
            p.notes.push(
                "Newer versions within each requirement, and newer ones outside it, as Cargo reports them; nothing is updated"
                    .into(),
            );
            p
        }
        PackageRequest::Audit => {
            let mut p = PackagePlan::query(
                "Audit with cargo audit (RustSec advisory database)",
                cargo(&["audit", "--json"]),
                "cargo-audit (`cargo install cargo-audit`) and the RustSec advisory database",
            );
            p.notes
                .push("cargo audit reads Cargo.lock: run it after the lockfile is current".into());
            p
        }
        PackageRequest::Add {
            name,
            version,
            kind,
            member,
        } => {
            let spec = match version {
                Some(v) => format!("{}@{}", crate_name(name)?, version_text(v)?),
                None => crate_name(name)?.to_owned(),
            };
            let mut args = vec!["add".to_owned(), spec];
            match kind {
                DependencyKind::Dev => args.push("--dev".into()),
                DependencyKind::Build => args.push("--build".into()),
                DependencyKind::Optional => args.push("--optional".into()),
                DependencyKind::Normal => {}
                DependencyKind::Peer => {
                    return Err(ProviderError::Invalid(
                        "Cargo has no peer dependencies".into(),
                    ));
                }
            }
            args.extend(manifest_args(member));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let mut p = PackagePlan::change(
                format!("Add {name} with cargo add"),
                vec![cargo(&refs)],
                requires,
            );
            p.notes
                .push("cargo add also updates Cargo.lock; nothing is built".into());
            p
        }
        PackageRequest::Update { name, version } => {
            let mut args = vec![
                "update".to_owned(),
                "--package".into(),
                crate_name(name)?.to_owned(),
            ];
            if let Some(v) = version {
                args.push("--precise".into());
                args.push(version_text(v)?.to_owned());
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let mut p = PackagePlan::change(
                format!("Update {name} with cargo update"),
                vec![cargo(&refs)],
                requires,
            );
            p.notes.push(
                "cargo update changes Cargo.lock only, within the manifest's requirement".into(),
            );
            p
        }
        PackageRequest::Remove { name, member } => {
            let mut args = vec!["remove".to_owned(), crate_name(name)?.to_owned()];
            args.extend(manifest_args(member));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            PackagePlan::change(
                format!("Remove {name} with cargo remove"),
                vec![cargo(&refs)],
                requires,
            )
        }
        PackageRequest::Restore => PackagePlan::restore(
            "Fetch crates with cargo fetch",
            cargo(&["fetch", "--locked"]),
            None,
            "Cargo, an up-to-date Cargo.lock and crates.io",
        ),
    })
}

pub(crate) fn read(
    request: &PackageRequest,
    output: &PackageOutput<'_>,
) -> Result<PackageAnswer, ProviderError> {
    match request {
        PackageRequest::Search { .. } => Ok(PackageAnswer::Found(search(output.text))),
        PackageRequest::Outdated => Ok(PackageAnswer::Outdated(outdated(output.text))),
        PackageRequest::Audit => audit(output.text).map(PackageAnswer::Audit),
        _ => Ok(PackageAnswer::Done),
    }
}

/// `name = "1.0.0"    # description` lines.
fn search(text: &str) -> Vec<FoundPackage> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once(" = \"")?;
            let (version, rest) = rest.split_once('"')?;
            let description = rest
                .split_once('#')
                .map(|(_, d)| d.trim().to_owned())
                .filter(|d| !d.is_empty());
            Some(FoundPackage {
                name: name.trim().to_owned(),
                version: Some(version.to_owned()),
                description,
            })
        })
        .collect()
}

/// `Updating serde v1.0.1 -> v1.0.2` (newest within the requirement) and
/// `Unchanged serde v1.0.2 (available: v2.0.0)` (newest beyond it).
fn outdated(text: &str) -> Vec<OutdatedPackage> {
    let mut out: Vec<OutdatedPackage> = Vec::new();
    let v = |s: &str| s.trim().trim_start_matches('v').to_owned();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Updating ") {
            let Some((name, versions)) = rest.split_once(' ') else {
                continue;
            };
            let Some((from, to)) = versions.split_once(" -> ") else {
                continue;
            };
            out.push(OutdatedPackage {
                name: name.to_owned(),
                current: Some(v(from)),
                wanted: Some(v(to)),
                latest: None,
                dependent: None,
            });
        } else if let Some(rest) = line.strip_prefix("Unchanged ") {
            let Some((name, versions)) = rest.split_once(' ') else {
                continue;
            };
            let Some((current, available)) = versions.split_once(" (available: ") else {
                continue;
            };
            out.push(OutdatedPackage {
                name: name.to_owned(),
                current: Some(v(current)),
                wanted: Some(v(current)),
                latest: Some(v(available.trim_end_matches(')'))),
                dependent: None,
            });
        }
    }
    out
}

/// `cargo audit --json`: `vulnerabilities.list[]` with each advisory, the
/// package and the patched versions.
fn audit(text: &str) -> Result<AuditReport, ProviderError> {
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("cargo audit printed no report ({e})")))?;
    let list = json
        .get("vulnerabilities")
        .and_then(|v| v.get("list"))
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Failed("cargo audit printed no vulnerability list".into()))?;
    let findings = list
        .iter()
        .filter_map(|v| {
            let advisory = v.get("advisory")?;
            let package = v.get("package")?;
            let text = |n: &Value, k: &str| n.get(k).and_then(Value::as_str).map(str::to_owned);
            let patched: Vec<&str> = v
                .get("versions")
                .and_then(|x| x.get("patched"))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            Some(Advisory {
                package: text(package, "name")?,
                version: text(package, "version"),
                id: text(advisory, "id")?,
                severity: advisory
                    .get("cvss")
                    .and_then(Value::as_str)
                    .map_or(Severity::Unknown, cvss_severity),
                title: text(advisory, "title").unwrap_or_default(),
                affected: None,
                fixed: (!patched.is_empty()).then(|| patched.join(", ")),
                url: text(advisory, "url"),
            })
        })
        .collect();
    let database = json
        .get("database")
        .and_then(|d| d.get("advisory-count"))
        .and_then(Value::as_u64)
        .map(|n| format!(", {n} advisories"))
        .unwrap_or_default();
    Ok(AuditReport::new(
        format!("cargo audit (RustSec advisory database{database})"),
        findings,
    ))
}

/// The severity of a CVSS v3 vector's base score (FIRST's CVSS v3.1
/// formula); a vector this cannot read is unknown.
fn cvss_severity(vector: &str) -> Severity {
    cvss3_base(vector).map_or(Severity::Unknown, |score| match score {
        s if s >= 9.0 => Severity::Critical,
        s if s >= 7.0 => Severity::High,
        s if s >= 4.0 => Severity::Moderate,
        _ => Severity::Low,
    })
}

fn cvss3_base(vector: &str) -> Option<f64> {
    let mut parts = vector.split('/');
    if !parts.next()?.starts_with("CVSS:3") {
        return None;
    }
    let metrics: std::collections::HashMap<&str, &str> =
        parts.filter_map(|p| p.split_once(':')).collect();
    let get = |k: &str| metrics.get(k).copied();
    let changed = match get("S")? {
        "U" => false,
        "C" => true,
        _ => return None,
    };
    let av = match get("AV")? {
        "N" => 0.85,
        "A" => 0.62,
        "L" => 0.55,
        "P" => 0.2,
        _ => return None,
    };
    let ac = match get("AC")? {
        "L" => 0.77,
        "H" => 0.44,
        _ => return None,
    };
    let pr = match (get("PR")?, changed) {
        ("N", _) => 0.85,
        ("L", false) => 0.62,
        ("L", true) => 0.68,
        ("H", false) => 0.27,
        ("H", true) => 0.5,
        _ => return None,
    };
    let ui = match get("UI")? {
        "N" => 0.85,
        "R" => 0.62,
        _ => return None,
    };
    let cia = |k: &str| match get(k) {
        Some("H") => Some(0.56),
        Some("L") => Some(0.22),
        Some("N") => Some(0.0),
        _ => None,
    };
    let iss = 1.0 - (1.0 - cia("C")?) * (1.0 - cia("I")?) * (1.0 - cia("A")?);
    let impact = if changed {
        7.52 * (iss - 0.029) - 3.25 * (iss - 0.02_f64).powi(15)
    } else {
        6.42 * iss
    };
    if impact <= 0.0 {
        return Some(0.0);
    }
    let exploitability = 8.22 * av * ac * pr * ui;
    let raw = if changed {
        (1.08 * (impact + exploitability)).min(10.0)
    } else {
        (impact + exploitability).min(10.0)
    };
    // CVSS v3.1 Roundup: the smallest one-decimal number not below `raw`.
    let int = (raw * 100_000.0).round() as i64;
    Some(if int % 10_000 == 0 {
        int as f64 / 100_000.0
    } else {
        ((int / 10_000) as f64 + 1.0) / 10.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_use_cargo_and_refuse_option_like_names() {
        let p = plan(
            &PackageRequest::Add {
                name: "serde".into(),
                version: Some("1.0".into()),
                kind: DependencyKind::Dev,
                member: Some("crates/app/Cargo.toml".into()),
            },
            &[],
            Path::new("/f"),
        )
        .unwrap();
        assert_eq!(
            p.steps[0].args,
            [
                "add",
                "serde@1.0",
                "--dev",
                "--manifest-path",
                "crates/app/Cargo.toml"
            ]
        );
        assert!(p.network && p.hooks.is_none());
        for bad in ["--config", "", "a b"] {
            assert!(
                plan(
                    &PackageRequest::Remove {
                        name: bad.into(),
                        member: None
                    },
                    &[],
                    Path::new("/f")
                )
                .is_err(),
                "{bad}"
            );
        }
        assert!(
            plan(
                &PackageRequest::Versions {
                    name: "serde".into()
                },
                &[],
                Path::new("/f")
            )
            .is_err()
        );
    }

    #[test]
    fn search_and_outdated_read_cargos_lines() {
        let found = search(
            "serde_json = \"1.0.157\"                # A JSON serialization file format\n... and 18193 crates more (use --limit N to see more)\n",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].version.as_deref(), Some("1.0.157"));
        assert_eq!(
            found[0].description.as_deref(),
            Some("A JSON serialization file format")
        );
        let o = outdated(
            "    Updating crates.io index\n    Updating serde v1.0.100 -> v1.0.230\n   Unchanged rand v0.8.5 (available: v0.9.2)\n",
        );
        assert_eq!(o.len(), 2);
        assert_eq!(
            (o[0].current.as_deref(), o[0].wanted.as_deref()),
            (Some("1.0.100"), Some("1.0.230"))
        );
        assert_eq!(o[1].latest.as_deref(), Some("0.9.2"));
    }

    #[test]
    fn an_audit_without_a_report_is_an_error_not_clean() {
        assert!(audit("error: couldn't fetch advisory database").is_err());
        let clean = audit(r#"{"database":{"advisory-count":900},"vulnerabilities":{"found":false,"count":0,"list":[]}}"#).unwrap();
        assert!(clean.findings.is_empty());
        assert!(clean.source.contains("RustSec"));
        // The specification's well-known scores: 9.8 (network, no
        // privileges, full impact) and 6.1 (reflected XSS).
        assert_eq!(
            cvss3_base("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"),
            Some(9.8)
        );
        assert_eq!(
            cvss3_base("CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:C/C:L/I:L/A:N"),
            Some(6.1)
        );
        // Worked by hand: 8.22*0.55*0.44*0.27*0.62 + 6.42*0.22 = 1.745,
        // rounded up to 1.8.
        assert_eq!(
            cvss3_base("CVSS:3.1/AV:L/AC:H/PR:H/UI:R/S:U/C:L/I:N/A:N"),
            Some(1.8)
        );
        assert_eq!(
            cvss_severity("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:N/A:N"),
            Severity::High
        );
        assert_eq!(cvss_severity("CVSS:2.0/AV:N"), Severity::Unknown);
    }
}
