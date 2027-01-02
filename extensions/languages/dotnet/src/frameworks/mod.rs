//! .NET framework modules (P4-020): ASP.NET Core, dependency injection,
//! Entity Framework Core and Razor components. Facts are read from C# syntax (Tree-sitter) and
//! JSON by the frameworks' conventions, never resolved by the compiler,
//! so every fact is [`Basis::Convention`]. Compiler-backed facts wait for
//! the .NET intelligence host of ADR 0108.

pub mod aspnetcore;
pub mod efcore;
pub mod injection;
pub mod razor;
pub(crate) mod syntax;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use ide_language_api::frameworks::{Detected, FrameworkModule, ProjectInput};

/// The modules this language contributes.
pub fn modules() -> Vec<Arc<dyn FrameworkModule>> {
    vec![
        Arc::new(aspnetcore::AspNetCore),
        Arc::new(injection::Injection),
        Arc::new(efcore::EfCore),
        Arc::new(razor::Razor),
    ]
}

/// The project SDK as written (`Microsoft.NET.Sdk.Web`).
pub(crate) fn sdk(project: &ProjectInput<'_>) -> Option<String> {
    let (_, text) = project.file?;
    let start = text.find("<Project")?;
    let tag = &text[start..];
    let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
    if let Some(sdk) = ide_language_api::frameworks::attribute(tag, "Sdk") {
        return Some(sdk.to_owned());
    }
    // `<Sdk Name="…" />` form.
    let at = text.find("<Sdk ")?;
    let tag = &text[at..];
    let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
    ide_language_api::frameworks::attribute(tag, "Name").map(str::to_owned)
}

/// The major version of the newest .NET target framework (`net10.0` →
/// `10`).
pub(crate) fn dotnet_major(project: &ProjectInput<'_>) -> Option<String> {
    let mut frameworks: Vec<String> = project.target_frameworks.to_vec();
    if frameworks.is_empty()
        && let Some((_, text)) = project.file
    {
        for tag in ["<TargetFramework>", "<TargetFrameworks>"] {
            if let Some(at) = text.find(tag) {
                let rest = &text[at + tag.len()..];
                if let Some(end) = rest.find('<') {
                    frameworks.extend(rest[..end].split(';').map(|s| s.trim().to_owned()));
                }
            }
        }
    }
    frameworks
        .iter()
        .filter_map(|f| {
            let digits = f.strip_prefix("net")?;
            let major = digits.split('.').next()?;
            (digits.contains('.') && !f.contains("standard") && !f.contains("coreapp"))
                .then(|| major.parse::<u32>().ok())
                .flatten()
        })
        .max()
        .map(|m| m.to_string())
}

/// Detection of a framework that ships with the .NET shared framework:
/// its version is the target framework's.
pub(crate) fn detected_with_runtime(
    project: &ProjectInput<'_>,
    evidence: String,
    needs_facts: bool,
) -> Detected {
    Detected {
        version: dotnet_major(project),
        evidence,
        needs_facts,
    }
}
