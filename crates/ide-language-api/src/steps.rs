//! Step definitions: the functions of a program that say what a line of a
//! `.feature` file does (Cucumber, Reqnroll, behave, pytest-bdd). A
//! language module reads them from the text of one file; what they match is
//! worked out in `ide-languages`, once for all languages.
//!
//! Nothing runs. Steps that a program makes up while it runs are not found,
//! and a reader says where it saw one that it cannot read.
//!
//! Provisional (P4E-060). Contract 3.66.

use std::ops::Range;

/// What a step is for, where a tool tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepKind {
    Given,
    When,
    Then,
    /// Fits each of them.
    Any,
}

/// How much of a step a regular expression has to match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Extent {
    /// It may stand anywhere in the step.
    Anywhere,
    /// From the beginning on.
    Start,
    Whole,
}

/// Whose rules a regular expression follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dialect {
    Java,
    JavaScript,
    Python,
    DotNet,
}

/// What a step definition answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pattern {
    /// A Cucumber expression: `I have {int} cucumber(s)`.
    Expression(String),
    Regex {
        source: String,
        dialect: Dialect,
        extent: Extent,
        ignore_case: bool,
    },
    /// An expression of the `parse` library of Python: `I have {n:d} eggs`.
    Parse { source: String, ignore_case: bool },
    /// These very words.
    Words(String),
    /// Something else, as it is written: a name, a template with a value.
    Unread(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub kind: StepKind,
    pub pattern: Pattern,
    /// Bytes of the pattern as it is written, with its quotes.
    pub at: Range<usize>,
    /// The function, if it has a name.
    pub name: Option<String>,
    /// It only counts in some scenarios, as with the scopes of Reqnroll.
    pub scoped: bool,
    /// Nothing in the file says how its pattern is written, so another file
    /// of the program may (see [`Steps::matcher`]).
    pub usual: bool,
}

/// A kind of parameter that the program adds: `{flight}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    /// The regular expressions it stands for, if they are written there.
    pub expressions: Option<Vec<String>>,
    pub dialect: Dialect,
    pub at: Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Steps {
    pub definitions: Vec<Definition>,
    pub parameters: Vec<Parameter>,
    /// How the files in this folder and below write their patterns when they
    /// do not say it, if this file settles that: `environment.py` of behave.
    pub matcher: Option<String>,
}

/// A new step definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skeleton {
    pub kind: StepKind,
    /// A Cucumber expression.
    pub expression: String,
    /// The kinds of its parameters in order: `int`, `string`.
    pub parameters: Vec<String>,
    /// The step has a table or a text under it.
    pub table: bool,
    pub text: bool,
}

/// Reads and writes the step definitions of a language.
pub trait StepReader: std::fmt::Debug + Send + Sync {
    /// The extensions of the files it reads, without the dot.
    fn extensions(&self) -> &'static [&'static str];

    /// Whether the file can have some, from a quick look.
    fn likely(&self, text: &str) -> bool;

    fn read(&self, rel: &str, text: &str) -> Steps;

    /// The pattern as the matcher that another file chose takes it.
    fn as_set(&self, pattern: &Pattern, _matcher: &str) -> Pattern {
        pattern.clone()
    }

    /// Whether the tool asks that a step has the kind of its definition.
    fn kinds_matter(&self) -> bool;

    /// Whether the tool stops when several definitions fit a step. Others
    /// take one of them.
    fn refuses_several(&self) -> bool;

    /// Write new definitions into the file: what is put in, and where. The
    /// places are in order. `None` when the file is not one where that is
    /// known.
    fn add(&self, rel: &str, text: &str, new: &[Skeleton]) -> Option<Vec<(usize, String)>>;
}

/// What a string literal says, from what is between its quotes.
pub fn unescaped(inner: &str, dialect: Dialect) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let code: String = chars.clone().take(4).collect();
                let said = (code.len() == 4).then(|| u32::from_str_radix(&code, 16).ok());
                match said.flatten().and_then(char::from_u32) {
                    Some(c) => {
                        out.push(c);
                        chars.nth(3);
                    }
                    None => out.push_str("\\u"),
                }
            }
            Some(c @ ('\\' | '"' | '\'' | '`')) => out.push(c),
            // JavaScript drops the backslash, and Python keeps it.
            Some(c) if dialect == Dialect::JavaScript => out.push(c),
            Some(c) => out.extend(['\\', c]),
            None => out.push('\\'),
        }
    }
    out
}

/// The words of an expression without its parameters, for a name.
pub fn words(expression: &str) -> Vec<String> {
    let (mut all, mut word, mut value) = (Vec::new(), String::new(), false);
    for c in expression.chars() {
        match c {
            '{' => value = true,
            '}' => value = false,
            _ if value => {}
            c if c.is_alphanumeric() => {
                word.push(c);
                continue;
            }
            '\'' => continue,
            _ => {}
        }
        if !word.is_empty() {
            all.push(std::mem::take(&mut word));
        }
    }
    all.extend((!word.is_empty()).then_some(word));
    all
}

/// `name`, or `name2` and so on when the text has it already.
pub fn free_name(name: &str, text: &str, taken: &[String]) -> String {
    let is_free = |n: &str| {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        !taken.iter().any(|t| t == n)
            && !text.match_indices(n).any(|(at, _)| {
                !text[..at].ends_with(word) && !text[at + n.len()..].starts_with(word)
            })
    };
    let more = (2..1_000).map(|n| format!("{name}{n}"));
    std::iter::once(name.to_owned())
        .chain(more)
        .find(|n| is_free(n))
        .unwrap_or_else(|| name.to_owned())
}

/// `first second` as `FirstSecond`, or as `firstSecond`.
pub fn camel(words: &[String], first_upper: bool) -> String {
    let mut out = String::new();
    for word in words.iter().take(12) {
        let mut chars = word.chars();
        let Some(first) = chars.next() else { continue };
        if out.is_empty() && !first_upper {
            out.extend(first.to_lowercase());
        } else {
            out.extend(first.to_uppercase());
        }
        out.push_str(chars.as_str());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_names() {
        assert_eq!(
            unescaped(r"a\\d \{b\u0041", Dialect::JavaScript),
            r"a\d {bA"
        );
        assert_eq!(unescaped(r"a\d \\d", Dialect::Python), r"a\d \d");
        assert_eq!(unescaped(r"\u12", Dialect::Java), r"\u12");
        let said = words("I don't have {int} green tea(s)");
        assert_eq!(said, ["I", "dont", "have", "green", "tea", "s"]);
        assert_eq!(camel(&said, false), "iDontHaveGreenTeaS");
        assert_eq!(free_name("buy", "buyer buy2 (buy)", &[]), "buy3");
    }
}
