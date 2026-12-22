//! Razor components and pages by convention: `@page "/route"` routes of
//! `.razor` and `.cshtml` files. Razor's own language service (the Roslyn
//! language server's Razor extension, MIT) is not integrated: it needs
//! the host process ADR 0108 proposes, so markup, C# in markup and
//! component parameters get no semantic support yet.

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput, clip, package_version,
};
use ide_language_api::relations::utf16_column;

pub const ID: &str = "sorite.dotnet.razor";

const SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Razor components (Blazor) and pages",
    versions: &["8", "9", "10", "11"],
    kinds: &[FactKind::Component],
    extensions: &["razor", "cshtml"],
    file_names: &[],
    project_files: &[],
    rules: &[],
};

#[derive(Debug, Default)]
pub struct Razor;

impl FrameworkModule for Razor {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let sdk = super::sdk(project).unwrap_or_default();
        if sdk.eq_ignore_ascii_case("Microsoft.NET.Sdk.BlazorWebAssembly")
            || sdk.eq_ignore_ascii_case("Microsoft.NET.Sdk.Razor")
        {
            return Some(super::detected_with_runtime(
                project,
                format!("Sdk=\"{sdk}\""),
                false,
            ));
        }
        if let Some(version) = package_version(project, "Microsoft.AspNetCore.Components") {
            return Some(Detected {
                evidence: "PackageReference Microsoft.AspNetCore.Components.*".into(),
                version: version
                    .and_then(|v| v.split('.').next().map(str::to_owned))
                    .or_else(|| super::dotnet_major(project)),
                needs_facts: false,
            });
        }
        // A web project may or may not have components or pages.
        sdk.eq_ignore_ascii_case("Microsoft.NET.Sdk.Web")
            .then(|| super::detected_with_runtime(project, format!("Sdk=\"{sdk}\""), true))
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if input.text.len() > super::syntax::MAX_SOURCE {
            return;
        }
        let component = input
            .file_name()
            .rsplit_once('.')
            .map_or(input.file_name(), |(stem, _)| stem)
            .to_owned();
        let mut in_comment = false;
        for (n, line) in input.text.lines().enumerate() {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            // Razor comments `@* … *@` may span lines.
            let mut rest = line;
            let mut visible = String::new();
            loop {
                if in_comment {
                    match rest.find("*@") {
                        Some(end) => {
                            visible.extend(std::iter::repeat_n(' ', end + 2));
                            rest = &rest[end + 2..];
                            in_comment = false;
                        }
                        None => break,
                    }
                } else {
                    match rest.find("@*") {
                        Some(start) => {
                            visible.push_str(&rest[..start]);
                            rest = &rest[start..];
                            in_comment = true;
                        }
                        None => {
                            visible.push_str(rest);
                            break;
                        }
                    }
                }
            }
            let trimmed = visible.trim_start();
            let Some(after) = trimmed.strip_prefix("@page") else {
                continue;
            };
            if !after.starts_with([' ', '\t', '"']) {
                continue;
            }
            let after = after.trim_start();
            let Some(route) = after
                .strip_prefix('"')
                .and_then(|r| r.split_once('"'))
                .map(|(route, _)| route)
            else {
                continue;
            };
            let at = visible.len() - trimmed.len();
            let character = utf16_column(line, at.min(line.len()));
            out.push(FrameworkFact {
                kind: FactKind::Component,
                name: clip(route),
                detail: component.clone(),
                line: n as u32,
                character,
                link: Some(FactLink::Here {
                    name: component.clone(),
                    line: 0,
                    character: 0,
                }),
                basis: Basis::Convention,
                module: ID,
                group: None,
            });
        }
    }
}
