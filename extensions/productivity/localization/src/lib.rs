//! Translation files for Sorite Localization (P4E-022): what the languages
//! of a program say, which texts are missing or do not fit, and the
//! smallest change that writes one.
//!
//! Functions over text that is given. Nothing here reads a file, runs, or
//! asks a service. What a format says stays as it is but for the text that
//! is changed: order, comments and other data.

mod check;
mod holes;
mod json;
mod locale;
mod place;
mod po;
mod properties;
mod uses;
mod xml;

#[cfg(test)]
mod tests;

use std::ops::Range;

pub use check::{Finding, Kind, Language, check, falls_back_to, reference};
pub use holes::{Holes, Syntax, holes, syntax_of};
pub use locale::{Locale, plural_forms};
pub use place::{Place, places};
pub use uses::{Lookup, Uses, reads_source, uses};

/// How a file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Format {
    /// `Strings.de.resx` of .NET.
    Resx,
    /// `locales/de.json`, also nested, and `app_de.arb`.
    Json,
    /// `po/de.po` of gettext. The key is the text of the source.
    Po,
    /// `messages_de.properties` of Java.
    Properties,
    /// `res/values-de/strings.xml` of Android.
    Android,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Resx => ".NET resources",
            Self::Json => "JSON",
            Self::Po => "gettext",
            Self::Properties => "Java properties",
            Self::Android => "Android resources",
        }
    }
}

/// A text of a file, or one of the forms of a text for several numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Nested keys are joined by a dot. With gettext, the text of the
    /// source after its context and [`CONTEXT`].
    pub key: String,
    /// `one`, `other`, or with gettext the number of the form.
    pub form: Option<String>,
    pub text: String,
    /// What the file says about it to translators.
    pub note: Option<String>,
    /// gettext: what the source says for several.
    pub plural: Option<String>,
    /// gettext: the text was guessed and somebody has to look at it.
    pub unsure: bool,
    /// The file says that it is the same in every language.
    pub fixed: bool,
    /// It has parts that are more than text, such as tags. It is not
    /// written here.
    pub rich: bool,
    /// gettext says by what rules its places for values are written.
    pub syntax: Option<Syntax>,
    /// Bytes of the key and the text as they are written.
    pub key_at: Range<usize>,
    pub text_at: Range<usize>,
    /// All that belongs to it, to be taken away together.
    pub(crate) at: Range<usize>,
}

/// Stands between a context of gettext and the text.
pub const CONTEXT: char = '\u{4}';

/// What one file says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Texts {
    pub entries: Vec<Entry>,
    /// What is wrong, and where. Texts after a fault may be unknown.
    pub faults: Vec<(Range<usize>, String)>,
    /// How many forms the file says its language has (gettext).
    pub forms: Option<usize>,
    /// The language that the file says it is in.
    pub language: Option<String>,
}

impl Texts {
    /// Every text could be read.
    pub fn whole(&self) -> bool {
        self.faults.is_empty()
    }

    pub fn of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(move |e| e.key == key)
    }
}

/// A change of a file: these bytes become this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub at: Range<usize>,
    pub with: String,
}

/// A text that a file gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct New {
    pub key: String,
    /// Each form and its text, or one without a form.
    pub texts: Vec<(Option<String>, String)>,
    pub note: Option<String>,
}

pub fn read(format: Format, text: &str) -> Texts {
    match format {
        Format::Resx => xml::read_resx(text),
        Format::Android => xml::read_android(text),
        Format::Json => json::read(text),
        Format::Po => po::read(text),
        Format::Properties => properties::read(text),
    }
}

/// Write another text in the place of this one.
pub fn set(format: Format, text: &str, entry: &Entry, value: &str) -> Result<Vec<Edit>, String> {
    if entry.rich {
        return Err("This text has tags or other parts in it. Change it in the file.".into());
    }
    let mut edits = vec![Edit {
        at: entry.text_at.clone(),
        with: match format {
            Format::Resx => xml::resx_text(text, entry, value),
            Format::Android => xml::android_text(value),
            Format::Json => json::literal(value, text),
            Format::Po => po::literal(value),
            Format::Properties => properties::text(value, text),
        },
    }];
    if format == Format::Po && entry.unsure {
        edits.splice(0..0, po::sure(text, entry));
    }
    Ok(edits)
}

/// Write a new text after the nearest of `before` that the file has, or at
/// its end. `before` are the keys that stand before it elsewhere, the
/// nearest first.
pub fn add(format: Format, text: &str, new: &New, before: &[&str]) -> Result<Vec<Edit>, String> {
    let all = read(format, text);
    if let Some((_, why)) = all.faults.first() {
        return Err(format!("The file cannot be read as a whole: {why}"));
    }
    if all.of(&new.key).next().is_some() {
        return Err("The file has this key already.".into());
    }
    let after = before.iter().find_map(|k| all.of(k).last());
    match format {
        Format::Resx => xml::add_resx(text, &all, new, after),
        Format::Android => xml::add_android(text, &all, new, after),
        Format::Json => json::add(text, new, after),
        Format::Po => Ok(vec![po::add(text, new)]),
        Format::Properties => Ok(vec![properties::add(text, &all, new, after)]),
    }
}

/// Take a key away with its texts.
pub fn remove(format: Format, text: &str, key: &str) -> Result<Vec<Edit>, String> {
    let all = read(format, text);
    if let Some((_, why)) = all.faults.first() {
        return Err(format!("The file cannot be read as a whole: {why}"));
    }
    if format == Format::Json {
        return json::remove(text, key);
    }
    let mut out: Vec<Edit> = Vec::new();
    for entry in all.of(key) {
        let at = lines(text, entry.at.clone());
        if out.last().is_none_or(|e| e.at != at) {
            out.push(Edit {
                at,
                with: String::new(),
            });
        }
    }
    Ok(out)
}

/// Give a key another name, where it stands.
pub fn rename(format: Format, text: &str, key: &str, name: &str) -> Result<Vec<Edit>, String> {
    let all = read(format, text);
    if let Some((_, why)) = all.faults.first() {
        return Err(format!("The file cannot be read as a whole: {why}"));
    }
    if all.of(name).next().is_some() {
        return Err("The file has this key already.".into());
    }
    let flat = format == Format::Json && json::flat(text);
    let mut out: Vec<Edit> = Vec::new();
    for entry in all.of(key) {
        let with = match format {
            Format::Resx | Format::Android => xml::escaped(name, true),
            Format::Properties => properties::key(name),
            Format::Json => json::renamed(&text[entry.key_at.clone()], key, name, flat)?,
            Format::Po => {
                return Err("The key is the text of the source. Change it there.".into());
            }
        };
        if out.last().is_none_or(|e| e.at != entry.key_at) {
            out.push(Edit {
                at: entry.key_at.clone(),
                with,
            });
        }
    }
    Ok(out)
}

/// Whether a key can be written in this format.
pub fn key_fault(format: Format, key: &str) -> Option<&'static str> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    if key.trim().is_empty() {
        return Some("A key has to have a name.");
    }
    if key.chars().any(char::is_control) {
        return Some("A key is written in one line.");
    }
    match format {
        Format::Android
            if !key.chars().all(word) || key.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            Some("Android takes letters, digits, _ and . and no digit first.")
        }
        Format::Json if key.split('.').any(str::is_empty) => {
            Some("A dot stands between two names.")
        }
        _ => None,
    }
}

/// The text of a file for another language, made after one that exists.
/// Only gettext lists the texts that are to be translated.
pub fn blank(format: Format, like: &str, language: &Locale) -> String {
    match format {
        Format::Resx => xml::blank_resx(like),
        Format::Android => {
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n</resources>\n".into()
        }
        Format::Json => "{}\n".into(),
        Format::Po => po::blank(like, language),
        Format::Properties => String::new(),
    }
}

/// The bytes with the rest of their lines when nothing else stands there.
fn lines(text: &str, at: Range<usize>) -> Range<usize> {
    let begun = text[..at.start].rfind('\n').map_or(0, |n| n + 1);
    let end = text[at.end..]
        .find('\n')
        .map_or(text.len(), |n| at.end + n + 1);
    let alone = text[begun..at.start].trim().is_empty() && text[at.end..end].trim().is_empty();
    if alone { begun..end } else { at }
}

/// The blanks at the beginning of the line of a byte.
fn indent(text: &str, at: usize) -> &str {
    let begun = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = &text[begun..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// How the lines of a text end.
fn line_end(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}
