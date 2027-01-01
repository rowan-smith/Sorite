//! Inspect Characters (P4E-050): what the characters at a place are, what
//! may be wrong with them, and every such one of the file. Changes are
//! offered, never made by themselves, and each is one step to undo.

use std::ops::Range;

use ide_core::Ide;
use ide_core::contracts::characters::{Concern, label};
use ide_core::documents::DocumentId;
use ide_core::languages::LanguageId;
use ide_core::text::unicode::{self, Suspect};
use ide_core::text::{Document, EditCommand, Selection};

/// The extension that marks them.
pub const EXTENSION: &str = "sorite.unicode-inspector";
/// Most characters shown one by one.
pub const MAX_SHOWN: usize = 64;
/// Most places listed for a file.
pub const MAX_PLACES: usize = 200;
/// Most of a file that is looked through, in characters.
const MAX_READ: usize = 8 * 1024 * 1024;

/// One character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    /// Where it is, in characters from the start of the document.
    pub at: usize,
    /// Itself, or a label where it cannot be drawn.
    pub shown: String,
    /// `U+200B`.
    pub code: String,
    pub name: String,
    /// Category and script: `lowercase letter, Cyrillic`.
    pub kind: String,
    /// How the file's language writes it in a text, if it has a way.
    pub escape: Option<String>,
    pub concern: Option<Concern>,
}

/// A change that can be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub doc: DocumentId,
    /// What to choose: `Replace with o`.
    pub title: String,
    range: Range<usize>,
    was: String,
    text: String,
}

/// A place in the file that needs a look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub at: usize,
    /// 1-based.
    pub line: usize,
    pub code: String,
    pub name: String,
    pub concern: Concern,
}

/// Everything the inspector shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspected {
    pub doc: DocumentId,
    pub characters: Vec<Character>,
    /// Characters of the selection after the last one shown.
    pub more: usize,
    /// For the character they stand beside, by its index.
    pub changes: Vec<(usize, Change)>,
    /// The selection in its composed form, if it is in another.
    pub composed: Option<Change>,
    /// The file's, in its order; the first [`MAX_PLACES`].
    pub places: Vec<Place>,
    /// Not all of the file is in `places`.
    pub cut: bool,
    /// The file begins with a byte order mark.
    pub mark: bool,
}

/// Inspect the selection of `doc` if `offset` is in it, otherwise the
/// character there with the marks that belong to it.
pub fn inspect(ide: &Ide, doc: DocumentId, offset: usize) -> Option<Inspected> {
    let document = ide.document(doc)?;
    let text = &document.text;
    let end = text.len_chars();
    let offset = offset.min(end);
    let prose = prose(&document.language);
    let concern = |at: usize| {
        let line = text.char_to_line(at);
        let found = on_line(text, line, prose, usize::MAX).into_iter();
        found
            .filter(|(n, _)| *n == at)
            .map(|(_, s)| s.concern)
            .next()
    };
    let selection = &document.selection;
    let chosen = selection.start()..selection.end();
    let chosen = if !chosen.is_empty() && (chosen.start..=chosen.end).contains(&offset) {
        chosen
    } else {
        // What follows the caret. What stands before it, at the end of a
        // line or if only that needs a look.
        let line = text.char_to_line(offset);
        let after = text.slice_to_string(offset..(offset + 1).min(end));
        let ends = matches!(after.as_str(), "" | "\n");
        let before = offset > text.line_to_char(line)
            && (ends || concern(offset).is_none() && concern(offset - 1).is_some());
        let start = if before {
            text.prev_grapheme_boundary(offset)
        } else {
            text.snap_to_grapheme(offset)
        };
        start..text.next_grapheme_boundary(start)
    };
    let language = document.language.as_str();
    let (places, cut) = places(text, prose);
    let shown = chosen.start..chosen.end.min(chosen.start + MAX_SHOWN);
    let mut here: Option<(usize, Vec<(usize, Suspect)>)> = None;
    let mut changes = Vec::new();
    let mut characters = Vec::new();
    for (at, c) in (shown.start..).zip(text.slice_to_string(shown.clone()).chars()) {
        // Each line once, also where the file's list no longer reaches.
        let line = text.char_to_line(at);
        if here.as_ref().is_none_or(|(n, _)| *n != line) {
            here = Some((line, on_line(text, line, prose, usize::MAX)));
        }
        let mut found = here.iter().flat_map(|(_, found)| found);
        let concern = found.find(|(n, _)| *n == at).map(|(_, s)| s.concern);
        let index = characters.len();
        let mut change = |title: String, text: String| {
            changes.push((
                index,
                Change {
                    doc,
                    title,
                    range: at..at + 1,
                    was: c.into(),
                    text,
                },
            ));
        };
        let escape = escaped(language, c);
        match concern {
            Some(Concern::LookAlike(ascii)) => {
                change(format!("Replace with {ascii}"), ascii.into())
            }
            Some(Concern::Space) => change("Replace with a space".into(), " ".into()),
            Some(_) => change("Remove".into(), String::new()),
            None => {}
        }
        if let (Some(_), Some(escape)) = (concern, &escape) {
            change(format!("Write as {escape}"), escape.clone());
        }
        characters.push(Character {
            at,
            shown: shown_as(c),
            code: code(c),
            name: unicode::name(c).unwrap_or_else(|| "No name".into()),
            kind: format!("{}, {}", unicode::category(c), unicode::script(c)),
            escape,
            concern,
        });
    }
    // Only a whole selection is composed, never a part of it.
    let composed = (chosen.len() <= MAX_READ)
        .then(|| text.slice_to_string(chosen.clone()))
        .and_then(|was| {
            Some(Change {
                doc,
                title: "Use composed characters (NFC)".into(),
                range: chosen.clone(),
                text: unicode::composed(&was)?,
                was,
            })
        });
    Some(Inspected {
        doc,
        characters,
        more: chosen.len() - shown.len(),
        changes,
        composed,
        places,
        cut,
        mark: text.encoding().bom,
    })
}

/// Text for people, where a space that keeps words together is ordinary.
fn prose(language: &LanguageId) -> bool {
    matches!(language.as_str(), "markdown" | "plaintext")
}

/// What needs a look on a line, whatever the settings leave unmarked, and
/// where it is in the document. At most `limit`.
fn on_line(text: &Document, line: usize, prose: bool, limit: usize) -> Vec<(usize, Suspect)> {
    let written = text.rope().line(line);
    let ascii = |b: u8| matches!(b, b' '..=b'~' | b'\t' | b'\n');
    if written.chunks().all(|part| part.bytes().all(ascii)) {
        return Vec::new();
    }
    let written = written.to_string();
    let written = written.trim_end_matches('\n');
    let (mut at, mut byte) = (text.line_to_char(line), 0);
    let found = unicode::suspects(written, prose, limit).into_iter();
    let place = |s: Suspect| {
        at += written[byte..s.at].chars().count();
        byte = s.at;
        (at, s)
    };
    found.map(place).collect()
}

/// The places of the whole file.
fn places(text: &Document, prose: bool) -> (Vec<Place>, bool) {
    let mut places = Vec::new();
    for line in 0..text.len_lines() {
        let left = MAX_PLACES - places.len();
        if left == 0 || text.line_to_char(line) > MAX_READ {
            return (places, true);
        }
        let found = on_line(text, line, prose, left).into_iter();
        places.extend(found.map(|(at, s)| Place {
            at,
            line: line + 1,
            code: code(s.character),
            name: unicode::name(s.character).unwrap_or_else(|| "No name".into()),
            concern: s.concern,
        }));
    }
    (places, false)
}

fn code(c: char) -> String {
    format!("U+{:04X}", u32::from(c))
}

/// A character as it can be shown on its own.
fn shown_as(c: char) -> String {
    let hidden = c.is_control() || ide_core::contracts::invisible(c);
    if hidden || c.is_whitespace() && c != ' ' {
        label(c)
    } else if c == ' ' {
        "SP".into()
    } else if unicode::category(c).starts_with("mark") {
        // On a circle, as in Unicode's own charts.
        format!("\u{25cc}{c}")
    } else {
        c.into()
    }
}

/// `c` as `language` writes it by its number. `None` where that depends on
/// the kind of text, or there is no way.
fn escaped(language: &str, c: char) -> Option<String> {
    let n = u32::from(c);
    let units = |c: char| {
        let mut both = [0; 2];
        let units = c.encode_utf16(&mut both).iter();
        units.map(|u| format!("\\u{u:04X}")).collect::<String>()
    };
    Some(match language {
        "rust" => format!("\\u{{{n:X}}}"),
        "javascript" | "javascriptreact" | "typescript" | "typescriptreact" if n > 0xffff => {
            format!("\\u{{{n:X}}}")
        }
        "javascript" | "javascriptreact" | "typescript" | "typescriptreact" | "json" | "jsonc"
        | "java" => units(c),
        "csharp" | "python" if n > 0xffff => format!("\\U{n:08X}"),
        // C and C++ refuse numbers below U+00A0 in this form.
        "c" | "cpp" if n < 0xa0 => return None,
        "c" | "cpp" if n > 0xffff => format!("\\U{n:08X}"),
        "csharp" | "python" | "c" | "cpp" => format!("\\u{n:04X}"),
        "html" | "xml" | "svg" | "vue" => format!("&#x{n:X};"),
        "css" | "scss" | "less" => format!("\\{n:06X}"),
        _ => return None,
    })
}

impl Change {
    /// Make the change: one step to undo. Refused when the text there is no
    /// longer the one that was inspected.
    pub fn apply(&self, ide: &mut Ide) -> Result<(), String> {
        let doc = ide
            .document(self.doc)
            .ok_or("The file is no longer open.")?;
        let now = (self.range.end <= doc.text.len_chars())
            .then(|| doc.text.slice_to_string(self.range.clone()));
        if now.as_ref() != Some(&self.was) {
            return Err("The text changed meanwhile, so it was left as it is.".into());
        }
        if ide.is_read_only(self.doc) {
            return Err("This file is read-only.".into());
        }
        ide.set_selection(self.doc, Selection::new(self.range.start, self.range.end));
        ide.edit(
            self.doc,
            if self.text.is_empty() {
                EditCommand::Backspace
            } else {
                EditCommand::Insert(self.text.clone())
            },
        );
        Ok(())
    }
}
