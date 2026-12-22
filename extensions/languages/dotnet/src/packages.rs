//! NuGet package operations (Phase 3 029): `dotnet package search`,
//! `dotnet add/remove package --no-restore` (only project files change),
//! `dotnet package update` (.NET 10 SDK; restores in the preview copy),
//! `dotnet list package --outdated` and `--vulnerable` with
//! `--no-restore`, as the .NET 10 SDK restores first otherwise (NuGet's
//! vulnerability data, from the GitHub Advisory Database) and `dotnet
//! restore`. Plans only; the host runs them.

use std::collections::HashSet;
use std::path::PathBuf;

use ide_language_api::dependencies::{DependencyKind, DependencySource, FileRole};
use ide_language_api::packages::{
    Advisory, AuditReport, FoundPackage, OutdatedPackage, PackageAnswer, PackageOutput,
    PackagePlan, PackageRequest, Severity, Unavailable, not_offered,
};
use ide_language_api::prelude::{Invocation, ProviderError};
use serde_json::Value;

use crate::providers::dotnet_env;

const NUGET: &str = "NuGet";
const REQUIRES: &str = "the .NET SDK and nuget.org (or the project's package sources)";
const MSBUILD: &str = "MSBuild targets of the projects and of the packages they reference (build/*.targets), which a restore evaluates";

fn dotnet(args: Vec<String>) -> Invocation {
    Invocation {
        program: PathBuf::from("dotnet"),
        args,
        cwd: PathBuf::new(),
        env: dotnet_env(),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// A NuGet package id, so it cannot pass for an option.
fn package_id(id: &str) -> Result<&str, ProviderError> {
    let ok = !id.is_empty()
        && id.len() <= 100
        && id.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    ok.then_some(id)
        .ok_or_else(|| ProviderError::Invalid(format!("{id:?} is not a NuGet package id")))
}

/// A version or version range (`13.0.3`, `[1.0,2.0)`).
fn version_text(v: &str) -> Result<&str, ProviderError> {
    let ok = !v.is_empty()
        && v.len() <= 64
        && v.chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '[' || c == '(')
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-+[](),*".contains(c));
    ok.then_some(v)
        .ok_or_else(|| ProviderError::Invalid(format!("{v:?} is not a NuGet version")))
}

/// The project files that reference `id`, by path.
fn referencing<'a>(files: &'a [DependencySource<'a>], id: &str) -> Vec<&'a str> {
    let needle = format!("include=\"{}\"", id.to_ascii_lowercase());
    files
        .iter()
        .filter(|f| {
            f.role == FileRole::Manifest && f.path.to_ascii_lowercase().ends_with(".csproj")
        })
        .filter(|f| {
            f.text
                .to_ascii_lowercase()
                .replace(' ', "")
                .contains(&needle)
        })
        .map(|f| f.path)
        .collect()
}

/// The project a change applies to: the member, else the only one.
fn project_file<'a>(
    files: &'a [DependencySource<'a>],
    member: &'a Option<String>,
) -> Result<&'a str, ProviderError> {
    let projects: Vec<&str> = files
        .iter()
        .filter(|f| f.path.to_ascii_lowercase().ends_with(".csproj"))
        .map(|f| f.path)
        .collect();
    match member {
        Some(m) if projects.contains(&m.as_str()) => Ok(m),
        Some(m) => Err(ProviderError::Invalid(format!(
            "{m} is not one of the folder's projects"
        ))),
        None if projects.len() == 1 => Ok(projects[0]),
        None => Err(ProviderError::Invalid(
            "the folder has several projects: name the one to change".into(),
        )),
    }
}

pub(crate) fn plan(
    target: Option<String>,
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let refuse = |why: &str| Err(ProviderError::Invalid(not_offered(NUGET, request, why)));
    let target_args = |mut head: Vec<String>, tail: &[&str]| {
        head.extend(target.clone());
        head.extend(strings(tail));
        head
    };
    let has_lock = files.iter().any(|f| f.role == FileRole::Lockfile);
    Ok(match request {
        PackageRequest::Unused => {
            return refuse(
                "there is no established tool that reports unused NuGet packages without adding a package to the build (ReferenceTrimmer); remove unused usings with the IDE0005 fix instead",
            );
        }
        PackageRequest::Search { query } => {
            let query = query.trim();
            if query.is_empty() || query.starts_with('-') || query.len() > 128 {
                return Err(ProviderError::Invalid(
                    "search for a package id or words".into(),
                ));
            }
            PackagePlan::query(
                format!("Search NuGet for {query}"),
                dotnet(strings(&[
                    "package", "search", query, "--format", "json", "--take", "100",
                ])),
                REQUIRES,
            )
        }
        PackageRequest::Versions { name } => PackagePlan::query(
            format!("Versions of {name}"),
            dotnet(strings(&[
                "package",
                "search",
                package_id(name)?,
                "--exact-match",
                "--format",
                "json",
            ])),
            REQUIRES,
        ),
        PackageRequest::Outdated => {
            let mut p = PackagePlan::query(
                "Outdated packages (dotnet list package --outdated)",
                dotnet(target_args(
                    strings(&["list"]),
                    &["package", "--outdated", "--no-restore", "--format", "json"],
                )),
                "the .NET SDK 10 or newer, a restore of the projects (run a restore first) and nuget.org",
            );
            p.notes
                .push("Reads the last restore; it never restores".into());
            p
        }
        PackageRequest::Audit => {
            let mut p = PackagePlan::query(
                "Audit with dotnet list package --vulnerable (NuGet vulnerability data)",
                dotnet(target_args(
                    strings(&["list"]),
                    &[
                        "package",
                        "--vulnerable",
                        "--include-transitive",
                        "--no-restore",
                        "--format",
                        "json",
                    ],
                )),
                "the .NET SDK 10 or newer, a restore of the projects (run a restore first) and nuget.org's vulnerability data",
            );
            p.notes
                .push("Reads the last restore; it never restores".into());
            // As the .NET 10 SDK says it in the report's problems.
            p.unavailable.push(Unavailable {
                marker: "No assets file was found".into(),
                reason: "the projects have not been restored: run a restore first".into(),
            });
            p
        }
        PackageRequest::Add {
            name,
            version,
            kind,
            member,
        } => {
            if *kind != DependencyKind::Normal {
                return refuse(
                    "PackageReference has no dependency kinds (set PrivateAssets by hand)",
                );
            }
            let Some(version) = version else {
                return refuse(
                    "give a version: without a restore, dotnet add would write a floating \"*\"",
                );
            };
            let project = project_file(files, member)?;
            let mut p = PackagePlan::change(
                format!("Add {name} {version} to {project}"),
                vec![dotnet(strings(&[
                    "add",
                    project,
                    "package",
                    package_id(name)?,
                    "--version",
                    version_text(version)?,
                    "--no-restore",
                ]))],
                "the .NET SDK",
            );
            p.network = false;
            p.notes.push(
                "Only the project file (or Directory.Packages.props) changes; nothing is restored"
                    .into(),
            );
            if has_lock {
                p.notes
                    .push("packages.lock.json updates at the next restore".into());
            }
            p
        }
        PackageRequest::Update { name, version } => {
            let id = package_id(name)?;
            match version {
                Some(v) => {
                    let projects = referencing(files, id);
                    if projects.is_empty() {
                        return Err(ProviderError::Invalid(format!(
                            "no project of the folder references {id}"
                        )));
                    }
                    if projects.len() > ide_language_api::packages::MAX_STEPS {
                        return refuse("more projects reference it than one change may edit");
                    }
                    let v = version_text(v)?;
                    let steps = projects
                        .iter()
                        .map(|p| {
                            dotnet(strings(&[
                                "add",
                                p,
                                "package",
                                id,
                                "--version",
                                v,
                                "--no-restore",
                            ]))
                        })
                        .collect();
                    let mut p =
                        PackagePlan::change(format!("Update {id} to {v}"), steps, "the .NET SDK");
                    p.network = false;
                    p.notes
                        .push("Rewrites the version in each project that references it; nothing is restored".into());
                    p
                }
                None => {
                    let mut args = strings(&["package", "update", id]);
                    if let Some(t) = &target {
                        args.push("--project".into());
                        args.push(t.clone());
                    }
                    let mut p = PackagePlan::change(
                        format!("Update {id} with dotnet package update"),
                        vec![dotnet(args)],
                        ".NET SDK 10 or newer (dotnet package update) and nuget.org",
                    );
                    p.hooks = Some(MSBUILD.into());
                    p.notes.push(
                        "dotnet package update restores to choose the version; the restore runs in the preview copy"
                            .into(),
                    );
                    p
                }
            }
        }
        PackageRequest::Remove { name, member } => {
            let id = package_id(name)?;
            let projects = match member {
                Some(_) => vec![project_file(files, member)?],
                None => referencing(files, id),
            };
            if projects.is_empty() {
                return Err(ProviderError::Invalid(format!(
                    "no project of the folder references {id}"
                )));
            }
            if projects.len() > ide_language_api::packages::MAX_STEPS {
                return refuse("more projects reference it than one change may edit: name one");
            }
            let steps = projects
                .iter()
                .map(|p| dotnet(strings(&["remove", p, "package", id])))
                .collect();
            let mut p = PackagePlan::change(format!("Remove {id}"), steps, "the .NET SDK");
            p.network = false;
            p
        }
        PackageRequest::Restore => {
            let mut args = strings(&["restore"]);
            args.extend(target.clone());
            if has_lock {
                args.push("--locked-mode".into());
            }
            PackagePlan::restore(
                "Restore with dotnet restore",
                dotnet(args),
                Some(MSBUILD.into()),
                REQUIRES,
            )
        }
    })
}

pub(crate) fn read(
    request: &PackageRequest,
    output: &PackageOutput<'_>,
) -> Result<PackageAnswer, ProviderError> {
    match request {
        PackageRequest::Search { .. } => {
            search(output.text, "latestVersion").map(PackageAnswer::Found)
        }
        PackageRequest::Versions { .. } => {
            let mut v: Vec<String> = search(output.text, "version")?
                .into_iter()
                .filter_map(|p| p.version)
                .collect();
            v.dedup();
            Ok(PackageAnswer::Versions(v))
        }
        PackageRequest::Outdated => outdated(output.text).map(PackageAnswer::Outdated),
        PackageRequest::Audit => audit(output.text).map(PackageAnswer::Audit),
        _ => Ok(PackageAnswer::Done),
    }
}

fn json(text: &str) -> Result<Value, ProviderError> {
    // dotnet may print a line or two before the JSON (first-run notes).
    let start = text.find('{').ok_or_else(|| {
        ProviderError::Failed(
            text.lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("dotnet printed no report")
                .trim()
                .to_owned(),
        )
    })?;
    serde_json::from_str(&text[start..])
        .map_err(|e| ProviderError::Failed(format!("dotnet printed no JSON report ({e})")))
}

/// `problems` entries of level error, as one message.
fn problems(json: &Value) -> Option<String> {
    let errors: Vec<&str> = json
        .get("problems")?
        .as_array()?
        .iter()
        .filter(|p| {
            p.get("level")
                .and_then(Value::as_str)
                .is_none_or(|l| l.eq_ignore_ascii_case("error"))
        })
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect();
    (!errors.is_empty()).then(|| errors.join("; "))
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_owned)
}

/// `dotnet package search --format json` (version 2).
fn search(text: &str, version_key: &str) -> Result<Vec<FoundPackage>, ProviderError> {
    let json = json(text)?;
    if let Some(e) = problems(&json) {
        return Err(ProviderError::Failed(e));
    }
    let mut seen = HashSet::new();
    Ok(json
        .get("searchResult")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|source| {
            source
                .get("packages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter_map(|p| {
            let found = FoundPackage {
                name: s(p, "id")?,
                version: s(p, version_key),
                description: s(p, "description"),
            };
            seen.insert((found.name.to_ascii_lowercase(), found.version.clone()))
                .then_some(found)
        })
        .collect())
}

/// The packages of every project and framework in a `dotnet list
/// package` report, with the project's file name.
fn listed(json: &Value) -> Result<Vec<(String, &Value)>, ProviderError> {
    if let Some(e) = problems(json) {
        return Err(ProviderError::Failed(e));
    }
    let projects = json
        .get("projects")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Failed("dotnet list printed no projects".into()))?;
    let mut out = Vec::new();
    for project in projects {
        let name = s(project, "path")
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(&p).to_owned())
            .unwrap_or_default();
        for fw in project
            .get("frameworks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for key in ["topLevelPackages", "transitivePackages"] {
                for p in fw.get(key).and_then(Value::as_array).into_iter().flatten() {
                    out.push((name.clone(), p));
                }
            }
        }
    }
    Ok(out)
}

fn outdated(text: &str) -> Result<Vec<OutdatedPackage>, ProviderError> {
    let json = json(text)?;
    let mut seen = HashSet::new();
    Ok(listed(&json)?
        .into_iter()
        .filter_map(|(project, p)| {
            let name = s(p, "id")?;
            let current = s(p, "resolvedVersion");
            seen.insert((project.clone(), name.to_ascii_lowercase(), current.clone()))
                .then(|| OutdatedPackage {
                    name,
                    current,
                    wanted: None,
                    latest: s(p, "latestVersion"),
                    dependent: Some(project),
                })
        })
        .collect())
}

fn audit(text: &str) -> Result<AuditReport, ProviderError> {
    let json = json(text)?;
    let mut seen = HashSet::new();
    let mut findings = Vec::new();
    for (_, p) in listed(&json)? {
        let Some(package) = s(p, "id") else { continue };
        for v in p
            .get("vulnerabilities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(url) = s(v, "advisoryurl") else {
                continue;
            };
            let id = url.rsplit('/').next().unwrap_or(&url).to_owned();
            let version = s(p, "resolvedVersion");
            if !seen.insert((package.to_ascii_lowercase(), version.clone(), id.clone())) {
                continue;
            }
            findings.push(Advisory {
                package: package.clone(),
                version,
                id,
                severity: v
                    .get("severity")
                    .and_then(Value::as_str)
                    .map_or(Severity::Unknown, Severity::parse),
                title: String::new(),
                affected: None,
                fixed: None,
                url: Some(url),
            });
        }
    }
    Ok(AuditReport::new(
        "dotnet list package --vulnerable (NuGet vulnerability data: GitHub Advisory Database)",
        findings,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csproj(path: &'static str, text: &'static str) -> DependencySource<'static> {
        DependencySource {
            path,
            role: FileRole::Manifest,
            text,
        }
    }

    #[test]
    fn changes_name_a_project_and_a_version() {
        let files = [
            csproj(
                "a/a.csproj",
                r#"<PackageReference Include="Newtonsoft.Json" Version="12.0.1" />"#,
            ),
            csproj("b/b.csproj", "<Project />"),
        ];
        let add = |member: Option<&str>, version: Option<&str>| PackageRequest::Add {
            name: "Humanizer.Core".into(),
            version: version.map(str::to_owned),
            kind: DependencyKind::Normal,
            member: member.map(str::to_owned),
        };
        assert!(
            plan(None, &add(None, Some("2.14.1")), &files).is_err(),
            "which project?"
        );
        assert!(
            plan(None, &add(Some("b/b.csproj"), None), &files).is_err(),
            "floating *"
        );
        let p = plan(None, &add(Some("b/b.csproj"), Some("2.14.1")), &files).unwrap();
        assert_eq!(
            p.steps[0].args,
            [
                "add",
                "b/b.csproj",
                "package",
                "Humanizer.Core",
                "--version",
                "2.14.1",
                "--no-restore"
            ]
        );
        assert!(!p.network);
        let up = plan(
            None,
            &PackageRequest::Update {
                name: "newtonsoft.json".into(),
                version: Some("13.0.3".into()),
            },
            &files,
        )
        .unwrap();
        assert_eq!(up.steps.len(), 1);
        assert_eq!(up.steps[0].args[1], "a/a.csproj");
        let latest = plan(
            Some("app.sln".into()),
            &PackageRequest::Update {
                name: "Newtonsoft.Json".into(),
                version: None,
            },
            &files,
        )
        .unwrap();
        assert!(latest.hooks.is_some(), "dotnet package update restores");
        assert!(package_id("--source").is_err());
        assert!(version_text("-1").is_err());
    }

    // Samples written by hand in the shape of the SDK's JSON reports.

    #[test]
    fn reports_read_into_answers() {
        let search_text = r#"{"version":2,"problems":[],"searchResult":[{"sourceName":"nuget.org","packages":[{"id":"Newtonsoft.Json","version":"12.0.1"},{"id":"Newtonsoft.Json","version":"13.0.3"}]}]}"#;
        let PackageAnswer::Versions(v) = read(
            &PackageRequest::Versions { name: "x".into() },
            &PackageOutput {
                text: search_text,
                success: true,
                files: &[],
            },
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(v, ["12.0.1", "13.0.3"]);

        let list = r#"Welcome!
{"version":1,"projects":[{"path":"/w/a/a.csproj","frameworks":[{"framework":"net10.0",
 "topLevelPackages":[{"id":"Newtonsoft.Json","resolvedVersion":"12.0.1","latestVersion":"13.0.3",
   "vulnerabilities":[{"severity":"High","advisoryurl":"https://github.com/advisories/GHSA-5crp-9r3c-p9vr"}]}],
 "transitivePackages":[]}]}]}"#;
        let o = outdated(list).unwrap();
        assert_eq!(o[0].dependent.as_deref(), Some("a.csproj"));
        assert_eq!(o[0].latest.as_deref(), Some("13.0.3"));
        let a = audit(list).unwrap();
        assert_eq!(a.findings[0].id, "GHSA-5crp-9r3c-p9vr");
        assert_eq!(a.findings[0].severity, Severity::High);
        let clean =
            audit(r#"{"version":1,"projects":[{"path":"a.csproj","frameworks":[]}]}"#).unwrap();
        assert!(clean.findings.is_empty());
        assert!(audit("error: No assets file was found").is_err());
        assert!(
            audit(r#"{"version":1,"problems":[{"level":"error","text":"No assets file"}]}"#)
                .is_err()
        );
    }
}
