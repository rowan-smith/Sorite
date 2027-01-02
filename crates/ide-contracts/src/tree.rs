//! Structured data, the same for JSON, YAML and TOML. Every value knows
//! where it stands in its text. Extensions that read such files get them
//! in this form (Data Tools, OpenAPI).

use std::ops::Range;

/// A value and its characters.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub value: Value,
    pub range: Range<usize>,
    /// Where its name stands, when it is a member of an object.
    pub key: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// As written, so that no digit is lost.
    Number(String),
    Text(String),
    /// A date or time of TOML, as written.
    DateTime(String),
    List(Vec<Node>),
    /// In the order of the text.
    Map(Vec<(String, Node)>),
}

impl Value {
    pub fn is_container(&self) -> bool {
        matches!(self, Self::List(_) | Self::Map(_))
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Self::Map(members) => members.iter().find(|(k, _)| k == key).map(|(_, n)| n),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The members of an object, and none of anything else.
    pub fn members(&self) -> &[(String, Node)] {
        match self {
            Self::Map(members) => members,
            _ => &[],
        }
    }

    /// The items of a list, and none of anything else.
    pub fn items(&self) -> &[Node] {
        match self {
            Self::List(items) => items,
            _ => &[],
        }
    }

    /// What kind it is, for people.
    pub fn called(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "true or false",
            Self::Number(_) => "number",
            Self::Text(_) => "text",
            Self::DateTime(_) => "date or time",
            Self::List(_) => "list",
            Self::Map(_) => "object",
        }
    }
}

impl Node {
    /// A value that stands in no text.
    pub fn new(value: Value) -> Self {
        Self {
            value,
            range: 0..0,
            key: 0..0,
        }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::new(Value::Text(text.into()))
    }

    pub fn number(number: impl ToString) -> Self {
        Self::new(Value::Number(number.to_string()))
    }
}

/// Whether two values are the same whatever the order of members and the
/// way their numbers are written.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => same_number(a, b),
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(&a.value, &b.value))
        }
        (Value::Map(a), Value::Map(m)) => {
            a.len() == m.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|w| same(&v.value, &w.value)))
        }
        (a, b) => a == b,
    }
}

/// `1.0`, `1` and `1e0` are one number. Long whole numbers are compared by
/// their digits: as floating-point numbers, neighbours are equal.
pub fn same_number(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (a.parse::<i128>(), b.parse::<i128>()) {
        (Ok(a), Ok(b)) => a == b,
        _ => match (a.parse::<f64>(), b.parse::<f64>()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        },
    }
}

/// One step from a value into what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Key(String),
    Index(usize),
}

/// A place as RFC 9535 writes it: `$['a'][0]`, shorter where a name allows.
pub fn place(steps: &[Step]) -> String {
    let mut out = String::from("$");
    for step in steps {
        match step {
            Step::Index(i) => out.push_str(&format!("[{i}]")),
            Step::Key(k) => {
                let mut chars = k.chars();
                let plain = chars
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
                if plain {
                    out.push('.');
                    out.push_str(k);
                } else {
                    out.push_str("['");
                    for c in k.chars() {
                        match c {
                            '\'' | '\\' => {
                                out.push('\\');
                                out.push(c);
                            }
                            '\n' => out.push_str("\\n"),
                            '\r' => out.push_str("\\r"),
                            '\t' => out.push_str("\\t"),
                            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
                            c => out.push(c),
                        }
                    }
                    out.push_str("']");
                }
            }
        }
    }
    out
}
