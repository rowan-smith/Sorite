//! Fonts of the window and the editor (P4-035, ADR 0065): the person's
//! own choices over the chosen font profile over Sorite's defaults. The
//! core knows names and numbers; the frontend finds the families.

use ide_extensions::{
    AppearanceBundleContribution, Contributed, EDITOR_SIZES, INTERFACE_SIZES, LINE_HEIGHTS,
    TypographyContribution, is_font_family,
};

use ide_contracts::appearance::Slot;

use crate::appearance::{AppearanceSettings, builtin_pack};
use crate::config::Settings;

/// Interface text in points when nobody chose a size.
pub const INTERFACE_SIZE: f32 = 13.0;
/// The editor's line height, as a multiple of the text size, likewise.
pub const LINE_HEIGHT: f32 = 1.45;

/// The fonts to draw with. A family of `None` is Sorite's own list.
#[derive(Debug, Clone, PartialEq)]
pub struct Fonts {
    pub interface_family: Option<String>,
    /// Points, before the interface scale.
    pub interface_size: f32,
    pub editor_family: Option<String>,
    pub editor_size: f32,
    pub line_height: f32,
    pub ligatures: bool,
}

/// A font profile an enabled extension contributes.
#[derive(Debug, Clone, PartialEq)]
pub struct FontProfile {
    /// `publisher.extension/id`.
    pub id: String,
    pub font: TypographyContribution,
}

/// A bundle an enabled extension contributes, or Sorite's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub id: String,
    pub label: String,
    /// What it chooses, by full id.
    pub choices: Vec<(Slot, String)>,
}

/// The bundle that puts every slot back to Sorite's own.
pub const SORITE_BUNDLE: &str = "sorite.appearance/default";

impl Bundle {
    pub(crate) fn sorite() -> Self {
        Self {
            id: SORITE_BUNDLE.into(),
            label: "Sorite".into(),
            choices: Slot::ALL
                .into_iter()
                .map(|slot| (slot, builtin_pack(slot).to_owned()))
                .collect(),
        }
    }

    pub(crate) fn from_contribution(c: &Contributed<AppearanceBundleContribution>) -> Self {
        let full = |id: &str| {
            // The built-in themes are the only ids without an extension.
            if id.contains('/') || id.starts_with("builtin.") {
                id.to_owned()
            } else {
                c.qualified_id(id)
            }
        };
        Self {
            id: c.qualified_id(&c.item.id),
            label: c.item.label.clone(),
            choices: c
                .item
                .choices()
                .filter_map(|(slot, id)| Some((Slot::parse(slot)?, full(id))))
                .collect(),
        }
    }

    /// Whether `settings` have everything this bundle chooses.
    pub fn is_chosen(&self, settings: &AppearanceSettings) -> bool {
        self.choices
            .iter()
            .all(|(slot, id)| settings.selected(*slot).unwrap_or(builtin_pack(*slot)) == id)
            && (!self.choices.iter().any(|(s, _)| *s == Slot::Typography)
                || !settings.has_own_fonts())
    }
}

impl FontProfile {
    pub(crate) fn from_contribution(c: &Contributed<TypographyContribution>) -> Self {
        Self {
            id: c.qualified_id(&c.item.id),
            font: c.item.clone(),
        }
    }
}

fn family(name: &Option<String>) -> Option<String> {
    name.clone().filter(|n| is_font_family(n))
}

/// Values out of range (a settings file written by hand) are left out.
fn number(value: Option<f64>, range: &std::ops::RangeInclusive<f64>) -> Option<f32> {
    value.filter(|v| range.contains(v)).map(|v| v as f32)
}

impl Fonts {
    pub(crate) fn resolve(settings: &Settings, profile: Option<&FontProfile>) -> Self {
        let own = &settings.appearance;
        let interface = profile.map(|p| &p.font.interface);
        let editor = profile.map(|p| &p.font.editor);
        // `font_size` always has a value: the default one lets the
        // profile decide.
        let default_size = Settings::default().font_size;
        let chosen_size = (settings.font_size != default_size).then_some(settings.font_size);
        Self {
            interface_family: family(&own.interface_font)
                .or_else(|| interface.and_then(|i| family(&i.family))),
            interface_size: number(own.interface_font_size, &INTERFACE_SIZES)
                .or_else(|| interface.and_then(|i| number(i.size, &INTERFACE_SIZES)))
                .unwrap_or(INTERFACE_SIZE),
            editor_family: family(&own.editor_font)
                .or_else(|| editor.and_then(|e| family(&e.family))),
            editor_size: chosen_size
                .or_else(|| editor.and_then(|e| number(e.size, &EDITOR_SIZES)))
                .unwrap_or(default_size),
            line_height: number(own.editor_line_height, &LINE_HEIGHTS)
                .or_else(|| editor.and_then(|e| number(e.line_height, &LINE_HEIGHTS)))
                .unwrap_or(LINE_HEIGHT),
            ligatures: own
                .editor_ligatures
                .or_else(|| editor.and_then(|e| e.ligatures))
                .unwrap_or(true),
        }
    }
}

/// Why the font choices of `settings` cannot be saved, if they cannot.
pub(crate) fn check(settings: &AppearanceSettings) -> Result<(), String> {
    for name in settings.interface_font.iter().chain(&settings.editor_font) {
        if !is_font_family(name) {
            return Err("a font is the name of one installed family".into());
        }
    }
    for (what, value, range) in [
        (
            "the interface text size",
            settings.interface_font_size,
            INTERFACE_SIZES,
        ),
        ("the line height", settings.editor_line_height, LINE_HEIGHTS),
    ] {
        if value.is_some_and(|v| !range.contains(&v)) {
            return Err(format!(
                "{what} is from {} to {}",
                range.start(),
                range.end()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> FontProfile {
        FontProfile {
            id: "acme.fonts/compact".into(),
            font: TypographyContribution {
                id: "compact".into(),
                label: "Compact".into(),
                interface: ide_extensions::InterfaceFont {
                    family: Some("Inter".into()),
                    size: Some(12.0),
                },
                editor: ide_extensions::EditorFont {
                    family: Some("Iosevka".into()),
                    size: Some(15.0),
                    line_height: Some(1.2),
                    ligatures: Some(false),
                },
            },
        }
    }

    #[test]
    fn own_choices_win_over_the_profile_and_the_profile_over_the_defaults() {
        let mut settings = Settings::default();
        let plain = Fonts::resolve(&settings, None);
        assert_eq!(
            (
                plain.interface_size,
                plain.editor_size,
                plain.line_height,
                plain.ligatures
            ),
            (INTERFACE_SIZE, 14.0, LINE_HEIGHT, true)
        );
        assert_eq!(plain.editor_family, None);

        let p = profile();
        let from_profile = Fonts::resolve(&settings, Some(&p));
        assert_eq!(from_profile.interface_family.as_deref(), Some("Inter"));
        assert_eq!(from_profile.editor_size, 15.0);
        assert!(!from_profile.ligatures);

        settings.font_size = 20.0;
        settings.appearance.editor_font = Some("Hack".into());
        settings.appearance.editor_ligatures = Some(true);
        let own = Fonts::resolve(&settings, Some(&p));
        assert_eq!(own.editor_family.as_deref(), Some("Hack"));
        assert_eq!((own.editor_size, own.ligatures), (20.0, true));
        assert_eq!(own.line_height, 1.2);
        assert_eq!(own.interface_size, 12.0);
    }

    #[test]
    fn a_value_written_by_hand_that_cannot_be_drawn_is_left_out() {
        let mut settings = Settings::default();
        settings.appearance.interface_font = Some("A, B".into());
        settings.appearance.interface_font_size = Some(400.0);
        settings.appearance.editor_line_height = Some(f64::NAN);
        assert_eq!(
            Fonts::resolve(&settings, None),
            Fonts::resolve(&Settings::default(), None)
        );
        assert!(check(&settings.appearance).is_err());
    }
}
