//! Language identification.

use std::path::Path;

pub use ide_contracts::{IconTone, LanguageIcon};

use crate::formats;

use crate::lsp::ServerConfig;
use crate::provider::LanguageProviders;
use crate::syntax::GrammarId;

pub use ide_language_api::{DefinitionSource, LanguageId, PLAIN_TEXT};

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
    /// File-type icon, when the language or its contribution names one;
    /// frontends draw a generic icon otherwise.
    pub icon: Option<LanguageIcon>,
    /// Classification rules from the language's contribution (NF-R13):
    /// which files get which roles. Empty for built-ins.
    pub classify: Vec<ide_contracts::appearance::ClassifyRule>,
    /// Comment tokens for comment toggling (P4-023), as the language's
    /// contribution declares them; `None` when it declares none.
    pub comments: Option<CommentSyntax>,
}

impl LanguageDefinition {
    /// The comment tokens as a decoration provider reads them.
    pub fn comment_marks(&self) -> ide_contracts::decorations::Comments<'_> {
        let marks = self.comments.as_ref();
        ide_contracts::decorations::Comments {
            line: marks.and_then(|m| m.line.as_deref()),
            block: marks
                .and_then(|m| m.block.as_ref())
                .map(|(open, close)| (open.as_str(), close.as_str())),
        }
    }
}

/// A language's comment tokens: `//` and `/* */` for Rust.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentSyntax {
    pub line: Option<String>,
    pub block: Option<(String, String)>,
}

impl CommentSyntax {
    fn of(line: Option<&str>, block: Option<(&str, &str)>) -> Self {
        Self {
            line: line.map(str::to_owned),
            block: block.map(|(a, b)| (a.to_owned(), b.to_owned())),
        }
    }
}

/// The comment tokens of a supporting format (`None`: it has none).
fn supporting_comments(id: &str) -> Option<CommentSyntax> {
    match id {
        formats::ids::JSONC => Some(CommentSyntax::of(Some("//"), Some(("/*", "*/")))),
        formats::ids::YAML
        | formats::ids::TOML
        | formats::ids::GITIGNORE
        | formats::ids::GITATTRIBUTES
        | formats::ids::GITCONFIG
        | formats::ids::EDITORCONFIG => Some(CommentSyntax::of(Some("#"), None)),
        formats::ids::MARKDOWN => Some(CommentSyntax::of(None, Some(("<!--", "-->")))),
        _ => None,
    }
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
/// A supporting format: id, name, grammar and icon (badge, tone).
type Supporting = (
    &'static str,
    &'static str,
    Option<GrammarId>,
    Option<(&'static str, IconTone)>,
);

const SUPPORTING: [Supporting; 11] = [
    (
        formats::ids::JSON,
        "JSON",
        Some(GrammarId::Json),
        Some(("{}", IconTone::Yellow)),
    ),
    (
        formats::ids::JSONC,
        "JSON with Comments",
        Some(GrammarId::Json),
        Some(("{}", IconTone::Yellow)),
    ),
    (
        formats::ids::YAML,
        "YAML",
        Some(GrammarId::Yaml),
        Some(("YML", IconTone::Purple)),
    ),
    (
        formats::ids::TOML,
        "TOML",
        Some(GrammarId::Toml),
        Some(("TML", IconTone::Muted)),
    ),
    (
        formats::ids::MARKDOWN,
        "Markdown",
        Some(GrammarId::Markdown),
        Some(("M↓", IconTone::Blue)),
    ),
    (
        formats::ids::GITIGNORE,
        "Ignore File",
        None,
        Some(("GIT", IconTone::Muted)),
    ),
    (
        formats::ids::GITATTRIBUTES,
        "Git Attributes",
        None,
        Some(("GIT", IconTone::Muted)),
    ),
    (
        formats::ids::GITCONFIG,
        "Git Config",
        None,
        Some(("GIT", IconTone::Muted)),
    ),
    (formats::ids::EDITORCONFIG, "EditorConfig", None, None),
    (formats::ids::YARN_LOCK, "Yarn Lockfile", None, None),
    (formats::ids::GRADLE_LOCK, "Gradle Lockfile", None, None),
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
                icon: None,
                classify: Vec::new(),
                comments: None,
            }],
        }
    }

    /// Registry with the languages that are always present: plain text
    /// and the supporting file formats. Programming languages (Rust, C#,
    /// Python, Java, JavaScript and TypeScript) are bundled extensions so
    /// they can be turned off independently.
    pub fn with_builtins() -> Self {
        let mut registry = Self::empty();
        for (id, name, grammar, icon) in SUPPORTING {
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
                    icon: icon.map(|(badge, tone)| {
                        LanguageIcon::new(badge, tone).expect("built-in icons are valid")
                    }),
                    classify: Vec::new(),
                    comments: supporting_comments(id),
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
        let begins = |name: &String| {
            name.strip_suffix('*')
                .is_some_and(|start| file_name.len() > start.len() && file_name.starts_with(start))
        };
        if let Some(language) = self
            .languages
            .iter()
            .find(|l| l.file_names.iter().any(begins))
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

    /// The built-ins plus JavaScript and TypeScript as the bundled
    /// extension contributes them.
    fn with_web() -> LanguageRegistry {
        let mut registry = LanguageRegistry::with_builtins();
        for (id, name, extensions, grammar) in [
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
        ] {
            registry
                .register(LanguageDefinition {
                    id: LanguageId::new(id),
                    name: name.into(),
                    extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
                    file_names: Vec::new(),
                    grammar: Some(grammar),
                    server: None,
                    providers: LanguageProviders::default(),
                    source: DefinitionSource::Extension("sorite.javascript".into()),
                    icon: None,
                    classify: Vec::new(),
                    comments: None,
                })
                .unwrap();
        }
        registry
    }

    #[test]
    fn programming_languages_are_extensions_and_text_is_the_fallback() {
        let bare = LanguageRegistry::with_builtins();
        assert!(
            bare.detect(Path::new("src/main.rs")).id.is_plain_text(),
            "Rust is a bundled extension, not a built-in"
        );
        assert!(
            bare.detect(Path::new("a.ts")).id.is_plain_text(),
            "TypeScript is a bundled extension too"
        );
        let registry = with_web();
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
        let mut registry = with_web();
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
                icon: None,
                classify: Vec::new(),
                comments: None,
            })
            .unwrap();
        assert_eq!(
            registry.detect(Path::new("Cargo.lock")).id.as_str(),
            "lockish",
            "a contributed exact file name wins over the built-in classification"
        );
    }

    #[test]
    fn a_name_with_anything_after_it_comes_after_whole_names() {
        let named = |id: &str, extensions: &[&str], names: &[&str]| LanguageDefinition {
            id: LanguageId::new(id),
            name: id.into(),
            extensions: extensions.iter().map(|e| (*e).into()).collect(),
            file_names: names.iter().map(|n| (*n).into()).collect(),
            grammar: None,
            server: None,
            providers: LanguageProviders::default(),
            source: DefinitionSource::Extension("example".into()),
            icon: None,
            classify: Vec::new(),
            comments: None,
        };
        let mut registry = LanguageRegistry::with_builtins();
        let recipe = named("recipe", &["recipe"], &["Recipe", "Recipe.*"]);
        registry.register(recipe).unwrap();
        registry
            .register(named("exact", &[], &["Recipe.lock"]))
            .unwrap();
        for (name, language) in [
            ("Recipe", "recipe"),
            ("Recipe.dev", "recipe"),
            // Before the extension: this one is no JSON.
            ("Recipe.json", "recipe"),
            ("Recipe.lock", "exact"),
            ("web.recipe", "recipe"),
            ("Recipe.", "plaintext"),
            ("Recipes.json", "json"),
        ] {
            let found = registry.detect(Path::new(name)).id.as_str();
            assert_eq!(found, language, "{name}");
        }
    }

    #[test]
    fn supporting_formats_are_built_in_and_detected() {
        let registry = with_web();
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
