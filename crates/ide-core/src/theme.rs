//! Themes.
//!
//! Two layers are kept separate:
//! - [`AppTheme`] styles shared UI: panels, tabs, status bar, menus.
//! - [`EditorTheme`] styles the text area: background, selection, caret,
//!   syntax classes and decoration styles.
//!
//! A theme entry combines one of each. Extension themes contribute editor
//! colours and inherit the built-in application theme of their kind. A
//! format 6 colour theme (ADR 0065) may also set the workbench roles of
//! `ide_contracts::colour_roles`. No role stands for what draws trust,
//! permissions or approvals: a frontend draws those with the built-in
//! theme's colours, so an extension cannot restyle or hide them.

use std::collections::BTreeMap;
use std::sync::Arc;

use ide_extensions::{
    ColorThemeContribution, ColorThemeKind, Contributed, DecorationStyle, ThemeContribution,
    ThemeKind,
};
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

    /// Set one colour by its key in a manifest (`background`,
    /// `bracketNesting.1`); false for a key that names nothing.
    pub fn set(&mut self, key: &str, color: Rgba) -> bool {
        let slot = match key {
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
                return true;
            }
            _ => return false,
        };
        *slot = color;
        true
    }

    /// Apply contributed colours. Unknown keys are reported, not fatal.
    fn apply(
        &mut self,
        editor: &BTreeMap<String, String>,
        syntax: &BTreeMap<String, String>,
    ) -> Vec<String> {
        let mut unknown = Vec::new();
        for (key, value) in editor {
            if let Some(color) = Rgba::parse(value)
                && !self.set(key, color)
            {
                unknown.push(format!("editor.{key}"));
            }
        }
        for (key, value) in syntax {
            match (syntax_class(key), Rgba::parse(value)) {
                (Some(class), Some(color)) => {
                    self.syntax.insert(class, color);
                }
                _ => unknown.push(format!("syntax.{key}")),
            }
        }
        unknown
    }
}

fn syntax_class(key: &str) -> Option<HighlightClass> {
    HighlightClass::ALL.iter().find(|c| c.key() == key).copied()
}

/// What a contributed colour theme sets itself. A frontend puts it over
/// its own version of the built-in theme of the same kind and checks that
/// the result can be read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnColours {
    /// By editor key (`background`).
    pub editor: BTreeMap<String, Rgba>,
    pub syntax: BTreeMap<HighlightClass, Rgba>,
    /// By role (`ide_contracts::colour_roles::WORKBENCH_ROLES`).
    pub workbench: BTreeMap<&'static str, Rgba>,
}

/// A selectable theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// `builtin.light`, `builtin.dark` or `extension.id/theme-id`.
    pub id: String,
    pub label: String,
    pub app: AppTheme,
    pub editor: EditorTheme,
    /// Made for people who need strong contrast.
    pub high_contrast: bool,
    /// The colours a format 6 colour theme sets; `None` for the built-in
    /// themes and for themes of the editor alone.
    pub own: Option<Arc<OwnColours>>,
}

impl Theme {
    /// The built-in theme of the same kind.
    pub fn builtin_base(&self) -> &'static str {
        match (self.app.variant, self.high_contrast) {
            (ThemeVariant::Dark, false) => BUILTIN_DARK,
            (ThemeVariant::Light, false) => BUILTIN_LIGHT,
            (ThemeVariant::Dark, true) => BUILTIN_HIGH_CONTRAST_DARK,
            (ThemeVariant::Light, true) => BUILTIN_HIGH_CONTRAST_LIGHT,
        }
    }

    pub fn variant(&self) -> ThemeVariant {
        self.app.variant
    }
}

pub const BUILTIN_LIGHT: &str = "builtin.light";
pub const BUILTIN_DARK: &str = "builtin.dark";
pub const BUILTIN_HIGH_CONTRAST_DARK: &str = "builtin.high-contrast-dark";
pub const BUILTIN_HIGH_CONTRAST_LIGHT: &str = "builtin.high-contrast-light";

/// Every built-in theme.
pub fn builtins() -> [Theme; 4] {
    [
        builtin_dark(),
        builtin_light(),
        builtin_high_contrast_dark(),
        builtin_high_contrast_light(),
    ]
}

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
        high_contrast: false,
        own: None,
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
        high_contrast: false,
        own: None,
    }
}

/// Sorite High Contrast Dark: white on black, every syntax colour at
/// least 7:1 on it.
pub fn builtin_high_contrast_dark() -> Theme {
    use HighlightClass as H;
    let hex = |v| Rgba::parse(v).unwrap_or(Rgba::rgb(255, 255, 255));
    let mut theme = builtin_dark();
    theme.id = BUILTIN_HIGH_CONTRAST_DARK.into();
    theme.label = "High Contrast Dark".into();
    theme.high_contrast = true;
    let (black, white) = (hex("#000000"), hex("#ffffff"));
    theme.app = AppTheme {
        variant: ThemeVariant::Dark,
        surface: black,
        panel: black,
        border: hex("#98a2b3"),
        text: hex("#f5f7fa"),
        text_muted: hex("#d3d9e3"),
        accent: hex("#9cc3ff"),
        tab_active: black,
        tab_inactive: black,
        status_bar: black,
        status_text: hex("#f5f7fa"),
        warning_banner: hex("#3a2c00"),
        error: hex("#ffb0b8"),
    };
    let e = &mut theme.editor;
    e.background = black;
    e.foreground = hex("#f5f7fa");
    e.gutter_background = black;
    e.gutter_foreground = hex("#b6becb");
    e.line_highlight = hex("#141a23");
    e.selection = hex("#0b3a75");
    e.caret = white;
    e.info = hex("#9cc3ff");
    e.warning = hex("#ffd479");
    e.error = hex("#ffb0b8");
    e.syntax = syntax(&[
        (H::Keyword, hex("#d3c2ff")),
        (H::Function, hex("#a9cbff")),
        (H::Macro, hex("#a9cbff")),
        (H::Type, hex("#8fe3dc")),
        (H::Constructor, hex("#8fe3dc")),
        (H::String, hex("#9be8bb")),
        (H::Escape, hex("#8fe3dc")),
        (H::Number, hex("#ffd98a")),
        (H::Constant, hex("#ffd98a")),
        (H::Comment, hex("#b6becb")),
        (H::Attribute, hex("#ffbd91")),
        (H::Property, hex("#ffb0b8")),
        (H::VariableBuiltin, hex("#ffb0b8")),
        (H::Tag, hex("#ffb0b8")),
        (H::Label, hex("#8fe3dc")),
        (H::Module, hex("#8fe3dc")),
        (H::Operator, hex("#f5f7fa")),
        (H::Punctuation, hex("#d3d9e3")),
    ]);
    theme
}

/// Sorite High Contrast Light: black on white, every syntax colour at
/// least 7:1 on it.
pub fn builtin_high_contrast_light() -> Theme {
    use HighlightClass as H;
    let hex = |v| Rgba::parse(v).unwrap_or(Rgba::rgb(0, 0, 0));
    let mut theme = builtin_light();
    theme.id = BUILTIN_HIGH_CONTRAST_LIGHT.into();
    theme.label = "High Contrast Light".into();
    theme.high_contrast = true;
    let (black, white) = (hex("#000000"), hex("#ffffff"));
    theme.app = AppTheme {
        variant: ThemeVariant::Light,
        surface: white,
        panel: white,
        border: hex("#4a5260"),
        text: black,
        text_muted: hex("#2b323d"),
        accent: hex("#0b3f9e"),
        tab_active: white,
        tab_inactive: white,
        status_bar: white,
        status_text: black,
        warning_banner: hex("#fff3c4"),
        error: hex("#86101d"),
    };
    let e = &mut theme.editor;
    e.background = white;
    e.foreground = black;
    e.gutter_background = white;
    e.gutter_foreground = hex("#3d4653");
    e.line_highlight = hex("#eef3ff");
    e.selection = hex("#cfe0ff");
    e.caret = black;
    e.info = hex("#0b3f9e");
    e.warning = hex("#523400");
    e.error = hex("#86101d");
    e.syntax = syntax(&[
        (H::Keyword, hex("#452a86")),
        (H::Function, hex("#123f7d")),
        (H::Macro, hex("#123f7d")),
        (H::Type, hex("#0b4540")),
        (H::Constructor, hex("#0b4540")),
        (H::String, hex("#0a4429")),
        (H::Escape, hex("#0b4540")),
        (H::Number, hex("#523400")),
        (H::Constant, hex("#523400")),
        (H::Comment, hex("#3d4653")),
        (H::Attribute, hex("#6b2c06")),
        (H::Property, hex("#86101d")),
        (H::VariableBuiltin, hex("#86101d")),
        (H::Tag, hex("#86101d")),
        (H::Label, hex("#0b4540")),
        (H::Module, hex("#0b4540")),
        (H::Operator, black),
        (H::Punctuation, hex("#2b323d")),
    ]);
    theme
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
    let unknown = editor.apply(&contributed.item.editor, &contributed.item.syntax);
    (
        Theme {
            id: contributed.qualified_id(&contributed.item.id),
            label: contributed.item.label.clone(),
            app: base.app,
            editor,
            high_contrast: false,
            own: None,
        },
        unknown,
    )
}

/// Build a colour theme of the whole window over the built-in theme of
/// its kind. Returns the theme and what of it is not used: names that
/// mean nothing, and see-through surfaces, whose contrast would depend on
/// what happens to lie below.
pub fn from_color_theme(contributed: &Contributed<ColorThemeContribution>) -> (Theme, Vec<String>) {
    let item = &contributed.item;
    let mut theme = match item.kind {
        ColorThemeKind::Dark => builtin_dark(),
        ColorThemeKind::Light => builtin_light(),
        ColorThemeKind::HighContrastDark => builtin_high_contrast_dark(),
        ColorThemeKind::HighContrastLight => builtin_high_contrast_light(),
    };
    theme.id = contributed.qualified_id(&item.id);
    theme.label = item.label.clone();
    let mut own = OwnColours::default();
    let mut unused = Vec::new();
    for (key, value) in &item.editor {
        let Some(colour) = Rgba::parse(value) else {
            continue;
        };
        let surface = matches!(key.as_str(), "background" | "gutter_background");
        if (surface && colour.0[3] != 255) || !theme.editor.set(key, colour) {
            unused.push(format!("editor.{key}"));
        } else {
            own.editor.insert(key.clone(), colour);
        }
    }
    for (key, value) in &item.syntax {
        match (syntax_class(key), Rgba::parse(value)) {
            (Some(class), Some(colour)) => {
                theme.editor.syntax.insert(class, colour);
                own.syntax.insert(class, colour);
            }
            _ => unused.push(format!("syntax.{key}")),
        }
    }
    for (key, value) in &item.workbench {
        match (
            ide_contracts::colour_roles::workbench_role(key),
            Rgba::parse(value),
        ) {
            (Some(role), Some(colour)) if role == "hover" || colour.0[3] == 255 => {
                own.workbench.insert(role, colour);
            }
            _ => unused.push(format!("workbench.{key}")),
        }
    }
    theme.own = Some(Arc::new(own));
    (theme, unused)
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
        for theme in builtins() {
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

    #[test]
    fn a_colour_theme_keeps_what_it_sets_and_says_what_it_cannot() {
        let table = |entries: &[(&str, &str)]| {
            entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let contribution = Contributed {
            extension_id: "ex.themes".into(),
            item: ColorThemeContribution {
                id: "night".into(),
                label: "Night".into(),
                kind: ColorThemeKind::HighContrastDark,
                editor: table(&[("background", "#01020380"), ("caret", "#ffcc00")]),
                syntax: table(&[("keyword", "#ff0000"), ("noun", "#ff0000")]),
                workbench: table(&[
                    ("panel", "#101112"),
                    ("hover", "#ffffff10"),
                    ("toolbar", "#10111280"),
                    ("safety.trust", "#101112"),
                ]),
            },
        };
        let (theme, unused) = from_color_theme(&contribution);
        assert_eq!(theme.id, "ex.themes/night");
        assert_eq!(theme.builtin_base(), BUILTIN_HIGH_CONTRAST_DARK);
        assert_eq!(
            unused,
            [
                "editor.background",
                "syntax.noun",
                "workbench.safety.trust",
                "workbench.toolbar"
            ]
        );
        let own = theme.own.unwrap();
        assert_eq!(
            own.workbench.keys().copied().collect::<Vec<_>>(),
            ["hover", "panel"]
        );
        assert_eq!(theme.editor.background, Rgba::rgb(0, 0, 0));
        assert_eq!(theme.editor.caret, Rgba::rgb(0xff, 0xcc, 0));
        assert_eq!(theme.app, builtin_high_contrast_dark().app);
    }
}
