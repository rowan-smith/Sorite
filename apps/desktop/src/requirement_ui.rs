//! What is known of a dependency (Dependency Version Lens, P4E-041): the
//! popup that opens from the note at the end of a manifest's line, or with
//! the command at the caret. What it says is
//! `ide_workbench::model::requirement`. Whatever asks a registry or changes
//! a file is planned in the Dependencies window first.

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::documents::DocumentId;
use ide_core::languages::packages::PackageRequest;
use ide_core::text::Selection;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::requirement::{EXTENSION, Shown, requirement};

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
    Lockfile,
    Plan(PackageRequest),
    Open(String),
}

impl SoriteApp {
    /// Show Dependency at Caret.
    pub(super) fn show_requirement_at_caret(&mut self) {
        let extension = self.ide.extensions().get(EXTENSION);
        if !extension.is_some_and(|r| r.is_enabled()) {
            self.notify(Notice::Info(
                "Turn on Dependency Version Lens in Extensions to see what is known of a dependency"
                    .into(),
            ));
            return;
        }
        let Some(doc) = self.active() else {
            return;
        };
        self.ide.follow_requirements(doc);
        let caret = self.ide.document(doc).map(|d| d.selection.head);
        if !caret.is_some_and(|at| self.show_requirement(doc, at, None)) {
            self.notify(Notice::Info(
                "No dependency that was read from a manifest is on this line".into(),
            ));
        }
    }

    /// Open the popup for the requirement on the line of `offset` in `doc`.
    /// Whether there is one.
    pub(super) fn show_requirement(
        &mut self,
        doc: DocumentId,
        offset: usize,
        at: Option<egui::Pos2>,
    ) -> bool {
        self.requirement = self.ide.document(doc).and_then(|d| {
            let line = d.text.char_to_line(offset.min(d.text.len_chars()));
            let now = super::vcs_history_ui::now();
            Some(Popup {
                doc,
                shown: requirement(&self.ide, doc, line, now)?,
                revision: d.revision().0,
                at,
                focused: false,
            })
        });
        self.requirement.is_some()
    }

    /// The open popup. Escape and Close close it.
    pub(super) fn show_requirement_popup(&mut self, ctx: &egui::Context) {
        let active = self.active();
        let Some(popup) = self.requirement.as_mut() else {
            return;
        };
        let doc = popup.doc;
        let current = self.ide.document(doc).map(|d| d.revision().0);
        if active != Some(doc) || current != Some(popup.revision) {
            self.requirement = None;
            return;
        }
        let Some(at) = popup.at else {
            ctx.request_repaint();
            return;
        };
        let t = style::tokens(ctx);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut action = None;
        egui::Area::new(egui::Id::unique("sorite-requirement"))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(t.spacing.m, t.spacing.m))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(t.sizes.left_panel * 2.0);
                    ui.horizontal(|ui| {
                        let title = &popup.shown.name;
                        let heading = ui.strong(title);
                        heading.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
                        close |= icons::button(ui, Icon::Close, "Close").clicked();
                    });
                    ui.separator();
                    body(ui, &popup.shown, &mut popup.focused, &mut action);
                });
            });
        let project = popup.shown.project.clone();
        let offset = popup.shown.at;
        match action {
            Some(Do::Lockfile) => {
                close = true;
                self.ide.set_selection(doc, Selection::caret(offset));
                let ctx = ctx.clone();
                self.run_command("dependencies.goToCounterpart", &ctx);
            }
            // Planned only: the window shows the commands and asks.
            Some(Do::Plan(request)) => {
                close = true;
                self.show_view("dependencies");
                self.dependencies.choose_project(project);
                self.dependencies.plan(&mut self.ide, request);
            }
            Some(Do::Open(url)) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            None if close => self.views.entry(doc).or_default().request_focus = true,
            None => {}
        }
        if close {
            self.requirement = None;
        }
    }
}

fn body(ui: &mut egui::Ui, shown: &Shown, focused: &mut bool, action: &mut Option<Do>) {
    for fact in &shown.facts {
        ui.label(fact);
    }
    for a in &shown.advisories {
        ui.horizontal_wrapped(|ui| {
            match &a.url {
                Some(url) => {
                    if ui.link(&a.id).on_hover_text(url).clicked() {
                        *action = Some(Do::Open(url.clone()));
                    }
                }
                None => {
                    ui.strong(&a.id);
                }
            }
            ui.label(&a.text);
        });
    }
    if !shown.askable && !shown.locked {
        return;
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
        if let Some((to, request)) = &shown.update {
            button(&format!("Update to {to}…"), Do::Plan(request.clone()));
        }
        if shown.askable {
            button(
                "Check for Newer Versions…",
                Do::Plan(PackageRequest::Outdated),
            );
            button("Check for Advisories…", Do::Plan(PackageRequest::Audit));
        }
        if shown.locked {
            button("Show in Lockfile", Do::Lockfile);
        }
    });
}
