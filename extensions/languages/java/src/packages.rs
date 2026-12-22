//! Maven and Gradle package operations (Phase 3 029). Neither tool has
//! commands that add, update or remove a dependency, so changes are text
//! edits of `pom.xml` and `build.gradle(.kts)`, previewed like every other
//! change. Maven's outdated report comes from the Versions plugin; Maven
//! restores with `dependency:resolve`. Audits run OWASP Dependency-Check
//! only where the build already declares it (the Maven plugin or the
//! Gradle plugin `org.owasp.dependencycheck`): Sorite never adds the
//! plugin or edits its configuration. Searching and version lists have no
//! tool in either ecosystem (Maven Central is a web search), so they are
//! refused with the reason; so are Gradle's outdated report (a third-party
//! plugin) and restore (no such task).

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use ide_language_api::dependencies::{DependencyKind, DependencySource};
use ide_language_api::packages::{
    Advisory, AuditReport, FileEdit, OutdatedPackage, PackageAnswer, PackageOutput, PackagePlan,
    PackageRequest, Severity, Unchecked, not_offered,
};
use ide_language_api::prelude::{Invocation, ProviderError};
use regex::Regex;
use serde_json::Value;

use crate::dependencies::{CATALOG, child, comments, parse_pom, text_of};
use crate::tasks::{gradle_args, maven_args, program};

const VERSIONS: &str = "org.codehaus.mojo:versions-maven-plugin:2.18.0:display-dependency-updates";
const RESOLVE: &str = "org.apache.maven.plugins:maven-dependency-plugin:3.8.1:resolve";
const UPDATES_FILE: &str = "dependency-updates.txt";
/// The JSON report's name, in the folder Dependency-Check writes to.
const ODC_REPORT: &str = "dependency-check-report.json";
const ODC_MAVEN: &str = "dependency-check-maven";
const ODC_GRADLE: &str = "org.owasp.dependencycheck";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Build {
    Maven,
    Gradle { kotlin: bool },
}

/// `group:artifact`, checked so it cannot break out of the edited text.
fn coordinates(name: &str) -> Result<(&str, &str), ProviderError> {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 128
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    name.split_once(':')
        .filter(|(g, a)| part(g) && part(a))
        .ok_or_else(|| {
            ProviderError::Invalid(format!("{name:?} is not group:artifact coordinates"))
        })
}

fn version_text(v: &str) -> Result<&str, ProviderError> {
    let ok = !v.is_empty()
        && v.len() <= 64
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+[](),".contains(c));
    ok.then_some(v)
        .ok_or_else(|| ProviderError::Invalid(format!("{v:?} is not a version")))
}

/// The build file a change edits: the member, else the root's.
fn build_file<'a>(
    files: &'a [DependencySource<'a>],
    member: &Option<String>,
) -> Result<(&'a DependencySource<'a>, Build), ProviderError> {
    let kind = |path: &str| {
        let name = path.rsplit('/').next().unwrap_or(path);
        match name {
            "pom.xml" => Some(Build::Maven),
            "build.gradle" => Some(Build::Gradle { kotlin: false }),
            "build.gradle.kts" => Some(Build::Gradle { kotlin: true }),
            _ => None,
        }
    };
    let found = match member {
        Some(m) => files.iter().find(|f| f.path == m && kind(f.path).is_some()),
        None => ["pom.xml", "build.gradle.kts", "build.gradle"]
            .iter()
            .find_map(|n| files.iter().find(|f| f.path == *n)),
    };
    let file = found.ok_or_else(|| {
        ProviderError::Invalid(match member {
            Some(m) => format!("{m} is not one of the project's build files"),
            None => {
                "the project has no pom.xml or build.gradle at its root: name the build file".into()
            }
        })
    })?;
    Ok((file, kind(file.path).expect("a build file")))
}

pub(crate) fn plan(
    root: &Path,
    request: &PackageRequest,
    files: &[DependencySource<'_>],
    folder: &Path,
) -> Result<PackagePlan, ProviderError> {
    let maven = files.iter().any(|f| f.path == "pom.xml");
    let ecosystem = if maven { "Maven" } else { "Gradle" };
    let refuse = |why: &str| Err(ProviderError::Invalid(not_offered(ecosystem, request, why)));
    // Maven loads the project's build extensions for any goal.
    let extensions = files
        .iter()
        .any(|f| f.path.ends_with("pom.xml") && f.text.contains("<extension"))
        || root.join(".mvn/extensions.xml").is_file();
    let maven_hooks = extensions.then(|| {
        "the project's Maven build extensions, which Maven loads before any goal".to_owned()
    });
    match request {
        PackageRequest::Search { .. } | PackageRequest::Versions { .. } => {
            return refuse(
                "there is no command for it; search Maven Central (central.sonatype.com) or the project's repository",
            );
        }
        PackageRequest::Unused if maven => return Ok(crate::unused_deps::plan(root, maven_hooks)),
        PackageRequest::Unused => {
            return refuse(
                "Gradle has no built-in analysis; the dependency-analysis plugin would have to be added to the build",
            );
        }
        PackageRequest::Audit if maven => {
            return maven_audit(root, files, folder, maven_hooks).map_err(ProviderError::Invalid);
        }
        PackageRequest::Audit => {
            return gradle_audit(root, files).map_err(ProviderError::Invalid);
        }
        PackageRequest::Outdated if !maven => {
            return refuse("it needs a third-party plugin (such as com.github.ben-manes.versions)");
        }
        PackageRequest::Restore if !maven => {
            return refuse(
                "Gradle has no restore task; dependencies download when a task needs them",
            );
        }
        PackageRequest::Outdated => {
            let out = folder.join(UPDATES_FILE);
            let mut args = maven_args(&[VERSIONS]);
            args.extend([
                "-q".to_owned(),
                format!("-Dversions.outputFile={}", out.display()),
                "-Dversions.outputEncoding=UTF-8".to_owned(),
            ]);
            let mut p = PackagePlan::query(
                "Outdated dependencies (Versions Maven Plugin)",
                Invocation {
                    program: program(root, "mvnw", "mvn"),
                    args,
                    cwd: root.to_path_buf(),
                    env: Default::default(),
                },
                "Maven and the project's repositories (the Versions plugin is fetched once)",
            );
            p.output_file = Some(UPDATES_FILE.into());
            p.hooks = maven_hooks;
            return Ok(p);
        }
        PackageRequest::Restore => {
            return Ok(PackagePlan::restore(
                "Download dependencies with dependency:resolve",
                Invocation {
                    program: program(root, "mvnw", "mvn"),
                    args: maven_args(&[RESOLVE]),
                    cwd: root.to_path_buf(),
                    env: Default::default(),
                },
                maven_hooks,
                "Maven and the project's repositories",
            ));
        }
        _ => {}
    }
    let (label, path, text, notes) = match request {
        PackageRequest::Add {
            name,
            version,
            kind,
            member,
        } => {
            let (file, build) = build_file(files, member)?;
            let (g, a) = coordinates(name)?;
            let version = version.as_deref().map(version_text).transpose()?;
            let text = match build {
                Build::Maven => maven_add(file.text, g, a, version, *kind)?,
                Build::Gradle { kotlin } => gradle_add(file.text, g, a, version, *kind, kotlin)?,
            };
            let mut notes = Vec::new();
            if version.is_none() {
                notes.push(
                    "No version: it must come from dependencyManagement, a BOM or a platform"
                        .into(),
                );
            }
            (
                format!("Add {name} to {}", file.path),
                file.path,
                text,
                notes,
            )
        }
        PackageRequest::Update { name, version } => {
            let Some(version) = version else {
                return refuse(
                    "the build files pin versions directly; give the version to move to",
                );
            };
            let (g, a) = coordinates(name)?;
            let version = version_text(version)?;
            let mut edited = None;
            for file in files.iter().filter(|f| {
                f.path.ends_with("pom.xml")
                    || f.path.ends_with(".gradle")
                    || f.path.ends_with(".kts")
            }) {
                let text = if file.path.ends_with("pom.xml") {
                    maven_update(file.text, g, a, version)?
                } else {
                    gradle_update(file.text, g, a, version)
                };
                if let Some(text) = text {
                    edited = Some((file.path, text));
                    break;
                }
            }
            let Some((path, text)) = edited else {
                let catalog = files
                    .iter()
                    .any(|f| f.path == CATALOG && f.text.contains(&format!("{g}:{a}")));
                return refuse(&if catalog {
                    format!("{name} is declared in {CATALOG}; change its version there")
                } else {
                    format!("no build file pins a version of {name}")
                });
            };
            (
                format!("Update {name} to {version}"),
                path,
                text,
                Vec::new(),
            )
        }
        PackageRequest::Remove { name, member } => {
            let (g, a) = coordinates(name)?;
            let candidates: Vec<&DependencySource<'_>> = match member {
                Some(_) => vec![build_file(files, member)?.0],
                None => files.iter().collect(),
            };
            let mut edited = None;
            for file in candidates {
                let text = if file.path.ends_with("pom.xml") {
                    maven_remove(file.text, g, a)?
                } else if file.path.ends_with(".gradle") || file.path.ends_with(".gradle.kts") {
                    gradle_remove(file.text, g, a)
                } else {
                    None
                };
                if let Some(text) = text {
                    edited = Some((file.path, text));
                    break;
                }
            }
            let Some((path, text)) = edited else {
                return refuse(&format!("no build file declares {name}"));
            };
            (format!("Remove {name}"), path, text, Vec::new())
        }
        _ => unreachable!("queries and restores are planned above"),
    };
    let mut p = PackagePlan::change(label, Vec::new(), "nothing: a text edit of the build file");
    p.network = false;
    p.edits.push(FileEdit {
        path: path.to_owned(),
        text,
    });
    p.notes.push(
        "A text edit of the build file; nothing is resolved or downloaded until the next build"
            .into(),
    );
    if files.iter().any(|f| f.path.ends_with("gradle.lockfile")) {
        p.notes
            .push("gradle.lockfile updates at the next build with --write-locks".into());
    }
    p.notes.extend(notes);
    Ok(p)
}

fn newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// The whitespace that starts the line holding `at`.
fn indent_at(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The start of the line holding `at`, when only whitespace precedes `at`.
fn line_start(text: &str, at: usize) -> usize {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    if text[start..at].trim().is_empty() {
        start
    } else {
        at
    }
}

/// Whether something other than whitespace precedes `at` on its line.
fn shares_line(text: &str, at: usize) -> bool {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    !text[start..at].trim().is_empty()
}

/// Past the end of the line holding `at`, when only whitespace follows.
fn line_end(text: &str, at: usize) -> usize {
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    if text[at..end].trim().is_empty() {
        end
    } else {
        at
    }
}

fn pom_error(e: String) -> ProviderError {
    ProviderError::Invalid(format!("pom.xml could not be read: {e}"))
}

fn is_dependency(node: roxmltree::Node<'_, '_>, g: &str, a: &str) -> bool {
    text_of(child(node, "groupId")).as_deref() == Some(g)
        && text_of(child(node, "artifactId")).as_deref() == Some(a)
}

fn maven_add(
    text: &str,
    g: &str,
    a: &str,
    version: Option<&str>,
    kind: DependencyKind,
) -> Result<String, ProviderError> {
    let doc = parse_pom(text).map_err(pom_error)?;
    let project = doc.root_element();
    let deps = child(project, "dependencies");
    if let Some(d) = deps
        && d.children()
            .any(|n| n.is_element() && is_dependency(n, g, a))
    {
        return Err(ProviderError::Invalid(format!(
            "pom.xml already declares {g}:{a}"
        )));
    }
    let nl = newline(text);
    let extra = match kind {
        DependencyKind::Normal => None,
        DependencyKind::Dev => Some("<scope>test</scope>"),
        DependencyKind::Build => Some("<scope>provided</scope>"),
        DependencyKind::Optional => Some("<optional>true</optional>"),
        DependencyKind::Peer => {
            return Err(ProviderError::Invalid(
                "Maven has no peer dependencies".into(),
            ));
        }
    };
    // One level of indentation, as the file's top-level elements have it.
    let unit = project
        .children()
        .find(|n| n.is_element())
        .map(|n| indent_at(text, n.range().start).to_owned())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "  ".into());
    let block = |base: &str| {
        let inner = format!("{base}{unit}");
        let mut b = format!(
            "{base}<dependency>{nl}{inner}<groupId>{g}</groupId>{nl}{inner}<artifactId>{a}</artifactId>{nl}"
        );
        if let Some(v) = version {
            b.push_str(&format!("{inner}<version>{v}</version>{nl}"));
        }
        if let Some(x) = extra {
            b.push_str(&format!("{inner}{x}{nl}"));
        }
        b.push_str(&format!("{base}</dependency>{nl}"));
        b
    };
    let mut out = text.to_owned();
    match deps {
        Some(d) => {
            let close = d.range().end - "</dependencies>".len();
            let at = line_start(text, close);
            let base = format!("{}{unit}", indent_at(text, d.range().start));
            let mut insert = block(&base);
            if shares_line(text, close) {
                // `</dependencies>` shares its line with something else.
                insert = format!("{nl}{insert}");
            }
            out.insert_str(at, &insert);
        }
        None => {
            let close = project.range().end - "</project>".len();
            let at = line_start(text, close);
            let mut insert = format!(
                "{unit}<dependencies>{nl}{}{unit}</dependencies>{nl}",
                block(&format!("{unit}{unit}"))
            );
            if shares_line(text, close) {
                insert = format!("{nl}{insert}");
            }
            out.insert_str(at, &insert);
        }
    }
    Ok(out)
}

/// The text with `g:a`'s version (or the property it names) changed;
/// `None` when this pom declares no version of it.
fn maven_update(
    text: &str,
    g: &str,
    a: &str,
    version: &str,
) -> Result<Option<String>, ProviderError> {
    let doc = parse_pom(text).map_err(pom_error)?;
    let project = doc.root_element();
    let Some(dep) = doc.descendants().find(|n| {
        n.has_tag_name("dependency") && is_dependency(*n, g, a) && child(*n, "version").is_some()
    }) else {
        return Ok(None);
    };
    let node = child(dep, "version").expect("checked");
    let current = text_of(Some(node)).unwrap_or_default();
    let target = match current.strip_prefix("${").and_then(|p| p.strip_suffix('}')) {
        Some(property) => child(project, "properties")
            .and_then(|p| child(p, property))
            .ok_or_else(|| {
                ProviderError::Invalid(format!(
                    "the version comes from ${{{property}}}, which this pom does not define"
                ))
            })?,
        None => node,
    };
    let range = target
        .first_child()
        .filter(|c| c.is_text())
        .map(|c| c.range())
        .unwrap_or_else(|| {
            let r = target.range();
            let open = text[r.clone()]
                .find('>')
                .map_or(r.start, |i| r.start + i + 1);
            open..open
        });
    let mut out = text.to_owned();
    out.replace_range(range, version);
    Ok(Some(out))
}

fn maven_remove(text: &str, g: &str, a: &str) -> Result<Option<String>, ProviderError> {
    let doc = parse_pom(text).map_err(pom_error)?;
    let Some(deps) = child(doc.root_element(), "dependencies") else {
        return Ok(None);
    };
    let Some(dep) = deps
        .children()
        .find(|n| n.is_element() && is_dependency(*n, g, a))
    else {
        return Ok(None);
    };
    let r = dep.range();
    let (start, end) = (line_start(text, r.start), line_end(text, r.end));
    let mut out = text.to_owned();
    out.replace_range(start..end, "");
    Ok(Some(out))
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

/// Each `"g:a"` / `"g:a:version"` string of the script outside comments:
/// the literal's range and the version's range.
fn gradle_literals(
    text: &str,
    g: &str,
    a: &str,
) -> Vec<(std::ops::Range<usize>, Option<std::ops::Range<usize>>)> {
    static LIT: OnceLock<Regex> = OnceLock::new();
    let lit = re(
        &LIT,
        r#"(["'])([\w.\-]+):([\w.\-]+)(?::([^"'@:\n]+))?(?:@\w+)?["']"#,
    );
    let skip = comments(text);
    lit.captures_iter(text)
        .filter(|c| &c[2] == g && &c[3] == a)
        .filter(|c| !skip.iter().any(|r| r.contains(&c.get(0).unwrap().start())))
        .map(|c| (c.get(0).unwrap().range(), c.get(4).map(|m| m.range())))
        .collect()
}

/// The top-level `dependencies { ... }` block: the `{` and the `}`.
fn dependencies_block(text: &str) -> Option<(usize, usize)> {
    static BLOCK: OnceLock<Regex> = OnceLock::new();
    let block = re(&BLOCK, r"(?m)^dependencies\s*\{");
    let skip = comments(text);
    let m = block
        .find_iter(text)
        .find(|m| !skip.iter().any(|r| r.contains(&m.start())))?;
    let open = m.end() - 1;
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (i, c) in text[open..].char_indices() {
        let at = open + i;
        if skip.iter().any(|r| r.contains(&at)) {
            continue;
        }
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => depth += 1,
            (None, '}') => {
                depth -= 1;
                if depth == 0 {
                    return Some((open, at));
                }
            }
            _ => {}
        }
    }
    None
}

fn gradle_add(
    text: &str,
    g: &str,
    a: &str,
    version: Option<&str>,
    kind: DependencyKind,
    kotlin: bool,
) -> Result<String, ProviderError> {
    if !gradle_literals(text, g, a).is_empty() {
        return Err(ProviderError::Invalid(format!(
            "the script already declares {g}:{a}"
        )));
    }
    let configuration = match kind {
        DependencyKind::Normal => "implementation",
        DependencyKind::Dev => "testImplementation",
        DependencyKind::Build => "compileOnly",
        _ => {
            return Err(ProviderError::Invalid(
                "Gradle has no optional or peer dependency configuration".into(),
            ));
        }
    };
    let coords = match version {
        Some(v) => format!("{g}:{a}:{v}"),
        None => format!("{g}:{a}"),
    };
    let line = if kotlin {
        format!("{configuration}(\"{coords}\")")
    } else {
        format!("{configuration} '{coords}'")
    };
    let nl = newline(text);
    let mut out = text.to_owned();
    match dependencies_block(text) {
        Some((open, close)) => {
            let body = &text[open + 1..close];
            let ind = body
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(|l| &l[..l.len() - l.trim_start().len()])
                .filter(|i| !i.is_empty())
                .unwrap_or("    ");
            let at = line_start(text, close);
            if shares_line(text, close) {
                out.insert_str(close, &format!("{nl}{ind}{line}{nl}"));
            } else {
                out.insert_str(at, &format!("{ind}{line}{nl}"));
            }
        }
        None => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(nl);
            }
            out.push_str(&format!("{nl}dependencies {{{nl}    {line}{nl}}}{nl}"));
        }
    }
    Ok(out)
}

fn gradle_update(text: &str, g: &str, a: &str, version: &str) -> Option<String> {
    let ranges: Vec<_> = gradle_literals(text, g, a)
        .into_iter()
        .filter_map(|(_, v)| v)
        .collect();
    if ranges.is_empty() {
        return None;
    }
    let mut out = text.to_owned();
    for r in ranges.into_iter().rev() {
        out.replace_range(r, version);
    }
    Some(out)
}

fn gradle_remove(text: &str, g: &str, a: &str) -> Option<String> {
    let literals = gradle_literals(text, g, a);
    if literals.is_empty() {
        return None;
    }
    let mut out = text.to_owned();
    for (r, _) in literals.into_iter().rev() {
        let start = out[..r.start].rfind('\n').map_or(0, |i| i + 1);
        let end = out[r.end..].find('\n').map_or(out.len(), |i| r.end + i + 1);
        out.replace_range(start..end, "");
    }
    Some(out)
}

/// Not offered: the build does not set Dependency-Check up.
const NOT_CONFIGURED: &str = "the build does not declare OWASP Dependency-Check, and Sorite does not add plugins or edit the build; declare the plugin to audit with it";

/// Dependency-Check through the Maven plugin the root pom declares
/// (`build/plugins` or `pluginManagement`), with its version and
/// configuration. The JSON report is asked for on the command line and
/// written to the host's folder; a pom that fixes other formats or the
/// output folder is respected and refused, not overridden.
fn maven_audit(
    root: &Path,
    files: &[DependencySource<'_>],
    folder: &Path,
    hooks: Option<String>,
) -> Result<PackagePlan, String> {
    let pom = files
        .iter()
        .find(|f| f.path == "pom.xml")
        .ok_or("the project has no pom.xml")?;
    let doc = parse_pom(pom.text).map_err(|e| format!("pom.xml does not parse: {e}"))?;
    let project = doc.root_element();
    let declared = doc.descendants().find(|n| {
        n.has_tag_name("plugin")
            && text_of(child(*n, "artifactId")).as_deref() == Some(ODC_MAVEN)
            && n.ancestors().any(|a| a.has_tag_name("build"))
    });
    let plugin = declared.ok_or_else(|| format!("Maven cannot audit: {NOT_CONFIGURED}"))?;
    if let Some(config) = child(plugin, "configuration") {
        if child(config, "outputDirectory").is_some() {
            return Err("Maven cannot audit: the pom sets Dependency-Check's outputDirectory, which Sorite does not override".into());
        }
        let formats: Vec<String> = config
            .descendants()
            .filter(|n| n.has_tag_name("format"))
            .filter_map(|n| text_of(Some(n)))
            .collect();
        if !formats.is_empty()
            && !formats
                .iter()
                .any(|f| f.eq_ignore_ascii_case("JSON") || f.eq_ignore_ascii_case("ALL"))
        {
            return Err(format!(
                "Maven cannot audit: the pom asks Dependency-Check for {} reports only; Sorite reads the JSON report and does not change the configuration",
                formats.join(", ")
            ));
        }
    }
    // A multi-module build writes one report for all modules.
    let goal = if child(project, "modules").is_some() {
        "org.owasp:dependency-check-maven:aggregate"
    } else {
        "org.owasp:dependency-check-maven:check"
    };
    let mut args = maven_args(&[goal]);
    args.extend([
        "-Dformat=JSON".to_owned(),
        format!("-Dodc.outputDirectory={}", folder.display()),
    ]);
    let mut p = PackagePlan::query(
        "Audit with OWASP Dependency-Check (the project's Maven plugin)",
        Invocation {
            program: program(root, "mvnw", "mvn"),
            args,
            cwd: root.to_path_buf(),
            env: Default::default(),
        },
        "Maven, the Dependency-Check plugin the pom declares, and its vulnerability data (the NVD, as the plugin is configured)",
    );
    p.output_file = Some(ODC_REPORT.into());
    p.hooks = Some(match hooks {
        Some(h) => format!("the Dependency-Check plugin as the pom configures it, and {h}"),
        None => "the Dependency-Check plugin as the pom configures it".into(),
    });
    p.notes.push(
        "Dependency-Check updates its local vulnerability data first; the first run can take many minutes, and an NVD API key, if any, stays in the plugin's own configuration".into(),
    );
    Ok(p)
}

/// Dependency-Check through the Gradle plugin a root build script applies.
/// Gradle's plugin takes its formats and output folder from the build
/// script only, so the script must already ask for a JSON report in the
/// default folder; Sorite does not edit it or inject configuration.
fn gradle_audit(root: &Path, files: &[DependencySource<'_>]) -> Result<PackagePlan, String> {
    let script = ["build.gradle.kts", "build.gradle"]
        .iter()
        .find_map(|n| files.iter().find(|f| f.path == *n))
        .ok_or("the project has no build.gradle at its root")?;
    let text = without_comments(script.text);
    if !text.contains(ODC_GRADLE) {
        return Err(format!("Gradle cannot audit: {NOT_CONFIGURED}"));
    }
    static FORMATS: OnceLock<Regex> = OnceLock::new();
    let formats = FORMATS.get_or_init(|| {
        Regex::new(
            r#"\bformats?\b[^
]*?['"](JSON|ALL)['"]"#,
        )
        .expect("a valid pattern")
    });
    if !formats.is_match(&text) {
        return Err("Gradle cannot audit: the build script does not ask Dependency-Check for a JSON report (format 'JSON' or 'ALL'), and Sorite does not edit build scripts".into());
    }
    if text.contains("outputDirectory") {
        return Err("Gradle cannot audit: the build script moves Dependency-Check's report, which Sorite does not follow".into());
    }
    let multi = files
        .iter()
        .any(|f| f.path.starts_with("settings.gradle") && f.text.contains("include"))
        || ["settings.gradle", "settings.gradle.kts"]
            .iter()
            .any(|n| std::fs::read_to_string(root.join(n)).is_ok_and(|t| t.contains("include")));
    let task = if multi {
        "dependencyCheckAggregate"
    } else {
        "dependencyCheckAnalyze"
    };
    let mut p = PackagePlan::query(
        format!("Audit with OWASP Dependency-Check (the build's Gradle plugin, {task})"),
        Invocation {
            program: program(root, "gradlew", "gradle"),
            args: gradle_args(&[task.to_owned()]),
            cwd: root.to_path_buf(),
            env: Default::default(),
        },
        "Gradle, the Dependency-Check plugin the build applies, and its vulnerability data (the NVD, as the plugin is configured)",
    );
    p.project_output = Some(format!("build/reports/{ODC_REPORT}"));
    p.hooks = Some("the project's Gradle build scripts and the Dependency-Check plugin, which Gradle runs to configure and run the build".into());
    p.notes.push(
        "The report is read from build/reports, where the plugin writes it by default".into(),
    );
    p.notes.push(
        "Dependency-Check updates its local vulnerability data first; the first run can take many minutes".into(),
    );
    Ok(p)
}

/// The script with `//` and `/* */` comments blanked.
fn without_comments(text: &str) -> String {
    let mut out = text.to_owned();
    for r in comments(text).into_iter().rev() {
        out.replace_range(r, "");
    }
    out
}

/// Dependency-Check's JSON report: `scanInfo {engineVersion, dataSource
/// [{name, timestamp}], analysisExceptions}` and `dependencies [{fileName,
/// packages [{id: purl}], vulnerabilities [{source, name, severity,
/// cvssv3 {baseSeverity}, description, references [{url}]}]}]`, as the
/// project's report template names its fields.
fn odc_report(text: &str) -> Result<AuditReport, ProviderError> {
    let json: Value = serde_json::from_str(text.trim()).map_err(|e| {
        ProviderError::Failed(format!("Dependency-Check wrote no JSON report ({e})"))
    })?;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let dependencies = json
        .get("dependencies")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ProviderError::Failed("the Dependency-Check report lists no dependencies".into())
        })?;
    let scan = json.get("scanInfo");
    let engine = scan
        .and_then(|i| s(i, "engineVersion"))
        .map(|v| format!(" {v}"))
        .unwrap_or_default();
    let sources: Vec<String> = scan
        .and_then(|i| i.get("dataSource"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let name = s(d, "name")?;
            Some(match s(d, "timestamp") {
                Some(t) => format!("{name} {t}"),
                None => name,
            })
        })
        .collect();
    let mut report = AuditReport::new(
        format!(
            "OWASP Dependency-Check{engine} ({})",
            if sources.is_empty() {
                "data sources not named".to_owned()
            } else {
                sources.join("; ")
            }
        ),
        Vec::new(),
    );
    // Analyzers that failed: parts of the project were not checked.
    for e in scan
        .and_then(|i| i.get("analysisExceptions"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        report.unchecked.push(Unchecked {
            package: "(analysis)".into(),
            reason: first_message(e).unwrap_or_else(|| "an analyzer failed".into()),
        });
    }
    let mut seen = HashSet::new();
    for dep in dependencies {
        let (package, version) = dep
            .get("packages")
            .and_then(Value::as_array)
            .and_then(|p| p.iter().find_map(|p| purl(&s(p, "id")?)))
            .or_else(|| s(dep, "fileName").map(|f| (f, None)))
            .unwrap_or_else(|| ("(unknown)".into(), None));
        for v in dep
            .get("vulnerabilities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = s(v, "name") else { continue };
            if !seen.insert((package.clone(), id.clone())) {
                continue;
            }
            let severity = s(v, "severity")
                .or_else(|| v.get("cvssv3").and_then(|c| s(c, "baseSeverity")))
                .map_or(Severity::Unknown, |t| Severity::parse(&t));
            report.findings.push(Advisory {
                package: package.clone(),
                version: version.clone(),
                id,
                severity,
                title: s(v, "description")
                    .unwrap_or_default()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect(),
                affected: None,
                fixed: None,
                url: v
                    .get("references")
                    .and_then(Value::as_array)
                    .and_then(|r| r.iter().find_map(|r| s(r, "url"))),
            });
        }
    }
    Ok(report)
}

/// `pkg:maven/group/artifact@version` as `group:artifact` and the version.
fn purl(id: &str) -> Option<(String, Option<String>)> {
    let rest = id.strip_prefix("pkg:")?;
    let rest = rest.split(['?', '#']).next()?;
    let (path, version) = match rest.rsplit_once('@') {
        Some((p, v)) => (p, Some(v.to_owned())),
        None => (rest, None),
    };
    let (kind, name) = path.split_once('/')?;
    Some(match kind {
        "maven" => (name.replacen('/', ":", 1), version),
        _ => (name.to_owned(), version),
    })
}

fn first_message(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => m
            .get("message")
            .and_then(Value::as_str)
            .map(|t| t.chars().take(300).collect())
            .or_else(|| m.values().find_map(first_message)),
        Value::Array(a) => a.iter().find_map(first_message),
        Value::String(t) => Some(t.chars().take(300).collect()),
        _ => None,
    }
}

pub(crate) fn read(
    request: &PackageRequest,
    output: &PackageOutput<'_>,
) -> Result<PackageAnswer, ProviderError> {
    match request {
        PackageRequest::Outdated => Ok(PackageAnswer::Outdated(maven_updates(output.text))),
        PackageRequest::Audit => odc_report(output.text).map(PackageAnswer::Audit),
        PackageRequest::Unused => {
            crate::unused_deps::read(output.text, output.success).map(PackageAnswer::Unused)
        }
        _ => Ok(PackageAnswer::Done),
    }
}

/// The Versions plugin's report: `  g:a ........ 1.0 -> 2.0`, a long name
/// wrapping the versions onto the next line.
fn maven_updates(text: &str) -> Vec<OutdatedPackage> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.ends_with(':') {
            pending.clear();
            continue;
        }
        let joined = if pending.is_empty() {
            line.to_owned()
        } else {
            format!("{pending} {line}")
        };
        let Some((head, latest)) = joined.rsplit_once(" -> ") else {
            pending = joined;
            continue;
        };
        pending.clear();
        let name = head.split_whitespace().next().unwrap_or("");
        let current = head
            .split_whitespace()
            .last()
            .filter(|c| !c.starts_with('.'));
        if !name.contains(':') {
            continue;
        }
        if seen.insert((name.to_owned(), current.map(str::to_owned))) {
            out.push(OutdatedPackage {
                name: name.to_owned(),
                current: current.map(str::to_owned),
                wanted: None,
                latest: Some(latest.trim().to_owned()),
                dependent: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::dependencies::FileRole;

    fn file<'a>(path: &'a str, text: &'a str) -> DependencySource<'a> {
        DependencySource {
            path,
            role: FileRole::Manifest,
            text,
        }
    }

    const POM: &str = "<project>\n    <modelVersion>4.0.0</modelVersion>\n    <properties>\n        <guava.version>30.0-jre</guava.version>\n    </properties>\n    <dependencies>\n        <dependency>\n            <groupId>com.google.guava</groupId>\n            <artifactId>guava</artifactId>\n            <version>${guava.version}</version>\n        </dependency>\n    </dependencies>\n</project>\n";

    fn edit(request: PackageRequest, files: &[DependencySource<'_>]) -> String {
        let p = plan(Path::new("/nowhere"), &request, files, Path::new("/tmp")).unwrap();
        assert!(!p.network);
        assert!(p.steps.is_empty());
        p.edits[0].text.clone()
    }

    #[test]
    fn poms_are_edited_in_their_own_layout() {
        let files = [file("pom.xml", POM)];
        let added = edit(
            PackageRequest::Add {
                name: "junit:junit".into(),
                version: Some("4.13.2".into()),
                kind: DependencyKind::Dev,
                member: None,
            },
            &files,
        );
        assert!(added.contains("        </dependency>\n        <dependency>\n            <groupId>junit</groupId>\n            <artifactId>junit</artifactId>\n            <version>4.13.2</version>\n            <scope>test</scope>\n        </dependency>\n    </dependencies>\n"), "{added}");
        let updated = edit(
            PackageRequest::Update {
                name: "com.google.guava:guava".into(),
                version: Some("33.0-jre".into()),
            },
            &files,
        );
        assert_eq!(
            updated,
            POM.replace("<guava.version>30.0-jre", "<guava.version>33.0-jre")
        );
        let removed = edit(
            PackageRequest::Remove {
                name: "com.google.guava:guava".into(),
                member: None,
            },
            &files,
        );
        assert!(
            removed.contains("    <dependencies>\n    </dependencies>\n"),
            "{removed}"
        );
        assert!(coordinates("a:b</groupId>").is_err());
        assert!(version_text("1<").is_err());
    }

    #[test]
    fn a_pom_without_dependencies_gets_the_section() {
        let pom = "<project>\n  <modelVersion>4.0.0</modelVersion>\n</project>\n";
        let files = [file("pom.xml", pom)];
        let added = edit(
            PackageRequest::Add {
                name: "a:b".into(),
                version: Some("1".into()),
                kind: DependencyKind::Normal,
                member: None,
            },
            &files,
        );
        assert_eq!(
            added,
            "<project>\n  <modelVersion>4.0.0</modelVersion>\n  <dependencies>\n    <dependency>\n      <groupId>a</groupId>\n      <artifactId>b</artifactId>\n      <version>1</version>\n    </dependency>\n  </dependencies>\n</project>\n"
        );
    }

    #[test]
    fn gradle_scripts_are_edited_in_their_dialect() {
        let kts = "plugins { java }\n\ndependencies {\n    implementation(\"com.google.guava:guava:30.0-jre\") // core\n    // testImplementation(\"junit:junit:4.12\")\n}\n";
        let files = [file("build.gradle.kts", kts)];
        let added = edit(
            PackageRequest::Add {
                name: "junit:junit".into(),
                version: Some("4.13.2".into()),
                kind: DependencyKind::Dev,
                member: None,
            },
            &files,
        );
        assert!(
            added.ends_with("    testImplementation(\"junit:junit:4.13.2\")\n}\n"),
            "{added}"
        );
        let updated = edit(
            PackageRequest::Update {
                name: "com.google.guava:guava".into(),
                version: Some("33.0-jre".into()),
            },
            &files,
        );
        assert_eq!(updated, kts.replace("30.0-jre", "33.0-jre"));
        let removed = edit(
            PackageRequest::Remove {
                name: "com.google.guava:guava".into(),
                member: None,
            },
            &files,
        );
        assert_eq!(
            removed,
            "plugins { java }\n\ndependencies {\n    // testImplementation(\"junit:junit:4.12\")\n}\n"
        );

        let groovy = [file("build.gradle", "apply plugin: 'java'\n")];
        let added = edit(
            PackageRequest::Add {
                name: "a:b".into(),
                version: Some("1".into()),
                kind: DependencyKind::Normal,
                member: None,
            },
            &groovy,
        );
        assert_eq!(
            added,
            "apply plugin: 'java'\n\ndependencies {\n    implementation 'a:b:1'\n}\n"
        );
        // No tool for these in Gradle; no audit without the plugin.
        for request in [
            PackageRequest::Outdated,
            PackageRequest::Restore,
            PackageRequest::Audit,
        ] {
            assert!(plan(Path::new("/nowhere"), &request, &groovy, Path::new("/tmp")).is_err());
        }
    }

    #[test]
    fn audits_use_dependency_check_only_where_the_build_declares_it() {
        let plain = "<project><modelVersion>4.0.0</modelVersion></project>";
        let err = plan(
            Path::new("/nowhere"),
            &PackageRequest::Audit,
            &[file("pom.xml", plain)],
            Path::new("/tmp/h"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("does not add plugins"), "{err}");
        // In a comment it is not declared.
        let commented = "<project><build><plugins><!-- <plugin><groupId>org.owasp</groupId><artifactId>dependency-check-maven</artifactId></plugin> --></plugins></build></project>";
        assert!(
            plan(
                Path::new("/nowhere"),
                &PackageRequest::Audit,
                &[file("pom.xml", commented)],
                Path::new("/tmp/h")
            )
            .is_err()
        );
        let declared = "<project><modules><module>a</module></modules><build><plugins><plugin><groupId>org.owasp</groupId><artifactId>dependency-check-maven</artifactId><version>12.1.0</version></plugin></plugins></build></project>";
        let p = plan(
            Path::new("/nowhere"),
            &PackageRequest::Audit,
            &[file("pom.xml", declared)],
            Path::new("/tmp/h"),
        )
        .unwrap();
        assert!(
            p.steps[0]
                .args
                .contains(&"org.owasp:dependency-check-maven:aggregate".to_owned())
        );
        assert!(p.steps[0].args.contains(&"-Dformat=JSON".to_owned()));
        assert_eq!(p.output_file.as_deref(), Some(ODC_REPORT));
        assert!(p.hooks.is_some() && p.network);
        // Configuration the pom fixes is respected, not overridden.
        let html = declared.replace(
            "</version>",
            "</version><configuration><formats><format>HTML</format></formats></configuration>",
        );
        assert!(
            plan(
                Path::new("/nowhere"),
                &PackageRequest::Audit,
                &[file("pom.xml", &html)],
                Path::new("/tmp/h")
            )
            .is_err()
        );
        let both = declared.replace("</version>", "</version><configuration><formats><format>HTML</format><format>JSON</format></formats></configuration>");
        assert!(
            plan(
                Path::new("/nowhere"),
                &PackageRequest::Audit,
                &[file("pom.xml", &both)],
                Path::new("/tmp/h")
            )
            .is_ok()
        );

        // Gradle: the script applies the plugin and asks for JSON.
        let kts = "plugins {\n    java\n    id(\"org.owasp.dependencycheck\") version \"12.1.0\"\n}\ndependencyCheck {\n    formats = listOf(\"HTML\", \"JSON\")\n}\n";
        let p = plan(
            Path::new("/nowhere"),
            &PackageRequest::Audit,
            &[file("build.gradle.kts", kts)],
            Path::new("/tmp/h"),
        )
        .unwrap();
        assert_eq!(
            p.steps[0].args,
            ["--console=plain", "dependencyCheckAnalyze"]
        );
        assert_eq!(
            p.project_output.as_deref(),
            Some("build/reports/dependency-check-report.json")
        );
        let html_only = kts.replace(", \"JSON\"", "");
        assert!(
            plan(
                Path::new("/nowhere"),
                &PackageRequest::Audit,
                &[file("build.gradle.kts", &html_only)],
                Path::new("/tmp/h")
            )
            .is_err()
        );
        let commented = "// id(\"org.owasp.dependencycheck\")\nformat = 'JSON'\n";
        assert!(
            plan(
                Path::new("/nowhere"),
                &PackageRequest::Audit,
                &[file("build.gradle", commented)],
                Path::new("/tmp/h")
            )
            .is_err()
        );
    }

    #[test]
    fn dependency_check_reports_name_their_data_and_what_failed() {
        // Field names as Dependency-Check's JSON report template writes them.
        let report = r#"{
            "reportSchema": "1.1",
            "scanInfo": {"engineVersion": "12.1.0",
                "dataSource": [{"name": "NVD API Last Checked", "timestamp": "2026-12-15T01:00:00"}],
                "analysisExceptions": [{"exception": {"message": "Failed to analyze lib.jar"}}]},
            "dependencies": [
                {"fileName": "commons-text-1.9.jar",
                 "packages": [{"id": "pkg:maven/org.apache.commons/commons-text@1.9", "confidence": "HIGHEST"}],
                 "vulnerabilities": [{"source": "NVD", "name": "CVE-2022-42889", "severity": "CRITICAL",
                    "cvssv3": {"baseScore": 9.8, "baseSeverity": "CRITICAL"},
                    "description": "Apache Commons Text performs variable interpolation",
                    "references": [{"source": "x", "url": "https://nvd.nist.gov/vuln/detail/CVE-2022-42889", "name": "n"}]}]},
                {"fileName": "clean.jar", "packages": [{"id": "pkg:maven/a/clean@1"}]}
            ]
        }"#;
        let r = odc_report(report).unwrap();
        assert_eq!(r.findings.len(), 1);
        let a = &r.findings[0];
        assert_eq!(a.package, "org.apache.commons:commons-text");
        assert_eq!(a.version.as_deref(), Some("1.9"));
        assert_eq!(a.severity, Severity::Critical);
        assert!(a.url.as_deref().unwrap().contains("CVE-2022-42889"));
        assert!(r.source.contains("12.1.0") && r.source.contains("NVD API Last Checked"));
        assert!(!r.is_complete());
        assert_eq!(r.unchecked[0].reason, "Failed to analyze lib.jar");
        assert!(odc_report("{}").is_err());
    }

    #[test]
    fn the_versions_report_reads_wrapped_lines() {
        // Written by hand in the plugin's report shape.
        let report = "The following dependencies in Dependencies have newer versions:\n  com.google.guava:guava ........................ 30.0-jre -> 33.8.0-jre\n  org.example.with.a.very.long.group:and-a-long-artifact-name ...\n                                                        1.0 -> 2.0\n\n";
        let o = maven_updates(report);
        assert_eq!(o.len(), 2);
        assert_eq!(o[0].current.as_deref(), Some("30.0-jre"));
        assert_eq!(
            o[1].name,
            "org.example.with.a.very.long.group:and-a-long-artifact-name"
        );
        assert_eq!(o[1].latest.as_deref(), Some("2.0"));
    }
}
