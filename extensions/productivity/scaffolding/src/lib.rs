//! Project and File Templates (`sorite.scaffolding`, P4E-039): the first
//! catalogue, templates that a person wrote as files, and what a project
//! [suggests](suggest) for their questions. The form of a template is
//! [`ide_language_api::blueprints`]; the host asks, shows and writes.

pub mod suggest;

use std::sync::{Arc, LazyLock};

use ide_language_api::blueprints::{
    Blueprint, FORMAT, MAX_ANSWER, Parameter, ParameterKind, TemplateFile,
};
use ide_language_api::project_templates::{
    MAX_FILE_BYTES, ProjectTemplate, Scaffold, TemplateProvider,
};

/// The local id of the provider.
pub const PROVIDER: &str = "catalogue";
/// Largest template file that is read, in bytes.
pub const MAX_TEMPLATE_BYTES: usize = 1024 * 1024;

macro_rules! catalogue {
    ($($name:literal),* $(,)?) => {
        &[$(include_str!(concat!("../templates/", $name, ".toml"))),*]
    };
}

const FILES: &[&str] = catalogue![
    "csharp-type",
    "csharp-service",
    "csharp-controller",
    "csharp-test",
    "java-type",
    "java-test",
    "typescript-class",
    "typescript-test",
    "python-class",
    "python-package",
    "python-test",
    "rust-module",
    "rust-integration-test",
    "cpp-class",
    "c-header",
    "csharp-project",
    "java-maven",
    "typescript-node",
    "python-project",
    "cpp-cmake",
];

static CATALOGUE: LazyLock<Vec<Arc<Blueprint>>> = LazyLock::new(|| {
    FILES
        .iter()
        .filter_map(|text| {
            let read = parse(text);
            debug_assert!(read.is_ok(), "{read:?}");
            read.ok().map(Arc::new)
        })
        .collect()
});

/// The templates that come with Sorite, read when they are first asked for.
#[derive(Debug, Default, Clone, Copy)]
pub struct Catalogue;

impl TemplateProvider for Catalogue {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn label(&self) -> &str {
        "Sorite"
    }

    fn templates(&self) -> Vec<ProjectTemplate> {
        Vec::new()
    }

    fn scaffold(&self, _template: &str, _name: &str) -> Result<Scaffold, String> {
        Err("no such template".into())
    }

    fn blueprints(&self) -> Vec<Arc<Blueprint>> {
        CATALOGUE.clone()
    }
}

/// Read a template file, and check it. Its files' lines end in `\n`, also
/// when the template's own end in `\r\n`.
///
/// # Errors
///
/// What is wrong with it, for its author.
pub fn parse(text: &str) -> Result<Blueprint, String> {
    if text.len() > MAX_TEMPLATE_BYTES {
        return Err(format!("it is larger than {MAX_TEMPLATE_BYTES} bytes"));
    }
    let mut read: Blueprint = toml::from_str(text).map_err(|e| {
        let line = e
            .span()
            .and_then(|s| text.get(..s.start))
            .map(|t| t.matches('\n').count() + 1);
        match line {
            Some(line) => format!("line {line}: {}", e.message()),
            None => e.message().to_owned(),
        }
    })?;
    // The template's own line ends say how it was saved or checked out, not
    // how the new file should end its lines.
    for file in &mut read.files {
        if file.text.contains("\r\n") {
            file.text = file.text.replace("\r\n", "\n");
        }
    }
    read.check()?;
    Ok(read)
}

fn part_of_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// `text` with the word `word` as `{{name}}`, and signs that would be read
/// as a question written so that they are not.
fn with_question(text: &str, word: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    let mut before = None;
    while let Some(next) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix(word)
            && !part_of_word(before)
            && !part_of_word(after.chars().next())
        {
            out.push_str("{{name}}");
            before = word.chars().next_back();
            rest = after;
        } else if let Some(after) = rest.strip_prefix("{{") {
            out.push_str("{{open}}");
            before = Some('{');
            rest = after;
        } else {
            out.push(next);
            before = Some(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    out
}

/// A template made from a file that is there: its name becomes a question,
/// also where the text says it.
///
/// # Errors
///
/// When the file is too large, or its name cannot be asked for.
pub fn from_file(file: &str, text: &str, language: Option<&str>) -> Result<String, String> {
    if text.len() > MAX_FILE_BYTES {
        return Err(format!("the file is larger than {MAX_FILE_BYTES} bytes"));
    }
    let stem = file.split('.').next().unwrap_or_default();
    if stem.is_empty() || stem.chars().count() > MAX_ANSWER {
        return Err("the name of the file cannot be a question".into());
    }
    let mut ask = Parameter {
        id: "name".into(),
        label: "Name".into(),
        ..Parameter::default()
    };
    if ask.refuse(stem).is_some() {
        ask.kind = ParameterKind::Text;
    }
    let ending = &file[stem.len()..];
    let made = Blueprint {
        format: FORMAT,
        id: String::new(),
        name: format!("Like {file}").chars().take(60).collect(),
        description: format!("Made from {file}.").chars().take(200).collect(),
        version: "1.0".into(),
        languages: language.map(str::to_owned).into_iter().collect(),
        open: Some(format!("{{{{name}}}}{ending}")),
        parameters: vec![ask],
        files: vec![TemplateFile {
            path: format!("{{{{name}}}}{ending}"),
            when: None,
            text: with_question(text, stem),
        }],
        ..Blueprint::default()
    };
    made.check()?;
    write(&made)
}

/// A template as a file.
///
/// # Errors
///
/// None that a template in order can have.
pub fn write(blueprint: &Blueprint) -> Result<String, String> {
    toml::to_string_pretty(blueprint).map_err(|e| e.to_string())
}
