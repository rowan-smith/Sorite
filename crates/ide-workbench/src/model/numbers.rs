//! Explain Number (P4E-040): everything a number or a date at a place can
//! mean, each to copy. What the code says comes first; the rest is for the
//! person to choose from, and says what it takes the number for.

use std::ops::Range;

use ide_core::Ide;
use ide_core::contracts::decorations::ComputedKind;
use ide_core::contracts::quantity::{self, Meaning, Scale};
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;

/// Most characters looked at on each side of the caret.
const REACH: usize = 64;

/// The extension that gives the hints and this explanation.
pub const EXTENSION: &str = "sorite.literal-hints";

/// A number, and its readings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explained {
    pub doc: DocumentId,
    /// As the file writes it.
    pub source: String,
    /// What it is taken for, and what it then is.
    pub readings: Vec<(&'static str, String)>,
}

/// Points in time worth offering for a number without a unit: 1990 to
/// 2100.
const LIKELY: Range<i128> = 631_152_000..4_102_444_800;

/// Explain what stands at `offset` of `doc`: the selection if there is
/// one, a number, or a date with a time. `None` if there is none.
pub fn explain(ide: &Ide, doc: DocumentId, offset: usize) -> Option<Explained> {
    let document = ide.document(doc)?;
    let text = &document.text;
    let line = text.char_to_line(offset.min(text.len_chars()));
    let known = ide
        .decorations(doc, line..line + 1)
        .into_iter()
        .find_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Explained { meaning, value })
                if d.range.start <= offset && offset <= d.range.end =>
            {
                Some((d.range, meaning, value))
            }
            _ => None,
        });
    if let Some((range, meaning, value)) = known {
        let value = i128::from(value);
        let mut readings = vec![(called(meaning), meaning.explain(value)?)];
        let others = of_number(value).into_iter();
        readings.extend(others.filter(|(name, _)| *name != called(meaning)));
        return Some(Explained {
            doc,
            source: text.slice_to_string(range),
            readings,
        });
    }
    let selection = &document.selection;
    let chosen = (selection.start() <= offset && offset <= selection.end())
        .then(|| selection.start()..selection.end())
        .filter(|r| !r.is_empty() && r.len() <= REACH)
        .map(|r| text.slice_to_string(r).trim().to_owned());
    let source = match chosen {
        Some(chosen) => chosen,
        None => {
            let start = text.line_to_char(line).max(offset.saturating_sub(REACH));
            let before = text.slice_to_string(start..offset);
            let after = text.slice_to_string(offset..(offset + REACH).min(text.len_chars()));
            let around = |part: fn(char) -> bool| {
                let left: Vec<char> = before.chars().rev().take_while(|c| part(*c)).collect();
                let right = after.chars().take_while(|c| part(*c));
                let all: String = left.into_iter().rev().chain(right).collect();
                all.trim().to_owned()
            };
            let moment = around(|c| c.is_ascii_digit() || "-:+.,TtZz ".contains(c));
            if quantity::moment(&moment).is_some() {
                moment
            } else {
                around(|c| c.is_alphanumeric() || c == '_' || c == '\'')
            }
        }
    };
    let readings = match quantity::moment(&source) {
        Some((nanos, zone)) => of_moment(nanos, zone.is_some()),
        None => {
            let value = quantity::integer(&source)?;
            let mut readings = of_number(value);
            if value.to_string() != source {
                readings.insert(0, ("Decimal", value.to_string()));
            }
            readings
        }
    };
    (!readings.is_empty()).then_some(Explained {
        doc,
        source,
        readings,
    })
}

fn called(meaning: Meaning) -> &'static str {
    match meaning {
        Meaning::Status => "HTTP status",
        Meaning::Instant(Scale::Nanoseconds) => "Nanoseconds since 1970",
        Meaning::Instant(Scale::Microseconds) => "Microseconds since 1970",
        Meaning::Instant(Scale::Milliseconds) => "Milliseconds since 1970",
        Meaning::Instant(Scale::Seconds) => "Seconds since 1970",
        Meaning::Instant(_) => "Since 1970",
        Meaning::Span(Scale::Nanoseconds) => "Nanoseconds",
        Meaning::Span(Scale::Microseconds) => "Microseconds",
        Meaning::Span(Scale::Milliseconds) => "Milliseconds",
        Meaning::Span(Scale::Seconds) => "Seconds",
        Meaning::Span(Scale::Minutes) => "Minutes",
        Meaning::Span(Scale::Hours) => "Hours",
        Meaning::Span(Scale::Days) => "Days",
        Meaning::Bytes(1) => "Bytes",
        Meaning::Bytes(1_024) => "KiB",
        Meaning::Bytes(1_048_576) => "MiB",
        Meaning::Bytes(_) => "GiB",
    }
}

/// Everything a number can mean.
fn of_number(value: i128) -> Vec<(&'static str, String)> {
    let mut readings = Vec::new();
    let mut add = |meaning: Meaning| {
        readings.extend(meaning.explain(value).map(|text| (called(meaning), text)));
    };
    add(Meaning::Status);
    for (scale, each) in [
        (Scale::Seconds, 1),
        (Scale::Milliseconds, 1_000),
        (Scale::Microseconds, 1_000_000),
        (Scale::Nanoseconds, 1_000_000_000),
    ] {
        if LIKELY.contains(&(value / each)) {
            add(Meaning::Instant(scale));
        }
    }
    add(Meaning::Span(Scale::Seconds));
    add(Meaning::Span(Scale::Milliseconds));
    let [binary, decimal] = quantity::bytes_both(value);
    readings.extend(binary.map(|text| ("Bytes, by 1,024", text)));
    readings.extend(decimal.map(|text| ("Bytes, by 1,000", text)));
    if value > 9 {
        readings.push(("Hexadecimal", format!("0x{value:x}")));
        if value < 1 << 16 {
            readings.push(("Binary", format!("0b{value:b}")));
        }
    }
    readings
}

fn of_moment(nanos: i128, zoned: bool) -> Vec<(&'static str, String)> {
    let mut readings = Vec::new();
    let utc = if zoned {
        "In UTC"
    } else {
        "No zone given: as UTC"
    };
    readings.extend(quantity::instant(nanos).map(|text| (utc, text)));
    readings.push((
        "Seconds since 1970",
        nanos.div_euclid(1_000_000_000).to_string(),
    ));
    readings.push((
        "Milliseconds since 1970",
        nanos.div_euclid(1_000_000).to_string(),
    ));
    readings
}
