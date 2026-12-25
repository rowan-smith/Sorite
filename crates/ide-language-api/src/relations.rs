//! Cross-language relations (P4-015): edges between files or symbols in
//! different languages, each with a kind, a confidence and its evidence.
//!
//! A relation provider reads one file at a time and reports **anchors**:
//! the places that refer across a boundary (the *source* end: a generated
//! declaration, a project reference in a build file) and the places that
//! can be referred to (the *target* end: a contract declaration, a
//! project). It runs no process, reads no other file and resolves nothing
//! beyond its own file, so the host can index it like any other syntax
//! fact. The host joins anchors of the same kind and key into edges at
//! query time, and an edge whose key matches more than one target is
//! ambiguous (shown as approximate, never used for an automated change).
//!
//! Heuristic providers (names matched without metadata) must say so in
//! their [`RelationSpec`]; the host runs them only when the person turns
//! them on, and labels their results.

use std::fmt;

/// What a relation says, across a language boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RelationKind {
    /// A generated file names the file it was generated from (a header
    /// such as `// source: api.proto`, or a generator's naming rule).
    GeneratorInput,
    /// A declaration in a contract file (protobuf, FlatBuffers, Thrift) and
    /// the declarations generated from it, linked through the generated
    /// file's metadata.
    ContractBinding,
    /// A build file refers to another project (a Cargo path dependency, an
    /// MSBuild project reference, a Maven module, a CMake subdirectory, an
    /// npm workspace package).
    BuildReference,
    /// A key of the project's configuration files (the target) and the
    /// code that reads it (the source), by a framework's conventions. The
    /// target's `evidence` is the whole key as the framework writes it
    /// (`Smtp:Host`); a value is never reported.
    ConfigBinding,
}

impl RelationKind {
    pub const ALL: [RelationKind; 4] = [
        Self::GeneratorInput,
        Self::ContractBinding,
        Self::BuildReference,
        Self::ConfigBinding,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GeneratorInput => "generator input",
            Self::ContractBinding => "contract binding",
            Self::BuildReference => "build reference",
            Self::ConfigBinding => "configuration binding",
        }
    }

    /// Stable short key, used in stored anchors.
    pub fn key(self) -> &'static str {
        match self {
            Self::GeneratorInput => "input",
            Self::ContractBinding => "contract",
            Self::BuildReference => "build",
            Self::ConfigBinding => "config",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }
}

impl fmt::Display for RelationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Which end of a relation an anchor is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum End {
    /// The place that refers (generated code, a reference in a build file).
    Source,
    /// The place referred to (a contract declaration, a project).
    Target,
}

/// One end of a relation, found in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub kind: RelationKind,
    pub end: End,
    /// What the other end must carry to be joined, ecosystem-prefixed so
    /// unrelated providers never meet (`cargo:crates/core`,
    /// `fbs:Schema.fbs#Field`).
    pub key: String,
    /// The text at the anchor (a declared name, a path as written).
    pub name: String,
    /// Zero-based line and UTF-16 column of `name`'s start.
    pub line: u32,
    pub character: u32,
    /// Why the provider reports it, in words (`// source: api.proto`,
    /// `ProjectReference`).
    pub evidence: String,
    /// The anchor stands for its whole file (a file-level link) rather
    /// than the name at its position.
    pub file_level: bool,
}

/// A declaration of the file being read, as the host's syntax index found
/// it (names unresolved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredName {
    pub name: String,
    /// Whether it declares a type (class, struct, enum, interface, …).
    pub is_type: bool,
    pub line: u32,
    pub character: u32,
}

/// The file a provider reads.
pub struct FileInput<'a> {
    /// Path relative to its folder, `/`-separated.
    pub rel: &'a str,
    pub text: &'a str,
    /// The file's declarations from the host's syntax index, computed on
    /// first call (empty when its language has no declaration query).
    pub declarations: &'a dyn Fn() -> Vec<DeclaredName>,
}

impl fmt::Debug for FileInput<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileInput").field("rel", &self.rel).finish()
    }
}

impl FileInput<'_> {
    /// The file's name (after the last `/`).
    pub fn file_name(&self) -> &str {
        self.rel.rsplit('/').next().unwrap_or(self.rel)
    }

    /// The folder the file is in, relative, `""` at the top.
    pub fn dir(&self) -> &str {
        self.rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
    }
}

/// What a provider reads and reports.
#[derive(Debug, Clone)]
pub struct RelationSpec {
    /// Stable id (`sorite.relations.cargo`), recorded as each edge's
    /// provenance.
    pub id: &'static str,
    pub kinds: &'static [RelationKind],
    /// Extensions it reads (lower case, without the dot).
    pub extensions: &'static [&'static str],
    /// Exact file names it reads (`Cargo.toml`, `CMakeLists.txt`).
    pub file_names: &'static [&'static str],
    /// Matches names without metadata: run only when the person turns
    /// heuristic relations on, and labelled.
    pub heuristic: bool,
}

impl RelationSpec {
    /// Whether it reads the file at `rel`.
    pub fn reads(&self, rel: &str) -> bool {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if self.file_names.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            return true;
        }
        name.rsplit_once('.')
            .is_some_and(|(_, ext)| self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
    }
}

/// A source of cross-language anchors. Pure: the same file always gives
/// the same anchors.
pub trait RelationProvider: Send + Sync + fmt::Debug {
    fn spec(&self) -> &RelationSpec;
    /// Anchors of one file, at most [`MAX_ANCHORS_PER_FILE`] (the host
    /// drops the rest and says so).
    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>);
    /// Whether the caret, after `before` on its line of the file `rel`,
    /// is where a configuration key is written (contract 3.35). The host
    /// then offers the keys the configuration files set.
    fn key_prompt(&self, _rel: &str, _before: &str) -> Option<KeyPrompt> {
        None
    }
}

/// A place where a configuration key is being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPrompt {
    /// Where the typed part begins, as a byte offset into the line.
    pub start: usize,
    /// What the keys offered start with ([`Anchor::key`]).
    pub scope: String,
    pub separator: char,
    /// Leading segments of the whole key that the place implies, left out
    /// of what is inserted (`GetConnectionString` implies one).
    pub implied: usize,
}

/// Lines and UTF-16 columns of ascending byte offsets, in one pass.
#[derive(Debug)]
pub struct Positions<'a> {
    text: &'a str,
    line: u32,
    line_start: usize,
}

impl<'a> Positions<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            line: 0,
            line_start: 0,
        }
    }

    /// The position of byte `at`, which is not before an earlier one.
    pub fn at(&mut self, at: usize) -> (u32, u32) {
        while let Some(end) = self.text[self.line_start..at].find('\n') {
            self.line += 1;
            self.line_start += end + 1;
        }
        let line = &self.text[self.line_start..];
        (self.line, utf16_column(line, at - self.line_start))
    }
}

/// Most anchors kept for one file.
pub const MAX_ANCHORS_PER_FILE: usize = 4096;
/// Longest key or name kept, in bytes.
pub const MAX_ANCHOR_TEXT: usize = 512;

/// `relative`, written in a file in folder `dir` (both relative to the
/// same folder), as a normalised `/`-separated path. `None` when it is
/// absolute, uses variables, or leaves the folder.
pub fn resolve(dir: &str, relative: &str) -> Option<String> {
    let relative = relative.trim();
    if relative.is_empty()
        || relative.contains("$(")
        || relative.contains("${")
        || relative.contains('%')
        || relative.starts_with('/')
        || relative.starts_with('\\')
        || relative.starts_with('~')
        || relative.as_bytes().get(1) == Some(&b':')
    {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in relative.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// The UTF-16 column of byte offset `byte` in `line`.
pub fn utf16_column(line: &str, byte: usize) -> u32 {
    line.get(..byte)
        .unwrap_or(line)
        .chars()
        .map(char::len_utf16)
        .sum::<usize>() as u32
}

/// Keep `s` within [`MAX_ANCHOR_TEXT`] bytes, on a character boundary.
pub fn clip(s: &str) -> String {
    if s.len() <= MAX_ANCHOR_TEXT {
        return s.to_owned();
    }
    let mut end = MAX_ANCHOR_TEXT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_resolve_inside_the_folder_only() {
        assert_eq!(resolve("app", "../core").as_deref(), Some("core"));
        assert_eq!(
            resolve("src/App", "..\\Lib\\Lib.csproj").as_deref(),
            Some("src/Lib/Lib.csproj")
        );
        assert_eq!(resolve("", "./crates/x/").as_deref(), Some("crates/x"));
        assert_eq!(resolve("", "../outside"), None);
        assert_eq!(resolve("a", "$(Root)/x"), None);
        assert_eq!(resolve("a", "${CMAKE_SOURCE_DIR}/x"), None);
        assert_eq!(resolve("a", "/abs"), None);
        assert_eq!(resolve("a", "C:\\x"), None);
    }

    #[test]
    fn specs_read_by_name_or_extension() {
        let spec = RelationSpec {
            id: "t",
            kinds: &[RelationKind::BuildReference],
            extensions: &["csproj"],
            file_names: &["CMakeLists.txt"],
            heuristic: false,
        };
        assert!(spec.reads("a/B.CSPROJ"));
        assert!(spec.reads("x/CMakeLists.txt"));
        assert!(!spec.reads("x/notes.txt"));
        assert_eq!(utf16_column("aé😀b", "aé😀".len()), 4);
        assert!(
            RelationKind::ALL
                .iter()
                .all(|k| RelationKind::from_key(k.key()) == Some(*k))
        );
    }
}
