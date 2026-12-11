//! Compiler listings (Phase 3 024), part of the `artifacts` subsystem.
//!
//! A listing is what a compiler makes of one source file: assembly, LLVM
//! IR or Rust MIR, in a debug or a release profile. It is opened like an
//! inspected artifact (one read-only document, functions as symbols,
//! source anchors), so navigation, search and staleness work the same.
//!
//! Making one runs a compiler, so it is an explicit request that needs
//! the workspace's `WorkspaceExecution` trust and a compiler the toolchain
//! service resolves. The compiler reads the source where it is, writes
//! the listing to its standard output (nothing else is emitted), works in
//! a private temporary folder and runs under the subsystem's deadline,
//! cancel token and output limit. Nothing compiled is executed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ide_artifacts_native::ListingKind;
use ide_artifacts_native::listing::FunctionChange;

use crate::Ide;
use crate::artifacts::{ArtifactEntry, ArtifactId, DocumentView, INSPECT_ACCESS, MAX_DIFFERENCES};

/// The provider id shown for listings.
pub(crate) const LISTING_PROVIDER: &str = "sorite.artifacts/listing";

/// Longest `Cargo.toml` read for the edition.
const MAX_MANIFEST: u64 = 256 * 1024;

/// Optimisation profile of a listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildProfile {
    /// No optimisation, full debug information.
    Debug,
    /// Optimised, with line information kept.
    Release,
}

impl BuildProfile {
    pub fn label(self) -> &'static str {
        match self {
            BuildProfile::Debug => "debug",
            BuildProfile::Release => "release",
        }
    }
}

/// What listing to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListingRequest {
    pub kind: ListingKind,
    pub profile: BuildProfile,
}

impl ListingRequest {
    pub fn new(kind: ListingKind, profile: BuildProfile) -> Self {
        Self { kind, profile }
    }

    pub fn label(self) -> String {
        format!("{}, {}", self.kind.label(), self.profile.label())
    }
}

/// The source languages a listing can be made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceLanguage {
    Rust,
    C,
    Cpp,
}

impl SourceLanguage {
    fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "rs" => SourceLanguage::Rust,
            "c" => SourceLanguage::C,
            "cc" | "cpp" | "cxx" | "c++" => SourceLanguage::Cpp,
            _ => return None,
        })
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

/// A compile the artifacts subsystem runs (resolved on the owner thread).
#[derive(Debug, Clone)]
pub(crate) struct Compile {
    pub(crate) request: ListingRequest,
    /// The compiler's tool id (`rustc`, `clang`, `gcc`).
    pub(crate) tool: String,
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) env: Vec<(String, String)>,
    /// Environment prefixes the compiler keeps.
    pub(crate) prefixes: &'static [&'static str],
    pub(crate) title: String,
    pub(crate) facts: Vec<(String, String)>,
}

/// The compiler's arguments for `request` (the source path is absolute,
/// so the listing records where it is).
fn arguments(
    language: SourceLanguage,
    tool: &str,
    source: &Path,
    request: ListingRequest,
    edition: &str,
    text: &str,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    let mut push = |a: &str| args.push(a.into());
    match language {
        SourceLanguage::Rust => {
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("listing");
            let name: String = stem
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let name = if name.starts_with(|c: char| c.is_ascii_digit()) || name.is_empty() {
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
            match request.profile {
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
            push(match request.kind {
                ListingKind::Assembly => "--emit=asm=-",
                ListingKind::LlvmIr => "--emit=llvm-ir=-",
                ListingKind::Mir => "--emit=mir=-",
            });
        }
        SourceLanguage::C | SourceLanguage::Cpp => {
            push("-S");
            push("-g");
            push(match request.profile {
                BuildProfile::Debug => "-O0",
                BuildProfile::Release => "-O2",
            });
            if request.kind == ListingKind::LlvmIr {
                push("-emit-llvm");
            }
            if tool == "gcc" && language == SourceLanguage::Cpp {
                push("-xc++");
            }
            push("-o");
            push("-");
        }
    }
    args.push(source.as_os_str().to_owned());
    args
}

/// The Rust edition of the package that holds `source`: the nearest
/// `Cargo.toml` up to the folder root, or 2021.
fn rust_edition(root: &Path, source: &Path) -> String {
    let mut folder = source.parent();
    while let Some(dir) = folder {
        if !dir.starts_with(root) {
            break;
        }
        let manifest = dir.join("Cargo.toml");
        let small = std::fs::symlink_metadata(&manifest)
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_MANIFEST);
        if small {
            let edition = std::fs::read_to_string(&manifest)
                .ok()
                .and_then(|t| t.parse::<toml::Table>().ok())
                .and_then(|t| {
                    t.get("package")?
                        .get("edition")?
                        .as_str()
                        .map(str::to_owned)
                });
            if let Some(edition) =
                edition.filter(|e| e.len() == 4 && e.bytes().all(|b| b.is_ascii_digit()))
            {
                return edition;
            }
            if std::fs::read_to_string(&manifest).is_ok() {
                // A manifest without an edition (or a workspace one).
                break;
            }
        }
        folder = dir.parent();
    }
    "2021".into()
}

impl Ide {
    /// Listing kinds a compiler can make of `source`, by its language
    /// (none for other files). Whether the compiler is installed is known
    /// only when the listing is made.
    pub fn listing_kinds(&self, source: &Path) -> Vec<ListingKind> {
        match SourceLanguage::of(source) {
            Some(SourceLanguage::Rust) => {
                vec![ListingKind::Assembly, ListingKind::LlvmIr, ListingKind::Mir]
            }
            Some(_) => vec![ListingKind::Assembly, ListingKind::LlvmIr],
            None => Vec::new(),
        }
    }

    /// Compile `source` (a Rust, C or C++ file inside an open folder) to
    /// the listing `request` asks for, in the background. It opens as an
    /// artifact with one document; read it with [`Ide::artifact`]. Asking
    /// again for an open listing compiles it again. Refused without
    /// `WorkspaceExecution` trust or a resolved compiler.
    pub fn generate_listing(
        &mut self,
        source: &Path,
        request: ListingRequest,
    ) -> Result<ArtifactId, String> {
        if source
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("the path must not contain `..`".into());
        }
        let (root, source) = self
            .owner_root_respelled(source)
            .map(|(w, p)| (w.root().to_path_buf(), p))
            .ok_or("the file is outside the open folders")?;
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&source),
        )
        .map_err(|e| crate::access::reason(&e))?;
        let language = SourceLanguage::of(&source)
            .ok_or("listings are made from Rust, C and C++ source files")?;
        let compilers = language.compilers(request.kind);
        if compilers.is_empty() {
            return Err(format!(
                "a C or C++ compiler does not write {}",
                request.kind.label()
            ));
        }
        self.authorize_in(crate::trust::Permission::WorkspaceExecution, &source)
            .map_err(|why| {
                format!(
                    "making a listing runs the compiler, which this workspace may not do yet: {why}"
                )
            })?;
        let mut missing = Vec::new();
        let mut found = None;
        for tool in compilers {
            match self.resolve_service_tool(
                tool,
                ide_toolchains::requirements::Constraint::Any,
                "compiler listing",
            ) {
                Ok((installation, env)) => {
                    found = Some((*tool, installation, env));
                    break;
                }
                Err(why) => missing.push(format!("{tool}: {why}")),
            }
        }
        let (tool, installation, env) = found.ok_or_else(|| {
            format!(
                "no compiler for this listing was found.\n\n{}",
                missing.join("\n\n")
            )
        })?;
        // Rust: the crate type and the edition come from the source and
        // its package (the text is read bounded; a large file is a lib).
        let (edition, text) = if language == SourceLanguage::Rust {
            let text = std::fs::symlink_metadata(&source)
                .ok()
                .filter(|m| m.is_file() && m.len() <= 4 * 1024 * 1024)
                .and_then(|_| std::fs::read_to_string(&source).ok())
                .unwrap_or_default();
            (rust_edition(&root, &source), text)
        } else {
            (String::new(), String::new())
        };
        let args = arguments(language, tool, &source, request, &edition, &text);
        let name = source
            .file_name()
            .map_or_else(|| "source".into(), |n| n.to_string_lossy().into_owned());
        let mut facts = vec![
            ("Source".to_owned(), name.clone()),
            ("Listing".to_owned(), request.kind.label().to_owned()),
            ("Profile".to_owned(), request.profile.label().to_owned()),
            (
                "Compiler".to_owned(),
                match &installation.version {
                    Some(v) => format!("{tool} {v}"),
                    None => tool.to_owned(),
                },
            ),
        ];
        if language == SourceLanguage::Rust {
            facts.push(("Edition".into(), edition.clone()));
        }
        let compile = Compile {
            request,
            tool: tool.to_owned(),
            program: installation.executable,
            args,
            env,
            prefixes: match language {
                SourceLanguage::Rust => &["CARGO_", "RUSTUP_"],
                _ => &[],
            },
            title: format!("{name} ({})", request.label()),
            facts,
        };
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        let id = artifacts.open_listing(&mut cx, root, source, compile)?;
        if artifacts.entry(id).is_some_and(ArtifactEntry::busy) {
            self.notify_artifact(id);
        }
        Ok(id)
    }

    /// Functions whose instruction counts differ between two listings of
    /// the same kind (for example debug and release): `None` where a
    /// function is absent (inlined or removed).
    pub fn compare_listings(
        &self,
        before: ArtifactId,
        after: ArtifactId,
    ) -> Result<Vec<FunctionChange>, String> {
        let get = |id| -> Result<(ListingKind, &str), String> {
            let entry: &ArtifactEntry = self.artifacts.entry(id).ok_or("no such listing")?;
            let request = entry
                .listing
                .ok_or("only listings can be compared this way")?;
            match entry.document(ide_artifacts_native::listing::LISTING_KEY) {
                Some(DocumentView::Ready(document)) => Ok((request.kind, document.text.as_str())),
                _ => Err("both listings must be made first".into()),
            }
        };
        let (kind, old) = get(before)?;
        let (other, new) = get(after)?;
        if kind != other {
            return Err("compare two listings of the same kind".into());
        }
        Ok(ide_artifacts_native::listing::compare(
            kind,
            old,
            new,
            MAX_DIFFERENCES,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_arguments_pick_the_crate_type_and_profile() {
        let args = arguments(
            SourceLanguage::Rust,
            "rustc",
            Path::new("/w/src/2d-shapes.rs"),
            ListingRequest::new(ListingKind::Mir, BuildProfile::Release),
            "2024",
            "pub fn f() {}",
        );
        let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into()).collect();
        assert_eq!(
            args,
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
                "/w/src/2d-shapes.rs"
            ]
        );
    }

    #[test]
    fn c_family_arguments_write_to_standard_output() {
        let args = arguments(
            SourceLanguage::Cpp,
            "gcc",
            Path::new("/w/a.cpp"),
            ListingRequest::new(ListingKind::Assembly, BuildProfile::Debug),
            "",
            "",
        );
        let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into()).collect();
        assert_eq!(args, ["-S", "-g", "-O0", "-xc++", "-o", "-", "/w/a.cpp"]);
        assert!(SourceLanguage::C.compilers(ListingKind::Mir).is_empty());
        assert_eq!(SourceLanguage::C.compilers(ListingKind::LlvmIr), ["clang"]);
    }

    #[test]
    fn the_edition_comes_from_the_nearest_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("app/src")).unwrap();
        std::fs::write(
            root.join("app/Cargo.toml"),
            "[package]\nname = \"app\"\nedition = \"2024\"\n",
        )
        .unwrap();
        assert_eq!(rust_edition(root, &root.join("app/src/main.rs")), "2024");
        assert_eq!(rust_edition(root, &root.join("loose.rs")), "2021");
    }
}
