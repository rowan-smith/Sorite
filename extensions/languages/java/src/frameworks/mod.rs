//! Java framework modules (P4-021): Spring (Spring Boot) and Jakarta
//! Persistence (JPA, Hibernate). Facts are read from Java syntax
//! (Tree-sitter) by the frameworks' conventions, never resolved by a
//! compiler, so every fact is [`Basis::Convention`].
//!
//! [`Basis::Convention`]: ide_language_api::frameworks::Basis::Convention

pub mod jpa;
pub mod spring;
pub(crate) mod syntax;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use ide_language_api::frameworks::{FrameworkModule, ProjectInput};

/// The modules this language contributes.
pub fn modules() -> Vec<Arc<dyn FrameworkModule>> {
    vec![Arc::new(spring::Spring), Arc::new(jpa::Jpa)]
}

/// Build files detection reads in a module's folder.
pub(crate) const BUILD_FILES: &[&str] = &["pom.xml", "build.gradle.kts", "build.gradle"];

/// The build file's text, if it was read.
pub(crate) fn build_text<'a>(project: &ProjectInput<'a>) -> Option<&'a str> {
    project.file.map(|(_, t)| t)
}

/// The version of a Maven or Gradle dependency, plugin or parent whose
/// artifact (or plugin id) is `artifact`, as written; `${…}` properties
/// are not followed. `Some(None)` when it is named without a version.
pub(crate) fn build_version(text: &str, artifact: &str) -> Option<Option<String>> {
    // Maven: <artifactId>artifact</artifactId> then a <version> in the
    // same element.
    let tag = format!("<artifactId>{artifact}</artifactId>");
    if let Some(at) = text.find(&tag) {
        let open = text[..at].rfind('<').unwrap_or(0);
        let before = &text[..at];
        let element_start = ["<parent>", "<dependency>", "<plugin>"]
            .iter()
            .filter_map(|t| before.rfind(t))
            .max()
            .unwrap_or(open);
        let rest = &text[element_start..];
        let end = ["</parent>", "</dependency>", "</plugin>"]
            .iter()
            .filter_map(|t| rest.find(t))
            .min()
            .unwrap_or(rest.len());
        let element = &rest[..end];
        let version = element.find("<version>").and_then(|v| {
            let after = &element[v + "<version>".len()..];
            after.find('<').map(|e| after[..e].trim().to_owned())
        });
        return Some(version.filter(|v| !v.starts_with("${")));
    }
    // Gradle: id("org.springframework.boot") version "3.4.0", or
    // "group:artifact:version" coordinates.
    for (at, _) in text.match_indices(artifact) {
        let line_end = text[at..].find('\n').map_or(text.len(), |e| at + e);
        let line = &text[at..line_end];
        let after = &line[artifact.len()..];
        if let Some(rest) = after.strip_prefix(':') {
            let version: String = rest
                .chars()
                .take_while(|c| !matches!(c, '"' | '\'' | ')' | ' '))
                .collect();
            return Some((!version.is_empty() && !version.starts_with('$')).then_some(version));
        }
        if let Some(v) = after.find("version") {
            let quoted = &after[v + "version".len()..];
            let quoted = quoted.trim_start().trim_start_matches('(');
            let quote = quoted.chars().next();
            if let Some(q @ ('"' | '\'')) = quote {
                let inner = &quoted[1..];
                if let Some(end) = inner.find(q) {
                    return Some(Some(inner[..end].to_owned()));
                }
            }
        }
        if after.starts_with(['"', '\'', ')']) {
            return Some(None);
        }
    }
    None
}

pub(crate) fn major(version: &str) -> Option<String> {
    ide_language_api::frameworks::major_of(version)
}
