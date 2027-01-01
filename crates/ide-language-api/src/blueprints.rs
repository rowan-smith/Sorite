//! Blueprints: templates with questions, as data (P4E-039). One makes a new
//! project, or files inside a project that is there. Extensions list them
//! through [`TemplateProvider::blueprints`](crate::project_templates) and a
//! person writes their own as a file.
//!
//! `{{id}}` stands for an answer, and `{{id|pascal}}` for the same in
//! another spelling. `{{#id}}…{{/id}}` is there only when a condition holds,
//! and so can a whole file be. That is all: nothing is computed, read or
//! run, so a template that a stranger wrote can do no more than make the
//! text it shows.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::project_templates::{
    MAX_FILES, MAX_NAME, Scaffold, ScaffoldFile, check_name, check_scaffold,
};

/// The version of the form below.
pub const FORMAT: u32 = 1;
pub const MAX_PARAMETERS: usize = 16;
pub const MAX_CHOICES: usize = 32;
/// Characters of an answer.
pub const MAX_ANSWER: usize = 200;
/// Characters of a name, a description or a hint.
const MAX_LINE: usize = 300;

/// What a person answered, by parameter.
pub type Answers = BTreeMap<String, String>;

/// What a blueprint is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Purpose {
    /// Files inside a folder of a project.
    #[default]
    Files,
    /// A new folder with a project in it. Its `name` is the folder's.
    Project,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Blueprint {
    /// [`FORMAT`].
    pub format: u32,
    /// Unique within its provider. Of a person's own, the file's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    pub description: String,
    /// The version of this template, as its author counts.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// The licence of what it makes, as its author names it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub licence: String,
    pub purpose: Purpose,
    /// Language ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// What is needed to use the result, in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub needs: String,
    /// The file to show first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    #[serde(rename = "parameter", skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    #[serde(rename = "file")]
    pub files: Vec<TemplateFile>,
}

/// A question.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Parameter {
    pub id: String,
    pub label: String,
    pub kind: ParameterKind,
    /// The answer until there is another; of a switch `true` or `false`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default: String,
    /// Of a choice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// May be left empty.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// What the host may look for in the project to suggest an answer
    /// (`csharp-namespace`). One that it does not know suggests nothing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suggest: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ParameterKind {
    /// A name in code: letters, digits and `_`, no digit first.
    #[default]
    Name,
    /// Names with dots between them: a namespace or package.
    Path,
    /// One line of text.
    Text,
    Choice,
    Switch,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TemplateFile {
    /// Relative, with `/`. May say `{{id}}`.
    pub path: String,
    /// `tests` (a switch that is on, or anything else that is not empty) or
    /// `build=maven` (a choice), with `!` before it for the opposite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    pub text: String,
}

/// How an answer is spelled.
const SPELLINGS: [&str; 7] = [
    "pascal", "camel", "snake", "kebab", "upper", "lower", "path",
];

/// Words of a name: `HTTPServer2 my-file` is http, server2, my, file.
fn words(text: &str) -> Vec<String> {
    let letters: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for (i, c) in letters.iter().enumerate() {
        if !c.is_alphanumeric() {
            out.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
            continue;
        }
        let before = i.checked_sub(1).map(|b| letters[b]);
        let starts = c.is_uppercase()
            && (before.is_some_and(|b| b.is_lowercase() || b.is_numeric())
                || (before.is_some_and(char::is_uppercase)
                    && letters.get(i + 1).is_some_and(|n| n.is_lowercase())));
        if starts && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        word.extend(c.to_lowercase());
    }
    out.extend((!word.is_empty()).then_some(word));
    out
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// `text` in the spelling `how`, one of [`SPELLINGS`].
pub fn spell(text: &str, how: &str) -> String {
    match how {
        "pascal" => words(text).iter().map(|w| capital(w)).collect(),
        "camel" => {
            let pascal = spell(text, "pascal");
            let first = words(text).first().map_or(0, |w| w.chars().count());
            let head = pascal.chars().take(first).flat_map(char::to_lowercase);
            head.chain(pascal.chars().skip(first)).collect()
        }
        "snake" => words(text).join("_"),
        "kebab" => words(text).join("-"),
        "upper" => words(text).join("_").to_uppercase(),
        "lower" => text.to_lowercase(),
        // A package as folders.
        "path" => text.replace('.', "/"),
        _ => text.to_owned(),
    }
}

/// Most sections inside each other.
const MAX_NESTED: usize = 8;

/// `text` with its answers and without the sections that do not hold. A
/// section's mark on a line of its own leaves no empty line. What is not
/// known is refused by [`Blueprint::check`], so a `{{` that code needs is
/// written `{{open}}`.
fn render(
    text: &str,
    value: impl Fn(&str) -> Result<String, String>,
    holds: impl Fn(&str) -> Result<bool, String>,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut open: Vec<(&str, bool)> = Vec::new();
    let mut rest = text;
    // Whether `rest` begins a line of the template.
    let mut begins = true;
    while let Some(at) = rest.find("{{") {
        let shown = open.iter().all(|(_, holds)| *holds);
        if shown {
            out.push_str(&rest[..at]);
        }
        begins = if at == 0 {
            begins
        } else {
            rest[..at].ends_with('\n')
        };
        let inner = &rest[at + 2..];
        let end = inner
            .find("}}")
            .ok_or("a {{ has no }}; write {{open}} for the two signs themselves")?;
        let mark = inner[..end].trim();
        rest = &inner[end + 2..];
        if let Some(when) = mark.strip_prefix('#') {
            if open.len() == MAX_NESTED {
                return Err(format!(
                    "more than {MAX_NESTED} sections are inside each other"
                ));
            }
            open.push((when.trim(), holds(when.trim())?));
        } else if let Some(when) = mark.strip_prefix('/') {
            let (last, _) = open
                .pop()
                .ok_or_else(|| format!("{{{{{mark}}}}} ends nothing"))?;
            if last != when.trim() {
                return Err(format!("{{{{#{last}}}}} ends with {{{{{mark}}}}}"));
            }
        } else {
            let value = value(mark)?;
            if shown {
                out.push_str(&value);
            }
            begins = false;
            continue;
        }
        match rest.strip_prefix('\n') {
            Some(next) if begins => rest = next,
            _ => begins = false,
        }
    }
    if let Some((when, _)) = open.last() {
        return Err(format!("{{{{#{when}}}}} has no {{{{/{when}}}}}"));
    }
    out.push_str(rest);
    Ok(out)
}

fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

impl Parameter {
    /// Why `answer` is not one, in words.
    pub fn refuse(&self, answer: &str) -> Option<String> {
        let label = &self.label;
        if answer.is_empty() {
            let need = !self.optional && self.kind != ParameterKind::Switch;
            return need.then(|| format!("{label} is empty."));
        }
        if answer.chars().count() > MAX_ANSWER {
            return Some(format!("{label} is longer than {MAX_ANSWER} characters."));
        }
        let wrong = match self.kind {
            ParameterKind::Name if !is_name(answer) => {
                "has letters, digits and _ only, and starts with no digit"
            }
            ParameterKind::Path if !answer.split('.').all(is_name) => {
                "is one name or more, with dots between them"
            }
            ParameterKind::Text if answer.chars().any(char::is_control) => "is one line",
            ParameterKind::Choice if !self.choices.iter().any(|c| c == answer) => {
                "is none of the choices"
            }
            ParameterKind::Switch if !matches!(answer, "true" | "false") => "is on or off",
            _ => return None,
        };
        Some(format!("{label} {wrong}."))
    }
}

/// A condition: a parameter, its value, and whether it must be so or must
/// not.
fn condition(when: &str) -> (&str, Option<&str>, bool) {
    let (when, wanted) = match when.strip_prefix('!') {
        Some(rest) => (rest, false),
        None => (when, true),
    };
    match when.split_once('=') {
        Some((id, value)) => (id, Some(value), wanted),
        None => (when, None, wanted),
    }
}

impl Blueprint {
    pub fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.id == id)
    }

    /// Whether the template can be used at all, whatever is answered later.
    ///
    /// # Errors
    ///
    /// What is wrong with it, for its author.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!(
                "it has format {}, and this build reads format {FORMAT}",
                self.format
            ));
        }
        let long = |t: &str| t.chars().count() > MAX_LINE || t.chars().any(char::is_control);
        if self.name.is_empty() || self.name.chars().count() > MAX_NAME || long(&self.name) {
            return Err(format!("it needs a name of at most {MAX_NAME} characters"));
        }
        for text in [&self.description, &self.version, &self.licence, &self.needs] {
            if long(text) {
                return Err(format!(
                    "a line is longer than {MAX_LINE} characters, or is two"
                ));
            }
        }
        if self.parameters.len() > MAX_PARAMETERS {
            return Err(format!("it asks more than {MAX_PARAMETERS} questions"));
        }
        for (i, p) in self.parameters.iter().enumerate() {
            let id = &p.id;
            if !is_id(id) || id == "open" {
                return Err(format!(
                    "`{id}` cannot name a parameter: use small letters, digits and -"
                ));
            }
            if self.parameters[..i].iter().any(|o| o.id == *id) {
                return Err(format!("the parameter `{id}` is there twice"));
            }
            if p.label.is_empty() || long(&p.label) || long(&p.hint) {
                return Err(format!("the parameter `{id}` needs a short label"));
            }
            if (p.kind == ParameterKind::Choice) != !p.choices.is_empty()
                || p.choices.len() > MAX_CHOICES
            {
                return Err(format!(
                    "the parameter `{id}` has choices without being one, none, or more than {MAX_CHOICES}"
                ));
            }
            if p.choices
                .iter()
                .any(|c| c.is_empty() || c.len() > MAX_ANSWER || long(c))
            {
                return Err(format!("a choice of `{id}` is empty or too long"));
            }
            if !p.default.is_empty()
                && let Some(why) = p.refuse(&p.default)
            {
                return Err(format!("the default of `{id}` does not do: {why}"));
            }
        }
        if self.purpose == Purpose::Project && self.parameter("name").is_some() {
            return Err("the name of a project is always asked; leave the parameter out".into());
        }
        if self.files.is_empty() || self.files.len() > MAX_FILES {
            return Err(format!("it has no file, or more than {MAX_FILES}"));
        }
        let known = |id: &str| {
            self.parameter(id).is_some() || (self.purpose == Purpose::Project && id == "name")
        };
        let each = |inner: &str| match inner.split_once('|') {
            _ if inner == "open" => Ok(String::new()),
            Some((_, how)) if !SPELLINGS.contains(&how.trim()) => Err(format!(
                "`{how}` is no spelling: use {}",
                SPELLINGS.join(", ")
            )),
            Some((id, _)) if known(id.trim()) => Ok(String::new()),
            None if known(inner) => Ok(String::new()),
            _ => Err(format!("{{{{{inner}}}}} names no parameter")),
        };
        let fits = |when: &str| {
            let (id, value, _) = condition(when);
            let fits = self.parameter(id).is_some_and(|p| match value {
                None => p.kind != ParameterKind::Choice,
                Some(v) => p.choices.iter().any(|c| c == v),
            });
            match fits {
                true => Ok(true),
                false => Err(format!(
                    "the condition `{when}` names no question and answer"
                )),
            }
        };
        for file in &self.files {
            let place = |why| format!("{}: {why}", file.path);
            render(&file.path, each, fits).map_err(place)?;
            render(&file.text, each, fits).map_err(place)?;
            file.when.as_deref().map_or(Ok(true), fits).map_err(place)?;
        }
        if let Some(open) = &self.open {
            render(open, each, fits)?;
        }
        Ok(())
    }

    /// The files for these answers. What is not answered has its default.
    ///
    /// # Errors
    ///
    /// The first answer that does not do, or a path that would be unsafe.
    pub fn fill(&self, answers: &Answers) -> Result<Scaffold, String> {
        self.check()?;
        let mut all = Answers::new();
        for p in &self.parameters {
            let answer = answers.get(&p.id).unwrap_or(&p.default);
            if let Some(why) = p.refuse(answer) {
                return Err(why);
            }
            all.insert(p.id.clone(), answer.clone());
        }
        if self.purpose == Purpose::Project {
            let name = answers.get("name").map_or("", String::as_str);
            check_name(name)?;
            all.insert("name".into(), name.into());
        }
        let value = |inner: &str| {
            if inner == "open" {
                return Ok("{{".to_owned());
            }
            let (id, how) = inner.split_once('|').unwrap_or((inner, ""));
            let answer = all.get(id.trim()).ok_or("no such parameter")?;
            Ok(spell(answer, how.trim()))
        };
        let holds = |when: &str| {
            let (id, value, wanted) = condition(when);
            let answer = all.get(id).map_or("", String::as_str);
            let is = match value {
                Some(value) => answer == value,
                None => !matches!(answer, "" | "false"),
            };
            is == wanted
        };
        let make = |text: &str| render(text, value, |when| Ok(holds(when)));
        let mut files = Vec::new();
        for file in &self.files {
            if file.when.as_deref().is_none_or(holds) {
                files.push(ScaffoldFile {
                    path: tidy(&make(&file.path)?),
                    text: make(&file.text)?,
                });
            }
        }
        let open = self.open.as_deref().map(make).transpose()?;
        let open = open.map(|o| tidy(&o));
        let scaffold = Scaffold {
            // The first one where the answers left that file out.
            open: (open.filter(|o| files.iter().any(|f| f.path == *o)))
                .or_else(|| files.first().map(|f| f.path.clone())),
            files,
        };
        check_scaffold(&scaffold)?;
        Ok(scaffold)
    }
}

/// An empty answer leaves no empty folder: `a//b` is `a/b`. A path that
/// begins with one stays wrong, and is refused.
fn tidy(path: &str) -> String {
    let mut out = path.to_owned();
    while let Some(at) = out.find("//").filter(|at| *at > 0) {
        out.remove(at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameter(id: &str, kind: ParameterKind, default: &str) -> Parameter {
        Parameter {
            id: id.into(),
            label: capital(id),
            kind,
            default: default.into(),
            ..Parameter::default()
        }
    }

    fn file(path: &str, when: Option<&str>, text: &str) -> TemplateFile {
        TemplateFile {
            path: path.into(),
            when: when.map(Into::into),
            text: text.into(),
        }
    }

    fn class() -> Blueprint {
        let mut style = parameter("style", ParameterKind::Choice, "guard");
        style.choices = vec!["guard".into(), "pragma".into()];
        Blueprint {
            format: FORMAT,
            id: "class".into(),
            name: "Class".into(),
            parameters: vec![
                parameter("name", ParameterKind::Name, ""),
                parameter("package", ParameterKind::Path, "a.b"),
                parameter("tests", ParameterKind::Switch, "true"),
                style,
            ],
            files: vec![
                file(
                    "{{package|path}}/{{name}}.x",
                    None,
                    "{{ name|snake }} {{open}}x}}",
                ),
                file("{{name|kebab}}-test.x", Some("tests"), "{{name|camel}}"),
                file("guard.x", Some("style=guard"), ""),
                file("other.x", Some("!style=guard"), ""),
            ],
            open: Some("{{package|path}}/{{name}}.x".into()),
            ..Blueprint::default()
        }
    }

    fn answers(all: &[(&str, &str)]) -> Answers {
        let own = |(a, b): &(&str, &str)| ((*a).to_owned(), (*b).to_owned());
        all.iter().map(own).collect()
    }

    #[test]
    fn names_are_spelled_as_each_language_does() {
        for (text, all) in [
            (
                "OrderLine",
                [
                    "OrderLine",
                    "orderLine",
                    "order_line",
                    "order-line",
                    "ORDER_LINE",
                ],
            ),
            (
                "order line",
                [
                    "OrderLine",
                    "orderLine",
                    "order_line",
                    "order-line",
                    "ORDER_LINE",
                ],
            ),
            (
                "HTTPServer2",
                [
                    "HttpServer2",
                    "httpServer2",
                    "http_server2",
                    "http-server2",
                    "HTTP_SERVER2",
                ],
            ),
            ("x", ["X", "x", "x", "x", "X"]),
            ("éTé_ñ", ["ÉTéÑ", "éTéÑ", "é_té_ñ", "é-té-ñ", "É_TÉ_Ñ"]),
            ("", ["", "", "", "", ""]),
        ] {
            let made = ["pascal", "camel", "snake", "kebab", "upper"].map(|h| spell(text, h));
            assert_eq!(made, all, "{text}");
        }
        assert_eq!(spell("a.b.c", "path"), "a/b/c");
    }

    #[test]
    fn answers_fill_paths_and_text_and_choose_files() {
        let made = class().fill(&answers(&[("name", "OrderLine")])).unwrap();
        let paths: Vec<&str> = made.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a/b/OrderLine.x", "order-line-test.x", "guard.x"]);
        assert_eq!(made.files[0].text, "order_line {{x}}");
        assert_eq!(made.files[1].text, "orderLine");
        assert_eq!(made.open.as_deref(), Some("a/b/OrderLine.x"));
        let made = class()
            .fill(&answers(&[
                ("name", "A"),
                ("tests", "false"),
                ("style", "pragma"),
            ]))
            .unwrap();
        let paths: Vec<&str> = made.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a/b/A.x", "other.x"]);
        // An answer is never read as a template.
        let mut b = class();
        b.parameters[0].kind = ParameterKind::Text;
        b.files[0].path = "one.x".into();
        b.files.truncate(1);
        b.open = None;
        let made = b.fill(&answers(&[("name", "{{package}}")])).unwrap();
        assert_eq!(made.files[0].text, "package {{x}}");
    }

    #[test]
    fn answers_that_do_not_fit_are_refused() {
        for (id, answer, why) in [
            ("name", "", "Name is empty."),
            ("name", "9a", "starts with no digit"),
            ("name", "a/b", "letters, digits"),
            ("package", "a..b", "dots between"),
            ("tests", "yes", "on or off"),
            ("style", "x", "none of the choices"),
            ("name", &"a".repeat(MAX_ANSWER + 1), "longer than"),
        ] {
            let mut all = answers(&[("name", "A")]);
            all.insert(id.into(), answer.into());
            let said = class().fill(&all).unwrap_err();
            assert!(said.contains(why), "{id} {answer}: {said}");
        }
        // Text may be anything, but not where it makes an unsafe path.
        let mut b = class();
        b.parameters[0].kind = ParameterKind::Text;
        for bad in ["../up", "/abs", "a\\b", "con", "x:y"] {
            b.files = vec![file("{{name}}", None, "")];
            b.open = None;
            assert!(b.fill(&answers(&[("name", bad)])).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_wrong_template_says_what_is_wrong() {
        type Case<'a> = (&'a str, &'a dyn Fn(&mut Blueprint));
        let cases: [Case; 12] = [
            ("format 2", &|b| b.format = 2),
            ("needs a name", &|b| b.name.clear()),
            ("there twice", &|b| {
                let again = b.parameters[0].clone();
                b.parameters.push(again);
            }),
            ("cannot name a parameter", &|b| {
                b.parameters[0].id = "Name".into()
            }),
            ("names no parameter", &|b| {
                b.files[0].text = "{{nam}}".into()
            }),
            ("no spelling", &|b| b.files[0].path = "{{name|loud}}".into()),
            ("has no }}", &|b| b.files[0].text = "a {{ b".into()),
            ("names no question", &|b| {
                b.files[1].when = Some("style".into())
            }),
            ("names no question", &|b| {
                b.files[2].when = Some("style=x".into())
            }),
            ("does not do", &|b| b.parameters[3].default = "x".into()),
            ("has no file", &|b| b.files.clear()),
            ("always asked", &|b| b.purpose = Purpose::Project),
        ];
        assert!(class().check().is_ok());
        for (why, spoil) in cases {
            let mut b = class();
            spoil(&mut b);
            let said = b.check().unwrap_err();
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    #[test]
    fn sections_are_there_when_they_hold() {
        let mut b = class();
        b.parameters[1].optional = true;
        b.parameters[1].default.clear();
        b.open = None;
        b.files = vec![file(
            "a.x",
            None,
            "{{#package}}\npackage {{package}};\n\n{{/package}}\nclass {{name}}{{#style=guard}} g{{/style=guard}} {\n{{#tests}}\n{{#!style=guard}}\n  p\n{{/!style=guard}}\n  t\n{{/tests}}\n}\n",
        )];
        let text = |all: &[(&str, &str)]| b.fill(&answers(all)).unwrap().files[0].text.clone();
        assert_eq!(text(&[("name", "A")]), "class A g {\n  t\n}\n");
        let all = [("name", "A"), ("package", "x.y"), ("style", "pragma")];
        assert_eq!(text(&all), "package x.y;\n\nclass A {\n  p\n  t\n}\n");
        for (bad, why) in [
            ("{{#tests}}", "has no {{/tests}}"),
            ("{{/tests}}", "ends nothing"),
            ("{{#tests}}{{#name}}{{/tests}}{{/name}}", "ends with"),
            ("{{#nobody}}{{/nobody}}", "names no question"),
        ] {
            b.files[0].text = bad.into();
            let said = b.check().unwrap_err();
            assert!(said.contains(why), "{bad}: {said}");
        }
    }

    #[test]
    fn an_empty_answer_leaves_no_empty_folder() {
        let mut b = class();
        b.parameters[1].optional = true;
        b.parameters[1].default.clear();
        b.files = vec![file("src/{{package|path}}/{{name}}.x", None, "")];
        b.open = None;
        let made = b.fill(&answers(&[("name", "A")])).unwrap();
        assert_eq!(made.files[0].path, "src/A.x");
    }
}
