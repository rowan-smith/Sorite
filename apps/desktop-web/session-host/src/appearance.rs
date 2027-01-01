//! Appearance: the core's themes as colours the frontend turns into CSS
//! variables, the core's decoration providers for visible lines, and
//! breakpoint markers. Colours are formatted here (`#rrggbbaa`) from the
//! core's parsed values, so nothing from a theme file reaches the page as
//! CSS text. Extension themes change editor colours only; the application
//! colours always come from the built-in theme of the same kind
//! (`ide_core::theme`).

use std::collections::BTreeMap;

use ide_core::contracts::decorations::ComputedKind;
use ide_core::decorations::{DecorationKind, DecorationLayer};
use ide_core::extensions::DecorationStyle;
use ide_core::languages::HighlightClass;
use ide_core::theme::{Rgba, Theme, ThemeVariant};
use serde::Serialize;

use crate::diagnostics::bounded;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Lines one decoration request may cover (as for syntax spans).
pub const MAX_DECORATION_LINES: usize = 1000;

fn hex(c: Rgba) -> String {
    let [r, g, b, a] = c.0;
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireThemeInfo {
    pub id: String,
    pub label: String,
    pub dark: bool,
}

/// Application colours (`#rrggbbaa`).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireAppColors {
    pub surface: String,
    pub panel: String,
    pub border: String,
    pub text: String,
    pub text_muted: String,
    pub accent: String,
    pub tab_active: String,
    pub tab_inactive: String,
    pub status_bar: String,
    pub status_text: String,
    pub warning_banner: String,
    pub error: String,
}

/// Editor colours (`#rrggbbaa`); `syntax` by highlight class key, with
/// dots as dashes (`variable-builtin`), as the span classes use them.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireEditorColors {
    pub background: String,
    pub foreground: String,
    pub gutter_background: String,
    pub gutter_foreground: String,
    pub line_highlight: String,
    pub selection: String,
    pub caret: String,
    pub info: String,
    pub warning: String,
    pub error: String,
    pub highlight: String,
    pub syntax: BTreeMap<String, String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    pub theme: WireThemeInfo,
    pub themes: Vec<WireThemeInfo>,
    pub app: WireAppColors,
    pub editor: WireEditorColors,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireDecorationStyle {
    Info,
    Warning,
    Error,
    Highlight,
}

impl From<DecorationStyle> for WireDecorationStyle {
    fn from(s: DecorationStyle) -> Self {
        match s {
            DecorationStyle::Info => Self::Info,
            DecorationStyle::Warning => Self::Warning,
            DecorationStyle::Error => Self::Error,
            DecorationStyle::Highlight => Self::Highlight,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireDecoration {
    /// UTF-16 `[from, to)`.
    pub from: usize,
    pub to: usize,
    /// Paint order: higher layers draw over lower ones.
    pub layer: u8,
    /// A tinted background (`false`: a wavy underline).
    pub background: bool,
    pub style: WireDecorationStyle,
    pub tooltip: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DecorationsReply {
    pub revision: String,
    pub items: Vec<WireDecoration>,
    /// Text drawn in a colour from the core's computed decorations
    /// (ADR 0073: Rainbow Brackets' nesting roles, the error colour for an
    /// unmatched bracket). The page draws them and computes none.
    pub foreground: Vec<WireForeground>,
}

/// A range of text drawn in a colour (`#rrggbbaa`, resolved by the core
/// from the theme's colour role, so no theme text reaches the page).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireForeground {
    /// UTF-16 `[from, to)`.
    pub from: usize,
    pub to: usize,
    pub colour: String,
}

fn info(theme: &Theme) -> WireThemeInfo {
    WireThemeInfo {
        id: theme.id.clone(),
        label: bounded(&theme.label),
        dark: theme.variant() == ThemeVariant::Dark,
    }
}

impl Owner {
    pub fn appearance(&self) -> Appearance {
        let theme = self.ide.theme();
        let (a, e) = (&theme.app, &theme.editor);
        Appearance {
            theme: info(theme),
            themes: self.ide.themes().iter().map(info).collect(),
            app: WireAppColors {
                surface: hex(a.surface),
                panel: hex(a.panel),
                border: hex(a.border),
                text: hex(a.text),
                text_muted: hex(a.text_muted),
                accent: hex(a.accent),
                tab_active: hex(a.tab_active),
                tab_inactive: hex(a.tab_inactive),
                status_bar: hex(a.status_bar),
                status_text: hex(a.status_text),
                warning_banner: hex(a.warning_banner),
                error: hex(a.error),
            },
            editor: WireEditorColors {
                background: hex(e.background),
                foreground: hex(e.foreground),
                gutter_background: hex(e.gutter_background),
                gutter_foreground: hex(e.gutter_foreground),
                line_highlight: hex(e.line_highlight),
                selection: hex(e.selection),
                caret: hex(e.caret),
                info: hex(e.info),
                warning: hex(e.warning),
                error: hex(e.error),
                highlight: hex(e.highlight),
                syntax: HighlightClass::ALL
                    .iter()
                    .map(|c| (c.key().replace('.', "-"), hex(e.syntax_color(*c))))
                    .collect(),
            },
        }
    }

    /// Switch theme (saved in the user's settings). Every window repaints
    /// on `appearanceChanged`; no document is reopened.
    pub fn set_theme(&mut self, id: &str) -> Result<Appearance, BridgeError> {
        self.ide.set_theme(id).map_err(BridgeError::Refused)?;
        self.emit(Event::AppearanceChanged);
        Ok(self.appearance())
    }

    /// Decorations from the core's providers for zero-based lines
    /// `[from_line, to_line)`, in UTF-16, tagged with the revision.
    /// Diagnostics are left out: the editor draws them from
    /// `document_diagnostics`, with their messages.
    pub fn document_decorations(
        &self,
        doc: &str,
        from_line: usize,
        to_line: usize,
    ) -> Result<DecorationsReply, BridgeError> {
        let id = self.document_id(doc)?;
        if to_line < from_line || to_line - from_line > MAX_DECORATION_LINES {
            return Err(BridgeError::invalid("line range"));
        }
        let text = &self.ide.document(id).expect("exists").text;
        let mut foreground = Vec::new();
        let error = hex(self.ide.theme().editor.error);
        let items = self
            .ide
            .decorations(id, from_line..to_line)
            .into_iter()
            .filter(|d| d.layer != DecorationLayer::Diagnostics)
            .filter_map(|d| {
                let (background, style) = match d.kind {
                    DecorationKind::Background(s) => (true, s),
                    DecorationKind::Underline(s) => (false, s),
                    // A word left for later (P4E-035), as its pattern was.
                    DecorationKind::Computed(ComputedKind::Marker { urgency, .. }) => {
                        (true, urgency.into())
                    }
                    // Computed decorations (ADR 0073), as the native
                    // workbench draws them: text in a role's colour or the
                    // error colour. Guides are not drawn by this frontend's
                    // guide layer yet (see the limitations page).
                    DecorationKind::Computed(kind) => {
                        let colour = match kind {
                            ComputedKind::Foreground(role) => {
                                self.ide.colour_role(&role.name()).map(hex)
                            }
                            ComputedKind::Error => Some(error.clone()),
                            ComputedKind::Syntax(class) => {
                                Some(hex(self.ide.theme().editor.syntax_color(class.into())))
                            }
                            ComputedKind::Guide { .. }
                            | ComputedKind::MixedIndentation
                            | ComputedKind::Marker { .. }
                            | ComputedKind::Swatch { .. }
                            | ComputedKind::Picture { .. }
                            | ComputedKind::Explained { .. }
                            | ComputedKind::Suspect { .. } => None,
                        };
                        if let Some(colour) = colour
                            && d.range.start < d.range.end
                        {
                            foreground.push(WireForeground {
                                from: text.char_to_utf16_offset(d.range.start),
                                to: text.char_to_utf16_offset(d.range.end),
                                colour,
                            });
                        }
                        return None;
                    }
                    // Inactive code: in the gutter's muted colour.
                    DecorationKind::Inactive => {
                        let colour = Some(hex(self.ide.theme().editor.gutter_foreground));
                        if let Some(colour) = colour
                            && d.range.start < d.range.end
                        {
                            foreground.push(WireForeground {
                                from: text.char_to_utf16_offset(d.range.start),
                                to: text.char_to_utf16_offset(d.range.end),
                                colour,
                            });
                        }
                        return None;
                    }
                };
                Some(WireDecoration {
                    from: text.char_to_utf16_offset(d.range.start),
                    to: text.char_to_utf16_offset(d.range.end),
                    layer: d.layer as u8,
                    background,
                    style: style.into(),
                    tooltip: d.tooltip.as_deref().map(bounded),
                })
            })
            .collect();
        Ok(DecorationsReply {
            revision: text.revision().0.to_string(),
            items,
            foreground,
        })
    }

    /// Breakpoint lines (1-based) of a document's file.
    pub fn breakpoints(&self, doc: &str) -> Result<Vec<u32>, BridgeError> {
        let id = self.document_id(doc)?;
        let path = &self.ide.document(id).expect("exists").path;
        Ok(self
            .ide
            .breakpoints()
            .get(path)
            .map(|lines| lines.iter().copied().collect())
            .unwrap_or_default())
    }

    /// Set or clear a breakpoint (1-based line); returns whether it is set.
    pub fn toggle_breakpoint(&mut self, doc: &str, line: u32) -> Result<bool, BridgeError> {
        let id = self.document_id(doc)?;
        let path = self.ide.document(id).expect("exists").path.clone();
        let set = self
            .ide
            .toggle_breakpoint(&path, line)
            .map_err(BridgeError::Refused)?;
        self.emit(Event::BreakpointsChanged {
            doc: doc.to_owned(),
        });
        Ok(set)
    }
}
