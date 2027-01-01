//! Characters that a reader does not see, or that change how others are
//! shown: the one list for everything that refuses, hides or marks them.

/// Characters that reorder text and could make it read as something else.
pub fn reorders_text(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Characters a reader does not see, or that change how others are shown:
/// Unicode's `Default_Ignorable_Code_Point` and its format characters
/// (`Cf`), and the blank ones that are neither.
pub fn invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
        | '\u{890}' | '\u{891}' | '\u{8e2}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}'
        | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// What may be wrong with a character where it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Concern {
    /// It changes the order in which the text around it is shown.
    Direction,
    /// Nothing is drawn for it.
    Invisible,
    /// It looks like a space and is none.
    Space,
    /// It is for a terminal or a printer, not for a reader.
    Control,
    /// It is another character than this ASCII one, which it looks like.
    LookAlike(char),
}

impl Concern {
    /// One sentence for a person.
    pub fn sentence(self) -> String {
        match self {
            Concern::Direction => "Changes the order in which the text around it is shown.".into(),
            Concern::Invisible => "Nothing is drawn for it.".into(),
            Concern::Space => "Looks like a space, but is another character.".into(),
            Concern::Control => "A control character, not meant to be read.".into(),
            Concern::LookAlike(ascii) => format!("Looks like {ascii}, but is another character."),
        }
    }
}

/// A short label for a character that cannot be drawn as itself: its usual
/// abbreviation, or `U+2062`.
pub fn label(c: char) -> String {
    const CONTROLS: [&str; 32] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "TAB", "LF", "VT", "FF",
        "CR", "SO", "SI", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM",
        "SUB", "ESC", "FS", "GS", "RS", "US",
    ];
    let short = match c {
        '\0'..='\u{1f}' => CONTROLS[c as usize],
        '\u{7f}' => "DEL",
        '\u{a0}' => "NBSP",
        '\u{ad}' => "SHY",
        '\u{34f}' => "CGJ",
        '\u{61c}' => "ALM",
        '\u{200b}' => "ZWSP",
        '\u{200c}' => "ZWNJ",
        '\u{200d}' => "ZWJ",
        '\u{200e}' => "LRM",
        '\u{200f}' => "RLM",
        '\u{2028}' => "LSEP",
        '\u{2029}' => "PSEP",
        '\u{202a}' => "LRE",
        '\u{202b}' => "RLE",
        '\u{202c}' => "PDF",
        '\u{202d}' => "LRO",
        '\u{202e}' => "RLO",
        '\u{202f}' => "NNBSP",
        '\u{2060}' => "WJ",
        '\u{2066}' => "LRI",
        '\u{2067}' => "RLI",
        '\u{2068}' => "FSI",
        '\u{2069}' => "PDI",
        '\u{feff}' => "BOM",
        _ => return format!("U+{:04X}", u32::from(c)),
    };
    short.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_reorders_text_is_invisible() {
        let reordering: Vec<char> = ('\0'..=char::MAX).filter(|c| reorders_text(*c)).collect();
        assert_eq!(reordering.len(), 12);
        assert!(reordering.iter().all(|c| invisible(*c)));
        for c in ['a', ' ', '\n', 'é', '中', '😀', '\u{301}'] {
            assert!(!invisible(c), "{c:?}");
        }
    }

    #[test]
    fn labels_are_short_and_ascii() {
        for c in ('\0'..=char::MAX).filter(|c| c.is_control() || invisible(*c)) {
            let label = label(c);
            assert!(
                label.is_ascii() && (2..=7).contains(&label.len()),
                "{label}"
            );
        }
        assert_eq!(label('\u{1b}'), "ESC");
        assert_eq!(label('\u{2062}'), "U+2062");
    }
}
