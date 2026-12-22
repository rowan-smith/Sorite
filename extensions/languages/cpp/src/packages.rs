//! Conan and vcpkg package operations (Phase 3 029). Conan searches and
//! lists versions with `conan search`, reports outdated requirements with
//! `conan graph outdated`, and restores with `conan install`; changes are
//! text edits of `conanfile.txt` (a `conanfile.py` is code, edited by
//! hand). vcpkg searches with `vcpkg search`, adds with `vcpkg add port`,
//! removes by a text edit of `vcpkg.json` and restores with `vcpkg
//! install`. Conan audits with `conan audit scan` when the person has set
//! up a token for its audit provider with Conan itself: Sorite never holds,
//! asks for or passes a token, and without one the audit is unavailable.
//! vcpkg has no audit. Plans only; the host runs them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ide_language_api::dependencies::{DependencyKind, DependencySource};
use ide_language_api::packages::{
    Advisory, AuditReport, FileEdit, FoundPackage, OutdatedPackage, PackageAnswer, PackageOutput,
    PackagePlan, PackageRequest, Severity, Unavailable, Unchecked, not_offered,
};
use ide_language_api::prelude::{Invocation, ProviderError};
use serde_json::Value;

const CONAN_TXT: &str = "conanfile.txt";
const CONAN_PY: &str = "conanfile.py";
const CONAN_LOCK: &str = "conan.lock";
const VCPKG: &str = "vcpkg.json";

const RECIPES: &str = "Conan recipes (Python code) of the project's packages, which Conan runs to compute their requirements and binaries";
const PORTS: &str = "vcpkg portfiles (CMake scripts) of the ports it builds";

fn run(program: &str, args: Vec<String>) -> Invocation {
    Invocation {
        program: PathBuf::from(program),
        args,
        cwd: PathBuf::new(),
        env: Default::default(),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// A Conan or vcpkg package name, so it cannot pass for an option or a
/// pattern.
fn package_name(name: &str) -> Result<&str, ProviderError> {
    let ok = !name.is_empty()
        && name.len() <= 101
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-+.".contains(c));
    ok.then_some(name)
        .ok_or_else(|| ProviderError::Invalid(format!("{name:?} is not a package name")))
}

/// A version or Conan range (`1.3.1`, `[>=1.3 <2]`).
fn version_text(v: &str) -> Result<&str, ProviderError> {
    let ok = !v.is_empty()
        && v.len() <= 64
        && !v.starts_with('-')
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+[]<>=~^, |".contains(c));
    ok.then_some(v)
        .ok_or_else(|| ProviderError::Invalid(format!("{v:?} is not a version")))
}

fn source<'a>(files: &'a [DependencySource<'a>], path: &str) -> Option<&'a DependencySource<'a>> {
    files.iter().find(|f| f.path == path)
}

pub(crate) fn plan(
    root: &Path,
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let has = |p: &str| source(files, p).is_some() || root.join(p).is_file();
    if has(CONAN_TXT) || has(CONAN_PY) {
        conan(request, files)
    } else if has(VCPKG) {
        vcpkg(request, files)
    } else {
        Err(ProviderError::Invalid(
            "the project has no conanfile or vcpkg.json".into(),
        ))
    }
}

fn conan(
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let refuse = |why: &str| Err(ProviderError::Invalid(not_offered("Conan", request, why)));
    let requires = "Conan 2 and its remotes";
    let search = |label: String, pattern: String| {
        PackagePlan::query(
            label,
            run(
                "conan",
                vec!["search".into(), pattern, "--format=json".into()],
            ),
            requires,
        )
    };
    Ok(match request {
        PackageRequest::Unused => {
            return refuse(
                "C and C++ have no import statements to match against declared packages, and no established tool reports unused Conan or vcpkg packages; use include-cleaner (clangd) for unused includes",
            );
        }
        PackageRequest::Search { query } => {
            let q = package_name(query.trim())?;
            search(format!("Search Conan remotes for {q}"), format!("{q}*"))
        }
        PackageRequest::Versions { name } => {
            let n = package_name(name)?;
            search(format!("Versions of {n}"), format!("{n}/*"))
        }
        PackageRequest::Outdated => {
            let mut p = PackagePlan::query(
                "Outdated requirements (conan graph outdated)",
                run(
                    "conan",
                    strings(&["graph", "outdated", ".", "--format=json"]),
                ),
                "Conan 2 with a default profile (conan profile detect) and its remotes",
            );
            p.hooks = Some(RECIPES.into());
            p
        }
        PackageRequest::Audit => {
            // `--severity-level 100.0` turns off Conan's "fail on a
            // critical score" threshold, so a finding is a finding, not
            // an error; every advisory is still listed.
            let mut p = PackagePlan::query(
                "Audit with conan audit scan (Conan audit provider)",
                run(
                    "conan",
                    strings(&[
                        "audit",
                        "scan",
                        ".",
                        "--format=json",
                        "--severity-level",
                        "100.0",
                    ]),
                ),
                "Conan 2.14 or newer with a default profile, its remotes and a token for its audit provider, set up with Conan (conan audit provider auth)",
            );
            p.hooks = Some(RECIPES.into());
            p.notes
                .push("The token stays with Conan: Sorite does not read, store or pass it".into());
            p.unavailable = vec![
                Unavailable {
                    marker: "Missing authentication token".into(),
                    reason: "conan audit has no token for its audit provider. Set one up with Conan (conan audit provider auth); Sorite does not hold or ask for tokens".into(),
                },
                Unavailable {
                    marker: "Authentication error (".into(),
                    reason: "conan audit's provider refused its token (invalid, or not yet validated). Fix it with Conan; Sorite does not handle tokens".into(),
                },
            ];
            p
        }
        PackageRequest::Restore => {
            let mut p = PackagePlan::restore(
                "Install packages with conan install",
                run("conan", strings(&["install", "."])),
                Some(RECIPES.into()),
                "Conan 2 with a default profile and its remotes",
            );
            p.notes.push(
                "Binaries missing from the remotes are not built (--build=missing is not passed)"
                    .into(),
            );
            p
        }
        PackageRequest::Add { .. }
        | PackageRequest::Update { .. }
        | PackageRequest::Remove { .. } => {
            let Some(txt) = source(files, CONAN_TXT) else {
                return refuse("a conanfile.py is code: change its requirements by hand");
            };
            let text = conan_edit(txt.text, request)?;
            let mut p = PackagePlan::change(
                format!("{} in conanfile.txt", label(request)),
                Vec::new(),
                "nothing: a text edit of conanfile.txt",
            );
            p.network = false;
            p.edits.push(FileEdit {
                path: CONAN_TXT.into(),
                text,
            });
            p.notes
                .push("A text edit; nothing is resolved or installed".into());
            if source(files, CONAN_LOCK).is_some() {
                p.notes.push(
                    "conan.lock no longer matches: run conan lock create to update it".into(),
                );
            }
            p
        }
    })
}

fn label(request: &PackageRequest) -> String {
    match request {
        PackageRequest::Add { name, .. } => format!("Add {name}"),
        PackageRequest::Update { name, .. } => format!("Update {name}"),
        PackageRequest::Remove { name, .. } => format!("Remove {name}"),
        _ => String::new(),
    }
}

/// The name of a requirement line (`zlib/1.3.1#rev`), when it is one.
fn line_package(line: &str) -> Option<&str> {
    let body = line.split('#').next()?.trim();
    let name = body.split('/').next()?.trim();
    (!name.is_empty() && !body.starts_with('[')).then_some(name)
}

fn conan_edit(text: &str, request: &PackageRequest) -> Result<String, ProviderError> {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // Lines with their section.
    let mut lines: Vec<(Option<String>, String)> = Vec::new();
    let mut section = None;
    for line in text.split_inclusive('\n') {
        let t = line.split('#').next().unwrap_or("").trim();
        if t.starts_with('[') && t.ends_with(']') {
            section = Some(t[1..t.len() - 1].to_owned());
        }
        lines.push((section.clone(), line.to_owned()));
    }
    let is_req = |s: &Option<String>| {
        matches!(
            s.as_deref(),
            Some("requires" | "tool_requires" | "build_requires" | "test_requires")
        )
    };
    let matches = |s: &Option<String>, l: &str, name: &str| {
        is_req(s) && !l.trim().starts_with('[') && line_package(l) == Some(name)
    };
    match request {
        PackageRequest::Add {
            name,
            version,
            kind,
            ..
        } => {
            let name = package_name(name)?;
            let Some(version) = version else {
                return Err(ProviderError::Invalid(
                    "a Conan requirement needs a version or a range".into(),
                ));
            };
            let version = version_text(version)?;
            if lines.iter().any(|(s, l)| matches(s, l, name)) {
                return Err(ProviderError::Invalid(format!(
                    "conanfile.txt already requires {name}"
                )));
            }
            let wanted = match kind {
                DependencyKind::Normal => "requires",
                DependencyKind::Dev => "test_requires",
                DependencyKind::Build => "tool_requires",
                _ => {
                    return Err(ProviderError::Invalid(
                        "Conan has no optional or peer requirements".into(),
                    ));
                }
            };
            let entry = format!("{name}/{version}{nl}");
            // After the section's last non-blank line, else a new section.
            let last = lines
                .iter()
                .enumerate()
                .filter(|(_, (s, l))| s.as_deref() == Some(wanted) && !l.trim().is_empty())
                .map(|(i, _)| i)
                .next_back();
            match last {
                Some(i) => {
                    if !lines[i].1.ends_with('\n') {
                        lines[i].1.push_str(nl);
                    }
                    lines.insert(i + 1, (None, entry));
                }
                None => {
                    if let Some(l) = lines.last_mut()
                        && !l.1.ends_with('\n')
                    {
                        l.1.push_str(nl);
                    }
                    let gap = if lines.is_empty() { "" } else { nl };
                    lines.push((None, format!("{gap}[{wanted}]{nl}{entry}")));
                }
            }
        }
        PackageRequest::Update { name, version } => {
            let name = package_name(name)?;
            let Some(version) = version else {
                return Err(ProviderError::Invalid(
                    "conanfile.txt pins versions directly: give the version to move to".into(),
                ));
            };
            let version = version_text(version)?;
            let mut hit = false;
            for (s, l) in &mut lines {
                if matches(s, l, name) {
                    let ending = if l.ends_with("\r\n") {
                        "\r\n"
                    } else if l.ends_with('\n') {
                        "\n"
                    } else {
                        ""
                    };
                    let lead = &l[..l.len() - l.trim_start().len()];
                    *l = format!("{lead}{name}/{version}{ending}");
                    hit = true;
                }
            }
            if !hit {
                return Err(ProviderError::Invalid(format!(
                    "conanfile.txt does not require {name}"
                )));
            }
        }
        PackageRequest::Remove { name, .. } => {
            let name = package_name(name)?;
            let before = lines.len();
            lines.retain(|(s, l)| !matches(s, l, name));
            if lines.len() == before {
                return Err(ProviderError::Invalid(format!(
                    "conanfile.txt does not require {name}"
                )));
            }
        }
        _ => unreachable!(),
    }
    Ok(lines.into_iter().map(|(_, l)| l).collect())
}

fn vcpkg(
    request: &PackageRequest,
    files: &[DependencySource<'_>],
) -> Result<PackagePlan, ProviderError> {
    let refuse = |why: &str| Err(ProviderError::Invalid(not_offered("vcpkg", request, why)));
    let requires = "vcpkg (VCPKG_ROOT or vcpkg on the PATH) and its registries";
    Ok(match request {
        PackageRequest::Unused => {
            return refuse(
                "C and C++ have no import statements to match against declared packages, and no established tool reports unused Conan or vcpkg packages; use include-cleaner (clangd) for unused includes",
            );
        }
        PackageRequest::Search { query } => {
            let q = package_name(query.trim())?;
            PackagePlan::query(
                format!("Search vcpkg ports for {q}"),
                run("vcpkg", strings(&["search", q])),
                requires,
            )
        }
        PackageRequest::Versions { .. } => {
            return refuse(
                "versions come from the registry's baseline; vcpkg x-history lists a port's history in the vcpkg repository",
            );
        }
        PackageRequest::Outdated => {
            return refuse(
                "vcpkg moves every port together with builtin-baseline (vcpkg x-update-baseline)",
            );
        }
        PackageRequest::Audit => return refuse("vcpkg has no vulnerability audit"),
        PackageRequest::Update { .. } => {
            return refuse(
                "versions follow builtin-baseline; change it or add an override in vcpkg.json",
            );
        }
        PackageRequest::Restore => PackagePlan::restore(
            "Install ports with vcpkg install",
            run("vcpkg", strings(&["install"])),
            Some(PORTS.into()),
            requires,
        ),
        PackageRequest::Add {
            name,
            version,
            kind,
            ..
        } => {
            if *kind != DependencyKind::Normal {
                return refuse(
                    "vcpkg.json dependencies have no kinds (use host: true or features by hand)",
                );
            }
            if version.is_some() {
                return refuse("vcpkg add port takes no version; versions follow builtin-baseline");
            }
            let name = package_name(name)?;
            let mut p = PackagePlan::change(
                format!("Add {name} with vcpkg add port"),
                vec![run("vcpkg", strings(&["add", "port", name]))],
                requires,
            );
            p.notes
                .push("vcpkg rewrites vcpkg.json in its own format; nothing is installed".into());
            p
        }
        PackageRequest::Remove { name, .. } => {
            let name = package_name(name)?;
            let manifest = source(files, VCPKG)
                .ok_or_else(|| ProviderError::Invalid("vcpkg.json was not read".into()))?;
            let text = vcpkg_remove(manifest.text, name)?;
            let mut p = PackagePlan::change(
                format!("Remove {name} from vcpkg.json"),
                Vec::new(),
                "nothing: a text edit of vcpkg.json",
            );
            p.network = false;
            p.edits.push(FileEdit {
                path: VCPKG.into(),
                text,
            });
            p
        }
    })
}

/// The span of each element of the top-level `"dependencies"` array.
fn dependency_elements(text: &str) -> Option<Vec<(usize, usize)>> {
    let bytes = text.as_bytes();
    let key = text.find("\"dependencies\"")?;
    let open = key + text[key..].find('[')?;
    let mut elements = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                start.get_or_insert(i);
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'{' | b'[' => {
                start.get_or_insert(i);
                depth += 1;
            }
            b'}' => depth = depth.checked_sub(1)?,
            b']' if depth == 0 => {
                if let Some(s) = start {
                    elements.push((s, text[..i].trim_end().len()));
                }
                return Some(elements);
            }
            b']' => depth -= 1,
            b',' if depth == 0 => {
                if let Some(s) = start.take() {
                    elements.push((s, text[..i].trim_end().len()));
                }
            }
            c if !c.is_ascii_whitespace() => {
                start.get_or_insert(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn vcpkg_remove(text: &str, name: &str) -> Result<String, ProviderError> {
    let json: Value = serde_json::from_str(text)
        .map_err(|e| ProviderError::Invalid(format!("vcpkg.json could not be read: {e}")))?;
    if !json.get("dependencies").is_some_and(Value::is_array) {
        return Err(ProviderError::Invalid(
            "vcpkg.json lists no dependencies".into(),
        ));
    }
    let elements = dependency_elements(text).ok_or_else(|| {
        ProviderError::Invalid("vcpkg.json's dependencies could not be placed".into())
    })?;
    let named = |s: usize, e: usize| -> bool {
        match serde_json::from_str::<Value>(&text[s..e]) {
            Ok(Value::String(n)) => n == name,
            Ok(Value::Object(o)) => o.get("name").and_then(Value::as_str) == Some(name),
            _ => false,
        }
    };
    let Some(i) = elements.iter().position(|&(s, e)| named(s, e)) else {
        return Err(ProviderError::Invalid(format!(
            "vcpkg.json does not list {name}"
        )));
    };
    let (s, e) = elements[i];
    // Remove the element with the separator before it (or after it, for
    // the first), keeping the layout of the rest.
    let range = if i > 0 {
        elements[i - 1].1..e
    } else if let Some(&(next, _)) = elements.get(1) {
        s..next
    } else {
        s..e
    };
    let mut out = text.to_owned();
    out.replace_range(range, "");
    serde_json::from_str::<Value>(&out)
        .map_err(|e| ProviderError::Failed(format!("the edit would break vcpkg.json: {e}")))?;
    Ok(out)
}

pub(crate) fn read(
    request: &PackageRequest,
    output: &PackageOutput<'_>,
) -> Result<PackageAnswer, ProviderError> {
    let conan = output
        .files
        .iter()
        .any(|f| f.path == CONAN_TXT || f.path == CONAN_PY);
    match request {
        PackageRequest::Search { .. } if conan => {
            conan_search(output.text).map(PackageAnswer::Found)
        }
        PackageRequest::Search { .. } => Ok(PackageAnswer::Found(vcpkg_search(output.text))),
        PackageRequest::Versions { .. } => Ok(PackageAnswer::Versions(
            conan_search(output.text)?
                .into_iter()
                .filter_map(|p| p.version)
                .collect(),
        )),
        PackageRequest::Outdated => conan_outdated(output.text).map(PackageAnswer::Outdated),
        PackageRequest::Audit => conan_audit(output.text).map(PackageAnswer::Audit),
        _ => Ok(PackageAnswer::Done),
    }
}

/// `conan audit scan --format=json`, as Conan 2's audit API documents its
/// result: `data` maps each scanned `name/version` to `vulnerabilities
/// {edges [{node {name, description, severity, cvss {preferredBaseScore},
/// references, vulnerablePackages {edges [{node {fixVersions [{version}]}}]}}}]}`,
/// or to `error {details}` when it was not scanned; `conan_error` is set
/// when the whole request failed; `provider_url` names the provider.
fn conan_audit(text: &str) -> Result<AuditReport, ProviderError> {
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("conan audit printed no JSON ({e})")))?;
    if let Some(e) = json.get("conan_error").and_then(Value::as_str) {
        return Err(ProviderError::Failed(format!("conan audit failed: {e}")));
    }
    let data = json
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| ProviderError::Failed("conan audit printed no scan data".into()))?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let mut report = AuditReport::new(
        match s(&json, "provider_url") {
            Some(url) => format!("conan audit scan (Conan audit provider {url})"),
            None => {
                "conan audit scan (Conan audit provider: JFrog Catalog for Conan Center)".into()
            }
        },
        Vec::new(),
    );
    for (reference, entry) in data {
        let (package, version) = match reference.split_once('/') {
            Some((n, v)) => (n.to_owned(), Some(v.to_owned())),
            None => (reference.clone(), None),
        };
        if let Some(error) = entry.get("error") {
            report.unchecked.push(Unchecked {
                package: reference.clone(),
                reason: s(error, "details").unwrap_or_else(|| "not scanned".into()),
            });
            continue;
        }
        let edges = entry
            .get("vulnerabilities")
            .and_then(|v| v.get("edges"))
            .and_then(Value::as_array);
        for node in edges.into_iter().flatten().filter_map(|e| e.get("node")) {
            let Some(id) = s(node, "name") else { continue };
            let fixed: Vec<String> = node
                .get("vulnerablePackages")
                .and_then(|v| v.get("edges"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|e| e.get("node")?.get("fixVersions")?.as_array())
                .flatten()
                .filter_map(|f| s(f, "version"))
                .collect();
            let url = node
                .get("references")
                .and_then(Value::as_array)
                .and_then(|r| r.first())
                .and_then(Value::as_str)
                .map(str::to_owned);
            let description = s(node, "description").unwrap_or_default();
            report.findings.push(Advisory {
                package: package.clone(),
                version: version.clone(),
                id,
                severity: s(node, "severity").map_or(Severity::Unknown, |t| Severity::parse(&t)),
                title: description
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect(),
                affected: None,
                fixed: (!fixed.is_empty()).then(|| fixed.join(", ")),
                url,
            });
        }
    }
    Ok(report)
}

/// `conan search --format=json`: remote -> `{"name/version": {}}`, or
/// `{"error": ...}` for a remote that failed.
fn conan_search(text: &str) -> Result<Vec<FoundPackage>, ProviderError> {
    let json: Value = serde_json::from_str(text.trim())
        .map_err(|e| ProviderError::Failed(format!("conan search printed no JSON ({e})")))?;
    let remotes = json
        .as_object()
        .ok_or_else(|| ProviderError::Failed("conan search printed no remotes".into()))?;
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for (remote, refs) in remotes {
        let Some(refs) = refs.as_object() else {
            continue;
        };
        if let Some(e) = refs.get("error").and_then(Value::as_str) {
            errors.push(format!("{remote}: {e}"));
            continue;
        }
        for reference in refs.keys() {
            let (name, version) = reference.split_once('/').unwrap_or((reference, ""));
            if seen.insert(reference.clone()) {
                found.push(FoundPackage {
                    name: name.to_owned(),
                    version: (!version.is_empty()).then(|| version.to_owned()),
                    description: None,
                });
            }
        }
    }
    if found.is_empty() && !errors.is_empty() {
        return Err(ProviderError::Failed(errors.join("; ")));
    }
    Ok(found)
}

/// `vcpkg search`: `name  version  description` columns; notes and
/// blank lines skipped.
fn vcpkg_search(text: &str) -> Vec<FoundPackage> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            package_name(name.split('[').next().unwrap_or(name)).ok()?;
            let version = words.next()?;
            if !version.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let description: Vec<&str> = words.collect();
            Some(FoundPackage {
                name: name.to_owned(),
                version: Some(version.to_owned()),
                description: (!description.is_empty()).then(|| description.join(" ")),
            })
        })
        .collect()
}

/// `conan graph outdated --format=json`: name -> `{current_versions,
/// latest_remote {ref}}`.
fn conan_outdated(text: &str) -> Result<Vec<OutdatedPackage>, ProviderError> {
    let json: Value = serde_json::from_str(text.trim()).map_err(|e| {
        ProviderError::Failed(format!("conan graph outdated printed no JSON ({e})"))
    })?;
    let map = json
        .as_object()
        .ok_or_else(|| ProviderError::Failed("conan graph outdated printed no map".into()))?;
    let version = |r: &str| {
        r.split_once('/')
            .map(|(_, v)| v.split('#').next().unwrap_or(v).to_owned())
    };
    Ok(map
        .iter()
        .map(|(name, entry)| OutdatedPackage {
            name: name.clone(),
            current: entry
                .get("current_versions")
                .and_then(Value::as_array)
                .and_then(|a| a.last())
                .and_then(Value::as_str)
                .and_then(version),
            wanted: None,
            latest: entry
                .get("latest_remote")
                .and_then(|l| l.get("ref"))
                .and_then(Value::as_str)
                .and_then(version),
            dependent: None,
        })
        .collect())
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

    fn edit(request: PackageRequest, files: &[DependencySource<'_>]) -> String {
        let p = plan(Path::new("/nowhere"), &request, files).unwrap();
        assert!(!p.network);
        p.edits[0].text.clone()
    }

    const TXT: &str =
        "[requires]\nfmt/10.2.1\nspdlog/1.14.1 # logging\n\n[generators]\nCMakeDeps\n";

    #[test]
    fn conanfile_txt_is_edited_by_section() {
        let files = [file(CONAN_TXT, TXT)];
        let add = |kind| PackageRequest::Add {
            name: "zlib".into(),
            version: Some("1.3.1".into()),
            kind,
            member: None,
        };
        assert_eq!(
            edit(add(DependencyKind::Normal), &files),
            "[requires]\nfmt/10.2.1\nspdlog/1.14.1 # logging\nzlib/1.3.1\n\n[generators]\nCMakeDeps\n"
        );
        assert_eq!(
            edit(add(DependencyKind::Dev), &files),
            format!("{TXT}\n[test_requires]\nzlib/1.3.1\n")
        );
        assert_eq!(
            edit(
                PackageRequest::Update {
                    name: "fmt".into(),
                    version: Some("11.0.2".into())
                },
                &files
            ),
            TXT.replace("fmt/10.2.1", "fmt/11.0.2")
        );
        assert_eq!(
            edit(
                PackageRequest::Remove {
                    name: "spdlog".into(),
                    member: None
                },
                &files
            ),
            "[requires]\nfmt/10.2.1\n\n[generators]\nCMakeDeps\n"
        );
        // A recipe is code: edited by hand.
        let py = [file(CONAN_PY, "class R: requires = 'fmt/10.2.1'\n")];
        assert!(plan(Path::new("/nowhere"), &add(DependencyKind::Normal), &py).is_err());
        assert!(package_name("--remote").is_err());
        assert!(version_text("-x").is_err());
    }

    #[test]
    fn conan_audits_need_conans_own_token_and_report_what_was_not_scanned() {
        let files = [file(CONAN_TXT, TXT)];
        let p = plan(Path::new("/nowhere"), &PackageRequest::Audit, &files).unwrap();
        assert_eq!(
            p.steps[0].args,
            [
                "audit",
                "scan",
                ".",
                "--format=json",
                "--severity-level",
                "100.0"
            ]
        );
        assert!(p.hooks.is_some(), "the graph runs recipes");
        // The message Conan prints without a token (seen locally, 2.32.0).
        assert!(p.unavailable.iter().any(|u| {
            "ERROR: Missing authentication token. Please authenticate and retry."
                .contains(&u.marker)
        }));
        assert!(!p.steps[0].args.iter().any(|a| a.contains("token")));

        // Shaped as Conan's audit API documents its scan result.
        let text = r#"{
            "data": {
                "zlib/1.2.11": {"vulnerabilities": {"totalCount": 1, "edges": [{"node": {
                    "name": "CVE-2022-37434",
                    "description": "zlib through 1.2.12 has a heap-based buffer over-read\nmore",
                    "severity": "Critical",
                    "cvss": {"preferredBaseScore": 9.8},
                    "references": ["https://nvd.nist.gov/vuln/detail/CVE-2022-37434"],
                    "vulnerablePackages": {"edges": [{"node": {"fixVersions": [{"version": "1.2.13"}]}}]}
                }}]}},
                "fmt/10.2.1": {"vulnerabilities": {"totalCount": 0, "edges": []}},
                "private/1.0": {"error": {"details": "Package 'private/1.0' not scanned: Not found."}}
            },
            "provider_url": null
        }"#;
        let r = conan_audit(text).unwrap();
        assert_eq!(r.findings.len(), 1);
        let a = &r.findings[0];
        assert_eq!(
            (a.package.as_str(), a.version.as_deref(), a.id.as_str()),
            ("zlib", Some("1.2.11"), "CVE-2022-37434")
        );
        assert_eq!(a.severity, Severity::Critical);
        assert_eq!(a.fixed.as_deref(), Some("1.2.13"));
        assert_eq!(
            a.title,
            "zlib through 1.2.12 has a heap-based buffer over-read"
        );
        assert!(!r.is_complete());
        assert_eq!(r.unchecked[0].package, "private/1.0");
        assert!(r.source.contains("Conan Center"));
        // The whole request failed: not a report.
        assert!(conan_audit(r#"{"data": {}, "conan_error": "Rate limit exceeded."}"#).is_err());
    }

    #[test]
    fn vcpkg_json_loses_one_dependency_and_keeps_its_layout() {
        let json = "{\n  \"name\": \"app\",\n  \"dependencies\": [\n    \"fmt\",\n    { \"name\": \"zlib\", \"features\": [\"x\"] },\n    \"spdlog\"\n  ]\n}\n";
        let files = [file(VCPKG, json)];
        let rm = |n: &str| {
            edit(
                PackageRequest::Remove {
                    name: n.into(),
                    member: None,
                },
                &files,
            )
        };
        assert_eq!(
            rm("zlib"),
            "{\n  \"name\": \"app\",\n  \"dependencies\": [\n    \"fmt\",\n    \"spdlog\"\n  ]\n}\n"
        );
        assert_eq!(
            rm("fmt"),
            "{\n  \"name\": \"app\",\n  \"dependencies\": [\n    { \"name\": \"zlib\", \"features\": [\"x\"] },\n    \"spdlog\"\n  ]\n}\n"
        );
        assert_eq!(
            rm("spdlog"),
            "{\n  \"name\": \"app\",\n  \"dependencies\": [\n    \"fmt\",\n    { \"name\": \"zlib\", \"features\": [\"x\"] }\n  ]\n}\n"
        );
        let p = plan(
            Path::new("/nowhere"),
            &PackageRequest::Add {
                name: "boost-asio".into(),
                version: None,
                kind: DependencyKind::Normal,
                member: None,
            },
            &files,
        )
        .unwrap();
        assert_eq!(p.steps[0].args, ["add", "port", "boost-asio"]);
    }

    // Samples written by hand in each tool's output shape.

    #[test]
    fn outputs_read_into_answers() {
        let found = conan_search(r#"{"conancenter": {"zlib/1.3": {}, "zlib/1.3.1": {}}, "other": {"error": "unreachable"}}"#).unwrap();
        assert_eq!(found.len(), 2);
        assert!(conan_search(r#"{"r": {"error": "no remote"}}"#).is_err());
        let o = conan_outdated(r#"{"zlib": {"current_versions": ["zlib/1.2.13"], "version_ranges": [], "latest_remote": {"ref": "zlib/1.4", "remote": "conancenter"}}}"#).unwrap();
        assert_eq!(
            (o[0].current.as_deref(), o[0].latest.as_deref()),
            (Some("1.2.13"), Some("1.4"))
        );
        let s = vcpkg_search(
            "fmt                      11.0.2           {fmt} is an open-source formatting library\nfmt[core]   \nThe result may be outdated. Run `git pull` to get the latest results.\n",
        );
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].version.as_deref(), Some("11.0.2"));
    }
}
