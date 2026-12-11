//! Themes.
//!
//! Two layers are kept separate:
//! - [`AppTheme`] styles shared UI: panels, tabs, status bar, menus.
//! - [`EditorTheme`] styles the text area: background, selection, caret,
//!   syntax classes and decoration styles.
//!
//! A theme entry combines one of each. Extension themes contribute editor
//! colours only and inherit the built-in application theme of their kind,
//! so an extension cannot restyle (or hide) IDE chrome such as trust
//! banners.

use std::collections::BTreeMap;

use ide_extensions::{Contributed, DecorationStyle, ThemeContribution, ThemeKind};
use ide_languages::HighlightClass;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    pub const fn from_rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    /// Parse `#rrggbb` or `#rrggbbaa`.
    pub fn parse(value: &str) -> Option<Self> {
        let hex = value.strip_prefix('#')?;
        let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        match hex.len() {
            6 => Some(Self::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Self::from_rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeVariant {
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppTheme {
    pub variant: ThemeVariant,
    pub surface: Rgba,
    pub panel: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub tab_active: Rgba,
    pub tab_inactive: Rgba,
    pub status_bar: Rgba,
    pub status_text: Rgba,
    pub warning_banner: Rgba,
    pub error: Rgba,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorTheme {
    pub background: Rgba,
    pub foreground: Rgba,
    pub gutter_background: Rgba,
    pub gutter_foreground: Rgba,
    pub line_highlight: Rgba,
    pub selection: Rgba,
    pub caret: Rgba,
    pub syntax: BTreeMap<HighlightClass, Rgba>,
    pub info: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub highlight: Rgba,
    /// Colour roles of role sequences (`editor.bracketNesting.1` ...,
    /// ADR 0073): every bundled theme defines all of them. A contributed
    /// theme sets them as `bracketNesting.1` and so on under `editor`.
    pub roles: BTreeMap<String, Rgba>,
}

impl EditorTheme {
    pub fn syntax_color(&self, class: HighlightClass) -> Rgba {
        self.syntax.get(&class).copied().unwrap_or(self.foreground)
    }

    pub fn decoration_color(&self, style: DecorationStyle) -> Rgba {
        match style {
            DecorationStyle::Info => self.info,
            DecorationStyle::Warning => self.warning,
            DecorationStyle::Error => self.error,
            DecorationStyle::Highlight => self.highlight,
        }
    }

    /// Apply contributed colours. Unknown keys are reported, not fatal.
    fn apply(&mut self, contribution: &ThemeContribution) -> Vec<String> {
        let mut unknown = Vec::new();
        for (key, value) in &contribution.editor {
            let Some(color) = Rgba::parse(value) else {
                continue;
            };
            let slot = match key.as_str() {
                "background" => &mut self.background,
                "foreground" => &mut self.foreground,
                "gutter_background" => &mut self.gutter_background,
                "gutter_foreground" => &mut self.gutter_foreground,
                "line_highlight" => &mut self.line_highlight,
                "selection" => &mut self.selection,
                "caret" => &mut self.caret,
                "info" => &mut self.info,
                "warning" => &mut self.warning,
                "error" => &mut self.error,
                "highlight" => &mut self.highlight,
                role if ide_contracts::colour_roles::role(&format!("editor.{role}")).is_some() => {
                    self.roles.insert(format!("editor.{role}"), color);
                    continue;
                }
                _ => {
                    unknown.push(format!("editor.{key}"));
                    continue;
                }
            };
            *slot = color;
        }
        for (key, value) in &contribution.syntax {
            match (
                HighlightClass::ALL.iter().find(|c| c.key() == key),
                Rgba::parse(value),
            ) {
                (Some(class), Some(color)) => {
                    self.syntax.insert(*class, color);
                }
                _ => unknown.push(format!("syntax.{key}")),
            }
        }
        unknown
    }
}

/// A selectable theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// `builtin.light`, `builtin.dark` or `extension.id/theme-id`.
    pub id: String,
    pub label: String,
    pub app: AppTheme,
    pub editor: EditorTheme,
}

impl Theme {
    pub fn variant(&self) -> ThemeVariant {
        self.app.variant
    }
}

pub const BUILTIN_LIGHT: &str = "builtin.light";
pub const BUILTIN_DARK: &str = "builtin.dark";

fn syntax(entries: &[(HighlightClass, Rgba)]) -> BTreeMap<HighlightClass, Rgba> {
    entries.iter().copied().collect()
}

pub fn builtin_light() -> Theme {
    use HighlightClass as H;
    Theme {
        id: BUILTIN_LIGHT.into(),
        label: "Light".into(),
        app: AppTheme {
            variant: ThemeVariant::Light,
            surface: Rgba::rgb(0xf6, 0xf7, 0xf9),
            panel: Rgba::rgb(0xee, 0xf0, 0xf3),
            border: Rgba::rgb(0xd5, 0xd9, 0xe0),
            text: Rgba::rgb(0x1f, 0x23, 0x28),
            text_muted: Rgba::rgb(0x5b, 0x63, 0x6e),
            accent: Rgba::rgb(0x1f, 0x6f, 0xeb),
            tab_active: Rgba::rgb(0xff, 0xff, 0xff),
            tab_inactive: Rgba::rgb(0xe6, 0xe9, 0xee),
            status_bar: Rgba::rgb(0xe6, 0xe9, 0xee),
            status_text: Rgba::rgb(0x33, 0x3a, 0x44),
            warning_banner: Rgba::rgb(0xff, 0xf3, 0xc4),
            error: Rgba::rgb(0xc5, 0x22, 0x1f),
        },
        editor: EditorTheme {
            background: Rgba::rgb(0xff, 0xff, 0xff),
            foreground: Rgba::rgb(0x1f, 0x23, 0x28),
            gutter_background: Rgba::rgb(0xfa, 0xfb, 0xfc),
            gutter_foreground: Rgba::rgb(0x8c, 0x95, 0x9f),
            line_highlight: Rgba::rgb(0xf3, 0xf6, 0xfa),
            selection: Rgba::from_rgba(0x1f, 0x6f, 0xeb, 0x40),
            caret: Rgba::rgb(0x1f, 0x23, 0x28),
            syntax: syntax(&[
                (H::Keyword, Rgba::rgb(0xa6, 0x26, 0xa4)),
                (H::Function, Rgba::rgb(0x40, 0x78, 0xf2)),
                (H::Macro, Rgba::rgb(0x40, 0x78, 0xf2)),
                (H::Type, Rgba::rgb(0xc1, 0x84, 0x01)),
                (H::Constructor, Rgba::rgb(0xc1, 0x84, 0x01)),
                (H::String, Rgba::rgb(0x50, 0xa1, 0x4f)),
                (H::Escape, Rgba::rgb(0x0e, 0x7c, 0x86)),
                (H::Number, Rgba::rgb(0x98, 0x68, 0x01)),
                (H::Constant, Rgba::rgb(0x98, 0x68, 0x01)),
                (H::Comment, Rgba::rgb(0x8a, 0x91, 0x99)),
                (H::Attribute, Rgba::rgb(0x98, 0x68, 0x01)),
                (H::Property, Rgba::rgb(0xe4, 0x56, 0x49)),
                (H::VariableBuiltin, Rgba::rgb(0xe4, 0x56, 0x49)),
                (H::Tag, Rgba::rgb(0xe4, 0x56, 0x49)),
                (H::Label, Rgba::rgb(0x0e, 0x7c, 0x86)),
                (H::Module, Rgba::rgb(0xc1, 0x84, 0x01)),
                (H::Operator, Rgba::rgb(0x38, 0x3a, 0x42)),
                (H::Punctuation, Rgba::rgb(0x55, 0x5a, 0x63)),
            ]),
            info: Rgba::rgb(0x1f, 0x6f, 0xeb),
            warning: Rgba::rgb(0xb0, 0x76, 0x00),
            error: Rgba::rgb(0xd1, 0x24, 0x2f),
            highlight: Rgba::from_rgba(0xff, 0xd3, 0x3d, 0x66),
            roles: nesting_roles(
                &[
                    "#a37f00", "#a626a4", "#0b6bcb", "#098658", "#c4511a", "#4f7a00",
                ],
                &[
                    "#a37f0040",
                    "#a626a440",
                    "#0b6bcb40",
                    "#09865840",
                    "#c4511a40",
                    "#4f7a0040",
                ],
            ),
        },
    }
}

pub fn builtin_dark() -> Theme {
    use HighlightClass as H;
    Theme {
        id: BUILTIN_DARK.into(),
        label: "Dark".into(),
        app: AppTheme {
            variant: ThemeVariant::Dark,
            surface: Rgba::rgb(0x1b, 0x1e, 0x23),
            panel: Rgba::rgb(0x21, 0x25, 0x2b),
            border: Rgba::rgb(0x33, 0x38, 0x40),
            text: Rgba::rgb(0xd7, 0xdb, 0xe0),
            text_muted: Rgba::rgb(0x8b, 0x93, 0x9e),
            accent: Rgba::rgb(0x4c, 0x9a, 0xff),
            tab_active: Rgba::rgb(0x28, 0x2c, 0x34),
            tab_inactive: Rgba::rgb(0x1e, 0x21, 0x27),
            status_bar: Rgba::rgb(0x18, 0x1a, 0x1f),
            status_text: Rgba::rgb(0xb4, 0xbb, 0xc4),
            warning_banner: Rgba::rgb(0x4a, 0x3b, 0x12),
            error: Rgba::rgb(0xff, 0x7b, 0x72),
        },
        editor: EditorTheme {
            background: Rgba::rgb(0x28, 0x2c, 0x34),
            foreground: Rgba::rgb(0xab, 0xb2, 0xbf),
            gutter_background: Rgba::rgb(0x25, 0x29, 0x30),
            gutter_foreground: Rgba::rgb(0x63, 0x6d, 0x83),
            line_highlight: Rgba::rgb(0x2f, 0x34, 0x3e),
            selection: Rgba::from_rgba(0x4c, 0x9a, 0xff, 0x55),
            caret: Rgba::rgb(0x52, 0x8b, 0xff),
            syntax: syntax(&[
                (H::Keyword, Rgba::rgb(0xc6, 0x78, 0xdd)),
                (H::Function, Rgba::rgb(0x61, 0xaf, 0xef)),
                (H::Macro, Rgba::rgb(0x61, 0xaf, 0xef)),
                (H::Type, Rgba::rgb(0xe5, 0xc0, 0x7b)),
                (H::Constructor, Rgba::rgb(0xe5, 0xc0, 0x7b)),
                (H::String, Rgba::rgb(0x98, 0xc3, 0x79)),
                (H::Escape, Rgba::rgb(0x56, 0xb6, 0xc2)),
                (H::Number, Rgba::rgb(0xd1, 0x9a, 0x66)),
                (H::Constant, Rgba::rgb(0xd1, 0x9a, 0x66)),
                (H::Comment, Rgba::rgb(0x7f, 0x84, 0x8e)),
                (H::Attribute, Rgba::rgb(0xd1, 0x9a, 0x66)),
                (H::Property, Rgba::rgb(0xe0, 0x6c, 0x75)),
                (H::VariableBuiltin, Rgba::rgb(0xe0, 0x6c, 0x75)),
                (H::Tag, Rgba::rgb(0xe0, 0x6c, 0x75)),
                (H::Label, Rgba::rgb(0x56, 0xb6, 0xc2)),
                (H::Module, Rgba::rgb(0xe5, 0xc0, 0x7b)),
                (H::Operator, Rgba::rgb(0xab, 0xb2, 0xbf)),
                (H::Punctuation, Rgba::rgb(0x9d, 0xa5, 0xb4)),
            ]),
            info: Rgba::rgb(0x61, 0xaf, 0xef),
            warning: Rgba::rgb(0xe5, 0xc0, 0x7b),
            error: Rgba::rgb(0xff, 0x6b, 0x6b),
            highlight: Rgba::from_rgba(0xe5, 0xc0, 0x7b, 0x40),
            roles: nesting_roles(
                &[
                    "#ffd700", "#da70d6", "#179fff", "#4ec9b0", "#f78c6c", "#c3e88d",
                ],
                &[
                    "#ffd70040",
                    "#da70d640",
                    "#179fff40",
                    "#4ec9b040",
                    "#f78c6c40",
                    "#c3e88d40",
                ],
            ),
        },
    }
}

/// The twelve nesting roles from six bracket and six indent colours.
fn nesting_roles(brackets: &[&str; 6], indents: &[&str; 6]) -> BTreeMap<String, Rgba> {
    let mut roles = BTreeMap::new();
    for (prefix, colours) in [
        ("editor.bracketNesting", brackets),
        ("editor.indentNesting", indents),
    ] {
        for (i, colour) in colours.iter().enumerate() {
            if let Some(rgba) = Rgba::parse(colour) {
                roles.insert(format!("{prefix}.{}", i + 1), rgba);
            }
        }
    }
    roles
}

/// Build a theme from an extension contribution layered over the built-in
/// theme of the same kind. Returns the theme and any ignored keys.
pub fn from_contribution(contributed: &Contributed<ThemeContribution>) -> (Theme, Vec<String>) {
    let base = match contributed.item.kind {
        ThemeKind::Light => builtin_light(),
        ThemeKind::Dark => builtin_dark(),
    };
    let mut editor = base.editor;
    let unknown = editor.apply(&contributed.item);
    (
        Theme {
            id: contributed.qualified_id(&contributed.item.id),
            label: contributed.item.label.clone(),
            app: base.app,
            editor,
        },
        unknown,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(Rgba::parse("#0a0B0c"), Some(Rgba::rgb(10, 11, 12)));
        assert_eq!(Rgba::parse("#01020304"), Some(Rgba::from_rgba(1, 2, 3, 4)));
        assert_eq!(Rgba::parse("0a0b0c"), None);
        assert_eq!(Rgba::parse("#zzzzzz"), None);
    }

    #[test]
    fn extension_theme_overrides_editor_only() {
        let contribution = Contributed {
            extension_id: "ex.themes".into(),
            item: ThemeContribution {
                id: "paper".into(),
                label: "Paper".into(),
                kind: ThemeKind::Light,
                editor: [
                    ("background".to_owned(), "#fffff0".to_owned()),
                    ("bogus".to_owned(), "#000000".to_owned()),
                ]
                .into(),
                syntax: [("keyword".to_owned(), "#ff0000".to_owned())].into(),
            },
        };
        let (theme, unknown) = from_contribution(&contribution);
        assert_eq!(theme.id, "ex.themes/paper");
        assert_eq!(theme.editor.background, Rgba::rgb(0xff, 0xff, 0xf0));
        assert_eq!(
            theme.editor.syntax_color(HighlightClass::Keyword),
            Rgba::rgb(0xff, 0, 0)
        );
        assert_eq!(
            theme.app,
            builtin_light().app,
            "app chrome is not overridable"
        );
        assert_eq!(unknown, vec!["editor.bogus"]);
    }

    #[test]
    fn every_syntax_class_has_a_color_in_builtins() {
        for theme in [builtin_light(), builtin_dark()] {
            for class in HighlightClass::ALL {
                if class == HighlightClass::Variable {
                    continue; // plain variables use the foreground colour
                }
                assert!(
                    theme.editor.syntax.contains_key(&class),
                    "{} lacks {class:?}",
                    theme.id
                );
            }
        }
    }
}
