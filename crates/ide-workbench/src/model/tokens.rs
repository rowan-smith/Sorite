//! Design tokens (UI-002): the one source of colours, type sizes, spacing,
//! sizes, shapes and motion for the native workbench, as data. Views read
//! roles from [`Tokens`]; no view names a colour or a size of its own (a
//! lint in `apps/desktop` enforces it).
//!
//! Sorite Dark and Sorite Light carry the values of the owner's reference
//! (unified UI U3 and the prototype in `docs/static/design/`), adjusted
//! where a contrast check failed ([`TEXT_PAIRS`]). The workbench chrome
//! always comes from these tokens: an extension theme contributes editor
//! colours only, so it can never restyle trust, approval or attribution
//! chrome. Built-in themes also take their editor surfaces from the tokens
//! ([`editor_theme`]); an extension theme keeps its own.

use ide_core::theme::{BUILTIN_DARK, BUILTIN_LIGHT, EditorTheme, Rgba, Theme, ThemeVariant};

/// Colour roles of the chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The editor and the active tab.
    pub editor: Rgba,
    /// Tool windows, the bottom dock, dialogs.
    pub panel: Rgba,
    /// The top toolbar and the inactive tab strip.
    pub toolbar: Rgba,
    /// Activity bars.
    pub rail: Rgba,
    /// Status bar.
    pub status: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    /// Secondary text: hints, counts, times.
    pub text_muted: Rgba,
    /// Text of a selected or active item (a little brighter than `text`).
    pub text_strong: Rgba,
    pub accent: Rgba,
    /// Text on an accent fill.
    pub on_accent: Rgba,
    pub selection: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    /// Fill of a hovered row or button.
    pub hover: Rgba,
    /// Fill of a pressed button.
    pub pressed: Rgba,
    pub focus_ring: Rgba,
    /// Text of a disabled control.
    pub disabled: Rgba,
    /// Fill of a count badge.
    pub badge: Rgba,
    /// Text fields and other inputs.
    pub input: Rgba,
    /// The current line in the editor.
    pub current_line: Rgba,
    /// Line numbers.
    pub gutter_text: Rgba,
    /// File-type badge colours, by the tone a language module names
    /// (`IconTone`); `Muted` is `text_muted`.
    pub tones: Tones,
}

/// The colours of the file-type badges' tones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tones {
    pub green: Rgba,
    pub blue: Rgba,
    pub yellow: Rgba,
    pub orange: Rgba,
    pub purple: Rgba,
    pub red: Rgba,
    pub teal: Rgba,
}

impl Palette {
    /// The colour of a file-type badge tone.
    pub fn tone(&self, tone: ide_core::languages::IconTone) -> Rgba {
        use ide_core::languages::IconTone as T;
        match tone {
            T::Green => self.tones.green,
            T::Blue => self.tones.blue,
            T::Yellow => self.tones.yellow,
            T::Orange => self.tones.orange,
            T::Purple => self.tones.purple,
            T::Red => self.tones.red,
            T::Teal => self.tones.teal,
            T::Muted => self.text_muted,
        }
    }
}

/// Default logical sizes (U4): starting points, not constraints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizes {
    pub toolbar: f32,
    pub activity_bar: f32,
    pub left_panel: f32,
    pub right_panel: f32,
    pub editor_tabs: f32,
    /// The breadcrumb row under the editor tabs.
    pub breadcrumbs: f32,
    pub bottom_dock: f32,
    pub status_bar: f32,
    /// A tool-window header.
    pub panel_header: f32,
    /// A row of a tree or list.
    pub row: f32,
    /// An icon drawn in a row or a button.
    pub icon: f32,
    /// The slot a file's icon or badge takes before its name (three badge
    /// characters fit).
    pub file_icon: f32,
    /// A square icon-only button.
    pub icon_button: f32,
    /// The widest tab title before it is cut.
    pub max_tab: f32,
    /// A splitter's grab width.
    pub splitter: f32,
    /// One level of indentation in a tree.
    pub indent: f32,
    /// A short text field (a name, a filter, a value).
    pub field_narrow: f32,
    /// A text field of a form.
    pub field: f32,
    /// A wide text field (paths, commands, arguments).
    pub field_wide: f32,
    /// A dialog's width.
    pub dialog: f32,
    /// A wide dialog (a diff, a review).
    pub dialog_wide: f32,
    /// A short scrolled list inside a view (watches, breakpoints).
    pub list_short: f32,
    /// A scrolled list inside a view or a dialog.
    pub list: f32,
    /// Tallest a scrolled list in a dialog grows.
    pub list_max: f32,
    /// Smallest and largest width a side panel can be dragged to.
    pub side_min: f32,
    pub side_max: f32,
    /// Smallest and largest height (or width) of the bottom dock.
    pub dock_min: f32,
    pub dock_max: f32,
    /// Room the editor keeps when the window is small: tool windows and
    /// the dock give way first (U4).
    pub editor_min_width: f32,
    pub editor_min_height: f32,
    /// The editor's scroll bars.
    pub scrollbar: f32,
    /// Shortest a scroll bar's thumb gets.
    pub thumb_min: f32,
    /// Narrowest a popup list (completion) gets.
    pub popup_min: f32,
    /// Widest a popup, a toast or a notice grows.
    pub popup: f32,
    /// Widest a hover or signature popup grows.
    pub popup_wide: f32,
    /// Room kept at a row's right edge for a status badge.
    pub badge: f32,
    /// The AI chat's message box.
    pub chat_input: f32,
    /// Smallest height a scrolled transcript keeps.
    pub transcript_min: f32,
}

/// Spacing scale, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing {
    pub xs: f32,
    pub s: f32,
    pub m: f32,
    pub l: f32,
    pub xl: f32,
}

/// Type sizes. The fonts themselves are the existing ones (owner decision
/// 2026-12-11): the interface's and the editor's font lists are unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Type {
    /// Interface text (U4: 13).
    pub ui: f32,
    /// Hints, badges, line numbers.
    pub small: f32,
    /// A dialog or view heading.
    pub heading: f32,
    /// The Sorite wordmark beside the mark in the toolbar.
    pub brand: f32,
    /// A file-type badge ("RS", "{}") in the tree and on tabs.
    pub badge: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
}

/// Borders, radii and strokes. Small radii, no gradients, no decorative
/// shadows (U3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub border: f32,
    /// Buttons, inputs, tabs.
    pub radius: f32,
    /// Menus and dialogs.
    pub radius_large: f32,
    pub focus_ring: f32,
    /// An icon's stroke at 24 units (scaled with the icon).
    pub icon_stroke: f32,
    /// The selected-tool indicator on an activity bar.
    pub indicator: f32,
}

/// Motion. The workbench does not animate layout; hovers and menus
/// change at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub duration_ms: u32,
}

/// Every token of one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub variant: ThemeVariant,
    pub palette: Palette,
    pub sizes: Sizes,
    pub spacing: Spacing,
    pub text: Type,
    pub shape: Shape,
    pub motion: Motion,
}

const fn hex(v: u32) -> Rgba {
    Rgba::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const fn hexa(v: u32, a: u8) -> Rgba {
    Rgba::from_rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, a)
}

const SIZES: Sizes = Sizes {
    toolbar: 44.0,
    activity_bar: 43.0,
    left_panel: 260.0,
    right_panel: 305.0,
    editor_tabs: 36.0,
    breadcrumbs: 28.0,
    bottom_dock: 230.0,
    status_bar: 24.0,
    panel_header: 38.0,
    row: 22.0,
    icon: 16.0,
    file_icon: 20.0,
    icon_button: 28.0,
    max_tab: 240.0,
    splitter: 4.0,
    indent: 12.0,
    field_narrow: 180.0,
    field: 320.0,
    field_wide: 480.0,
    dialog: 560.0,
    dialog_wide: 720.0,
    list_short: 160.0,
    list: 320.0,
    list_max: 420.0,
    side_min: 120.0,
    side_max: 800.0,
    dock_min: 60.0,
    dock_max: 1200.0,
    editor_min_width: 320.0,
    editor_min_height: 120.0,
    scrollbar: 10.0,
    thumb_min: 16.0,
    popup_min: 260.0,
    popup: 480.0,
    popup_wide: 600.0,
    badge: 24.0,
    chat_input: 150.0,
    transcript_min: 80.0,
};

const SPACING: Spacing = Spacing {
    xs: 2.0,
    s: 4.0,
    m: 8.0,
    l: 12.0,
    xl: 16.0,
};

const TYPE: Type = Type {
    ui: 13.0,
    small: 11.0,
    heading: 15.0,
    brand: 16.0,
    badge: 9.5,
    line_height: 1.3,
};

const SHAPE: Shape = Shape {
    border: 1.0,
    radius: 4.0,
    radius_large: 6.0,
    focus_ring: 2.0,
    icon_stroke: 1.65,
    indicator: 2.0,
};

const MOTION: Motion = Motion { duration_ms: 0 };

/// Sorite Dark: the reference's starting values (U3). Changed for
/// contrast: none of the reference's text pairs failed; the derived roles
/// (hover, pressed, badge, disabled) are new.
pub const fn sorite_dark() -> Tokens {
    Tokens {
        variant: ThemeVariant::Dark,
        palette: Palette {
            editor: hex(0x171a20),
            panel: hex(0x1c2027),
            toolbar: hex(0x20242c),
            rail: hex(0x1b1f26),
            status: hex(0x1b1f26),
            border: hex(0x30353f),
            text: hex(0xc9cfd9),
            text_muted: hex(0x858e9e),
            text_strong: hex(0xe4e9f3),
            accent: hex(0x699bff),
            on_accent: hex(0x0d1320),
            selection: hex(0x273953),
            success: hex(0x79c9a2),
            warning: hex(0xe6b96f),
            error: hex(0xee8591),
            hover: hexa(0xffffff, 0x0a),
            pressed: hex(0x303846),
            focus_ring: hex(0x699bff),
            disabled: hex(0x6b7382),
            badge: hex(0x30353f),
            input: hex(0x161920),
            current_line: hex(0x202833),
            gutter_text: hex(0x677386),
            // The prototype's badge colours where it has them (green,
            // yellow, blue), the others in the same lightness.
            tones: Tones {
                green: hex(0x8fceaa),
                blue: hex(0x8cb4ed),
                yellow: hex(0xd9b673),
                orange: hex(0xe39d6b),
                purple: hex(0xb9a2ee),
                red: hex(0xee8591),
                teal: hex(0x6fc9c2),
            },
        },
        sizes: SIZES,
        spacing: SPACING,
        text: TYPE,
        shape: SHAPE,
        motion: MOTION,
    }
}

/// Sorite Light: the prototype's light values for the roles it has.
/// Changed for contrast: secondary text `#647087` became `#5c677c` (4.40
/// on the panel, 4.24 on the rails, below 4.5). The state colours
/// (success, warning, error), which the reference gives for dark only, are
/// darkened to pass on the light surfaces.
pub const fn sorite_light() -> Tokens {
    Tokens {
        variant: ThemeVariant::Light,
        palette: Palette {
            editor: hex(0xf8f9fb),
            panel: hex(0xeef1f5),
            toolbar: hex(0xeef1f5),
            rail: hex(0xe8edf3),
            status: hex(0xe8edf3),
            border: hex(0xd5dbe4),
            text: hex(0x344055),
            text_muted: hex(0x5c677c),
            text_strong: hex(0x26374d),
            accent: hex(0x3d67ba),
            on_accent: hex(0xffffff),
            selection: hex(0xdce7fa),
            success: hex(0x23704f),
            warning: hex(0x8a5a00),
            error: hex(0xb3313d),
            hover: hexa(0x000000, 0x0a),
            pressed: hex(0xd5dbe4),
            focus_ring: hex(0x3d67ba),
            disabled: hex(0x8f98a8),
            badge: hex(0xd5dbe4),
            input: hex(0xffffff),
            current_line: hex(0xe7edf8),
            gutter_text: hex(0x7a8599),
            // Darkened to pass on the light surfaces.
            tones: Tones {
                green: hex(0x23704f),
                blue: hex(0x2f5fa8),
                yellow: hex(0x815400),
                orange: hex(0x9c4a12),
                purple: hex(0x6a4bb0),
                red: hex(0xb3313d),
                teal: hex(0x1b6b66),
            },
        },
        sizes: SIZES,
        spacing: SPACING,
        text: TYPE,
        shape: SHAPE,
        motion: MOTION,
    }
}

/// The tokens of a theme: Sorite Dark or Light by its kind. Extension
/// themes contribute editor colours only, so every theme of a kind shares
/// the chrome.
pub fn for_theme(theme: &Theme) -> Tokens {
    match theme.app.variant {
        ThemeVariant::Dark => sorite_dark(),
        ThemeVariant::Light => sorite_light(),
    }
}

/// The tokens with the `[appearance] icon_size` applied (ADR 0065:
/// small 14, medium 16, large 20 points). The file-icon slot keeps its
/// room for a three-letter badge beside the icon; rows grow only when an
/// icon would not fit them.
pub fn with_icon_size(mut t: Tokens, size: ide_core::appearance::IconSize) -> Tokens {
    use ide_core::appearance::IconSize;
    let icon = match size {
        IconSize::Small => 14.0,
        IconSize::Medium => 16.0,
        IconSize::Large => 20.0,
    };
    let grow = icon - t.sizes.icon;
    t.sizes.icon = icon;
    t.sizes.file_icon += grow;
    t.sizes.row = t.sizes.row.max(icon + 6.0);
    t
}

/// The label a theme is shown with: the built-ins are Sorite Dark and
/// Sorite Light.
pub fn theme_label(theme: &Theme) -> &str {
    match theme.id.as_str() {
        BUILTIN_DARK => "Sorite Dark",
        BUILTIN_LIGHT => "Sorite Light",
        _ => &theme.label,
    }
}

/// The editor colours to draw with. A built-in theme takes its surfaces
/// and syntax colours from the reference; an extension theme is used as
/// it is (it was made for its own surfaces).
pub fn editor_theme(theme: &Theme) -> EditorTheme {
    use ide_core::languages::HighlightClass as H;
    let mut editor = theme.editor.clone();
    let dark = match theme.id.as_str() {
        BUILTIN_DARK => true,
        BUILTIN_LIGHT => false,
        _ => return editor,
    };
    let t = for_theme(theme).palette;
    editor.background = t.editor;
    editor.gutter_background = t.editor;
    editor.gutter_foreground = t.gutter_text;
    editor.line_highlight = t.current_line;
    editor.foreground = t.text;
    editor.caret = t.accent;
    editor.selection = if dark {
        hexa(0x699bff, 0x45)
    } else {
        hexa(0x3d67ba, 0x33)
    };
    let (kw, ty, st, num, func, comment) = if dark {
        (0xbc9cfa, 0x7fc9c1, 0xa6ce8b, 0xe8b986, 0x81b4f7, 0x768597)
    } else {
        (0x8250b3, 0x16756c, 0x447c2c, 0x8a5a00, 0x245cba, 0x6b7689)
    };
    for (class, color) in [
        (H::Keyword, kw),
        (H::Type, ty),
        (H::Constructor, ty),
        (H::Module, ty),
        (H::String, st),
        (H::Number, num),
        (H::Constant, num),
        (H::Function, func),
        (H::Macro, func),
        (H::Comment, comment),
    ] {
        editor.syntax.insert(class, hex(color));
    }
    editor
}

/// WCAG relative luminance of an opaque colour.
fn luminance(c: Rgba) -> f64 {
    let channel = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b, _] = c.0;
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// `top` drawn over `bottom` (alpha blended), opaque.
pub fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let [r, g, b, a] = top.0;
    let [br, bg, bb, _] = bottom.0;
    let a = f64::from(a) / 255.0;
    let mix = |x: u8, y: u8| (f64::from(x) * a + f64::from(y) * (1.0 - a)).round() as u8;
    Rgba::rgb(mix(r, br), mix(g, bg), mix(b, bb))
}

/// WCAG contrast ratio of two colours (1 to 21).
pub fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// A text role, the surface it is drawn on, and the contrast it needs:
/// 4.5 for text (WCAG AA), 3.0 for large text, icons and focus
/// indicators (WCAG 1.4.11). Disabled text is exempt (WCAG 1.4.3) and is
/// not listed.
pub type Pair = (
    &'static str,
    fn(&Palette) -> Rgba,
    fn(&Palette) -> Rgba,
    f64,
);

pub const TEXT_PAIRS: &[Pair] = &[
    ("text on editor", |p| p.text, |p| p.editor, 4.5),
    ("text on panel", |p| p.text, |p| p.panel, 4.5),
    ("text on toolbar", |p| p.text, |p| p.toolbar, 4.5),
    ("text on rail", |p| p.text, |p| p.rail, 4.5),
    ("text on status bar", |p| p.text, |p| p.status, 4.5),
    ("text on selection", |p| p.text_strong, |p| p.selection, 4.5),
    ("text on hover", |p| p.text, |p| over(p.hover, p.panel), 4.5),
    ("text on pressed", |p| p.text_strong, |p| p.pressed, 4.5),
    ("text on input", |p| p.text, |p| p.input, 4.5),
    ("text on badge", |p| p.text, |p| p.badge, 4.5),
    ("text on current line", |p| p.text, |p| p.current_line, 4.5),
    ("muted text on editor", |p| p.text_muted, |p| p.editor, 4.5),
    ("muted text on panel", |p| p.text_muted, |p| p.panel, 4.5),
    (
        "muted text on toolbar",
        |p| p.text_muted,
        |p| p.toolbar,
        4.5,
    ),
    (
        "muted text on status bar",
        |p| p.text_muted,
        |p| p.status,
        4.5,
    ),
    ("accent text on panel", |p| p.accent, |p| p.panel, 4.5),
    ("accent text on editor", |p| p.accent, |p| p.editor, 4.5),
    ("text on accent", |p| p.on_accent, |p| p.accent, 4.5),
    ("success on panel", |p| p.success, |p| p.panel, 4.5),
    ("warning on panel", |p| p.warning, |p| p.panel, 4.5),
    ("error on panel", |p| p.error, |p| p.panel, 4.5),
    ("error on editor", |p| p.error, |p| p.editor, 4.5),
    (
        "line numbers on editor",
        |p| p.gutter_text,
        |p| p.editor,
        3.0,
    ),
    ("focus ring on panel", |p| p.focus_ring, |p| p.panel, 3.0),
    ("focus ring on editor", |p| p.focus_ring, |p| p.editor, 3.0),
    ("border on panel (non-text)", |p| p.border, |p| p.panel, 1.2),
    // File-type badges: in the tree (panel), on inactive tabs (toolbar)
    // and on the active tab (editor).
    ("green badge on panel", |p| p.tones.green, |p| p.panel, 4.5),
    (
        "green badge on toolbar",
        |p| p.tones.green,
        |p| p.toolbar,
        4.5,
    ),
    (
        "green badge on editor",
        |p| p.tones.green,
        |p| p.editor,
        4.5,
    ),
    ("blue badge on panel", |p| p.tones.blue, |p| p.panel, 4.5),
    (
        "blue badge on toolbar",
        |p| p.tones.blue,
        |p| p.toolbar,
        4.5,
    ),
    ("blue badge on editor", |p| p.tones.blue, |p| p.editor, 4.5),
    (
        "yellow badge on panel",
        |p| p.tones.yellow,
        |p| p.panel,
        4.5,
    ),
    (
        "yellow badge on toolbar",
        |p| p.tones.yellow,
        |p| p.toolbar,
        4.5,
    ),
    (
        "yellow badge on editor",
        |p| p.tones.yellow,
        |p| p.editor,
        4.5,
    ),
    (
        "orange badge on panel",
        |p| p.tones.orange,
        |p| p.panel,
        4.5,
    ),
    (
        "orange badge on toolbar",
        |p| p.tones.orange,
        |p| p.toolbar,
        4.5,
    ),
    (
        "orange badge on editor",
        |p| p.tones.orange,
        |p| p.editor,
        4.5,
    ),
    (
        "purple badge on panel",
        |p| p.tones.purple,
        |p| p.panel,
        4.5,
    ),
    (
        "purple badge on toolbar",
        |p| p.tones.purple,
        |p| p.toolbar,
        4.5,
    ),
    (
        "purple badge on editor",
        |p| p.tones.purple,
        |p| p.editor,
        4.5,
    ),
    ("red badge on panel", |p| p.tones.red, |p| p.panel, 4.5),
    ("red badge on toolbar", |p| p.tones.red, |p| p.toolbar, 4.5),
    ("red badge on editor", |p| p.tones.red, |p| p.editor, 4.5),
    ("teal badge on panel", |p| p.tones.teal, |p| p.panel, 4.5),
    (
        "teal badge on toolbar",
        |p| p.tones.teal,
        |p| p.toolbar,
        4.5,
    ),
    ("teal badge on editor", |p| p.tones.teal, |p| p.editor, 4.5),
    ("success icon on toolbar", |p| p.success, |p| p.toolbar, 3.0),
    ("error icon on toolbar", |p| p.error, |p| p.toolbar, 3.0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_pass_contrast_for_every_text_pair() {
        let mut failures = Vec::new();
        for tokens in [sorite_dark(), sorite_light()] {
            for (name, fg, bg, min) in TEXT_PAIRS {
                let ratio = contrast(fg(&tokens.palette), bg(&tokens.palette));
                if ratio < *min {
                    failures.push(format!("{:?} {name}: {ratio:.2} < {min}", tokens.variant));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_icon_size_setting_sizes_icons() {
        use ide_core::appearance::IconSize;
        let base = sorite_dark();
        let small = with_icon_size(base, IconSize::Small);
        let large = with_icon_size(base, IconSize::Large);
        assert_eq!(
            with_icon_size(base, IconSize::Medium).sizes.icon,
            base.sizes.icon
        );
        assert_eq!(small.sizes.icon, 14.0);
        assert_eq!(large.sizes.icon, 20.0);
        assert!(large.sizes.file_icon > base.sizes.file_icon);
        assert!(large.sizes.row >= large.sizes.icon);
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast(hex(0xffffff), hex(0x000000)) - 21.0).abs() < 0.01);
        assert!((contrast(hex(0x777777), hex(0xffffff)) - 4.48).abs() < 0.01);
        assert_eq!(over(hexa(0xffffff, 0), hex(0x123456)), hex(0x123456));
    }

    #[test]
    fn extension_themes_keep_their_editor_colours_and_share_the_chrome() {
        let mut ext = ide_core::theme::builtin_dark();
        ext.id = "ex.themes/night".into();
        ext.editor.background = hex(0x010203);
        assert_eq!(editor_theme(&ext).background, hex(0x010203));
        assert_eq!(for_theme(&ext), sorite_dark());
        assert_eq!(theme_label(&ext), ext.label);
        let builtin = ide_core::theme::builtin_dark();
        assert_eq!(
            editor_theme(&builtin).background,
            sorite_dark().palette.editor
        );
        assert_eq!(theme_label(&builtin), "Sorite Dark");
    }
}
