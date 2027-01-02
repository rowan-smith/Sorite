//! What the tests ran at a line (Coverage Lens, P4E-049): the popup that
//! opens from the note at the end of a line, or with the command at the
//! caret, and the commands that go to lines the tests missed. What it says
//! is `ide_workbench::model::coverage_line`.

use std::path::PathBuf;

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_workbench::model::coverage_line::{EXTENSION, Shown, coverage_line};
use ide_workbench::model::icons::Icon;

use super::SoriteApp;
use crate::{icons, style};

/// The open popup.
pub(crate) struct Popup {
    pub doc: DocumentId,
    shown: Shown,
    /// The text it was opened for: an edit closes it.
    revision: u64,
    /// None until the editor has said where the caret is.
    pub at: Option<egui::Pos2>,
    /// Its first button has the focus once.
    focused: bool,
}

enum Do {
    Open(PathBuf, u32),
    Run,
    Tests,
}

impl SoriteApp {
    /// Show Coverage at Caret.
    pub(super) fn show_coverage_at_caret(&mut self) {
        let extension = self.ide.extensions().get(EXTENSION);
        if !extension.is_some_and(|r| r.is_enabled()) {
            self.notify(Notice::Info(
                "Turn on Coverage Lens in Extensions to see what the tests ran at a line".into(),
            ));
            return;
        }
        let Some((doc, line)) = self.line_of_caret() else {
            return;
        };
        if !self.show_coverage(doc, line, None) {
            self.notify(Notice::Info(if self.ide.has_coverage_runs() {
                "No coverage is known of this line: it cannot run, was not measured, or changed"
                    .into()
            } else {
                "Run the tests with coverage first, or import a report".into()
            }));
        }
    }

    pub(super) fn line_of_caret(&self) -> Option<(DocumentId, usize)> {
        let doc = self.active()?;
        let d = self.ide.document(doc)?;
        let head = d.selection.head.min(d.text.len_chars());
        Some((doc, d.text.char_to_line(head)))
    }

    /// Go to the next line that the tests missed, or the one before.
    pub(super) fn go_to_missed(&mut self, forward: bool) {
        let Some((doc, line)) = self.line_of_caret() else {
            return;
        };
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        if self.ide.coverage_marks(doc).is_none() {
            self.notify(Notice::Info(
                "No coverage is known of this file. Run the tests with coverage first".into(),
            ));
        } else if let Some(to) = self.ide.next_uncovered(doc, line, forward) {
            self.ide.go_to_line(doc, to as usize + 1, None);
            self.views.entry(doc).or_default().scroll_to_caret = true;
        } else {
            self.notify(Notice::Info("The tests ran every measured line".into()));
        }
    }

    /// Open the popup for 0-based `line` of `doc`. Whether there is one.
    pub(super) fn show_coverage(
        &mut self,
        doc: DocumentId,
        line: usize,
        at: Option<egui::Pos2>,
    ) -> bool {
        let now = u64::try_from(super::vcs_history_ui::now()).unwrap_or(0);
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        self.coverage_line = self.ide.document(doc).and_then(|d| {
            Some(Popup {
                doc,
                shown: coverage_line(&self.ide, doc, line, now)?,
                revision: d.revision().0,
                at,
                focused: false,
            })
        });
        self.coverage_line.is_some()
    }

    /// The open popup. Escape and Close close it.
    pub(super) fn show_coverage_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.coverage_line.as_mut() else {
            return;
        };
        let doc = popup.doc;
        let current = self.ide.document(doc).map(|d| d.revision().0);
        if active != Some(doc) || current != Some(popup.revision) {
            self.coverage_line = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let t = style::tokens(ctx);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut action = None;
        egui::Area::new(egui::Id::unique("sorite-coverage-line"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(t.sizes.left_panel * 2.0);
                    ui.horizontal(|ui| {
                        let title = format!("Coverage of line {}", popup.shown.line + 1);
                        let heading = ui.strong(&title);
                        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
                        close |= icons::button(ui, Icon::Close, "Close").clicked();
                    });
                    ui.separator();
                    body(ui, &popup.shown, &mut popup.focused, &mut action);
                });
            });
        let run = popup.shown.run.clone();
        if action.is_some() {
            self.coverage_line = None;
        } else if close {
            self.coverage_line = None;
            self.views.entry(doc).or_default().request_focus = true;
        }
        match action {
            Some(Do::Open(path, line)) => self.open_at(&path, Some(line as usize)),
            Some(Do::Run) => {
                if let Some((project, tests)) = run
                    && let Err(why) = self.ide.run_tests(&project, tests)
                {
                    self.notify(Notice::Warning(why));
                }
            }
            Some(Do::Tests) => self.show_view("tests"),
            None => {}
        }
    }
}

fn body(ui: &mut egui::Ui, shown: &Shown, focused: &mut bool, action: &mut Option<Do>) {
    for fact in &shown.facts {
        ui.label(fact);
    }
    if !shown.tests.is_empty() {
        ui.separator();
        ui.strong("Ran by");
        for t in &shown.tests {
            match &t.place {
                Some((path, line)) => {
                    if ui.link(&t.name).clicked() {
                        *action = Some(Do::Open(path.clone(), *line));
                    }
                }
                None => {
                    ui.label(&t.name);
                }
            }
        }
        if shown.more > 0 {
            ui.weak(format!("and {} more", shown.more));
        }
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let mut button = |text: &str, does: Do| {
            let b = ui.button(text);
            if !*focused {
                b.request_focus();
                *focused = true;
            }
            if b.clicked() {
                *action = Some(does);
            }
        };
        if shown.run.is_some() {
            button("Run These Tests", Do::Run);
        }
        button("All Coverage", Do::Tests);
    });
}
