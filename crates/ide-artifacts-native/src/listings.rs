//! The listing provider for Rust, C and C++ (Phase 3 024): assembly,
//! LLVM IR and Rust MIR from `rustc`, `clang` or `gcc`, written to the
//! compiler's standard output.

use ide_artifacts::{
    ArtifactError, BuildProfile, FunctionChange, Inspection, Limits, ListingInput, ListingKindInfo,
    ListingOutput, ListingPlan, ListingProvider, ListingRequest, ToolArg, VirtualDocument,
};

use crate::listing::{self, ListingKind};

/// The source languages a listing can be made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceLanguage {
    Rust,
    C,
    Cpp,
}

impl SourceLanguage {
    fn of(file_name: &str) -> Option<Self> {
        let (_, extension) = file_name.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "rs" => SourceLanguage::Rust,
            "c" => SourceLanguage::C,
            "cc" | "cpp" | "cxx" | "c++" => SourceLanguage::Cpp,
            _ => return None,
        })
    }

    fn kinds(self) -> &'static [ListingKind] {
        match self {
            SourceLanguage::Rust => &[ListingKind::Assembly, ListingKind::LlvmIr, ListingKind::Mir],
            _ => &[ListingKind::Assembly, ListingKind::LlvmIr],
        }
    }

    /// Compilers to try, best first.
    fn compilers(self, kind: ListingKind) -> &'static [&'static str] {
        match (self, kind) {
            (SourceLanguage::Rust, _) => &["rustc"],
            // GCC writes no LLVM IR; neither writes MIR.
            (_, ListingKind::Mir) => &[],
            (_, ListingKind::LlvmIr) => &["clang"],
            (_, ListingKind::Assembly) => &["clang", "gcc"],
        }
    }
}

/// The `edition` of a `Cargo.toml`'s `[package]` table, when it is a
/// literal year.
fn edition_of(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "edition" {
            let value = value.trim().trim_matches(['"', '\'']);
            if value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit()) {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// The compiler's arguments (`Input` is the absolute source path, so the
/// listing records where it is).
fn arguments(
    language: SourceLanguage,
    tool: &str,
    file_name: &str,
    kind: ListingKind,
    profile: BuildProfile,
    edition: &str,
    text: &str,
) -> Vec<ToolArg> {
    let mut args: Vec<ToolArg> = Vec::new();
    let mut push = |a: &str| args.push(ToolArg::Text(a.to_owned()));
    match language {
        SourceLanguage::Rust => {
            let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
            let name: String = stem
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let name = if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
                format!("c_{name}")
            } else {
                name
            };
            push("--edition");
            push(edition);
            push("--crate-type");
            push(if text.contains("fn main(") {
                "bin"
            } else {
                "lib"
            });
            push("--crate-name");
            push(&name);
            match profile {
                BuildProfile::Debug => {
                    push("-Copt-level=0");
                    push("-Cdebuginfo=2");
                }
                BuildProfile::Release => {
                    push("-Copt-level=3");
                    push("-Cdebuginfo=line-tables-only");
                }
            }
            // One codegen unit: the whole listing in one stream.
            push("-Ccodegen-units=1");
            push(match kind {
                ListingKind::Assembly => "--emit=asm=-",
                ListingKind::LlvmIr => "--emit=llvm-ir=-",
                ListingKind::Mir => "--emit=mir=-",
            });
        }
        SourceLanguage::C | SourceLanguage::Cpp => {
            push("-S");
            push("-g");
            push(match profile {
                BuildProfile::Debug => "-O0",
                BuildProfile::Release => "-O2",
            });
            if kind == ListingKind::LlvmIr {
                push("-emit-llvm");
            }
            if tool == "gcc" && language == SourceLanguage::Cpp {
                push("-xc++");
            }
            push("-o");
            push("-");
        }
    }
    args.push(ToolArg::Input);
    args
}

/// Rust, C and C++ listings.
#[derive(Debug, Default)]
pub struct NativeListings;

impl NativeListings {
    pub fn new() -> Self {
        Self
    }
}

impl ListingProvider for NativeListings {
    fn id(&self) -> &str {
        "compiler"
    }

    fn label(&self) -> &str {
        "Compiler listing"
    }

    fn kinds(&self, file_name: &str) -> Vec<ListingKindInfo> {
        SourceLanguage::of(file_name)
            .map(|l| {
                l.kinds()
                    .iter()
                    .map(|k| ListingKindInfo {
                        id: k.id().into(),
                        label: k.label().into(),
                        profiles: true,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn context_files(&self, file_name: &str) -> Vec<String> {
        match SourceLanguage::of(file_name) {
            Some(SourceLanguage::Rust) => vec!["Cargo.toml".into()],
            _ => Vec::new(),
        }
    }

    fn plan(&self, input: &ListingInput<'_>) -> Result<Vec<ListingPlan>, String> {
        let language = SourceLanguage::of(input.file_name)
            .ok_or("listings are made from Rust, C and C++ source files")?;
        let kind = ListingKind::from_id(&input.request.kind)
            .filter(|k| language.kinds().contains(k))
            .ok_or_else(|| {
                format!(
                    "a {} file has no `{}` listing",
                    input.file_name, input.request.kind
                )
            })?;
        let edition = input
            .context
            .iter()
            .find(|(name, _)| name == "Cargo.toml")
            .and_then(|(_, text)| edition_of(text))
            .unwrap_or_else(|| "2021".into());
        Ok(language
            .compilers(kind)
            .iter()
            .map(|tool| {
                let mut facts = vec![
                    ("Listing".to_owned(), kind.label().to_owned()),
                    (
                        "Profile".to_owned(),
                        input.request.profile.label().to_owned(),
                    ),
                ];
                let mut env_prefixes = Vec::new();
                if language == SourceLanguage::Rust {
                    facts.push(("Edition".into(), edition.clone()));
                    env_prefixes = vec!["RUSTUP_".into(), "CARGO_".into()];
                }
                ListingPlan {
                    tool: (*tool).into(),
                    args: arguments(
                        language,
                        tool,
                        input.file_name,
                        kind,
                        input.request.profile,
                        &edition,
                        input.text,
                    ),
                    env_prefixes,
                    facts,
                }
            })
            .collect())
    }

    fn read(
        &self,
        request: &ListingRequest,
        output: ListingOutput,
        limits: &Limits,
    ) -> Result<(Inspection, VirtualDocument), ArtifactError> {
        let kind = ListingKind::from_id(&request.kind)
            .ok_or_else(|| ArtifactError::Unsupported(format!("no `{}` listing", request.kind)))?;
        Ok(listing::inspection(
            kind,
            output.text,
            output.truncated,
            output.title,
            output.facts,
            limits,
        ))
    }

    fn compare(&self, kind: &str, before: &str, after: &str, limit: usize) -> Vec<FunctionChange> {
        match ListingKind::from_id(kind) {
            Some(kind) => listing::compare(kind, before, after, limit),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(args: &[ToolArg]) -> Vec<String> {
        args.iter()
            .map(|a| match a {
                ToolArg::Text(t) => t.clone(),
                ToolArg::Input => "<source>".into(),
            })
            .collect()
    }

    #[test]
    fn rust_plans_pick_the_crate_type_edition_and_profile() {
        let request = ListingRequest::new("mir", BuildProfile::Release);
        let context = [(
            "Cargo.toml".to_owned(),
            "[package]\nname = \"x\"\nedition = \"2024\"\n[dependencies]\nedition = \"1\"\n"
                .to_owned(),
        )];
        let plans = NativeListings
            .plan(&ListingInput {
                file_name: "2d-shapes.rs",
                request: &request,
                text: "pub fn f() {}",
                context: &context,
            })
            .unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(
            texts(&plans[0].args),
            [
                "--edition",
                "2024",
                "--crate-type",
                "lib",
                "--crate-name",
                "c_2d_shapes",
                "-Copt-level=3",
                "-Cdebuginfo=line-tables-only",
                "-Ccodegen-units=1",
                "--emit=mir=-",
                "<source>"
            ]
        );
    }

    #[test]
    fn c_family_plans_write_to_standard_output() {
        let request = ListingRequest::new("assembly", BuildProfile::Debug);
        let plans = NativeListings
            .plan(&ListingInput {
                file_name: "a.cpp",
                request: &request,
                text: "",
                context: &[],
            })
            .unwrap();
        let tools: Vec<&str> = plans.iter().map(|p| p.tool.as_str()).collect();
        assert_eq!(tools, ["clang", "gcc"]);
        assert_eq!(
            texts(&plans[1].args),
            ["-S", "-g", "-O0", "-xc++", "-o", "-", "<source>"]
        );
        // C has no MIR; other files have no listings.
        let mir = ListingRequest::new("mir", BuildProfile::Debug);
        assert!(
            NativeListings
                .plan(&ListingInput {
                    file_name: "a.c",
                    request: &mir,
                    text: "",
                    context: &[]
                })
                .is_err()
        );
        assert!(NativeListings.kinds("Cargo.toml").is_empty());
        assert_eq!(NativeListings.kinds("a.c").len(), 2);
    }
}
