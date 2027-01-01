//! Inspect Characters (P4E-050): the popup that opens at a marked
//! character, or with the command at the caret. What it shows and changes is
//! `ide_workbench::model::characters`.

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_core::text::Selection;
use ide_workbench::model::characters::{Change, EXTENSION, Inspected, inspect};
use ide_workbench::model::icons::Icon;

use super::SoriteApp;
use crate::{icons, style};

/// The open popup.
pub(crate) struct Popup {
    pub seen: Inspected,
    /// None until the editor has said where the caret is.
    pub at: Option<egui::Pos2>,
    /// Its first button has the focus once, when the popup opens.
    focused: bool,
}

enum Do {
    Change(Change),
    Copy(String),
    Show(usize),
}

/// Lines of the list of characters, and of the file's places, before they
/// scroll.
const ROWS: f32 = 8.0;

impl SoriteApp {
    /// Inspect Characters: the selection, or what stands at the caret.
    pub(super) fn inspect_characters_at_caret(&mut self) {
        let on = self
            .ide
            .extensions()
            .get(EXTENSION)
            .is_some_and(|r| r.is_enabled());
        if !on {
            self.notify(Notice::Info(
                "Turn on Unicode Inspector in Extensions to inspect characters".into(),
            ));
            return;
        }
        let caret = self
            .active()
            .and_then(|doc| Some((doc, self.ide.document(doc)?.selection.head)));
        if let Some((doc, offset)) = caret {
            self.inspect_characters_at(doc, offset, None);
        }
    }

    /// Open the popup for what stands at `offset` of `doc`.
    pub(super) fn inspect_characters_at(
        &mut self,
        doc: DocumentId,
        offset: usize,
        at: Option<egui::Pos2>,
    ) {
        self.character_popup = inspect(&self.ide, doc, offset).map(|seen| Popup {
            seen,
            at,
            focused: false,
        });
    }

    /// The open popup. Escape and Close close it.
    pub(super) fn show_character_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.character_popup.as_mut() else {
            return;
        };
        let doc = popup.seen.doc;
        if active != Some(doc) {
            self.character_popup = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let t = style::tokens(ctx);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut action = None;
        egui::Area::new(egui::Id::unique("sorite-characters"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let title = match popup.seen.characters.len() + popup.seen.more {
                            0 => "No character here".to_owned(),
                            1 => "Character".to_owned(),
                            n => format!("{n} characters"),
                        };
                        let heading = ui.strong(&title);
                        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
                        close |= icons::button(ui, Icon::Close, "Close").clicked();
                    });
                    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
                    egui::ScrollArea::vertical()
                        .id_salt("characters")
                        .max_height(ROWS * row)
                        .show(ui, |ui| characters(ui, popup, &mut action));
                    if let Some(change) = &popup.seen.composed {
                        ui.separator();
                        ui.label("Letters and their marks are separate characters here.");
                        if ui.button(&change.title).clicked() {
                            action = Some(Do::Change(change.clone()));
                        }
                    }
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("places")
                        .max_height(ROWS * row)
                        .show(ui, |ui| places(ui, &popup.seen, &mut action));
                });
            });
        let mut back = close;
        match action {
            Some(Do::Change(change)) => {
                if let Err(why) = change.apply(&mut self.ide) {
                    self.notify(Notice::Warning(why));
                }
                close = true;
                back = true;
            }
            Some(Do::Copy(text)) => ctx.copy_text(text),
            Some(Do::Show(at)) => {
                self.ide.set_selection(doc, Selection::caret(at));
                self.views.entry(doc).or_default().scroll_to_caret = true;
                self.inspect_characters_at(doc, at, None);
            }
            None => {}
        }
        if close {
            self.character_popup = None;
        }
        if back {
            self.views.entry(doc).or_default().request_focus = true;
        }
    }
}

/// Each character: itself, its number and name, what it is, what may be
/// wrong, and what can be done.
fn characters(ui: &mut egui::Ui, popup: &mut Popup, action: &mut Option<Do>) {
    for (n, c) in popup.seen.characters.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.monospace(&c.shown);
            ui.strong(&c.code);
            ui.label(&c.name);
            let copy = ui.small_button("Copy");
            copy.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, format!("Copy {} {}", c.code, c.name))
            });
            if !popup.focused {
                copy.request_focus();
                popup.focused = true;
            }
            if copy.clicked() {
                *action = Some(Do::Copy(format!("{} {}", c.code, c.name)));
            }
        });
        let weak = match &c.escape {
            Some(escape) => format!("{}, written as {escape}", c.kind),
            None => c.kind.clone(),
        };
        ui.weak(weak);
        if let Some(concern) = c.concern {
            ui.colored_label(style::colors(ui.ctx()).warning, concern.sentence());
            ui.horizontal(|ui| {
                for (_, change) in popup.seen.changes.iter().filter(|(at, _)| *at == n) {
                    let button = ui.button(&change.title);
                    let button = if change.title.starts_with("Write") {
                        button.on_hover_text("Right inside a text in quotes")
                    } else {
                        button
                    };
                    if button.clicked() {
                        *action = Some(Do::Change(change.clone()));
                    }
                }
            });
        }
    }
    if popup.seen.more > 0 {
        ui.weak(format!("and {} more", popup.seen.more));
    }
}

/// Every place of the file that needs a look.
fn places(ui: &mut egui::Ui, seen: &Inspected, action: &mut Option<Do>) {
    let head = match (seen.places.len(), seen.cut) {
        (0, false) => "Nothing hidden or look-alike in this file".to_owned(),
        (n, true) => format!("The first {n} in this file"),
        (n, false) => format!("In this file: {n}"),
    };
    ui.strong(head);
    for place in &seen.places {
        let text = format!("Line {}: {} {}", place.line, place.code, place.name);
        if ui.link(&text).clicked() {
            *action = Some(Do::Show(place.at));
        }
    }
    if seen.mark {
        ui.weak("The file begins with a byte order mark (U+FEFF), which is kept when it is saved.");
    }
}
