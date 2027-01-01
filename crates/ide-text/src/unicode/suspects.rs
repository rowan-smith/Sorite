//! The characters of a line that may not be what they seem, and only
//! those: a joiner inside a word of a script that needs it, the parts of an
//! emoji or a direction mark beside Hebrew are left alone, and so is every
//! letter that merely is not ASCII.

use ide_contracts::characters::{Concern, invisible, reorders_text};

use super::{in_words, looks_like, script};

/// A character that needs a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Suspect {
    /// Its first byte in the line.
    pub at: usize,
    pub character: char,
    pub concern: Concern,
}

/// The suspects of `line`, in their order, at most `limit`. In `prose`,
/// spaces that keep words together are ordinary.
pub fn suspects(line: &str, prose: bool, limit: usize) -> Vec<Suspect> {
    let mut found = Vec::new();
    // Nearly every line: nothing but printable ASCII.
    if line.bytes().all(|b| matches!(b, b' '..=b'~' | b'\t')) {
        return found;
    }
    let (mut before, mut word) = (None, 0);
    // Inside the letters that spell the region of a flag.
    let mut flag = false;
    for (at, c) in line.char_indices() {
        if !(in_words(c) || c == '_') {
            look_alikes(line, word..at, &mut found);
            word = at + c.len_utf8();
        }
        let after = line[at + c.len_utf8()..].chars().next();
        flag = c == '\u{1f3f4}' || flag && ('\u{e0020}'..='\u{e007f}').contains(&c);
        if !flag && let Some(concern) = concern(c, before, after, prose) {
            found.push(Suspect {
                at,
                character: c,
                concern,
            });
        }
        before = Some(c);
        if found.len() >= limit {
            break;
        }
    }
    look_alikes(line, word..line.len(), &mut found);
    found.sort_by_key(|s| s.at);
    found.truncate(limit);
    found
}

fn concern(c: char, before: Option<char>, after: Option<char>, prose: bool) -> Option<Concern> {
    // A neighbour that is seen and is not ASCII.
    let seen =
        |c: Option<char>| c.is_some_and(|c| !c.is_ascii() && !c.is_whitespace() && !hides(c));
    let variation = |c: char| matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}');
    Some(match c {
        '\t' => return None,
        _ if c.is_control() => Concern::Control,
        '\u{2028}' | '\u{2029}' => Concern::Control,
        // Marks for one place beside Hebrew or Arabic are there for it.
        '\u{61c}' | '\u{200e}' | '\u{200f}' if right_to_left(before) || right_to_left(after) => {
            return None;
        }
        _ if reorders_text(c) => Concern::Direction,
        // Joiners shape a word, or make one emoji of several.
        '\u{200c}' | '\u{200d}'
            if (seen(before) || before.is_some_and(variation)) && seen(after) =>
        {
            return None;
        }
        // `1️⃣` is a digit, a variation and a mark around both.
        _ if variation(c) && (seen(before) || after == Some('\u{20e3}')) => return None,
        '\u{180b}'..='\u{180f}' | '\u{2800}' if seen(before) || seen(after) => return None,
        // Signs for numbers and notes, drawn with what follows.
        '\u{600}'..='\u{605}' | '\u{6dd}' | '\u{70f}' | '\u{890}' | '\u{891}' | '\u{8e2}' => {
            return None;
        }
        '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1d173}'..='\u{1d17a}' => {
            return None;
        }
        _ if invisible(c) => Concern::Invisible,
        '\u{3000}' if seen(before) || seen(after) => return None,
        '\u{a0}' | '\u{202f}' if prose => return None,
        _ if c.is_whitespace() && c != ' ' => Concern::Space,
        // The one mark that compilers and readers take for a semicolon:
        // Unicode counts both as the same character.
        '\u{37e}' => Concern::LookAlike(';'),
        _ => return None,
    })
}

fn hides(c: char) -> bool {
    c.is_control() || invisible(c)
}

fn right_to_left(c: Option<char>) -> bool {
    matches!(
        c,
        Some(
            '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}',
        )
    )
}

/// The letters of another script in a word with ASCII letters, when each of
/// them looks like an ASCII one: `pаypal` with a Cyrillic `а`. A word of one
/// script has none, whatever its script, and neither has a word whose other
/// letters are plain to see.
fn look_alikes(line: &str, word: std::ops::Range<usize>, found: &mut Vec<Suspect>) {
    let start = word.start;
    let Some(word) = line.get(word).filter(|w| !w.is_ascii()) else {
        return;
    };
    if !word.bytes().any(|b| b.is_ascii_alphabetic()) {
        return;
    }
    let first = found.len();
    for (at, character) in word.char_indices().filter(|(_, c)| !c.is_ascii()) {
        if matches!(script(character), "Latin" | "Inherited" | "Common") {
            continue;
        }
        let Some(ascii) = looks_like(character) else {
            found.truncate(first);
            return;
        };
        found.push(Suspect {
            at: start + at,
            character,
            concern: Concern::LookAlike(ascii),
        });
    }
}
