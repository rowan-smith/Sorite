//! A language's file-type icon: a short badge drawn in a tone. Tones are
//! token roles, never colours: the theme decides the colour, so a
//! contribution cannot break a theme's contrast.

use serde::{Deserialize, Serialize};

/// Longest badge, in characters (Unicode scalar values): `C++`, `M↓`.
pub const MAX_ICON_BADGE_CHARS: usize = 3;
/// Longest badge in bytes (three four-byte characters).
pub const MAX_ICON_BADGE_BYTES: usize = 12;

/// The tone a badge is drawn in; the theme maps each to a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconTone {
    Green,
    Blue,
    Yellow,
    Orange,
    Purple,
    Red,
    Teal,
    Muted,
}

impl IconTone {
    pub const ALL: [IconTone; 8] = [
        IconTone::Green,
        IconTone::Blue,
        IconTone::Yellow,
        IconTone::Orange,
        IconTone::Purple,
        IconTone::Red,
        IconTone::Teal,
        IconTone::Muted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            IconTone::Green => "green",
            IconTone::Blue => "blue",
            IconTone::Yellow => "yellow",
            IconTone::Orange => "orange",
            IconTone::Purple => "purple",
            IconTone::Red => "red",
            IconTone::Teal => "teal",
            IconTone::Muted => "muted",
        }
    }

    pub fn parse(name: &str) -> Option<IconTone> {
        IconTone::ALL.into_iter().find(|t| t.as_str() == name)
    }
}

/// A file-type icon: [`LanguageIcon::new`] is the only way to make one, so
/// every icon holds a valid badge.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct LanguageIcon {
    badge: String,
    tone: IconTone,
}

impl LanguageIcon {
    /// An icon with `badge` (1 to [`MAX_ICON_BADGE_CHARS`] printable
    /// characters, no whitespace or control characters).
    pub fn new(badge: &str, tone: IconTone) -> Result<Self, String> {
        check_badge(badge)?;
        Ok(Self {
            badge: badge.to_owned(),
            tone,
        })
    }

    pub fn badge(&self) -> &str {
        &self.badge
    }

    pub fn tone(&self) -> IconTone {
        self.tone
    }
}

/// Check a badge: 1 to [`MAX_ICON_BADGE_CHARS`] printable characters, no
/// whitespace, control or invisible characters.
pub(crate) fn check_badge(badge: &str) -> Result<(), String> {
    let chars = badge.chars().count();
    if chars == 0 || chars > MAX_ICON_BADGE_CHARS || badge.len() > MAX_ICON_BADGE_BYTES {
        return Err(format!(
            "an icon badge is 1 to {MAX_ICON_BADGE_CHARS} characters"
        ));
    }
    if badge
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || is_invisible(c))
    {
        return Err("an icon badge has no spaces, control or invisible characters".into());
    }
    Ok(())
}

/// Format characters that draw nothing or reorder text (zero-width,
/// bidirectional controls, byte order mark).
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_are_short_and_visible() {
        for ok in ["RS", "C#", "C++", "{}", "M↓", "J", "PY"] {
            assert_eq!(LanguageIcon::new(ok, IconTone::Blue).unwrap().badge(), ok);
        }
        for bad in [
            "",
            "RUST",
            " R",
            "R S",
            "R\t",
            "\u{7}",
            "A\u{200B}",
            "\u{202E}AB",
            "\u{FEFF}",
            "\n",
        ] {
            assert!(LanguageIcon::new(bad, IconTone::Blue).is_err(), "{bad:?}");
        }
        // Three four-byte characters fit; the byte bound is never the
        // tighter one for a valid count.
        assert!(LanguageIcon::new("😀😀😀", IconTone::Muted).is_ok());
    }

    #[test]
    fn tones_round_trip_by_name_and_serde() {
        for tone in IconTone::ALL {
            assert_eq!(IconTone::parse(tone.as_str()), Some(tone));
            let json = serde_json::to_string(&tone).unwrap();
            assert_eq!(json, format!("\"{}\"", tone.as_str()));
        }
        assert_eq!(IconTone::parse("#ff0000"), None);
        assert_eq!(IconTone::parse("Green"), None);
    }
}
