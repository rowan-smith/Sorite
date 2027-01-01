//! The facts against Unicode's own test file and some known characters.

use ide_contracts::characters::{Concern, label};
use ide_text::unicode::{Suspect, category, composed, looks_like, name, script, suspects, version};

#[test]
fn characters_have_their_names() {
    assert_eq!(version(), "17.0");
    for (c, says) in [
        ('A', "LATIN CAPITAL LETTER A"),
        ('\0', "NULL"),
        ('\u{1b}', "ESCAPE"),
        ('\u{200b}', "ZERO WIDTH SPACE"),
        ('\u{202e}', "RIGHT-TO-LEFT OVERRIDE"),
        ('\u{feff}', "ZERO WIDTH NO-BREAK SPACE"),
        ('\u{43e}', "CYRILLIC SMALL LETTER O"),
        ('\u{1f600}', "GRINNING FACE"),
        ('\u{4e2d}', "CJK UNIFIED IDEOGRAPH-4E2D"),
        ('\u{f900}', "CJK COMPATIBILITY IDEOGRAPH-F900"),
        ('\u{17000}', "TANGUT IDEOGRAPH-17000"),
        ('\u{d55c}', "HANGUL SYLLABLE HAN"),
        ('\u{ac00}', "HANGUL SYLLABLE GA"),
        ('\u{e01ef}', "VARIATION SELECTOR-256"),
        ('\u{e007f}', "CANCEL TAG"),
    ] {
        assert_eq!(name(c).as_deref(), Some(says));
    }
    // Every 128th name starts a block of its own.
    let named = ('\0'..='\u{2ff}').filter(|c| name(*c).is_some()).count();
    assert_eq!(named, 768 - 4, "all but four controls");
    for c in ['\u{e000}', '\u{378}', '\u{10ffff}', '\u{80}'] {
        assert_eq!(name(c), None, "{c:?}");
    }
}

#[test]
fn categories_and_scripts() {
    for (c, kind, of) in [
        ('a', "lowercase letter", "Latin"),
        ('\u{410}', "uppercase letter", "Cyrillic"),
        ('\u{a0}', "space", "Common"),
        ('\u{200b}', "format character", "Common"),
        ('\u{301}', "mark without width", "Inherited"),
        ('\u{e000}', "private use", "Unknown"),
        ('\u{10ffff}', "not assigned", "Unknown"),
        ('\0', "control character", "Common"),
    ] {
        assert_eq!((category(c), script(c)), (kind, of), "{c:?}");
    }
}

#[test]
fn letters_of_another_script_in_an_ascii_word() {
    assert_eq!(looks_like('\u{43e}'), Some('o'));
    assert_eq!(looks_like('\u{37e}'), Some(';'));
    assert_eq!(looks_like('o'), None);
    assert_eq!(looks_like('\u{e9}'), None);
    let found = suspects("let passw\u{43e}rd = 1;", false, 9);
    let one = Suspect {
        at: 9,
        character: '\u{43e}',
        concern: Concern::LookAlike('o'),
    };
    assert_eq!(found, [one]);
    assert_eq!(labels("return x\u{37e}"), ["U+037E"]);
    assert_eq!(labels("_\u{441}ount"), ["U+0441"]);
}

/// The labels of what is found in a line of code.
fn labels(line: &str) -> Vec<String> {
    let found = suspects(line, false, 99);
    found.iter().map(|s| label(s.character)).collect()
}

#[test]
fn ordinary_writing_is_left_alone() {
    for line in [
        "fn main() {\t}",
        "caf\u{e9} cafe\u{301} na\u{131}f Stra\u{df}e",
        // Words of one script, and words whose other letters are plain.
        "\u{441}\u{43e}\u{440}\u{43e}\u{43a} GET\u{43e}\u{43c} \u{394}x API-\u{43a}\u{43b}\u{44e}\u{447}",
        // Emoji of several characters, a keycap, and a flag of Wales.
        "\u{1f469}\u{200d}\u{1f4bb} \u{2764}\u{fe0f}\u{200d}\u{1f525} 1\u{fe0f}\u{20e3}",
        "\u{1f3f4}\u{e0067}\u{e0062}\u{e0077}\u{e006c}\u{e0073}\u{e007f}",
        // Persian and Hindi use joiners inside words.
        "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645} \u{915}\u{94d}\u{200d}\u{937}",
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd}\u{200e}!",
        "\u{65e5}\u{672c}\u{3000}\u{8a9e}",
        "\u{201c}quoted\u{201d} \u{2013} \u{2026} \u{2192} \u{d7}",
    ] {
        assert_eq!(labels(line), [""; 0], "{line}");
    }
    // Spaces that keep words together belong to prose.
    assert!(suspects("10\u{a0}km", true, 9).is_empty());
}

#[test]
fn what_cannot_be_seen_is_found() {
    for (line, says) in [
        ("a\u{200b}b", vec!["ZWSP"]),
        ("a\u{200d}b", vec!["ZWJ"]),
        ("10\u{a0}km", vec!["NBSP"]),
        ("x\u{3000}=", vec!["U+3000"]),
        ("a\u{fe0f}", vec!["U+FE0F"]),
        ("\u{1b}[31m\u{7f}", vec!["ESC", "DEL"]),
        ("ok\u{e0041}", vec!["U+E0041"]),
        ("\u{3164}", vec!["U+3164"]),
        ("\u{feff}x", vec!["BOM"]),
        // "Trojan Source": a comment that seems to end before the code.
        (
            "/*\u{202e} } \u{2066}if admin\u{2069} \u{2066} begin */",
            vec!["RLO", "LRI", "PDI", "LRI"],
        ),
    ] {
        assert_eq!(labels(line), says, "{line:?}");
    }
    assert_eq!(suspects(&"\u{200b}".repeat(500), false, 10).len(), 10);
}

/// Unicode's own cases, a few hundred of each part of its file.
#[test]
fn text_is_composed_as_unicode_says() {
    check(include_str!("normalization.txt"));
    assert_eq!(composed("plain é"), None);
}

/// All of them: `NORMALIZATION_TEST` names the file.
#[test]
#[ignore = "needs Unicode's NormalizationTest.txt"]
fn all_of_unicodes_cases() {
    let file = std::env::var("NORMALIZATION_TEST").unwrap();
    check(&std::fs::read_to_string(file).unwrap());
}

fn check(cases: &str) {
    let mut count = 0;
    for line in cases.lines().filter(|l| l.contains(';')) {
        let columns: Vec<String> = line
            .split(';')
            .take(5)
            .map(|c| {
                let codes = c.split(' ').filter_map(|c| u32::from_str_radix(c, 16).ok());
                codes.filter_map(char::from_u32).collect()
            })
            .collect();
        if line.starts_with('#') || columns.len() < 5 {
            continue;
        }
        count += 1;
        // NFC of the first three is the second, of the last two the fourth.
        for (from, to) in [(0, 1), (1, 1), (2, 1), (3, 3), (4, 3)] {
            let out = composed(&columns[from]).unwrap_or_else(|| columns[from].clone());
            assert_eq!(out, columns[to], "{line}");
        }
    }
    assert!(count > 500, "{count}");
}
