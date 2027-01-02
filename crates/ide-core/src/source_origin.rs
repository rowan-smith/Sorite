//! Where a source file comes from (P4-012): the workspace, a generated
//! source folder, or a dependency (a package cache, an installed library,
//! a toolchain's own sources).
//!
//! Navigation can land in any of them. A dependency's source outside every
//! open folder is read-only: Sorite never edits or saves a package cache.
//! A dependency vendored inside the workspace (`node_modules`, a virtual
//! environment) and generated sources stay editable, with a marker that
//! says what they are.
//!
//! Classification reads the path and the project model only (no file
//! system access), so it is cheap enough for every edit. Generated
//! sources come from the project model's source sets (provider facts);
//! the generator input is named only when the file itself names it.

use std::path::{Component, Path, PathBuf};

use crate::Ide;
use crate::documents::DocumentId;

/// Lines of a generated file read for the name of its input.
const INPUT_SCAN_LINES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceOrigin {
    /// In an open folder.
    Workspace,
    /// In a source folder the project model marks as generated.
    Generated,
    /// A package or library source: `kind` names where it lives.
    Dependency {
        kind: &'static str,
        /// Outside every open folder: never edited or saved here.
        read_only: bool,
    },
    /// Outside every open folder, and not a known dependency location.
    Outside,
}

impl SourceOrigin {
    pub fn read_only(&self) -> bool {
        matches!(
            self,
            SourceOrigin::Dependency {
                read_only: true,
                ..
            }
        )
    }

    /// A short marker for an editor or a result row; `None` for workspace
    /// sources.
    pub fn label(&self) -> Option<String> {
        match self {
            SourceOrigin::Workspace => None,
            SourceOrigin::Generated => Some("generated".into()),
            SourceOrigin::Dependency {
                kind,
                read_only: true,
            } => Some(format!("{kind}, read-only")),
            SourceOrigin::Dependency { kind, .. } => Some((*kind).to_owned()),
            SourceOrigin::Outside => Some("outside the workspace".into()),
        }
    }
}

/// Known dependency locations, as runs of folder names (compared without
/// case).
const LOCATIONS: &[(&[&str], &str)] = &[
    (&[".cargo", "registry", "src"], "Rust crate"),
    (&[".cargo", "git", "checkouts"], "Rust crate"),
    (&[".rustup", "toolchains"], "Rust toolchain source"),
    (&[".m2", "repository"], "Maven artifact"),
    (&[".gradle", "caches"], "Gradle dependency"),
    (&[".nuget", "packages"], "NuGet package"),
    (&["go", "pkg", "mod"], "Go module"),
    (&["node_modules"], "npm package"),
    (&["site-packages"], "Python package"),
    (&["dist-packages"], "Python package"),
    (&[".venv"], "Python environment"),
];

/// The dependency location `path` is in, if it is in a known one.
pub fn dependency_kind(path: &Path) -> Option<&'static str> {
    let names: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    // The innermost match wins (a crate's vendored node_modules is npm).
    let mut best: Option<(usize, &'static str)> = None;
    for (run, kind) in LOCATIONS {
        if run.len() > names.len() {
            continue;
        }
        for start in 0..=names.len() - run.len() {
            // The file itself is not a folder of the run.
            if start + run.len() >= names.len() {
                break;
            }
            if names[start..start + run.len()]
                .iter()
                .zip(run.iter())
                .all(|(a, b)| a == b)
                && best.is_none_or(|(at, _)| start > at)
            {
                best = Some((start, kind));
            }
        }
    }
    best.map(|(_, kind)| kind)
}

impl Ide {
    /// Where `path` comes from (no file system access).
    pub fn source_origin(&self, path: &Path) -> SourceOrigin {
        let inside = self.roots().iter().any(|r| path.starts_with(r.root()));
        let dependency = dependency_kind(path);
        match (inside, dependency) {
            (true, Some(kind)) => SourceOrigin::Dependency {
                kind,
                read_only: false,
            },
            (true, None) => {
                if self.project_model().file_classification(path) == Some("role.generated") {
                    SourceOrigin::Generated
                } else {
                    SourceOrigin::Workspace
                }
            }
            (false, Some(kind)) => SourceOrigin::Dependency {
                kind,
                read_only: true,
            },
            (false, None) => SourceOrigin::Outside,
        }
    }

    /// Whether the open document is a source Sorite does not edit (a
    /// dependency outside every open folder, or a file that Generated Code
    /// Explorer lists).
    pub fn is_read_only(&self, id: DocumentId) -> bool {
        self.documents.get(&id).is_some_and(|d| {
            !d.untitled
                && (self.source_origin(&d.path).read_only() || self.is_listed_generated(&d.path))
        })
    }

    /// The input a generated document was made from, when the document
    /// names it in its first lines (`source: api.proto`, `Generated from
    /// schema.graphql`) and that file exists in an open folder. Reads the
    /// file system: call it once per document, not every frame.
    pub fn generator_input(&self, id: DocumentId) -> Option<PathBuf> {
        let doc = self.documents.get(&id)?;
        if self.source_origin(&doc.path) != SourceOrigin::Generated {
            return None;
        }
        let head: Vec<String> = (0..INPUT_SCAN_LINES.min(doc.text.len_lines()))
            .filter_map(|i| doc.text.line(i).map(|l| l.to_string()))
            .collect();
        let named = head.iter().find_map(|line| input_named(line))?;
        let named = Path::new(&named);
        let mut candidates = Vec::new();
        if named.is_absolute() {
            candidates.push(named.to_path_buf());
        } else {
            if let Some(dir) = doc.path.parent() {
                candidates.push(dir.join(named));
            }
            if let Some(project) = self.project_context_for(&doc.path) {
                candidates.push(project.root.join(named));
            }
            candidates.extend(self.roots().iter().map(|r| r.root().join(named)));
        }
        candidates.into_iter().take(8).find(|c| {
            !c.components().any(|p| p == Component::ParentDir)
                && self.roots().iter().any(|r| c.starts_with(r.root()))
                && c.is_file()
        })
    }
}

/// The input file a generated file's header line names, if any.
fn input_named(line: &str) -> Option<String> {
    let line = line
        .trim()
        .trim_start_matches(['/', '#', '*', '-', ';', '!', '<'])
        .trim();
    let lower = line.to_lowercase();
    let rest = ["source:", "generated from ", "generated by protoc from "]
        .iter()
        .find_map(|p| lower.starts_with(p).then(|| &line[p.len()..]))?;
    let name = rest
        .split_whitespace()
        .next()?
        .trim_matches(['"', '\'', '`', '.', ',', ';', ':']);
    (!name.is_empty() && name.len() <= 260 && name.contains('.')).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_locations_are_named_by_the_innermost_folder() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(
            dependency_kind(&p("/home/a/.cargo/registry/src/index/serde-1.0/src/lib.rs")),
            Some("Rust crate")
        );
        assert_eq!(
            dependency_kind(&p("/home/a/.cargo/registry/src/x/node_modules/y/index.js")),
            Some("npm package")
        );
        assert_eq!(
            dependency_kind(&p("C:/Users/A/.nuget/packages/newtonsoft.json/13.0.1/x.cs")),
            Some("NuGet package")
        );
        assert_eq!(dependency_kind(&p("/work/app/src/main.rs")), None);
        // A file named like a location is not in one.
        assert_eq!(dependency_kind(&p("/work/node_modules")), None);
    }

    #[test]
    fn generator_inputs_are_read_from_header_lines() {
        assert_eq!(
            input_named("// source: api/cart.proto"),
            Some("api/cart.proto".into())
        );
        assert_eq!(
            input_named("# Generated from schema.graphql. Do not edit."),
            Some("schema.graphql".into())
        );
        assert_eq!(input_named("// <auto-generated/>"), None);
        assert_eq!(input_named("fn main() {}"), None);
    }
}
