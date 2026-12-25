//! What an extension knows about a project's files (format 6, P4-035):
//! schemas for the files it names, and run configurations to start from.
//!
//! Both are data. A schema is a file of the package or one Sorite already
//! has, never an address to download from. A run template fills the form
//! a person edits and saves; nothing runs before that, and then under the
//! same trust and execution rules as a configuration they wrote.

use serde::Deserialize;

use crate::manifest::{Manifest, plain};

/// Most file patterns of one schema.
pub const MAX_SCHEMA_PATTERNS: usize = 32;
/// Longest file pattern, in bytes.
pub const MAX_SCHEMA_PATTERN: usize = 200;
/// Largest schema file of a package, in bytes.
pub const MAX_SCHEMA_FILE: usize = 1024 * 1024;
/// Most arguments of a run template.
pub const MAX_TEMPLATE_ARGS: usize = 64;
/// Most environment entries of a run template.
pub const MAX_TEMPLATE_ENV: usize = 32;
/// Longest argument, path or value of a run template, in characters.
pub const MAX_TEMPLATE_VALUE: usize = 1024;

/// A JSON Schema for the JSON, YAML and TOML files it names. The person's
/// own associations, the project's and the built-in ones come first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaContribution {
    pub id: String,
    pub label: String,
    /// Patterns as in `[schemas] associations`: without `/` they match
    /// the file's name, with one the path inside the workspace folder.
    pub files: Vec<String>,
    pub schema: SchemaSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SchemaSource {
    /// A `.json` file, relative to the extension's folder.
    File(String),
    /// The id of a schema Sorite has.
    Bundled(String),
}

/// What a run template starts. Projects a language extension discovers
/// offer their own builds and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunTemplateKind {
    /// A source program, run or debugged by its language.
    Launch,
    /// A command.
    Custom,
}

/// A run configuration offered under Add Configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunTemplateContribution {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type")]
    pub kind: RunTemplateKind,
    /// The program: relative to the folder, or for a command also a name
    /// on PATH.
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Relative to the folder.
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: Vec<TemplateEnv>,
    /// A requirement such as `node>=20`.
    #[serde(default)]
    pub toolchain: Option<String>,
}

/// An environment entry: a value, or the name of a secret the person
/// sets on their computer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateEnv {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub secret: Option<String>,
}

/// Why `pattern` cannot name an extension's files.
fn pattern_problem(pattern: &str) -> Option<&'static str> {
    if pattern.is_empty() || pattern.len() > MAX_SCHEMA_PATTERN {
        return Some("a pattern is 1 to 200 bytes");
    }
    if pattern.contains('\\')
        || pattern.chars().any(char::is_control)
        || pattern.split('/').any(|p| p == "..")
        || pattern.starts_with('/')
    {
        return Some("a pattern uses `/`, stays inside the folder and has no `..`");
    }
    // `*`, `**/*` or `*.json` would claim files the extension knows
    // nothing about.
    let named = pattern
        .split('/')
        .map(|part| match part.strip_prefix('*') {
            Some(rest) if rest.matches('.').count() <= 1 => "",
            _ => part,
        })
        .any(|part| part.chars().any(char::is_alphanumeric));
    if !named {
        return Some("a pattern names a file or folder, not only an extension");
    }
    None
}

/// Problems of the schemas and run templates: key path, kind, id and
/// message. Ids and duplicates are checked with every other kind's.
pub(crate) fn problems(m: &Manifest) -> Vec<(String, &'static str, String, String)> {
    let mut out = Vec::new();
    for (i, s) in m.contributes.schemas.iter().enumerate() {
        let mut bad = |field: String, message: &str| {
            let path = format!("contributes.schemas.{i}.{field}");
            out.push((path, "schema", s.id.clone(), message.to_owned()));
        };
        if !plain(&s.label, 256) {
            bad("label".into(), "this is one line of at most 256 characters");
        }
        if s.files.is_empty() || s.files.len() > MAX_SCHEMA_PATTERNS {
            bad("files".into(), "a schema names 1 to 32 patterns");
        }
        for (j, pattern) in s.files.iter().take(MAX_SCHEMA_PATTERNS).enumerate() {
            if let Some(why) = pattern_problem(pattern) {
                bad(format!("files.{j}"), why);
            }
        }
        match &s.schema {
            SchemaSource::File(path) => {
                if !path.ends_with(".json") || !crate::package::is_package_path(path) {
                    bad(
                        "schema.file".into(),
                        "this is a `.json` file inside the extension's folder",
                    );
                }
            }
            SchemaSource::Bundled(id) => {
                if !plain(id, 128) || id.contains(['/', ':']) {
                    bad(
                        "schema.bundled".into(),
                        "this is the id of a built-in schema",
                    );
                }
            }
        }
    }
    for (i, t) in m.contributes.run_templates.iter().enumerate() {
        let mut bad = |field: String, message: &str| {
            let path = format!("contributes.run_templates.{i}.{field}");
            out.push((path, "run template", t.id.clone(), message.to_owned()));
        };
        if !plain(&t.title, 128) {
            bad("title".into(), "this is one line of at most 128 characters");
        }
        if !t.description.is_empty() && !plain(&t.description, MAX_TEMPLATE_VALUE) {
            bad(
                "description".into(),
                "this is one line of at most 1024 characters",
            );
        }
        // What is shown in the form must be what runs: no control or
        // direction-changing characters anywhere.
        let mut value = |field: String, text: &str| {
            if !plain(text, MAX_TEMPLATE_VALUE) {
                bad(field, "this is one line of at most 1024 characters");
            }
        };
        value("program".into(), &t.program);
        for (j, arg) in t.args.iter().take(MAX_TEMPLATE_ARGS).enumerate() {
            value(format!("args.{j}"), arg);
        }
        for (field, text) in [("cwd", &t.cwd), ("toolchain", &t.toolchain)] {
            if let Some(text) = text {
                value(field.into(), text);
            }
        }
        for (j, e) in t.env.iter().take(MAX_TEMPLATE_ENV).enumerate() {
            for text in [Some(&e.name), e.value.as_ref(), e.secret.as_ref()]
                .into_iter()
                .flatten()
            {
                value(format!("env.{j}"), text);
            }
        }
        if t.args.len() > MAX_TEMPLATE_ARGS {
            bad("args".into(), "at most 64 arguments");
        }
        if t.env.len() > MAX_TEMPLATE_ENV {
            bad("env".into(), "at most 32 entries");
        }
        for (j, e) in t.env.iter().take(MAX_TEMPLATE_ENV).enumerate() {
            if e.value.is_some() == e.secret.is_some() {
                bad(
                    format!("env.{j}"),
                    "an entry has a `value` or a `secret`, not both",
                );
            }
        }
    }
    out
}
