//! Unicode Inspector (`sorite.unicode-inspector/suspects`, P4E-050):
//! characters that are not what they seem. What counts as one is decided in
//! `ide_text::unicode`, which the inspector's list of a whole file asks
//! too; here are only the settings.

use ide_contracts::characters::Concern;
use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, MAX_PER_LINE, ScanContext, ScanProvider, ScanState,
    Unresolved,
};
use ide_text::unicode;

pub const ID: &str = "sorite.unicode-inspector/suspects";

const SAMPLE: &str = "let price\u{200b} = 10;\nlet p\u{430}ssword = \"10\u{a0}km\";\n";

#[derive(Debug, Default)]
pub struct Suspects;

impl ScanProvider for Suspects {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, _language: &str) -> bool {
        true
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("rust", SAMPLE))
    }

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        ScanState::default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        _state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let Some(out) = out else { return Ok(()) };
        // Bytes to characters, once along the line.
        let (mut byte, mut chars) = (0, line.start);
        for s in unicode::suspects(line.text, prose(cx.language), MAX_PER_LINE) {
            let setting = match s.concern {
                Concern::Space => "spaces",
                Concern::LookAlike(_) => "letters",
                Concern::Direction | Concern::Invisible | Concern::Control => "hidden",
            };
            if cx.bool(setting, true) {
                chars += line.text[byte..s.at].chars().count();
                byte = s.at;
                out.push(ComputedDecoration {
                    range: chars..chars + 1,
                    kind: ComputedKind::Suspect {
                        character: s.character,
                        concern: s.concern,
                    },
                });
            }
        }
        Ok(())
    }
}

/// Text for people, where a space that keeps words together is ordinary.
pub fn prose(language: &str) -> bool {
    matches!(language, "markdown" | "plaintext")
}
