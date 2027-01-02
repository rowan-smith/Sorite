//! The elements that a file writes (P4E-046): HTML, a template, or the
//! elements inside of a program, as what does not depend on the language.
//!
//! A [`MarkupReader`] reads one file from its syntax. What an expression
//! gives is [`Value::Unknown`] and never guessed: who asks has to say "not
//! known" then, and not "missing".
//!
//! Names are those of HTML: `htmlFor` is `for`, and a handler of a click is
//! `onclick`, however the template writes it.
//!
//! **Provisional**, contract 3.65: the shape can change until a second
//! consumer uses it.

use std::ops::Range;

/// Elements of one file. What is over it is not read, and
/// [`Markup::complete`] is false.
pub const MAX_ELEMENTS: usize = 50_000;

/// What something is worth in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// An attribute without a value.
    Bare,
    Text(String),
    /// An expression gives it.
    Unknown,
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Bare => Some(""),
            Self::Text(text) => Some(text),
            Self::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// Lower case, as HTML calls it.
    pub name: String,
    pub value: Value,
    /// Bytes of its name.
    pub at: Range<usize>,
    /// Bytes of its value without quotes, where it is written as text.
    pub value_at: Option<Range<usize>>,
}

/// What is between the tags of an element, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Index into [`Markup::elements`].
    Element(usize),
    /// Never only white space.
    Text(Range<usize>),
    /// What an expression, or a part of a template, puts there.
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    /// As it is written; HTML in lower case.
    pub name: String,
    /// It is a component of the program and no element of HTML: nothing is
    /// known of what it shows.
    pub component: bool,
    /// Bytes of its start tag.
    pub at: Range<usize>,
    /// Bytes of its name in there.
    pub name_at: Range<usize>,
    pub parent: Option<usize>,
    pub attributes: Vec<Attribute>,
    /// It is given more attributes than are written.
    pub spread: bool,
    /// Who uses this component can write more on it, as on the outermost
    /// element of one of Vue.
    pub outermost: bool,
    pub content: Vec<Content>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.name == name)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Markup {
    /// In the order of their start tags.
    pub elements: Vec<Element>,
    /// Comments: where they are, and what they say.
    pub comments: Vec<(Range<usize>, String)>,
    /// It is a page of its own, and not a part of one.
    pub page: bool,
    pub complete: bool,
}

/// Reads the elements of one language. Pure: the same input always gives
/// the same output.
pub trait MarkupReader: Send + Sync + std::fmt::Debug {
    /// Extensions that it reads (lower case, without the dot).
    fn extensions(&self) -> &'static [&'static str];
    /// None when the file cannot be read.
    fn read(&self, rel: &str, text: &str) -> Option<Markup>;
    /// Where a comment about an element goes, and how it is written: right
    /// before it, in a line of its own when the element begins one. `said`
    /// does not end a comment.
    fn comment(&self, text: &str, element: &Element, said: &str) -> (usize, String) {
        let at = element.at.start;
        let begin = text[..at].rfind('\n').map_or(0, |n| n + 1);
        let before = &text[begin..at];
        let after = match before.trim().is_empty() {
            true => format!("\n{before}"),
            false => String::new(),
        };
        (at, format!("<!-- {said} -->{after}"))
    }
}
