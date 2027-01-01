//! Writing a value as JSON, YAML or TOML, with a word for everything the
//! other format cannot say.

use std::fmt::Write as _;

use crate::value::{Node, Step, Value, place};

/// The formats written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Json,
    Yaml,
    Toml,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Json, Self::Yaml, Self::Toml];

    pub fn called(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
        }
    }
}

/// A converted text, and what it does not say any more.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Written {
    pub text: String,
    pub lost: Vec<String>,
}

/// Most losses named one by one.
const MAX_LOST: usize = 20;

struct Writer {
    out: String,
    lost: Vec<String>,
    more: usize,
}

/// Write `node` as `format`. Refused only where the format has no place for
/// the whole: TOML is always an object.
pub fn write(node: &Node, format: Format) -> Result<Written, String> {
    let mut w = Writer {
        out: String::new(),
        lost: Vec::new(),
        more: 0,
    };
    let mut at = Vec::new();
    match format {
        Format::Json => {
            w.json(node, 0, &mut at);
            w.out.push('\n');
        }
        Format::Yaml => {
            if node.value.is_container() && !is_empty(&node.value) {
                w.yaml(node, 0, &mut at);
            } else {
                w.yaml_short(&node.value, &at);
                w.out.push('\n');
            }
        }
        Format::Toml => {
            let Value::Map(members) = &node.value else {
                return Err(format!(
                    "TOML is always an object with names. This is a {}.",
                    node.value.called()
                ));
            };
            w.table(members, &mut at);
        }
    }
    if w.more > 0 {
        w.lost.push(format!("And {} more.", w.more));
    }
    Ok(Written {
        text: w.out,
        lost: w.lost,
    })
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::List(items) => items.is_empty(),
        Value::Map(members) => members.is_empty(),
        _ => false,
    }
}

/// A number as every format reads it: `0x1f`, `1_000` and `+1` are 31, 1000
/// and 1. `None` for what is no finite number.
pub fn plain_number(text: &str) -> Option<String> {
    let bare = text.replace('_', "");
    let (sign, digits) = match bare.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", bare.strip_prefix('+').unwrap_or(&bare)),
    };
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = digits.strip_prefix(prefix) {
            let n = u128::from_str_radix(rest, radix).ok()?;
            return Some(format!("{sign}{n}"));
        }
    }
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        let short = digits.trim_start_matches('0');
        return Some(format!(
            "{sign}{}",
            if short.is_empty() { "0" } else { short }
        ));
    }
    let candidate = format!("{sign}{digits}");
    if serde_json::from_str::<serde_json::Number>(&candidate).is_ok() {
        return Some(candidate);
    }
    // `.5` and `5.` of YAML.
    let n: f64 = candidate.parse().ok()?;
    n.is_finite().then(|| {
        let n = serde_json::Number::from_f64(n);
        n.map_or_else(String::new, |n| n.to_string())
    })
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

impl Writer {
    fn lose(&mut self, at: &[Step], what: &str) {
        if self.lost.len() < MAX_LOST {
            self.lost.push(format!("{}: {what}", place(at)));
        } else {
            self.more += 1;
        }
    }

    fn line(&mut self, depth: usize) {
        self.out.push('\n');
        self.indent(depth);
    }

    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
    }

    fn json(&mut self, node: &Node, depth: usize, at: &mut Vec<Step>) {
        match &node.value {
            Value::Null => self.out.push_str("null"),
            Value::Bool(b) => write!(self.out, "{b}").unwrap_or_default(),
            Value::Number(n) => match plain_number(n) {
                Some(n) => self.out.push_str(&n),
                None => {
                    self.lose(at, &format!("{n} is no number in JSON; null is written"));
                    self.out.push_str("null");
                }
            },
            Value::Text(t) => self.out.push_str(&quoted(t)),
            Value::DateTime(t) => {
                self.lose(at, "a date becomes a text");
                self.out.push_str(&quoted(t));
            }
            Value::List(items) => {
                self.out.push('[');
                for (i, item) in items.iter().enumerate() {
                    self.out.push_str(if i == 0 { "" } else { "," });
                    self.line(depth + 1);
                    at.push(Step::Index(i));
                    self.json(item, depth + 1, at);
                    at.pop();
                }
                if !items.is_empty() {
                    self.line(depth);
                }
                self.out.push(']');
            }
            Value::Map(members) => {
                self.out.push('{');
                for (i, (key, item)) in members.iter().enumerate() {
                    self.out.push_str(if i == 0 { "" } else { "," });
                    self.line(depth + 1);
                    self.out.push_str(&quoted(key));
                    self.out.push_str(": ");
                    at.push(Step::Key(key.clone()));
                    self.json(item, depth + 1, at);
                    at.pop();
                }
                if !members.is_empty() {
                    self.line(depth);
                }
                self.out.push('}');
            }
        }
    }

    /// A list or an object over several lines; the first line's indent is
    /// there already.
    fn yaml(&mut self, node: &Node, depth: usize, at: &mut Vec<Step>) {
        let each: Vec<(Option<&String>, &Node)> = match &node.value {
            Value::List(items) => items.iter().map(|n| (None, n)).collect(),
            Value::Map(members) => members.iter().map(|(k, n)| (Some(k), n)).collect(),
            _ => return,
        };
        for (i, (key, item)) in each.into_iter().enumerate() {
            if i > 0 {
                self.indent(depth);
            }
            let long = item.value.is_container() && !is_empty(&item.value);
            match key {
                Some(key) => {
                    at.push(Step::Key(key.clone()));
                    self.out.push_str(&yaml_text(key));
                    self.out.push(':');
                    if long {
                        self.line(depth + 1);
                    } else {
                        self.out.push(' ');
                    }
                }
                None => {
                    at.push(Step::Index(i));
                    self.out.push_str("- ");
                }
            }
            if long {
                self.yaml(item, depth + 1, at);
            } else {
                self.yaml_short(&item.value, at);
                self.out.push('\n');
            }
            at.pop();
        }
    }

    fn yaml_short(&mut self, value: &Value, at: &[Step]) {
        let text = match value {
            Value::Null => "null".to_owned(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => plain_number(n).unwrap_or_else(|| {
                let n = n.trim_start_matches('+').to_ascii_lowercase();
                match &*n {
                    "-inf" | "-.inf" => "-.inf".to_owned(),
                    "inf" | ".inf" => ".inf".to_owned(),
                    _ => ".nan".to_owned(),
                }
            }),
            Value::Text(t) => yaml_text(t),
            // YAML 1.2 has no dates: every reader takes it as a text.
            Value::DateTime(t) => {
                self.lose(at, "a date becomes a text");
                quoted(t)
            }
            Value::List(_) => "[]".to_owned(),
            Value::Map(_) => "{}".to_owned(),
        };
        self.out.push_str(&text);
    }

    /// The members of a table: first those on one line, then the tables,
    /// which would take later lines for theirs.
    fn table(&mut self, members: &[(String, Node)], at: &mut Vec<Step>) {
        for (key, item) in members {
            if is_table(&item.value) || is_tables(&item.value) {
                continue;
            }
            at.push(Step::Key(key.clone()));
            if item.value == Value::Null {
                self.lose(at, "TOML has no null; the line is left out");
            } else {
                self.out.push_str(&toml_key(key));
                self.out.push_str(" = ");
                self.toml(&item.value, at);
                self.out.push('\n');
            }
            at.pop();
        }
        for (key, item) in members {
            at.push(Step::Key(key.clone()));
            match &item.value {
                Value::Map(inner) if is_table(&item.value) => {
                    // Its header is only needed for lines of its own.
                    let own = inner.is_empty()
                        || inner
                            .iter()
                            .any(|(_, n)| !is_table(&n.value) && !is_tables(&n.value));
                    if own {
                        self.header("[", at, "]");
                    }
                    self.table(inner, at);
                }
                Value::List(items) if is_tables(&item.value) => {
                    for (i, item) in items.iter().enumerate() {
                        self.header("[[", at, "]]");
                        if let Value::Map(inner) = &item.value {
                            at.push(Step::Index(i));
                            self.table(inner, at);
                            at.pop();
                        }
                    }
                }
                _ => {}
            }
            at.pop();
        }
    }

    fn header(&mut self, open: &str, at: &[Step], close: &str) {
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        let keys: Vec<String> = at
            .iter()
            .filter_map(|s| match s {
                Step::Key(k) => Some(toml_key(k)),
                Step::Index(_) => None,
            })
            .collect();
        self.out
            .push_str(&format!("{open}{}{close}\n", keys.join(".")));
    }

    fn toml(&mut self, value: &Value, at: &mut Vec<Step>) {
        match value {
            Value::Null => {}
            Value::Bool(b) => self.out.push_str(&b.to_string()),
            Value::Number(n) => {
                let text = match plain_number(n) {
                    Some(n) if n.parse::<i64>().is_err() && !n.contains(['.', 'e', 'E']) => {
                        self.lose(at, "TOML's whole numbers have 64 bits; it becomes a text");
                        quoted(&n)
                    }
                    Some(n) => n,
                    None if n.starts_with('-') => "-inf".to_owned(),
                    None if n.to_ascii_lowercase().contains("inf") => "inf".to_owned(),
                    None => "nan".to_owned(),
                };
                self.out.push_str(&text);
            }
            Value::Text(t) => self.out.push_str(&toml_text(t)),
            Value::DateTime(t) => self.out.push_str(t),
            Value::List(items) => {
                self.out.push('[');
                let mut first = true;
                for (i, item) in items.iter().enumerate() {
                    at.push(Step::Index(i));
                    if item.value == Value::Null {
                        self.lose(at, "TOML has no null; the item is left out");
                    } else {
                        self.out.push_str(if first { "" } else { ", " });
                        first = false;
                        self.toml(&item.value, at);
                    }
                    at.pop();
                }
                self.out.push(']');
            }
            Value::Map(members) => {
                self.out.push('{');
                let mut first = true;
                for (key, item) in members {
                    at.push(Step::Key(key.clone()));
                    if item.value == Value::Null {
                        self.lose(at, "TOML has no null; it is left out");
                    } else {
                        self.out.push_str(if first { " " } else { ", " });
                        first = false;
                        self.out.push_str(&toml_key(key));
                        self.out.push_str(" = ");
                        self.toml(&item.value, at);
                    }
                    at.pop();
                }
                self.out.push_str(if first { "}" } else { " }" });
            }
        }
    }
}

fn is_table(value: &Value) -> bool {
    matches!(value, Value::Map(_))
}

/// A list that only holds objects.
fn is_tables(value: &Value) -> bool {
    matches!(value, Value::List(items) if !items.is_empty() && items.iter().all(|i| is_table(&i.value)))
}

fn toml_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if bare { key.to_owned() } else { toml_text(key) }
}

/// JSON's escapes are TOML's, except for DEL.
fn toml_text(text: &str) -> String {
    quoted(text).replace('\u{7f}', "\\u007F")
}

/// A text as YAML, without quotes where every version of YAML still reads
/// it as this text.
fn yaml_text(text: &str) -> String {
    let word = text.to_ascii_lowercase();
    let taken = matches!(
        &*word,
        "" | "~"
            | "null"
            | "true"
            | "false"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "y"
            | "n"
            | "<<"
            | "="
            | ".inf"
            | "-.inf"
            | "+.inf"
            | ".nan"
    );
    let first = text.chars().next().unwrap_or(' ');
    let like_number = first.is_ascii_digit()
        || matches!(first, '+' | '-' | '.')
            && text[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.');
    let plain = !taken
        && !like_number
        && !text.starts_with([
            '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%',
            '@', '`', ' ',
        ])
        && !text.ends_with([' ', ':'])
        && !text.contains(": ")
        && !text.contains(" #")
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{85}')
        });
    if plain {
        text.to_owned()
    } else {
        yaml_quoted(text)
    }
}

/// JSON's texts are YAML's, except for characters that YAML does not allow
/// as they are.
fn yaml_quoted(text: &str) -> String {
    let mut out = String::new();
    for c in quoted(text).chars() {
        match c {
            '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{feff}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}
