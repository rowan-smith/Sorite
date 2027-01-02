//! The places in a text that a program fills: `{0}`, `{{name}}`, `%1$s`,
//! and the messages of ICU.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::{Entry, Format};

/// By what rules places are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Syntax {
    /// `{0}`, `{0:N2}` of .NET and Java.
    Numbered,
    /// `{name}`.
    Braces,
    /// `{{name}}` of i18next.
    Double,
    /// `{count, plural, one {# file} other {# files}}`.
    Icu,
    /// `%{name}`.
    Percent,
    /// `%s`, `%1$d`.
    Printf,
    /// `%(name)s` and `%s` of Python.
    Python,
}

/// What a text has places for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holes {
    pub names: BTreeSet<String>,
    /// Of ICU: the values that choose a text, and for what forms there is
    /// one. Only for numbers that are counted.
    pub counted: Vec<(String, Vec<String>)>,
}

macro_rules! pattern {
    ($name:ident, $text:literal) => {
        static $name: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new($text).ok());
    };
}

pattern!(BRACES, r"\{\s*([\w.]*)\s*(?:[,:][^{}]*)?\}");
pattern!(DOUBLE, r"\{\{-?\s*([\w.]+)[^{}]*\}\}");
pattern!(PERCENT, r"%\{\s*([\w.]+)\s*\}");
pattern!(
    PRINTF,
    r"%(?:(\d+)\$)?[-+0,#(]*\d*(?:\.\d+)?(?:hh|h|ll|l|L|z|j|t)?([sdiufFeEgGxXoOcCbBa@%])"
);
pattern!(PYTHON, r"%\((\w+)\)");
pattern!(
    COMPLEX,
    r"\{\s*\w+\s*,\s*(?:plural|select|selectordinal|number|date|time)\b"
);

fn is_match(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|p| p.is_match(text))
}

fn names(pattern: &LazyLock<Option<Regex>>, text: &str) -> BTreeSet<String> {
    let all = pattern.iter().flat_map(|p| p.captures_iter(text));
    let mut next = 0;
    all.filter_map(|c| c.get(1))
        .map(|m| match m.as_str() {
            // `{}` of Python takes the next value.
            "" => {
                next += 1;
                (next - 1).to_string()
            }
            name => name.to_owned(),
        })
        .collect()
}

/// The rules of a file, told from its texts where the format leaves it
/// open. `None` when no text has a place.
pub fn syntax_of<'a>(
    format: Format,
    texts: impl Iterator<Item = &'a Entry> + Clone,
) -> Option<Syntax> {
    let any = |p| texts.clone().any(|e: &Entry| is_match(p, &e.text));
    match format {
        Format::Resx | Format::Properties => Some(Syntax::Numbered),
        Format::Android => Some(Syntax::Printf),
        // Each text says it for itself.
        Format::Po => None,
        Format::Json if any(&DOUBLE) => Some(Syntax::Double),
        Format::Json if any(&COMPLEX) => Some(Syntax::Icu),
        Format::Json if any(&PERCENT) => Some(Syntax::Percent),
        Format::Json if any(&BRACES) => Some(Syntax::Braces),
        Format::Json => any(&PRINTF).then_some(Syntax::Printf),
    }
}

/// The places of a text, or why it cannot be read by these rules.
pub fn holes(syntax: Syntax, text: &str) -> Result<Holes, String> {
    let of = |names| Holes {
        names,
        counted: Vec::new(),
    };
    Ok(match syntax {
        Syntax::Numbered => {
            let plain = text.replace("{{", "").replace("}}", "");
            let all = names(&BRACES, &plain);
            // `{}` says nothing in .NET and Java.
            of(if plain.contains("{}") {
                BTreeSet::new()
            } else {
                all
            })
        }
        Syntax::Braces => of(names(&BRACES, text)),
        Syntax::Double => of(names(&DOUBLE, text)),
        Syntax::Percent => of(names(&PERCENT, text)),
        Syntax::Printf => of(printf(text)),
        Syntax::Python => {
            let named = names(&PYTHON, text);
            of(if named.is_empty() {
                printf(text)
            } else {
                named
            })
        }
        Syntax::Icu => {
            let mut reader = Icu {
                chars: text.chars().collect(),
                at: 0,
                out: Holes::default(),
            };
            reader.message(0, false)?;
            reader.out
        }
    })
}

/// Each place with its number and kind: `1:s`.
fn printf(text: &str) -> BTreeSet<String> {
    let mut next = 0;
    let all = PRINTF.iter().flat_map(|p| p.captures_iter(text));
    all.filter(|c| &c[2] != "%")
        .map(|c| {
            let number = c.get(1).map_or_else(
                || {
                    next += 1;
                    next.to_string()
                },
                |n| n.as_str().to_owned(),
            );
            let kind = match &c[2] {
                "i" | "u" => "d",
                kind => kind,
            };
            format!("{number}:{kind}")
        })
        .collect()
}

struct Icu {
    chars: Vec<char>,
    at: usize,
    out: Holes,
}

/// Deeper messages are not read.
const MAX_DEPTH: usize = 20;

impl Icu {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn blanks(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn word(&mut self) -> String {
        self.blanks();
        let from = self.at;
        while self
            .peek()
            .is_some_and(|c| !c.is_whitespace() && !"{},#'".contains(c))
        {
            self.at += 1;
        }
        let word = self.chars[from..self.at].iter().collect();
        self.blanks();
        word
    }

    /// Up to the end, or to the `}` that closes it.
    fn message(&mut self, depth: usize, inner: bool) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("The message is nested too deeply.".into());
        }
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                // `'{'` is a brace, and `''` is one of these.
                '\'' => match self.peek() {
                    Some('\'') => self.at += 1,
                    Some('{' | '}') => {
                        while self.peek().is_some_and(|c| c != '\'') {
                            self.at += 1;
                        }
                        self.at += 1;
                    }
                    _ => {}
                },
                '{' => self.argument(depth)?,
                '}' if inner => return Ok(()),
                '}' => return Err("A } has no { before it.".into()),
                _ => {}
            }
        }
        match inner {
            true => Err("A { is not closed.".into()),
            false => Ok(()),
        }
    }

    fn argument(&mut self, depth: usize) -> Result<(), String> {
        let name = self.word();
        if name.is_empty() {
            return Err("A { is not followed by a name.".into());
        }
        self.out.names.insert(name.clone());
        match self.peek() {
            Some('}') => {
                self.at += 1;
                return Ok(());
            }
            Some(',') => self.at += 1,
            Some(_) => return Err(format!("After {name} there is neither a comma nor a }}.")),
            None => return Err("A { is not closed.".into()),
        }
        let kind = self.word();
        if !["plural", "selectordinal", "select"].contains(&kind.as_str()) {
            // A style, such as `::currency/EUR`.
            let mut open = 1;
            while let Some(c) = self.peek() {
                self.at += 1;
                open += match c {
                    '{' => 1,
                    '}' => -1,
                    _ => 0,
                };
                if open == 0 {
                    return Ok(());
                }
            }
            return Err("A { is not closed.".into());
        }
        if self.peek() == Some(',') {
            self.at += 1;
        }
        let mut forms = Vec::new();
        loop {
            let form = self.word();
            match self.peek() {
                _ if form.starts_with("offset:") => {}
                Some('{') if !form.is_empty() => {
                    self.at += 1;
                    self.message(depth + 1, true)?;
                    forms.push(form);
                }
                Some('}') if form.is_empty() => {
                    self.at += 1;
                    break;
                }
                Some(_) => return Err(format!("The choices of {name} cannot be read.")),
                None => return Err("A { is not closed.".into()),
            }
        }
        if !forms.iter().any(|f| f == "other") {
            return Err(format!("The choices of {name} have no “other”."));
        }
        if kind == "plural" {
            forms.retain(|f| !f.starts_with('='));
            self.out.counted.push((name, forms));
        }
        Ok(())
    }
}
