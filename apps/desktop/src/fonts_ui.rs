//! The fonts a person chose (`ide_core::fonts`), found on this machine and
//! handed to both text engines: the editor view's layout, which also draws
//! the shell's user text, and egui's, which draws controls.

use std::sync::{Arc, OnceLock};

use eframe::egui;
use ide_core::fonts::Fonts;
use ide_editor_view::Style;
use ide_editor_view::fonts::{Family, Font};

use super::{Notice, SoriteApp};
use crate::style;

/// Largest font file given to egui, which keeps a copy of its own. Fonts
/// of Chinese, Japanese and Korean are larger; user text shows them all
/// the same, because the shell's labels do not go through egui.
const MAX_CONTROL_FONT: usize = 8 * 1024 * 1024;

/// How the editor's text is set, besides its size.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLook {
    /// An installed family of fixed width, before Sorite's own list.
    pub family: Option<String>,
    pub line_height: f32,
    pub ligatures: bool,
}

impl Default for TextLook {
    fn default() -> Self {
        Self {
            family: None,
            line_height: ide_core::fonts::LINE_HEIGHT,
            ligatures: true,
        }
    }
}

impl TextLook {
    /// The style of text of `font_px` physical pixels.
    pub fn style(&self, font_px: f32) -> Style {
        let mut style = Style {
            row_h: (font_px * self.line_height).round(),
            ligatures: self.ligatures,
            ..Style::new(font_px)
        };
        if let Some(name) = &self.family {
            style.prefer(name);
        }
        style
    }
}

/// The installed families, read once on a thread of its own when the
/// Settings dialog first asks.
#[derive(Debug, Default, Clone)]
pub struct InstalledList(Option<Arc<OnceLock<Vec<Family>>>>);

impl InstalledList {
    pub fn get(&mut self, ctx: &egui::Context) -> &[Family] {
        let list = self.0.get_or_insert_with(|| {
            let list = Arc::new(OnceLock::new());
            let (filled, ctx) = (list.clone(), ctx.clone());
            let started = std::thread::Builder::new()
                .name("installed-fonts".into())
                .spawn(move || {
                    let _ = filled.set(ide_editor_view::fonts::installed());
                    ctx.request_repaint();
                });
            if let Err(e) = started {
                log::warn!("the installed fonts cannot be listed: {e}");
            }
            list
        });
        list.get().map_or(&[], Vec::as_slice)
    }
}

fn for_controls(font: &Font) -> Option<Arc<egui::FontData>> {
    if font.data.len() > MAX_CONTROL_FONT {
        return None;
    }
    let mut data = egui::FontData::from_owned(font.data.as_ref().to_vec());
    data.index = font.index;
    Some(Arc::new(data))
}

impl SoriteApp {
    /// Follow the chosen fonts; nothing to do while they stay the same.
    pub(super) fn apply_fonts(&mut self, ctx: &egui::Context) {
        let fonts = self.ide.fonts();
        if self.applied_fonts.as_ref() == Some(&fonts) {
            return;
        }
        let before = self.applied_fonts.replace(fonts.clone());
        let same = |of: fn(&Fonts) -> &Option<String>| match &before {
            Some(b) => of(b) == of(&fonts),
            None => of(&fonts).is_none(),
        };
        self.editor.look.line_height = fonts.line_height;
        self.editor.look.ligatures = fonts.ligatures;
        if same(|f| &f.interface_family) && same(|f| &f.editor_family) {
            return;
        }
        let mut problems = Vec::new();
        let mut find = |name: &Option<String>| {
            let name = name.as_ref()?;
            let font = self.labels.font(ctx, name);
            if font.is_none() {
                problems.push(format!(
                    "The font \u{201c}{name}\u{201d} is not installed. Sorite's own is used."
                ));
            }
            font
        };
        let interface = find(&fonts.interface_family);
        let mut code = find(&fonts.editor_family);
        if code.as_ref().is_some_and(|f| !f.fixed_width) {
            code = None;
            problems.push(format!(
                "The font \u{201c}{}\u{201d} cannot be used for the editor: its letters differ in width. Sorite's own is used.",
                fonts.editor_family.as_deref().unwrap_or_default()
            ));
        }
        self.editor.look.family = fonts.editor_family.filter(|_| code.is_some());
        style::set_interface_family(
            ctx,
            fonts
                .interface_family
                .as_deref()
                .filter(|_| interface.is_some()),
        );
        self.installed_fonts.interface = interface.as_ref().and_then(for_controls);
        self.installed_fonts.code = code.as_ref().and_then(for_controls);
        style::install_fonts(ctx, &self.installed_fonts);
        for problem in problems {
            self.notify(Notice::Warning(problem));
        }
    }
}
