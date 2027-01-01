//! Fonts of inspected files (Font Inspector, P4E-038): what the tab shows
//! of them, which characters a text lacks, and how two fonts differ. The
//! core reads the file (`ide_core::artifacts`) and the frontend draws;
//! nothing here knows a toolkit.

use std::collections::BTreeMap;

use ide_core::artifacts::{ArtifactEntry, ArtifactId, FontEntry};

/// What the tab shows of the font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Part {
    /// The sample text in several sizes.
    #[default]
    Text,
    /// Every character that the font has.
    Characters,
}

/// Which characters are listed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    /// Of one script, as Unicode names it.
    Script(String),
    /// That the other font lacks, and that only the other has.
    OnlyHere,
    OnlyThere,
}

/// How the font of a tab is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Which font of the file.
    pub index: u32,
    pub part: Part,
    pub sample: String,
    /// The values of the axes, in the font's order; empty: as it is.
    pub axes: Vec<f32>,
    /// Features that were switched on or off. The others are as usual.
    pub features: BTreeMap<String, bool>,
    pub filter: Filter,
    /// A character or its code, to find it.
    pub find: String,
    pub chosen: Option<char>,
    /// The artifact that this one is compared with.
    pub against: Option<ArtifactId>,
}

/// What is written before a person writes something else: every letter of
/// English, numbers, and signs that are often mistaken for each other.
pub const SAMPLE: &str = "The quick brown fox jumps over the lazy dog\n0123456789 Il1| O0o {}[]()";

/// The sizes of the sample text, in points.
pub const SIZES: [f32; 6] = [12.0, 16.0, 20.0, 28.0, 40.0, 64.0];

/// Most characters of the sample text.
pub const MAX_SAMPLE: usize = 1_000;

impl Default for Look {
    fn default() -> Self {
        Self {
            index: 0,
            part: Part::default(),
            sample: SAMPLE.into(),
            axes: Vec::new(),
            features: BTreeMap::new(),
            filter: Filter::default(),
            find: String::new(),
            chosen: None,
            against: None,
        }
    }
}

/// The font that the look names, else the first.
pub fn shown<'a>(entry: &'a ArtifactEntry, look: &Look) -> Option<&'a FontEntry> {
    let fonts = &entry.inspection()?.fonts;
    fonts
        .iter()
        .find(|f| f.index == look.index)
        .or_else(|| fonts.first())
}

/// `Inter Bold Italic`.
pub fn title(font: &FontEntry) -> String {
    format!("{} {}", font.family, font.style).trim().to_owned()
}

/// Values by the four letters of their names.
pub type Tagged<T> = Vec<([u8; 4], T)>;

/// Axes and features as a text engine takes them: four letters each.
pub fn settings(font: &FontEntry, look: &Look) -> (Tagged<f32>, Tagged<bool>) {
    let tag = |text: &str| -> Option<[u8; 4]> {
        let mut out = [b' '; 4];
        (text.is_ascii() && text.len() <= 4)
            .then(|| out[..text.len()].copy_from_slice(text.as_bytes()))?;
        Some(out)
    };
    let axes = (font.axes.iter().zip(&look.axes))
        .filter_map(|(axis, value)| Some((tag(&axis.tag)?, value.clamp(axis.min, axis.max))));
    let features = (look.features.iter())
        .filter(|(name, _)| font.features.iter().any(|f| f.tag == **name))
        .filter_map(|(name, on)| Some((tag(name)?, *on)));
    (axes.collect(), features.collect())
}

/// Features that text has without being asked: they can be switched off,
/// the others on.
pub fn usual(tag: &str) -> bool {
    matches!(
        tag,
        "calt"
            | "ccmp"
            | "clig"
            | "curs"
            | "kern"
            | "liga"
            | "locl"
            | "mark"
            | "mkmk"
            | "rclt"
            | "rlig"
    )
}

/// The features that a person can choose: not those that a script needs to
/// be right at all.
pub fn offered(font: &FontEntry) -> impl Iterator<Item = &ide_core::artifacts::FontFeature> {
    font.features.iter().filter(|f| {
        !matches!(
            f.tag.as_str(),
            "ccmp"
                | "curs"
                | "locl"
                | "mark"
                | "mkmk"
                | "rclt"
                | "rlig"
                | "size"
                | "aalt"
                | "init"
                | "medi"
                | "fina"
                | "isol"
                | "med2"
                | "fin2"
                | "fin3"
                | "akhn"
                | "rphf"
                | "rkrf"
                | "pref"
                | "blwf"
                | "half"
                | "abvf"
                | "pstf"
                | "vatu"
                | "cjct"
                | "nukt"
                | "pres"
                | "abvs"
                | "blws"
                | "psts"
                | "haln"
                | "dist"
                | "abvm"
                | "blwm"
                | "ljmo"
                | "vjmo"
                | "tjmo"
                | "vert"
                | "vrt2"
                | "valt"
                | "vkrn"
                | "vpal"
                | "vhal"
        )
    })
}

/// Characters of `text` that the font lacks, each once, in order. What is
/// never drawn does not count.
pub fn missing(font: &FontEntry, text: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    for c in text.chars() {
        let unseen = c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}');
        if !unseen && !font.has(c) && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// `U+0041 LATIN CAPITAL LETTER A`.
pub fn character(c: char) -> String {
    let code = format!("U+{:04X}", u32::from(c));
    match ide_core::text::unicode::name(c) {
        Some(name) => format!("{code} {name}"),
        None => code,
    }
}

/// How many characters are named one by one.
const MAX_NAMED: usize = 12;
/// And up to how many of them with their names.
const MAX_FULL: usize = 3;

/// What the font lacks for the sample text, in words.
pub fn missing_text(missing: &[char]) -> String {
    // Few are named, as they may look like others; of many, the code is
    // enough.
    let few = missing.len() <= MAX_FULL;
    let one = |c: &char| {
        let what = match few {
            true => character(*c),
            false => format!("U+{:04X}", u32::from(*c)),
        };
        match c.is_whitespace() {
            true => what,
            false => format!("{c} ({what})"),
        }
    };
    let named: Vec<String> = missing.iter().take(MAX_NAMED).map(one).collect();
    match missing.len() {
        0 => "It has every character of the text.".into(),
        n if n > MAX_NAMED => format!("Missing: {} and {} more", named.join(", "), n - MAX_NAMED),
        _ => format!("Missing: {}", named.join(", ")),
    }
}

/// What is in `a` and not in `b`. Both are in order and do not touch.
pub fn without(a: &[(u32, u32)], b: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut rest = b;
    for &(first, last) in a {
        let mut from = first;
        while let Some(&(start, end)) = rest.first() {
            if start > last {
                break;
            }
            if end >= from {
                if start > from {
                    out.push((from, start - 1));
                }
                from = from.max(end + 1);
            }
            if end > last {
                break;
            }
            rest = &rest[1..];
        }
        if from <= last {
            out.push((from, last));
        }
    }
    out
}

/// Characters in order, found by their place without listing them all.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listed {
    runs: Vec<(u32, u32)>,
    /// How many come before each run.
    before: Vec<usize>,
    len: usize,
}

impl Listed {
    pub fn new(runs: Vec<(u32, u32)>) -> Self {
        let mut out = Self::default();
        for (a, b) in runs {
            out.before.push(out.len);
            out.runs.push((a, b));
            out.len += (b - a + 1) as usize;
        }
        out
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, place: usize) -> Option<char> {
        let run = self
            .before
            .partition_point(|b| *b <= place)
            .checked_sub(1)?;
        let (a, b) = self.runs[run];
        let c = a.checked_add(u32::try_from(place - self.before[run]).ok()?)?;
        (c <= b).then(|| char::from_u32(c))?
    }

    /// Where `c` is, or the next one after it.
    pub fn place(&self, c: char) -> Option<usize> {
        let c = u32::from(c);
        let run = self.runs.partition_point(|(_, b)| *b < c);
        let (a, _) = self.runs.get(run)?;
        Some(self.before[run] + c.saturating_sub(*a) as usize)
    }
}

/// The characters that `filter` leaves of `font`, compared with `other`.
pub fn listed(font: &FontEntry, filter: &Filter, other: Option<&FontEntry>) -> Listed {
    let none: &[(u32, u32)] = &[];
    let theirs = other.map_or(none, |o| &o.coverage[..]);
    Listed::new(match filter {
        Filter::All => font.coverage.to_vec(),
        Filter::OnlyHere => without(&font.coverage, theirs),
        Filter::OnlyThere => without(theirs, &font.coverage),
        Filter::Script(script) => {
            // What is not of this script, taken away.
            let of: Vec<(u32, u32)> = ide_core::text::unicode::script_runs()
                .filter(|(_, _, name)| name == script)
                .map(|(a, b, _)| (a, b))
                .collect();
            let others = without(&[(0, 0x10_FFFF)], &of);
            without(&font.coverage, &others)
        }
    })
}

/// The scripts of the font's characters, by name.
pub fn scripts(font: &FontEntry) -> Vec<&'static str> {
    let mut out: Vec<&str> = ide_core::text::unicode::script_runs()
        .filter(|(a, b, _)| {
            let next = font.coverage.partition_point(|(_, last)| last < a);
            font.coverage.get(next).is_some_and(|(first, _)| first <= b)
        })
        .map(|(_, _, name)| name)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// `3 of 1,204`, or only how many when the chosen one is not listed.
pub fn count_text(listed: &Listed, chosen: Option<usize>) -> String {
    let all = super::settings::grouped(listed.len() as u64);
    match chosen {
        Some(at) => format!("{} of {all}", super::settings::grouped(at as u64 + 1)),
        None => format!("{all} characters"),
    }
}

/// How many characters each of two fonts has that the other lacks.
pub fn difference_text(font: &FontEntry, other: &FontEntry) -> String {
    let count = |runs: &[(u32, u32)]| Listed::new(runs.to_vec()).len() as u64;
    let here = count(&without(&font.coverage, &other.coverage));
    let there = count(&without(&other.coverage, &font.coverage));
    match (here, there) {
        (0, 0) => "Both have the same characters.".into(),
        _ => format!(
            "{} only in {}, {} only in {}",
            super::settings::grouped(here),
            title(font),
            super::settings::grouped(there),
            title(other)
        ),
    }
}

/// What was meant in the search field: a character, or its code.
pub fn sought(text: &str) -> Option<char> {
    let text = text.trim();
    let mut letters = text.chars();
    if let (Some(c), None) = (letters.next(), letters.next()) {
        return Some(c);
    }
    let code = ["U+", "u+", "0x", "\\u"]
        .iter()
        .find_map(|p| text.strip_prefix(p));
    u32::from_str_radix(code.unwrap_or(text).trim_matches(['{', '}']), 16)
        .ok()
        .and_then(char::from_u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::artifacts::{FontAxis, FontFeature};

    fn font(coverage: &[(u32, u32)]) -> FontEntry {
        let feature = |tag: &str| FontFeature {
            tag: tag.into(),
            name: None,
        };
        FontEntry {
            index: 0,
            family: "Test".into(),
            style: "Bold".into(),
            weight: 700,
            width: 5,
            italic: false,
            units_per_em: 1000,
            ascent: 800,
            descent: -200,
            line_gap: 0,
            glyphs: 10,
            axes: vec![FontAxis {
                tag: "wght".into(),
                name: "Weight".into(),
                min: 100.0,
                default: 400.0,
                max: 900.0,
                hidden: false,
            }],
            instances: Vec::new(),
            features: vec![feature("liga"), feature("mark"), feature("ss01")],
            coverage: coverage.to_vec().into(),
            undrawn: None,
        }
    }

    #[test]
    fn missing_characters_are_named_once() {
        let f = font(&[(0x20, 0x59)]);
        // Lines and what joins emoji are not drawn.
        assert_eq!(missing(&f, "AZ\nZ é\u{200D}\u{FE0F}"), ['Z', 'é']);
        assert_eq!(
            missing_text(&['Z', '\u{a0}']),
            "Missing: Z (U+005A LATIN CAPITAL LETTER Z), U+00A0 NO-BREAK SPACE"
        );
        let many: Vec<char> = ('a'..='z').collect();
        assert!(missing_text(&many).ends_with("and 14 more"));
        assert!(missing_text(&[]).starts_with("It has every"));
    }

    #[test]
    fn what_one_font_has_and_another_lacks() {
        let (a, b) = (
            [(1, 10), (20, 30), (40, 40)],
            [(0, 1), (5, 6), (10, 22), (29, 50)],
        );
        assert_eq!(without(&a, &b), [(2, 4), (7, 9), (23, 28)]);
        assert_eq!(without(&a, &[]), a);
        assert_eq!(without(&b, &[(0, 99)]), []);
        // Every pair of small sets, against one character at a time.
        let set = |bits: u32| {
            let mut runs: Vec<(u32, u32)> = Vec::new();
            for c in (0..7).filter(|c| bits >> c & 1 == 1) {
                match runs.last_mut() {
                    Some((_, last)) if *last + 1 == c => *last = c,
                    _ => runs.push((c, c)),
                }
            }
            runs
        };
        for a in 0..128 {
            for b in 0..128 {
                assert_eq!(without(&set(a), &set(b)), set(a & !b), "{a} {b}");
            }
        }
        let (f, g) = (font(&[(0x41, 0x43)]), font(&[(0x42, 0x50)]));
        assert_eq!(difference_text(&f, &f), "Both have the same characters.");
        assert_eq!(
            difference_text(&f, &g),
            "1 only in Test Bold, 13 only in Test Bold"
        );
    }

    #[test]
    fn characters_are_found_by_place_and_by_code() {
        let f = font(&[(0x41, 0x43), (0x3B1, 0x3B2), (0x1F642, 0x1F642)]);
        let all = listed(&f, &Filter::All, None);
        let list: Vec<char> = (0..all.len()).map(|i| all.get(i).unwrap()).collect();
        assert_eq!(list, ['A', 'B', 'C', 'α', 'β', '🙂']);
        assert_eq!(all.get(6), None);
        for (i, c) in list.iter().enumerate() {
            assert_eq!(all.place(*c), Some(i));
        }
        assert_eq!((all.place('D'), all.place('\u{1FFFF}')), (Some(3), None));
        let greek = listed(&f, &Filter::Script("Greek".into()), None);
        assert_eq!((greek.len(), greek.get(1)), (2, Some('β')));
        assert_eq!(scripts(&f), ["Common", "Greek", "Latin"]);
        for (text, c) in [
            ("A", 'A'),
            ("U+41", 'A'),
            ("1f642", '🙂'),
            (r"\u{3b1}", 'α'),
            ("7", '7'),
        ] {
            assert_eq!(sought(text), Some(c), "{text}");
        }
        assert_eq!(sought("word"), None);
    }

    #[test]
    fn what_is_set_is_what_the_font_has() {
        let f = font(&[]);
        let look = Look {
            axes: vec![5000.0],
            features: [("liga".to_owned(), false), ("smcp".to_owned(), true)].into(),
            ..Look::default()
        };
        assert_eq!(
            settings(&f, &look),
            (vec![(*b"wght", 900.0)], vec![(*b"liga", false)])
        );
        let choice: Vec<_> = offered(&f).map(|f| f.tag.as_str()).collect();
        assert_eq!(choice, ["liga", "ss01"]);
        assert!(usual("liga") && !usual("ss01"));
    }
}
