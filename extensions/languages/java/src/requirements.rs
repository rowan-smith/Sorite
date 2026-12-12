//! What a Java project needs from the toolchain service, read
//! statically: jenv's `.java-version`, SDKMAN's `.sdkmanrc`, Maven's
//! compiler release and toolchains declaration, and Gradle's
//! `JavaLanguageVersion.of(..)`, as written. Maven and Gradle are never
//! run. `.tool-versions` and mise files are shared and read by the
//! registry.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
use ide_toolchains::requirements::read::{
    Parsed, ProjectReader, first_line, project, version_or_prefix,
};
use ide_toolchains::requirements::{Comparator, Constraint, Op};

/// Files whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File(".java-version"),
    RootMarker::File(".sdkmanrc"),
    RootMarker::File("pom.xml"),
    RootMarker::File("build.gradle"),
    RootMarker::File("build.gradle.kts"),
];

/// `.java-version` and `.sdkmanrc` (nearest first).
pub fn read_version_files(reader: &mut ProjectReader) {
    reader.nearest(&[".java-version"], java_version);
    reader.nearest(&[".sdkmanrc"], sdkmanrc);
}

/// The build files of the project folder.
pub fn read_manifests(reader: &mut ProjectReader) {
    reader.here("pom.xml", pom);
    reader.here("build.gradle", gradle);
    reader.here("build.gradle.kts", gradle);
}

/// jenv's `.java-version` (`17`, `21.0.2`, `temurin64-21.0.2`).
fn java_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let version = line.rsplit('-').next().unwrap_or(line);
    let constraint =
        version_or_prefix(version).ok_or_else(|| format!("`{line}` is not a Java version"))?;
    Ok(vec![project("java", constraint, file, text, line)])
}

/// SDKMAN's `.sdkmanrc`: `java=21.0.2-tem`, `maven=3.9.6`, `gradle=8.5`.
fn sdkmanrc(file: &Path, text: &str) -> Parsed {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let tool = match name.trim() {
            "java" => "java",
            "maven" => "maven",
            "gradle" => "gradle",
            _ => continue,
        };
        let version = value.trim().split('-').next().unwrap_or("");
        let constraint =
            version_or_prefix(version).ok_or_else(|| format!("`{line}` is not a version"))?;
        out.push(project(tool, constraint, file, text, line));
    }
    Ok(out)
}

/// Maven: `maven.compiler.release` (or `source`), and the toolchains
/// plugin's `<jdk><version>` range, as declared.
fn pom(file: &Path, text: &str) -> Parsed {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for name in [
        "maven.compiler.release",
        "maven.compiler.source",
        "maven.compiler.target",
    ] {
        if let Some(node) = doc.descendants().find(|n| n.has_tag_name(name)) {
            let value = node.text().unwrap_or("").trim();
            let constraint = if value.contains("${") {
                Constraint::Unresolved("the release is a property".into())
            } else {
                // Release 17 compiles with any JDK from 17 on.
                let v = value.trim_start_matches("1.");
                version_or_prefix(v)
                    .map(|_| Constraint::Range(vec![vec![Comparator::new(Op::Ge, v)]]))
                    .ok_or_else(|| format!("`{value}` is not a Java release"))?
            };
            out.push(project("java", constraint, file, text, value));
            break;
        }
    }
    if let Some(jdk) = doc.descendants().find(|n| n.has_tag_name("jdk"))
        && let Some(version) = jdk.children().find(|n| n.has_tag_name("version"))
    {
        let value = version.text().unwrap_or("").trim();
        let constraint =
            maven_range(value).ok_or_else(|| format!("`{value}` is not a version range"))?;
        out.push(project("java", constraint, file, text, value));
    }
    Ok(out)
}

/// Maven ranges: `17`, `[17,)`, `[11,18)`, `(,21]`.
fn maven_range(text: &str) -> Option<Constraint> {
    let t = text.trim();
    if !t.starts_with(['[', '(']) {
        return version_or_prefix(t).map(|_| Constraint::Prefix(t.into()));
    }
    let inclusive_low = t.starts_with('[');
    let inclusive_high = t.ends_with(']');
    let inner = &t[1..t.len().checked_sub(1)?];
    let (low, high) = inner.split_once(',').unwrap_or((inner, inner));
    let mut all = Vec::new();
    if !low.trim().is_empty() {
        all.push(Comparator::new(
            if inclusive_low { Op::Ge } else { Op::Gt },
            low.trim(),
        ));
    }
    if !high.trim().is_empty() {
        all.push(Comparator::new(
            if inclusive_high { Op::Le } else { Op::Lt },
            high.trim(),
        ));
    }
    (!all.is_empty()).then_some(Constraint::Range(vec![all]))
}

/// Gradle's toolchain declaration `JavaLanguageVersion.of(17)`, as
/// written (the build is never run).
pub(crate) fn gradle(file: &Path, text: &str) -> Parsed {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r#"JavaLanguageVersion\.of\(\s*"?([^)"\s]+)"?\s*\)"#).expect("valid")
    });
    let Some(c) = re.captures(text) else {
        return Ok(Vec::new());
    };
    let value = &c[1];
    let constraint = match version_or_prefix(value) {
        Some(_) => Constraint::Prefix(value.into()),
        None => Constraint::Unresolved("the language version is computed by the build".into()),
    };
    Ok(vec![project("java", constraint, file, text, &c[0])])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admits(c: &Constraint, v: &str) -> bool {
        c.admits(Some(v))
    }

    #[test]
    fn maven_ranges_bound_both_ends() {
        let upto = maven_range("(,21]").unwrap();
        assert!(admits(&upto, "21") && !admits(&upto, "22"));
        let between = maven_range("[11,18)").unwrap();
        assert!(admits(&between, "11") && admits(&between, "17.0.9") && !admits(&between, "18"));
        assert_eq!(maven_range("17"), Some(Constraint::Prefix("17".into())));
    }
}
