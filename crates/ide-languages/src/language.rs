//! Language identification.

use std::fmt;
use std::path::Path;

use crate::formats;
use std::sync::Arc;

use crate::lsp::ServerConfig;
use crate::provider::LanguageProviders;
use crate::syntax::GrammarId;

/// Stable identifier of a language, e.g. `rust` or `typescript`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LanguageId(Arc<str>);

impl LanguageId {
    pub fn new(id: &str) -> Self {
        Self(Arc::from(id))
    }

    pub fn plain_text() -> Self {
        Self::new(PLAIN_TEXT)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_plain_text(&self) -> bool {
        &*self.0 == PLAIN_TEXT
    }
}

impl fmt::Display for LanguageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub const PLAIN_TEXT: &str = "plaintext";

/// Everything the IDE knows about a language. Built-in languages and
/// extension-contributed languages use the same structure.
#[derive(Debug, Clone)]
pub struct LanguageDefinition {
    pub id: LanguageId,
    pub name: String,
    /// File extensions without the dot, compared case-insensitively.
    pub extensions: Vec<String>,
    /// Exact file names such as `Cargo.lock`.
    pub file_names: Vec<String>,
    /// Built-in Tree-sitter grammar used for syntax classification.
    pub grammar: Option<GrammarId>,
    /// Language server that provides semantic capabilities, if any.
    pub server: Option<ServerConfig>,
    /// Providers named by the contribution, by role (empty for built-ins).
    pub providers: LanguageProviders,
    /// Where the definition came from, for diagnostics and the UI.
    pub source: DefinitionSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinitionSource {
    BuiltIn,
    Extension(String),
}

/// Maps paths to languages. Later registrations do not override earlier
/// ones for the same extension; conflicts are reported.
#[derive(Debug, Clone)]
pub struct LanguageRegistry {
    languages: Vec<LanguageDefinition>,
}

impl Default for LanguageRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistrationError {
    #[error("language `{0}` is already registered")]
    DuplicateId(String),
    #[error("file extension `.{extension}` is already mapped to `{existing}`")]
    ExtensionConflict { extension: String, existing: String },
}

/// Supporting formats that are always present (data, configuration and
/// documentation files every project has).
const SUPPORTING: [(&str, &str, Option<GrammarId>); 11] = [
    (formats::ids::JSON, "JSON", Some(GrammarId::Json)),
    (
        formats::ids::JSONC,
        "JSON with Comments",
        Some(GrammarId::Json),
    ),
    (formats::ids::YAML, "YAML", Some(GrammarId::Yaml)),
    (formats::ids::TOML, "TOML", Some(GrammarId::Toml)),
    (
        formats::ids::MARKDOWN,
        "Markdown",
        Some(GrammarId::Markdown),
    ),
    (formats::ids::GITIGNORE, "Ignore File", None),
    (formats::ids::GITATTRIBUTES, "Git Attributes", None),
    (formats::ids::GITCONFIG, "Git Config", None),
    (formats::ids::EDITORCONFIG, "EditorConfig", None),
    (formats::ids::YARN_LOCK, "Yarn Lockfile", None),
    (formats::ids::GRADLE_LOCK, "Gradle Lockfile", None),
];

impl LanguageRegistry {
    /// Registry with no languages except plain text.
    pub fn empty() -> Self {
        Self {
            languages: vec![LanguageDefinition {
                id: LanguageId::plain_text(),
                name: "Plain Text".into(),
                extensions: vec!["txt".into()],
                file_names: Vec::new(),
                grammar: None,
                server: None,
                providers: LanguageProviders::default(),
                source: DefinitionSource::BuiltIn,
            }],
        }
    }

    /// Registry with the languages that are always present: plain text,
    /// TypeScript and JavaScript. Rust, C# and Python are bundled extensions
    /// so they can be turned off independently.
    pub fn with_builtins() -> Self {
        let mut registry = Self::empty();
        let builtins = [
            (
                "typescript",
                "TypeScript",
                &["ts", "mts", "cts"][..],
                GrammarId::TypeScript,
            ),
            (
                "typescriptreact",
                "TypeScript JSX",
                &["tsx"][..],
                GrammarId::Tsx,
            ),
            (
                "javascript",
                "JavaScript",
                &["js", "mjs", "cjs", "jsx"][..],
                GrammarId::JavaScript,
            ),
        ];
        for (id, name, extensions, grammar) in builtins {
            registry
                .register(LanguageDefinition {
                    id: LanguageId::new(id),
                    name: name.into(),
                    extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
                    file_names: Vec::new(),
                    grammar: Some(grammar),
                    server: None,
                    providers: LanguageProviders::default(),
                    source: DefinitionSource::BuiltIn,
                })
                .expect("built-in languages do not conflict");
        }
        for (id, name, grammar) in SUPPORTING {
            let extensions = formats::EXTENSIONS
                .iter()
                .find(|(l, _)| *l == id)
                .map(|(_, e)| e.iter().map(|e| (*e).to_owned()).collect())
                .unwrap_or_default();
            registry
                .register(LanguageDefinition {
                    id: LanguageId::new(id),
                    name: name.into(),
                    extensions,
                    file_names: Vec::new(),
                    grammar,
                    server: None,
                    providers: LanguageProviders::default(),
                    source: DefinitionSource::BuiltIn,
                })
                .expect("built-in languages do not conflict");
        }
        registry
    }

    /// Add a language. Rejects duplicate ids and extension conflicts so a
    /// later contribution can never silently hijack an existing mapping.
    pub fn register(&mut self, definition: LanguageDefinition) -> Result<(), RegistrationError> {
        if self.get(&definition.id).is_some() {
            return Err(RegistrationError::DuplicateId(definition.id.to_string()));
        }
        for extension in &definition.extensions {
            if let Some(existing) = self.by_extension(extension) {
                return Err(RegistrationError::ExtensionConflict {
                    extension: extension.clone(),
                    existing: existing.id.to_string(),
                });
            }
        }
        self.languages.push(definition);
        Ok(())
    }

    /// Replace the language server of an existing language (used by profiles
    /// and tests to point at a different binary).
    pub fn set_server(&mut self, id: &LanguageId, server: Option<ServerConfig>) -> bool {
        match self.languages.iter_mut().find(|l| &l.id == id) {
            Some(language) => {
                language.server = server;
                true
            }
            None => false,
        }
    }

    pub fn get(&self, id: &LanguageId) -> Option<&LanguageDefinition> {
        self.languages.iter().find(|l| &l.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &LanguageDefinition> {
        self.languages.iter()
    }

    fn by_extension(&self, extension: &str) -> Option<&LanguageDefinition> {
        self.languages.iter().find(|l| {
            l.extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
        })
    }

    /// Identify the language of `path` from its file name, path
    /// conventions of the supporting formats and extension. Falls back to
    /// plain text; never inspects file contents (see [`Self::detect_with_head`]).
    pub fn detect(&self, path: &Path) -> &LanguageDefinition {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if let Some(language) = self
            .languages
            .iter()
            .find(|l| l.file_names.iter().any(|n| n == file_name))
        {
            return language;
        }
        if let Some(language) =
            formats::classify(path).and_then(|c| self.get(&LanguageId::new(c.language)))
        {
            return language;
        }
        path.extension()
            .and_then(|e| e.to_str())
            .and_then(|extension| self.by_extension(extension))
            .unwrap_or_else(|| self.plain_text())
    }

    /// Like [`Self::detect`], and when that finds nothing, a bounded look
    /// at the first bytes of the file (a shebang, `%YAML`, a JSON value).
    /// Only languages that are registered are returned.
    pub fn detect_with_head(&self, path: &Path, head: &str) -> &LanguageDefinition {
        let detected = self.detect(path);
        if !detected.id.is_plain_text() || path.extension().is_some_and(|e| e == "txt") {
            return detected;
        }
        formats::sniff(head)
            .and_then(|id| self.get(&LanguageId::new(id)))
            .unwrap_or(detected)
    }

    pub fn plain_text(&self) -> &LanguageDefinition {
        self.languages
            .iter()
            .find(|l| l.id.is_plain_text())
            .expect("plain text is always registered")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_builtin_languages_and_falls_back_to_plain_text() {
        let registry = LanguageRegistry::with_builtins();
        assert!(
            registry.detect(Path::new("src/main.rs")).id.is_plain_text(),
            "Rust is a bundled extension, not a built-in"
        );
        assert_eq!(
            registry.detect(Path::new("a/b.TS")).id.as_str(),
            "typescript"
        );
        assert_eq!(
            registry.detect(Path::new("App.tsx")).id.as_str(),
            "typescriptreact"
        );
        assert_eq!(
            registry.detect(Path::new("index.mjs")).id.as_str(),
            "javascript"
        );
        assert!(registry.detect(Path::new("README")).id.is_plain_text());
        assert!(
            registry
                .detect(Path::new("notes.unknown"))
                .id
                .is_plain_text()
        );
    }

    #[test]
    fn rejects_conflicting_registrations() {
        let mut registry = LanguageRegistry::with_builtins();
        let mut def = registry.plain_text().clone();
        def.id = LanguageId::new("other");
        def.extensions = vec!["TS".into()];
        assert_eq!(
            registry.register(def.clone()),
            Err(RegistrationError::ExtensionConflict {
                extension: "TS".into(),
                existing: "typescript".into()
            })
        );
        def.id = LanguageId::new("javascript");
        assert!(matches!(
            registry.register(def),
            Err(RegistrationError::DuplicateId(_))
        ));
    }

    #[test]
    fn file_name_mapping_takes_precedence() {
        let mut registry = LanguageRegistry::with_builtins();
        registry
            .register(LanguageDefinition {
                id: LanguageId::new("lockish"),
                name: "Lock".into(),
                extensions: vec!["lockish".into()],
                file_names: vec!["Cargo.lock".into()],
                grammar: None,
                server: None,
                providers: LanguageProviders::default(),
                source: DefinitionSource::Extension("example".into()),
            })
            .unwrap();
        assert_eq!(
            registry.detect(Path::new("Cargo.lock")).id.as_str(),
            "lockish",
            "a contributed exact file name wins over the built-in classification"
        );
    }

    #[test]
    fn supporting_formats_are_built_in_and_detected() {
        let registry = LanguageRegistry::with_builtins();
        let id = |p: &str| registry.detect(Path::new(p)).id.as_str().to_owned();
        assert_eq!(id("package.json"), "json");
        assert_eq!(id("tsconfig.json"), "jsonc");
        assert_eq!(id("x.code-workspace"), "jsonc");
        assert_eq!(id(".github/ci.yml"), "yaml");
        assert_eq!(id("Cargo.toml"), "toml");
        assert_eq!(id("Cargo.lock"), "toml");
        assert_eq!(id("README.md"), "markdown");
        assert_eq!(id(".gitignore"), "gitignore");
        assert_eq!(id(".editorconfig"), "editorconfig");
        assert_eq!(id("yarn.lock"), "yarnlock");
        assert_eq!(
            registry.get(&LanguageId::new("jsonc")).unwrap().grammar,
            Some(GrammarId::Json)
        );
        let with = |p: &str, head: &str| {
            registry
                .detect_with_head(Path::new(p), head)
                .id
                .as_str()
                .to_owned()
        };
        assert_eq!(with("bin/tool", "#!/usr/bin/env node\n"), "javascript");
        assert_eq!(
            with("bin/tool", "#!/usr/bin/env python3\n"),
            "plaintext",
            "Python is not registered here"
        );
        assert_eq!(with("data", "{\"a\": 1}"), "json");
        assert_eq!(
            with("notes.txt", "{\"a\": 1}"),
            "plaintext",
            "an explicit .txt stays text"
        );
        assert_eq!(with("a.ts", "{}"), "typescript");
    }
}
