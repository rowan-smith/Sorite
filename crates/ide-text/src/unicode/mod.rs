//! What Unicode says about characters: names, categories, scripts, which
//! characters look like an ASCII one, and the composed form of text (NFC);
//! and which characters of a line may not be what they seem ([`suspects`]).
//! For the Unicode Inspector (P4E-050).
//!
//! The facts are `unicode.bin`, made from the Unicode data files by
//! `tools/unicode/tables.py`: eleven sections, after the length of each in
//! four bytes. Nothing is unpacked or kept: an answer reads the few bytes it
//! needs. Numbers of three bytes and lengths are little endian.
//!
//! | Section | What |
//! |---|---|
//! | version | `17.0` |
//! | scripts | their names, one a line |
//! | ranges, range names | first and last of each range whose names follow a rule |
//! | kinds | from which character on which category and script hold |
//! | alike | a character and the ASCII one it looks like |
//! | decomposed | a character, its two parts (the second may be 0), and whether it is never composed again |
//! | marks | a character that goes onto the one before, and its combining class |
//! | words, index, names | each word once, every 128th name's place, and the names as numbers of words |

mod suspects;

pub use suspects::{Suspect, suspects};

const DATA: &[u8] = include_bytes!("unicode.bin");
const SECTIONS: usize = 11;

/// The `n`-th section.
fn section(n: usize) -> &'static [u8] {
    let len = |i: usize| -> usize {
        let bytes = DATA[i * 4..i * 4 + 4].try_into().expect("four bytes");
        u32::from_le_bytes(bytes) as usize
    };
    let start = SECTIONS * 4 + (0..n).map(len).sum::<usize>();
    &DATA[start..start + len(n)]
}

fn text(n: usize) -> &'static str {
    std::str::from_utf8(section(n)).unwrap_or_default()
}

fn u24(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

/// How many records of `size` bytes begin with a character up to `c`.
fn up_to(records: &[u8], size: usize, c: u32) -> usize {
    let (mut low, mut high) = (0, records.len() / size);
    while low < high {
        let middle = low.midpoint(high);
        if u24(&records[middle * size..]) <= c {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

/// The record of exactly `c`, without its first three bytes.
fn of(records: &'static [u8], size: usize, c: u32) -> Option<&'static [u8]> {
    let n = up_to(records, size, c).checked_sub(1)?;
    let record = &records[n * size..(n + 1) * size];
    (u24(record) == c).then_some(&record[3..])
}

/// The version of Unicode the facts are from.
pub fn version() -> &'static str {
    text(0)
}

const CATEGORIES: [&str; 30] = [
    "uppercase letter",
    "lowercase letter",
    "titlecase letter",
    "modifier letter",
    "letter",
    "mark without width",
    "mark with width",
    "enclosing mark",
    "digit",
    "number letter",
    "number",
    "connecting punctuation",
    "dash",
    "opening punctuation",
    "closing punctuation",
    "opening quotation mark",
    "closing quotation mark",
    "punctuation",
    "mathematical symbol",
    "currency symbol",
    "modifier symbol",
    "symbol",
    "space",
    "line separator",
    "paragraph separator",
    "control character",
    "format character",
    "surrogate",
    "private use",
    "not assigned",
];

fn kind(c: char) -> (usize, usize) {
    let kinds = section(4);
    let n = up_to(kinds, 5, u32::from(c)).max(1) - 1;
    (usize::from(kinds[n * 5 + 3]), usize::from(kinds[n * 5 + 4]))
}

/// The general category, in words: `uppercase letter`.
pub fn category(c: char) -> &'static str {
    CATEGORIES.get(kind(c).0).copied().unwrap_or("not assigned")
}

/// The script, as Unicode names it: `Latin`, `Cyrillic`; `Common` and
/// `Inherited` belong to several.
pub fn script(c: char) -> &'static str {
    text(1).split('\n').nth(kind(c).1).unwrap_or("Unknown")
}

/// Characters in order that have one script and mean something: first,
/// last, script. What is not assigned, private, a surrogate or a control
/// character is left out. For counting, without a look at each character.
pub fn script_runs() -> impl Iterator<Item = (u32, u32, &'static str)> {
    let names: Vec<&str> = text(1).split('\n').collect();
    let kinds = section(4);
    let count = kinds.len() / 5;
    (0..count).filter_map(move |n| {
        let record = &kinds[n * 5..n * 5 + 5];
        let last = match n + 1 < count {
            true => u24(&kinds[(n + 1) * 5..]) - 1,
            false => 0x10_FFFF,
        };
        let meant = !matches!(
            CATEGORIES.get(usize::from(record[3])),
            None | Some(&("control character" | "surrogate" | "private use" | "not assigned"))
        );
        let script = names.get(usize::from(record[4])).copied();
        meant.then_some((u24(record), last, script.unwrap_or("Unknown")))
    })
}

/// Letters, digits and marks.
fn in_words(c: char) -> bool {
    kind(c).0 <= 10
}

/// The visible ASCII character that `c`, which is none, looks like
/// (Unicode's `confusables.txt`).
pub fn looks_like(c: char) -> Option<char> {
    of(section(5), 4, u32::from(c)).map(|target| char::from(target[0]))
}

/// The name: `ZERO WIDTH SPACE`. Control characters have their old name.
/// `None` for characters without one.
pub fn name(c: char) -> Option<String> {
    let code = u32::from(c);
    let ranges = section(2).chunks_exact(6);
    for (range, called) in ranges.zip(text(3).split('\n')) {
        if (u24(range)..=u24(&range[3..])).contains(&code) {
            return if called.starts_with("CJK") {
                Some(format!("CJK UNIFIED IDEOGRAPH-{code:04X}"))
            } else if called.starts_with("Tangut") {
                Some(format!("TANGUT IDEOGRAPH-{code:04X}"))
            } else if called.starts_with("Hangul") {
                Some(hangul(code))
            } else {
                None
            };
        }
    }
    let (index, names) = (section(9), section(10));
    let block = up_to(index, 6, code).checked_sub(1)?;
    let record = &index[block * 6..];
    let (mut at, mut here) = (u24(&record[3..]) as usize, u24(record));
    // The next block counts from its own first character.
    let block = index
        .get(block * 6 + 9..)
        .map_or(names.len(), |next| u24(next) as usize);
    let names = &names[..block];
    let mut next = || {
        let (mut n, mut shift) = (0u32, 0);
        loop {
            let byte = *names.get(at)?;
            at += 1;
            n |= u32::from(byte & 0x7f) << shift;
            shift += 7;
            if byte < 0x80 {
                return Some(n as usize);
            }
        }
    };
    loop {
        here += next()? as u32;
        let count = next()?;
        if here > code {
            return None;
        }
        let words: Vec<usize> = (0..count).map_while(|_| next()).collect();
        if here == code {
            let name: Vec<&str> = words.into_iter().filter_map(word).collect();
            return Some(name.join(" ").replace('@', &format!("{code:04X}")));
        }
    }
}

fn word(n: usize) -> Option<&'static str> {
    text(8).split('\n').nth(n)
}

const S: u32 = 0xac00;
const L: u32 = 0x1100;
const V: u32 = 0x1161;
const T: u32 = 0x11a7;

/// A syllable's name is made of its letters' (Unicode, section 3.12).
fn hangul(code: u32) -> String {
    const FIRST: [&str; 19] = [
        "G", "GG", "N", "D", "DD", "R", "M", "B", "BB", "S", "SS", "", "J", "JJ", "C", "K", "T",
        "P", "H",
    ];
    const MIDDLE: [&str; 21] = [
        "A", "AE", "YA", "YAE", "EO", "E", "YEO", "YE", "O", "WA", "WAE", "OE", "YO", "U", "WEO",
        "WE", "WI", "YU", "EU", "YI", "I",
    ];
    const LAST: [&str; 28] = [
        "", "G", "GG", "GS", "N", "NJ", "NH", "D", "L", "LG", "LM", "LB", "LS", "LT", "LP", "LH",
        "M", "B", "BS", "S", "SS", "NG", "J", "C", "K", "T", "P", "H",
    ];
    let n = (code - S) as usize;
    format!(
        "HANGUL SYLLABLE {}{}{}",
        FIRST[n / 588],
        MIDDLE[n % 588 / 28],
        LAST[n % 28]
    )
}

/// The combining class: 0 for what stands on its own.
fn class(c: char) -> u8 {
    of(section(7), 4, u32::from(c)).map_or(0, |class| class[0])
}

fn decompose(c: char, out: &mut Vec<(u8, char)>) {
    let code = u32::from(c);
    if (S..S + 11172).contains(&code) {
        let n = code - S;
        let parts = [L + n / 588, V + n % 588 / 28, T + n % 28];
        let parts = parts.into_iter().filter(|p| *p != T);
        out.extend(parts.filter_map(char::from_u32).map(|c| (0, c)));
    } else if let Some(parts) = of(section(6), 10, code) {
        for part in [u24(parts), u24(&parts[3..])] {
            if let Some(part) = char::from_u32(part).filter(|p| *p != '\0') {
                decompose(part, out);
            }
        }
    } else {
        out.push((class(c), c));
    }
}

/// `a` followed by `b` as one character. `pairs` are those that compose.
fn compose(pairs: &[(u32, u32, u32)], a: char, b: char) -> Option<char> {
    let (a, b) = (u32::from(a), u32::from(b));
    if (L..L + 19).contains(&a) && (V..V + 21).contains(&b) {
        return char::from_u32(S + ((a - L) * 21 + b - V) * 28);
    }
    if (S..S + 11172).contains(&a) && (a - S).is_multiple_of(28) && (T + 1..T + 28).contains(&b) {
        return char::from_u32(a + b - T);
    }
    let n = pairs.binary_search_by_key(&(a, b), |p| (p.0, p.1)).ok()?;
    char::from_u32(pairs[n].2)
}

/// `text` in its composed form (NFC), if that is not what it is already.
pub fn composed(text: &str) -> Option<String> {
    // Nothing below U+0300 composes with what stands before it, and only a
    // few letters have another form.
    if text.chars().all(|c| u32::from(c) < 0x300) {
        return None;
    }
    let mut chars = Vec::with_capacity(text.len());
    text.chars().for_each(|c| decompose(c, &mut chars));
    // Marks on one letter stand in the order of their classes.
    for marks in chars.chunk_by_mut(|_, next| next.0 != 0) {
        let first = usize::from(marks[0].0 == 0);
        marks[first..].sort_by_key(|(class, _)| *class);
    }
    let mut pairs: Vec<(u32, u32, u32)> = section(6)
        .chunks_exact(10)
        .filter(|r| r[9] == 0)
        .map(|r| (u24(&r[3..]), u24(&r[6..]), u24(r)))
        .collect();
    pairs.sort_unstable();
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let (mut starter, mut last) = (None::<usize>, 0);
    for (class, c) in chars {
        if let Some(at) = starter {
            // Nothing of the same or a higher class may stand between.
            let free = at + 1 == out.len() || last != 0 && last < class;
            if free && let Some(one) = compose(&pairs, out[at], c) {
                out[at] = one;
                continue;
            }
        }
        if class == 0 {
            starter = Some(out.len());
        }
        last = class;
        out.push(c);
    }
    let out: String = out.into_iter().collect();
    (out != text).then_some(out)
}
