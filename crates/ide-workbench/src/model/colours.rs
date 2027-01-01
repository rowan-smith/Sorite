//! Changing a colour that a file writes (P4E-027): the one at a place, its
//! other notations, how it reads against the colour it stands with, and
//! the change itself. Where colours are is the extension's answer
//! (`sorite.decorations`); without it there are none.

use std::ops::Range;

use ide_core::Ide;
use ide_core::contracts::colour::{Colour, Notation, read};
use ide_core::contracts::decorations::ComputedKind;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::text::{Document as TextDocument, EditCommand, Selection};

/// Lines looked at on each side for the other colours of a file.
const REACH: usize = 1_000;
/// Most colours offered from the file.
pub const MAX_PALETTE: usize = 24;
/// The contrast WCAG 2 asks of ordinary text (AA).
pub const ENOUGH: f64 = 4.5;

/// A colour in a document.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Characters of the document that write it.
    pub range: Range<usize>,
    pub colour: [u8; 4],
    pub notation: Notation,
    /// sRGB cannot show it; `colour` is the nearest it can.
    pub clipped: bool,
}

/// The colours on `lines`, in their order.
pub fn on_lines(ide: &Ide, doc: DocumentId, lines: Range<usize>) -> Vec<Found> {
    let mut found: Vec<Found> = ide
        .decorations(doc, lines)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Swatch {
                colour,
                notation,
                clipped,
                ..
            }) => Some(Found {
                range: d.range,
                colour,
                notation,
                clipped,
            }),
            _ => None,
        })
        .collect();
    found.sort_by_key(|f| f.range.start);
    found
}

/// The colour at `offset`, its end included.
pub fn at(ide: &Ide, doc: DocumentId, offset: usize) -> Option<Found> {
    let text = &ide.document(doc)?.text;
    let line = text.char_to_line(offset.min(text.len_chars()));
    on_lines(ide, doc, line..line + 1)
        .into_iter()
        .find(|f| f.range.start <= offset && offset <= f.range.end)
}

/// A colour being changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub doc: DocumentId,
    pub range: Range<usize>,
    /// What the file says there: the change is refused once it does not.
    pub was: String,
    pub before: [u8; 4],
    /// sRGB cannot show what the file says.
    pub clipped: bool,
    pub colour: [u8; 4],
    pub notation: Notation,
    /// What was typed for it, as it is, when it is a colour.
    pub typed: Option<String>,
    /// The other colour of the same rule, if it has exactly one, and its
    /// line (1-based).
    pub beside: Option<([u8; 4], usize)>,
    /// Colours of the lines around, each once, in their order.
    pub palette: Vec<[u8; 4]>,
}

/// The notations a colour can be changed to, with their names.
pub const NOTATIONS: &[(Notation, &str)] = &[
    (Notation::Hex, "Hex"),
    (Notation::Rgb, "RGB"),
    (Notation::Hsl, "HSL"),
    (Notation::Hwb, "HWB"),
    (Notation::Oklab, "OKLab"),
    (Notation::Oklch, "OKLCH"),
    (Notation::Named, "Name"),
];

/// Hue (0 to 1), saturation and value of an sRGB colour. A grey has no
/// hue: `hue` is kept for it, so a picker does not jump to red.
pub fn to_hsv([r, g, b, _]: [u8; 4], hue: f32) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let span = high - low;
    if span <= 0.0 {
        return [hue, 0.0, high];
    }
    let sixth = if high == r {
        ((g - b) / span).rem_euclid(6.0)
    } else if high == g {
        (b - r) / span + 2.0
    } else {
        (r - g) / span + 4.0
    };
    [sixth / 6.0, span / high, high]
}

/// The opaque sRGB colour of a hue, a saturation and a value.
pub fn from_hsv([hue, saturation, value]: [f32; 3]) -> [u8; 3] {
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + hue * 6.0).rem_euclid(6.0);
        let part = value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0);
        (part * 255.0).round() as u8
    })
}

fn colour_of([r, g, b, a]: [u8; 4]) -> Colour {
    Colour {
        rgb: [r, g, b].map(|c| f64::from(c) / 255.0),
        alpha: f64::from(a) / 255.0,
    }
}

/// The property whose value the colour at `offset` is part of, as far as
/// its own line says; empty when it does not.
fn property_of(text: &TextDocument, offset: usize) -> String {
    let line = text.line_to_char(text.char_to_line(offset));
    let before = text.slice_to_string(line.max(offset.saturating_sub(200))..offset);
    let value = before
        .rsplit([';', '{', '"', '\''])
        .next()
        .unwrap_or_default();
    let name = value.split_once(':').map_or("", |(name, _)| name);
    name.trim().to_ascii_lowercase()
}

impl Change {
    /// Begin with the colour at `offset`.
    pub fn begin(ide: &Ide, doc: DocumentId, offset: usize) -> Option<Change> {
        let found = at(ide, doc, offset)?;
        let text = &ide.document(doc)?.text;
        let line = text.char_to_line(found.range.start);
        let around = on_lines(
            ide,
            doc,
            line.saturating_sub(REACH)..(line + REACH).min(text.len_lines()),
        );
        let mut palette: Vec<[u8; 4]> = Vec::new();
        for f in &around {
            if palette.len() < MAX_PALETTE && !palette.contains(&f.colour) {
                palette.push(f.colour);
            }
        }
        // The same rule: no brace between the two.
        let apart = |f: &&Found| {
            let between = found.range.end.min(f.range.end)..found.range.start.max(f.range.start);
            f.range != found.range && !text.slice_to_string(between).contains(['{', '}'])
        };
        let others: Vec<&Found> = around.iter().filter(apart).collect();
        let property = |f: &Found| property_of(text, f.range.start);
        // Text on its background, whatever else the rule colours; else the
        // rule's only other one. More than one: it is not known which.
        let across: &[&str] = match property(&found).as_str() {
            "color" => &["background", "background-color"],
            "background" | "background-color" => &["color"],
            _ => &[],
        };
        let paired: Vec<&Found> = others
            .iter()
            .copied()
            .filter(|f| across.contains(&property(f).as_str()))
            .collect();
        let beside = match (paired.as_slice(), others.as_slice()) {
            ([one], _) | ([], [one]) => Some((one.colour, text.char_to_line(one.range.start) + 1)),
            _ => None,
        };
        // Lab and LCH can be read but not written yet.
        let notation = match found.notation {
            Notation::Lab => Notation::Oklab,
            Notation::Lch => Notation::Oklch,
            other => other,
        };
        Some(Change {
            doc,
            was: text.slice_to_string(found.range.clone()),
            range: found.range,
            before: found.colour,
            clipped: found.clipped,
            colour: found.colour,
            notation,
            typed: None,
            beside,
            palette,
        })
    }

    /// Take `text` as the colour, in the notation it is written in. Says
    /// whether it is one; if not, nothing changes.
    pub fn take(&mut self, text: &str) -> bool {
        let text = text.trim();
        let Some(read) = read(text).filter(|r| r.len == text.len()) else {
            return false;
        };
        self.colour = read.colour.bytes();
        self.notation = read.notation;
        self.typed = Some(text.to_owned());
        true
    }

    /// Choose a colour; its notation stays.
    pub fn choose(&mut self, colour: [u8; 4]) {
        self.colour = colour;
        self.typed = None;
    }

    /// Choose a notation; the colour stays.
    pub fn write_as(&mut self, notation: Notation) {
        self.notation = notation;
        self.typed = None;
    }

    /// The colour as it will be written. What was not changed stays as the
    /// file has it, in capitals or with commas.
    pub fn text(&self) -> String {
        if let Some(typed) = &self.typed {
            return typed.clone();
        }
        let same = read(&self.was).is_some_and(|r| r.notation == self.notation);
        if self.colour == self.before && same {
            return self.was.clone();
        }
        let colour = colour_of(self.colour);
        let text = colour
            .write(self.notation)
            .or_else(|| colour.write(Notation::Hex))
            .unwrap_or_default();
        let capitals = self.was.starts_with('#') && self.was.contains(|c: char| c.is_uppercase());
        if capitals && text.starts_with('#') {
            text.to_uppercase()
        } else {
            text
        }
    }

    /// Whether the colour can be written in `notation`.
    pub fn can(&self, notation: Notation) -> bool {
        colour_of(self.colour).write(notation).is_some()
    }

    /// Its contrast with white, with black and with the colour beside it.
    /// None where neither of two is opaque: what lies under them is unknown.
    pub fn contrasts(&self) -> Vec<(String, f64)> {
        let mut with = vec![
            ("white".to_owned(), [255; 4]),
            ("black".to_owned(), [0, 0, 0, 255]),
        ];
        if let Some((colour, line)) = self.beside {
            let name = colour_of(colour).write(Notation::Hex).unwrap_or_default();
            with.push((format!("{name} on line {line}"), colour));
        }
        let own = colour_of(self.colour);
        with.into_iter()
            .filter_map(|(name, other)| {
                let other = colour_of(other);
                let (a, b) = if other.alpha >= 1.0 {
                    (own.over(other), other)
                } else if own.alpha >= 1.0 {
                    (own, other.over(own))
                } else {
                    return None;
                };
                Some((name, a.contrast(b)))
            })
            .collect()
    }

    /// Write the colour into the document: one step to undo. Refused when
    /// the text there is no longer the one the change began with.
    pub fn apply(&self, ide: &mut Ide) -> Result<(), String> {
        let doc = ide
            .document(self.doc)
            .ok_or("The file is no longer open.")?;
        let now = (self.range.end <= doc.text.len_chars())
            .then(|| doc.text.slice_to_string(self.range.clone()));
        if now.as_ref() != Some(&self.was) {
            return Err("The text changed meanwhile, so the colour was left as it is.".into());
        }
        if ide.is_read_only(self.doc) {
            return Err("This file is read-only.".into());
        }
        let text = self.text();
        if text != self.was {
            ide.set_selection(self.doc, Selection::new(self.range.start, self.range.end));
            ide.edit(self.doc, EditCommand::Insert(text));
        }
        Ok(())
    }
}
