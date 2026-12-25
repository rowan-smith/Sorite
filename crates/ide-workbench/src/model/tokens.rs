//! Design tokens (UI-002): the one source of colours, type sizes, spacing,
//! sizes, shapes and motion for the native workbench, as data. Views read
//! roles from [`Tokens`]; no view names a colour or a size of its own (a
//! lint in `apps/desktop` enforces it).
//!
//! Sorite Dark and Sorite Light carry the values of the owner's reference
//! (unified UI U3 and the prototype in `docs/static/design/`), adjusted
//! where a contrast check failed ([`TEXT_PAIRS`]). A contributed colour
//! theme (ADR 0065) may set the roles of
//! `ide_contracts::colour_roles::WORKBENCH_ROLES`; what cannot be read on
//! what lies below it is replaced by the built-in colour
//! ([`replaced_colours`]). What draws trust, permissions and approvals
//! uses [`protected`], the built-in tokens, whatever the theme says.
//! Built-in themes also take their editor surfaces from the tokens
//! ([`editor_theme`]); an extension theme keeps its own.

use std::collections::BTreeMap;

use ide_core::theme::{
    BUILTIN_DARK, BUILTIN_HIGH_CONTRAST_DARK, BUILTIN_HIGH_CONTRAST_LIGHT, BUILTIN_LIGHT,
    EditorTheme, Rgba, Theme, ThemeVariant,
};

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

    /// The colour of a role by its name in a theme (`tone_green` for a
    /// tone); `None` for a name no role has.
    pub fn role(&self, name: &str) -> Option<Rgba> {
        let mut copy = *self;
        copy.slot(name).copied()
    }

    fn slot(&mut self, name: &str) -> Option<&mut Rgba> {
        Some(match name {
            "editor" => &mut self.editor,
            "panel" => &mut self.panel,
            "toolbar" => &mut self.toolbar,
            "rail" => &mut self.rail,
            "status" => &mut self.status,
            "border" => &mut self.border,
            "text" => &mut self.text,
            "text_muted" => &mut self.text_muted,
            "text_strong" => &mut self.text_strong,
            "accent" => &mut self.accent,
            "on_accent" => &mut self.on_accent,
            "selection" => &mut self.selection,
            "success" => &mut self.success,
            "warning" => &mut self.warning,
            "error" => &mut self.error,
            "hover" => &mut self.hover,
            "pressed" => &mut self.pressed,
            "focus_ring" => &mut self.focus_ring,
            "disabled" => &mut self.disabled,
            "badge" => &mut self.badge,
            "input" => &mut self.input,
            "current_line" => &mut self.current_line,
            "gutter_text" => &mut self.gutter_text,
            "tone_green" => &mut self.tones.green,
            "tone_blue" => &mut self.tones.blue,
            "tone_yellow" => &mut self.tones.yellow,
            "tone_orange" => &mut self.tones.orange,
            "tone_purple" => &mut self.tones.purple,
            "tone_red" => &mut self.tones.red,
            "tone_teal" => &mut self.tones.teal,
            _ => return None,
        })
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

/// Shapes of the high contrast themes: a wider focus ring.
const HIGH_CONTRAST_SHAPE: Shape = Shape {
    focus_ring: 3.0,
    ..SHAPE
};

/// High Contrast Dark: every text pair at least 7:1, borders and focus
/// rings at least 3:1 ([`Pair::least`]).
pub const fn high_contrast_dark() -> Tokens {
    Tokens {
        palette: Palette {
            editor: hex(0x000000),
            panel: hex(0x000000),
            toolbar: hex(0x0a0c0f),
            rail: hex(0x000000),
            status: hex(0x000000),
            border: hex(0x98a2b3),
            text: hex(0xf5f7fa),
            text_muted: hex(0xd3d9e3),
            text_strong: hex(0xffffff),
            accent: hex(0x9cc3ff),
            on_accent: hex(0x000000),
            selection: hex(0x0b3a75),
            success: hex(0x86e8b0),
            warning: hex(0xffd479),
            error: hex(0xffb0b8),
            hover: hexa(0xffffff, 0x24),
            pressed: hex(0x24405f),
            focus_ring: hex(0xffcc33),
            disabled: hex(0xa3abb8),
            badge: hex(0x2a2f38),
            input: hex(0x000000),
            current_line: hex(0x141a23),
            gutter_text: hex(0xb6becb),
            tones: Tones {
                green: hex(0x9be8bb),
                blue: hex(0xa9cbff),
                yellow: hex(0xffd98a),
                orange: hex(0xffbd91),
                purple: hex(0xd3c2ff),
                red: hex(0xffb0b8),
                teal: hex(0x8fe3dc),
            },
        },
        shape: HIGH_CONTRAST_SHAPE,
        ..sorite_dark()
    }
}

/// High Contrast Light: the same rules on white.
pub const fn high_contrast_light() -> Tokens {
    Tokens {
        palette: Palette {
            editor: hex(0xffffff),
            panel: hex(0xffffff),
            toolbar: hex(0xf4f6f9),
            rail: hex(0xffffff),
            status: hex(0xffffff),
            border: hex(0x4a5260),
            text: hex(0x000000),
            text_muted: hex(0x2b323d),
            text_strong: hex(0x000000),
            accent: hex(0x0b3f9e),
            on_accent: hex(0xffffff),
            selection: hex(0xcfe0ff),
            success: hex(0x0a4429),
            warning: hex(0x523400),
            error: hex(0x86101d),
            hover: hexa(0x000000, 0x14),
            pressed: hex(0xb9cdf0),
            focus_ring: hex(0x0b3f9e),
            disabled: hex(0x5f6773),
            badge: hex(0xdfe4ec),
            input: hex(0xffffff),
            current_line: hex(0xeef3ff),
            gutter_text: hex(0x3d4653),
            tones: Tones {
                green: hex(0x0a4429),
                blue: hex(0x123f7d),
                yellow: hex(0x523400),
                orange: hex(0x6b2c06),
                purple: hex(0x452a86),
                red: hex(0x86101d),
                teal: hex(0x0b4540),
            },
        },
        shape: HIGH_CONTRAST_SHAPE,
        ..sorite_light()
    }
}

/// The built-in tokens of a theme's kind, untouched by the theme: what
/// trust, permission, approval and attribution areas are drawn with.
pub fn protected(theme: &Theme) -> Tokens {
    match (theme.app.variant, theme.high_contrast) {
        (ThemeVariant::Dark, false) => sorite_dark(),
        (ThemeVariant::Light, false) => sorite_light(),
        (ThemeVariant::Dark, true) => high_contrast_dark(),
        (ThemeVariant::Light, true) => high_contrast_light(),
    }
}

/// The tokens of a theme: the built-in ones of its kind, with the roles a
/// contributed colour theme sets, as far as they can be read.
pub fn for_theme(theme: &Theme) -> Tokens {
    let mut t = protected(theme);
    let (own, _) = own_workbench(theme);
    for (role, colour) in own {
        if let Some(slot) = t.palette.slot(role) {
            *slot = colour;
        }
    }
    t
}

/// A colour of a contributed theme that is not used, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Replaced {
    /// `workbench.panel`, `editor.foreground`.
    pub role: String,
    /// An editor colour that still serves the code, only not the window
    /// around it (the active tab, the line in a list of code).
    pub around_editor: bool,
    /// The pair it failed (`text on panel`).
    pub pair: &'static str,
    pub ratio: f64,
    pub least: f64,
}

impl std::fmt::Display for Replaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "`{}` is not used{}: {} would have a contrast of {:.1}:1, and needs {}:1",
            self.role,
            if self.around_editor {
                " around the editor"
            } else {
                ""
            },
            self.pair,
            self.ratio,
            self.least
        )
    }
}

/// Which colours of a contributed theme are replaced by the built-in ones
/// because they could not be read. Empty for every other theme.
pub fn replaced_colours(theme: &Theme) -> Vec<Replaced> {
    let mut out: Vec<Replaced> = own_workbench(theme)
        .1
        .into_iter()
        .map(|mut r| {
            // Three workbench roles follow the editor's colours.
            let key = EDITOR_ROLES.iter().find(|(role, _)| *role == r.role);
            r.around_editor = key.is_some();
            r.role = match key {
                Some((_, key)) => format!("editor.{key}"),
                None => format!("workbench.{}", r.role),
            };
            r
        })
        .collect();
    out.extend(own_editor(theme).1.into_iter().map(|mut r| {
        r.role = format!("editor.{}", r.role);
        r
    }));
    out
}

/// What a manifest's colour themes set in vain, for the person who writes
/// them (`sorite --check-extension`) and for the extension's details.
pub fn theme_notes(manifest: &ide_core::extensions::Manifest) -> Vec<String> {
    let mut out = Vec::new();
    for item in &manifest.contributes.color_themes {
        let (theme, unused) =
            ide_core::theme::from_color_theme(&ide_core::extensions::Contributed {
                extension_id: manifest.id.clone(),
                item: item.clone(),
            });
        let label = &item.label;
        out.extend(unused.iter().map(|key| {
            format!("{label}: `{key}` is not used: it names no colour, or it is see-through where a colour must cover")
        }));
        out.extend(
            replaced_colours(&theme)
                .iter()
                .map(|r| format!("{label}: {r}")),
        );
    }
    out
}

/// Workbench roles that a theme sets through its editor colours.
const EDITOR_ROLES: &[(&str, &str)] = &[
    ("editor", "background"),
    ("current_line", "line_highlight"),
    ("gutter_text", "gutter_foreground"),
];

type Colours = BTreeMap<&'static str, Rgba>;

fn own_workbench(theme: &Theme) -> (Colours, Vec<Replaced>) {
    let Some(own) = &theme.own else {
        return Default::default();
    };
    let base = protected(theme).palette;
    let mut set: Colours = own.workbench.clone();
    for (role, key) in EDITOR_ROLES {
        if let Some(colour) = own.editor.get(*key) {
            // The window has no see-through surfaces below its text.
            let on = own.editor.get("background").copied().unwrap_or(base.editor);
            set.insert(role, over(*colour, on));
        }
    }
    settle(set, |role| base.role(role), TEXT_PAIRS, theme.high_contrast)
}

fn own_editor(theme: &Theme) -> (Colours, Vec<Replaced>) {
    let Some(own) = &theme.own else {
        return Default::default();
    };
    let base = base_editor(theme);
    let mut set: Colours = EDITOR_KEYS
        .iter()
        .filter_map(|key| Some((*key, *own.editor.get(*key)?)))
        .collect();
    if let Some(background) = set.get("background").copied() {
        set.entry("gutter_background").or_insert(background);
    }
    settle(
        set,
        |key| {
            Some(match key {
                "background" => base.background,
                "foreground" => base.foreground,
                "gutter_background" => base.gutter_background,
                "gutter_foreground" => base.gutter_foreground,
                "line_highlight" => base.line_highlight,
                "selection" => base.selection,
                "caret" => base.caret,
                _ => return None,
            })
        },
        EDITOR_PAIRS,
        theme.high_contrast,
    )
}

/// Take colours out of `set` until every pair can be read. A pair that
/// fails loses the text's colour if the theme set it, else the surface's.
/// Ends: each round takes one out, and the built-in colours pass.
fn settle(
    mut set: Colours,
    base: impl Fn(&str) -> Option<Rgba>,
    pairs: &[Pair],
    high_contrast: bool,
) -> (Colours, Vec<Replaced>) {
    let mut replaced = Vec::new();
    loop {
        let failed = pairs.iter().find_map(|pair| {
            let ratio = pair.ratio(|role| set.get(role).copied().or_else(|| base(role)))?;
            let least = pair.least(high_contrast);
            if ratio >= least {
                return None;
            }
            // A separator is decoration: the built-in one never costs a
            // theme its surface, except where contrast is the point.
            if pair.is_decoration() && !high_contrast && !set.contains_key(pair.text) {
                return None;
            }
            let role = std::iter::once(&pair.text)
                .chain(pair.on)
                .find(|role| set.contains_key(**role))?;
            Some((*role, pair.name, ratio, least))
        });
        let Some((role, pair, ratio, least)) = failed else {
            return (set, replaced);
        };
        set.remove(role);
        replaced.push(Replaced {
            role: role.to_owned(),
            around_editor: false,
            pair,
            ratio,
            least,
        });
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

/// The tokens with interface text of `points` ([`ide_core::fonts`]): the
/// other type sizes keep their proportion, and rows keep room for it.
pub fn with_text_size(mut t: Tokens, points: f32) -> Tokens {
    let scale = points / t.text.ui;
    let room = t.sizes.row - t.text.ui * t.text.line_height;
    t.text.ui = points;
    t.text.small *= scale;
    t.text.heading *= scale;
    t.text.brand *= scale;
    t.text.badge *= scale;
    // Smaller text keeps the row: icons and the pointer need it.
    t.sizes.row = t
        .sizes
        .row
        .max((points * t.text.line_height + room).round());
    t
}

/// The label a theme is shown with: the built-ins are Sorite Dark and
/// Sorite Light.
pub fn theme_label(theme: &Theme) -> &str {
    match theme.id.as_str() {
        BUILTIN_DARK => "Sorite Dark",
        BUILTIN_LIGHT => "Sorite Light",
        BUILTIN_HIGH_CONTRAST_DARK => "Sorite High Contrast Dark",
        BUILTIN_HIGH_CONTRAST_LIGHT => "Sorite High Contrast Light",
        _ => &theme.label,
    }
}

/// The editor colours to draw with. A built-in theme takes its surfaces
/// and syntax colours from the reference; a colour theme of the whole
/// window is drawn over those, where it can be read; a theme of the editor
/// alone is used as it is (it was made for its own surfaces).
pub fn editor_theme(theme: &Theme) -> EditorTheme {
    let Some(own) = &theme.own else {
        return if theme.id == theme.builtin_base() {
            base_editor(theme)
        } else {
            theme.editor.clone()
        };
    };
    let mut editor = base_editor(theme);
    let (checked, _) = own_editor(theme);
    // Line numbers lie on the editor's own background unless the theme
    // gives them another.
    if let Some(colour) = checked.get("gutter_background") {
        editor.gutter_background = *colour;
    }
    for (key, colour) in &own.editor {
        if checked.contains_key(key.as_str()) || !EDITOR_KEYS.contains(&key.as_str()) {
            editor.set(key, *colour);
        }
    }
    editor
        .syntax
        .extend(own.syntax.iter().map(|(c, v)| (*c, *v)));
    editor
}

/// The built-in editor colours of a theme's kind.
fn base_editor(theme: &Theme) -> EditorTheme {
    use ide_core::languages::HighlightClass as H;
    use ide_core::theme;
    let (mut editor, dark) = match (theme.app.variant, theme.high_contrast) {
        (ThemeVariant::Dark, false) => (theme::builtin_dark().editor, true),
        (ThemeVariant::Light, false) => (theme::builtin_light().editor, false),
        // Made as a whole in the core.
        (ThemeVariant::Dark, true) => return theme::builtin_high_contrast_dark().editor,
        (ThemeVariant::Light, true) => return theme::builtin_high_contrast_light().editor,
    };
    let t = protected(theme).palette;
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

/// A role drawn on a surface, and the contrast it needs: 4.5 for text
/// (WCAG AA), 3.0 for icons, large text, focus indicators (WCAG 1.4.11)
/// and hints on a hovered or selected row, 2.0 for disabled text (exempt
/// from WCAG 1.4.3, but it must still be seen).
#[derive(Debug, Clone, Copy)]
pub struct Pair {
    pub name: &'static str,
    pub text: &'static str,
    /// What it is drawn on, topmost first; see-through ones over the next.
    pub on: &'static [&'static str],
    pub min: f64,
}

const fn pair(
    name: &'static str,
    text: &'static str,
    on: &'static [&'static str],
    min: f64,
) -> Pair {
    Pair {
        name,
        text,
        on,
        min,
    }
}

impl Pair {
    /// The contrast needed in a high contrast theme or in another one.
    pub fn least(&self, high_contrast: bool) -> f64 {
        match self.min {
            min if !high_contrast => min,
            min if min >= 4.5 => 7.0,
            min if min >= 2.0 => 4.5,
            _ => 3.0,
        }
    }

    /// A separator beside text that carries the meaning.
    fn is_decoration(&self) -> bool {
        self.min < 2.0
    }

    /// The contrast with these colours; `None` for a role without one.
    pub fn ratio(&self, colour: impl Fn(&str) -> Option<Rgba>) -> Option<f64> {
        let mut layers = self.on.iter().rev();
        let mut surface = colour(layers.next()?)?;
        for layer in layers {
            surface = over(colour(layer)?, surface);
        }
        Some(contrast(over(colour(self.text)?, surface), surface))
    }

    /// The contrast in a palette of the workbench.
    pub fn of(&self, palette: &Palette) -> f64 {
        self.ratio(|role| palette.role(role)).unwrap_or(0.0)
    }
}

/// The states the workbench draws. The built-in themes pass every pair; a
/// contributed theme's colours are used as far as they do.
pub const TEXT_PAIRS: &[Pair] = &[
    pair("text on editor", "text", &["editor"], 4.5),
    pair("text on panel", "text", &["panel"], 4.5),
    pair("text on toolbar", "text", &["toolbar"], 4.5),
    pair("text on rail", "text", &["rail"], 4.5),
    pair("text on status bar", "text", &["status"], 4.5),
    pair("text on selection", "text", &["selection"], 4.5),
    pair(
        "strong text on selection",
        "text_strong",
        &["selection"],
        4.5,
    ),
    pair(
        "strong text on hovered selection",
        "text_strong",
        &["hover", "selection"],
        4.5,
    ),
    pair("text on hover", "text", &["hover", "panel"], 4.5),
    pair(
        "text on hovered toolbar",
        "text",
        &["hover", "toolbar"],
        4.5,
    ),
    pair("text on hovered rail", "text", &["hover", "rail"], 4.5),
    pair(
        "text on hovered status bar",
        "text",
        &["hover", "status"],
        4.5,
    ),
    pair("strong text on pressed", "text_strong", &["pressed"], 4.5),
    pair("text on input", "text", &["input"], 4.5),
    pair("text on badge", "text", &["badge"], 4.5),
    pair("text on current line", "text", &["current_line"], 4.5),
    pair("muted text on editor", "text_muted", &["editor"], 4.5),
    pair("muted text on panel", "text_muted", &["panel"], 4.5),
    pair("muted text on toolbar", "text_muted", &["toolbar"], 4.5),
    pair("muted text on rail", "text_muted", &["rail"], 4.5),
    pair("muted text on status bar", "text_muted", &["status"], 4.5),
    pair("muted text on input", "text_muted", &["input"], 4.5),
    pair(
        "muted text on hover",
        "text_muted",
        &["hover", "panel"],
        3.0,
    ),
    pair("muted text on selection", "text_muted", &["selection"], 3.0),
    pair("accent text on panel", "accent", &["panel"], 4.5),
    pair("accent text on editor", "accent", &["editor"], 4.5),
    pair("text on accent", "on_accent", &["accent"], 4.5),
    pair("success on panel", "success", &["panel"], 4.5),
    pair("warning on panel", "warning", &["panel"], 4.5),
    pair("error on panel", "error", &["panel"], 4.5),
    pair("error on editor", "error", &["editor"], 4.5),
    pair("success icon on toolbar", "success", &["toolbar"], 3.0),
    pair("success icon on rail", "success", &["rail"], 3.0),
    pair("success icon on status bar", "success", &["status"], 3.0),
    pair("warning icon on toolbar", "warning", &["toolbar"], 3.0),
    pair("warning icon on rail", "warning", &["rail"], 3.0),
    pair("warning icon on status bar", "warning", &["status"], 3.0),
    pair("error icon on toolbar", "error", &["toolbar"], 3.0),
    pair("error icon on rail", "error", &["rail"], 3.0),
    pair("error icon on status bar", "error", &["status"], 3.0),
    pair("line numbers on editor", "gutter_text", &["editor"], 3.0),
    pair(
        "line number on current line",
        "gutter_text",
        &["current_line"],
        3.0,
    ),
    pair("focus ring on panel", "focus_ring", &["panel"], 3.0),
    pair("focus ring on editor", "focus_ring", &["editor"], 3.0),
    pair("focus ring on toolbar", "focus_ring", &["toolbar"], 3.0),
    pair("focus ring on rail", "focus_ring", &["rail"], 3.0),
    pair("focus ring on status bar", "focus_ring", &["status"], 3.0),
    pair("focus ring on input", "focus_ring", &["input"], 3.0),
    pair("focus ring on selection", "focus_ring", &["selection"], 3.0),
    pair("disabled text on panel", "disabled", &["panel"], 2.0),
    pair("disabled text on toolbar", "disabled", &["toolbar"], 2.0),
    pair("disabled text on editor", "disabled", &["editor"], 2.0),
    pair("border on panel (non-text)", "border", &["panel"], 1.2),
    pair("border on editor (non-text)", "border", &["editor"], 1.2),
    pair("green badge on panel", "tone_green", &["panel"], 4.5),
    pair("green badge on toolbar", "tone_green", &["toolbar"], 4.5),
    pair("green badge on editor", "tone_green", &["editor"], 4.5),
    pair(
        "green badge on selection",
        "tone_green",
        &["selection"],
        3.0,
    ),
    pair("blue badge on panel", "tone_blue", &["panel"], 4.5),
    pair("blue badge on toolbar", "tone_blue", &["toolbar"], 4.5),
    pair("blue badge on editor", "tone_blue", &["editor"], 4.5),
    pair("blue badge on selection", "tone_blue", &["selection"], 3.0),
    pair("yellow badge on panel", "tone_yellow", &["panel"], 4.5),
    pair("yellow badge on toolbar", "tone_yellow", &["toolbar"], 4.5),
    pair("yellow badge on editor", "tone_yellow", &["editor"], 4.5),
    pair(
        "yellow badge on selection",
        "tone_yellow",
        &["selection"],
        3.0,
    ),
    pair("orange badge on panel", "tone_orange", &["panel"], 4.5),
    pair("orange badge on toolbar", "tone_orange", &["toolbar"], 4.5),
    pair("orange badge on editor", "tone_orange", &["editor"], 4.5),
    pair(
        "orange badge on selection",
        "tone_orange",
        &["selection"],
        3.0,
    ),
    pair("purple badge on panel", "tone_purple", &["panel"], 4.5),
    pair("purple badge on toolbar", "tone_purple", &["toolbar"], 4.5),
    pair("purple badge on editor", "tone_purple", &["editor"], 4.5),
    pair(
        "purple badge on selection",
        "tone_purple",
        &["selection"],
        3.0,
    ),
    pair("red badge on panel", "tone_red", &["panel"], 4.5),
    pair("red badge on toolbar", "tone_red", &["toolbar"], 4.5),
    pair("red badge on editor", "tone_red", &["editor"], 4.5),
    pair("red badge on selection", "tone_red", &["selection"], 3.0),
    pair("teal badge on panel", "tone_teal", &["panel"], 4.5),
    pair("teal badge on toolbar", "tone_teal", &["toolbar"], 4.5),
    pair("teal badge on editor", "tone_teal", &["editor"], 4.5),
    pair("teal badge on selection", "tone_teal", &["selection"], 3.0),
];

/// The editor colours the pairs below check. Syntax colours are the
/// theme's own affair: quiet comments are a choice.
const EDITOR_KEYS: &[&str] = &[
    "background",
    "foreground",
    "gutter_background",
    "gutter_foreground",
    "line_highlight",
    "selection",
    "caret",
];

const EDITOR_PAIRS: &[Pair] = &[
    pair("code on the editor", "foreground", &["background"], 4.5),
    pair(
        "code on the current line",
        "foreground",
        &["line_highlight", "background"],
        4.5,
    ),
    pair(
        "selected code",
        "foreground",
        &["selection", "background"],
        4.5,
    ),
    pair(
        "line numbers",
        "gutter_foreground",
        &["gutter_background"],
        3.0,
    ),
    pair("the caret", "caret", &["background"], 3.0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_passes_contrast_for_every_pair() {
        let mut failures = Vec::new();
        for theme in ide_core::theme::builtins() {
            let palette = protected(&theme).palette;
            for pair in TEXT_PAIRS {
                let (ratio, least) = (pair.of(&palette), pair.least(theme.high_contrast));
                if ratio < least {
                    failures.push(format!("{} {}: {ratio:.2} < {least}", theme.id, pair.name));
                }
            }
            let editor = base_editor(&theme);
            for pair in EDITOR_PAIRS {
                let ratio = pair
                    .ratio(|key| {
                        Some(match key {
                            "background" => editor.background,
                            "foreground" => editor.foreground,
                            "gutter_background" => editor.gutter_background,
                            "gutter_foreground" => editor.gutter_foreground,
                            "line_highlight" => editor.line_highlight,
                            "selection" => editor.selection,
                            _ => editor.caret,
                        })
                    })
                    .unwrap();
                let least = pair.least(theme.high_contrast);
                if ratio < least {
                    failures.push(format!("{} {}: {ratio:.2} < {least}", theme.id, pair.name));
                }
            }
            if theme.high_contrast {
                for (class, colour) in &editor.syntax {
                    let ratio = contrast(*colour, editor.background);
                    if ratio < 7.0 {
                        failures.push(format!("{} {class:?}: {ratio:.2} < 7", theme.id));
                    }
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
    fn every_interface_text_size_has_room() {
        let base = sorite_dark();
        assert_eq!(base.text.ui, ide_core::fonts::INTERFACE_SIZE);
        assert_eq!(with_text_size(base, base.text.ui), base);
        for points in 11..=18 {
            let t = with_text_size(base, points as f32);
            let line = |size: f32| size * t.text.line_height;
            for (place, room, text) in [
                ("row", t.sizes.row, t.text.ui),
                ("tab", t.sizes.editor_tabs, t.text.ui),
                ("panel header", t.sizes.panel_header, t.text.heading),
                ("breadcrumbs", t.sizes.breadcrumbs, t.text.small),
                ("status bar", t.sizes.status_bar, t.text.small),
                ("toolbar", t.sizes.toolbar, t.text.brand),
            ] {
                assert!(room >= line(text), "{place} at {points}");
            }
            assert!(t.sizes.row >= base.sizes.row);
        }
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

    use ide_core::extensions::{ColorThemeContribution, ColorThemeKind};

    type Table<'a> = &'a [(&'a str, &'a str)];

    fn contributed(kind: ColorThemeKind, editor: Table<'_>, workbench: Table<'_>) -> Theme {
        let table = |entries: Table<'_>| {
            entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        ide_core::theme::from_color_theme(&ide_core::extensions::Contributed {
            extension_id: "ex.themes".into(),
            item: ColorThemeContribution {
                id: "t".into(),
                label: "T".into(),
                kind,
                editor: table(editor),
                syntax: Default::default(),
                workbench: table(workbench),
            },
        })
        .0
    }

    #[test]
    fn a_colour_theme_restyles_the_window_and_leaves_protected_areas_alone() {
        let theme = contributed(
            ColorThemeKind::Dark,
            &[
                ("background", "#2e3440"),
                ("foreground", "#eceff4"),
                ("gutter_foreground", "#949db0"),
                ("line_highlight", "#3b4252"),
            ],
            &[
                ("panel", "#3b4252"),
                ("accent", "#9fd4e4"),
                ("on_accent", "#2e3440"),
                ("text", "#eceff4"),
                ("text_muted", "#c0c8d8"),
                ("warning", "#ebcb8b"),
                ("error", "#f4b4bb"),
                ("success", "#b5d19e"),
                ("tone_green", "#b5d19e"),
                ("tone_blue", "#b4cff0"),
                ("tone_yellow", "#ebcb8b"),
                ("tone_orange", "#f0bfa6"),
                ("tone_purple", "#dcc6e4"),
                ("tone_red", "#f4b4bb"),
                ("tone_teal", "#a0d0cf"),
                ("disabled", "#949db0"),
                ("focus_ring", "#9fd4e4"),
            ],
        );
        assert_eq!(replaced_colours(&theme), []);
        let t = for_theme(&theme).palette;
        assert_eq!(t.panel, hex(0x3b4252));
        assert_eq!(t.editor, hex(0x2e3440), "the active tab follows the editor");
        assert_eq!(t.toolbar, sorite_dark().palette.toolbar, "left out");
        assert_eq!(editor_theme(&theme).background, hex(0x2e3440));
        assert_eq!(editor_theme(&theme).gutter_background, hex(0x2e3440));
        assert_eq!(editor_theme(&theme).caret, sorite_dark().palette.accent);
        assert_eq!(protected(&theme), sorite_dark());
    }

    #[test]
    fn colours_that_cannot_be_read_give_way_to_the_built_in_ones() {
        use ColorThemeKind::{Dark, HighContrastDark};
        // Hidden text and a hidden warning on a panel of their colour.
        let theme = contributed(
            Dark,
            &[("background", "#101010"), ("foreground", "#111111")],
            &[
                ("panel", "#101010"),
                ("text", "#101010"),
                ("warning", "#111111"),
                ("accent", "#80a8ff"),
            ],
        );
        let replaced = replaced_colours(&theme);
        let roles: Vec<_> = replaced.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(
            roles,
            ["workbench.text", "workbench.warning", "editor.foreground"]
        );
        assert_eq!(
            replaced[0].to_string(),
            "`workbench.text` is not used: text on editor would have a contrast of 1.0:1, and needs 4.5:1"
        );
        let t = for_theme(&theme).palette;
        assert_eq!(t.panel, hex(0x101010), "the surface is fine");
        assert_eq!(t.accent, hex(0x80a8ff));
        assert_eq!(t.text, sorite_dark().palette.text);
        assert_eq!(t.warning, sorite_dark().palette.warning);
        // A surface the built-in text cannot be read on goes itself.
        let pale = contributed(Dark, &[], &[("panel", "#e0e0e0")]);
        assert_eq!(for_theme(&pale), sorite_dark());
        // A high contrast theme is held to more.
        let soft: Table<'_> = &[("text_muted", "#8a94a6")];
        assert_eq!(replaced_colours(&contributed(Dark, &[], soft)), []);
        assert_eq!(
            replaced_colours(&contributed(HighContrastDark, &[], soft)).len(),
            1
        );
    }

    /// Whatever a theme sets, everything the workbench draws can be read.
    #[test]
    fn no_combination_of_colours_leaves_a_pair_unreadable() {
        let mut seed = 0x9e37_79b9_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let roles = ide_core::contracts::colour_roles::WORKBENCH_ROLES;
        for kind in [
            ColorThemeKind::Dark,
            ColorThemeKind::Light,
            ColorThemeKind::HighContrastDark,
            ColorThemeKind::HighContrastLight,
        ] {
            for _ in 0..300 {
                let mut table = |keys: &'static [&'static str]| -> Vec<(&'static str, String)> {
                    keys.iter()
                        .filter_map(|k| {
                            let colour = format!("#{:06x}", next() & 0xff_ffff);
                            (next() % 3 == 0).then_some((*k, colour))
                        })
                        .collect()
                };
                let (editor, workbench) = (table(EDITOR_KEYS), table(roles));
                fn view<'a>(t: &'a [(&'static str, String)]) -> Vec<(&'a str, &'a str)> {
                    t.iter().map(|(k, v)| (*k, v.as_str())).collect()
                }
                let theme = contributed(kind, &view(&editor), &view(&workbench));
                let palette = for_theme(&theme).palette;
                for pair in TEXT_PAIRS {
                    if pair.is_decoration() && !theme.high_contrast {
                        continue;
                    }
                    let least = pair.least(theme.high_contrast);
                    assert!(
                        pair.of(&palette) >= least,
                        "{kind:?} {}: {editor:?} {workbench:?}",
                        pair.name
                    );
                }
            }
        }
    }

    /// Every role a manifest may name is one the palette has.
    #[test]
    fn the_roles_of_a_theme_are_roles_of_the_palette() {
        for role in ide_core::contracts::colour_roles::WORKBENCH_ROLES {
            assert!(sorite_dark().palette.role(role).is_some(), "{role}");
        }
    }
}
