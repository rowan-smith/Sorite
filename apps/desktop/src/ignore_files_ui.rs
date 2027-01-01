//! The dialogs of the Gitignore Generator (P4E-029): templates for a
//! `.gitignore` with what they would hide, and testing paths. What they
//! say is `ide_workbench::model::ignore_files`'.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::ignore_files::templates::{Addition, TEMPLATES, Template};
use ide_core::ignore_files::{self as core, Place, Verdict};
use ide_workbench::model::ignore_files::{self as model, Tone};

use super::regex_play_ui::said;
use super::{Dialog, Notice, SoriteApp};
use crate::style;
use crate::workflows;

/// Generate .gitignore: where, and the templates.
#[derive(Default)]
pub(crate) struct Generate {
    /// Looked at, which needs the list of files.
    ready: bool,
    places: Vec<Place>,
    at: usize,
    asked_for: Vec<(&'static Template, String)>,
    chosen: Vec<&'static str>,
    /// Of the chosen ones, as they were.
    draft: Option<(usize, Vec<&'static str>, Result<Addition, String>)>,
}

/// Test Ignore Rules: the folder, the paths and what was said of them.
pub(crate) struct Test {
    roots: Vec<PathBuf>,
    at: usize,
    paths: String,
    said: Option<Result<Vec<Verdict>, String>>,
}

/// One of `names`, when there are more.
pub(super) fn one_of(ui: &mut egui::Ui, name: &str, names: &[String], at: &mut usize) -> bool {
    if names.len() < 2 {
        return false;
    }
    let before = *at;
    let shown = names.get(*at).cloned().unwrap_or_default();
    egui::ComboBox::from_id_salt(name)
        .selected_text(&shown)
        .show_ui(ui, |ui| {
            for (n, each) in names.iter().enumerate() {
                ui.selectable_value(at, n, each);
            }
        })
        .response
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{name}: {shown}")));
    *at != before
}

impl SoriteApp {
    /// Carry out a command of the Gitignore Generator. Returns whether `id`
    /// was one.
    pub(super) fn run_ignore_files_command(&mut self, id: &str) -> bool {
        match id {
            core::GENERATE => {
                if self.ide.request_file_list().is_err() {
                    let busy = "Sorite is busy. Try again in a moment.";
                    self.notify(Notice::Info(busy.into()));
                    return true;
                }
                self.dialog = Some(Dialog::GenerateIgnoreFile(Box::default()));
            }
            core::TEST => {
                let roots = self.ide.roots().iter();
                let roots: Vec<PathBuf> = roots.map(|r| r.root().to_path_buf()).collect();
                // The open file's path, unless it is a rule file itself.
                let open = self.active().and_then(|d| self.ide.document(d));
                let open = open
                    .map(|d| d.path.clone())
                    .filter(|p| p.file_name().is_some_and(|n| n != core::templates::FILE));
                let (at, paths) = open
                    .and_then(|path| {
                        roots.iter().enumerate().find_map(|(at, root)| {
                            let below = path.strip_prefix(root).ok()?;
                            let parts: Vec<_> = below.iter().map(|p| p.to_string_lossy()).collect();
                            Some((at, parts.join("/")))
                        })
                    })
                    .unwrap_or_default();
                self.dialog = Some(Dialog::TestIgnoreRules(Box::new(Test {
                    roots,
                    at,
                    paths,
                    said: None,
                })));
            }
            _ => return false,
        }
        true
    }

    /// A path as the person knows it: within its workspace folder.
    pub(super) fn shown_path(&self, path: &Path) -> String {
        match self.ide.owner_root(path) {
            Some(w) => path
                .strip_prefix(w.root())
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned(),
            None => path.display().to_string(),
        }
    }

    pub(super) fn generate_ignore_file_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut g: Box<Generate>,
    ) -> Option<Dialog> {
        let mut look = false;
        if !g.ready && self.ide.file_list_ready() {
            g.ready = true;
            g.places = self.ide.ignore_places();
            look = true;
        }
        let (mut review, mut open) = (false, true);
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            let title = ui.strong("Generate .gitignore");
            let c = style::colors(ui.ctx());
            if !g.ready {
                said(ui, c.muted, "Looking at your files…");
            } else {
                let labels: Vec<String> = g.places.iter().map(|p| p.label.clone()).collect();
                look |= one_of(ui, "File", &labels, &mut g.at);
            }
            if look && let Some(place) = g.places.get(g.at) {
                g.asked_for = self.ide.ignore_suggestions(&place.dir);
                g.chosen = g.asked_for.iter().map(|(t, _)| t.id).collect();
            }
            if g.ready {
                templates(ui, &mut g);
                ui.separator();
                self.ignore_draft(ui, &mut g);
            }
            let can = matches!(&g.draft, Some((_, _, Ok(a))) if a.added > 0);
            ui.horizontal(|ui| {
                let button = ui.add_enabled(can, egui::Button::new("Review Change…"));
                review = button.clicked();
                open &= !ui.button("Cancel").clicked();
            });
            // Enter on a template or a button is theirs.
            if ui.memory(|m| m.focused()).is_none() {
                review |= can && ui.input(|i| i.key_pressed(Key::Enter));
            }
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
            title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Generate .gitignore"));
        });
        if review && let Some(place) = g.places.get(g.at) {
            let proposal = self.ide.propose_ignore_file(&place.dir, &g.chosen);
            self.ide.clear_ignore_draft();
            match proposal {
                Ok(proposal) => self.review(proposal),
                Err(why) => self.notify(Notice::Warning(why)),
            }
            // The review may be a dialog itself.
            return self.dialog.take();
        }
        if !open {
            self.ide.clear_ignore_draft();
            return None;
        }
        Some(Dialog::GenerateIgnoreFile(g))
    }

    /// What the chosen templates add, and what that would hide.
    fn ignore_draft(&mut self, ui: &mut egui::Ui, g: &mut Generate) {
        let Some(place) = g.places.get(g.at) else {
            return;
        };
        let same = g
            .draft
            .as_ref()
            .is_some_and(|(at, ids, _)| (*at, ids) == (g.at, &g.chosen));
        if !same {
            let made = self.ide.draft_ignore_file(&place.dir, &g.chosen);
            g.draft = Some((g.at, g.chosen.clone(), made));
        }
        let c = style::colors(ui.ctx());
        let addition = match &g.draft {
            Some((_, _, Ok(addition))) => addition,
            Some((_, _, Err(why))) => return said(ui, c.warning, why),
            None => return,
        };
        let mut lines = model::adds(addition, &place.label, place.exists);
        if addition.added > 0 {
            let coming = self.ide.ignore_effect_coming();
            lines.extend(model::effect(
                self.ide.ignore_effect().map(|e| &**e),
                coming,
            ));
        }
        for (tone, line) in lines {
            let colour = match tone {
                Tone::Plain => c.text,
                Tone::Warning => c.warning,
            };
            said(ui, colour, &line);
        }
    }

    pub(super) fn test_ignore_rules_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut t: Box<Test>,
    ) -> Option<Dialog> {
        let mut open = true;
        modal.show(ctx, |ui| {
            ui.set_width(style::sizes(ui.ctx()).dialog);
            ui.strong("Test Ignore Rules");
            let c = style::colors(ui.ctx());
            let hint =
                "One path a line, from the folder. End a folder's with /. They need not exist.";
            said(ui, c.muted, hint);
            let names: Vec<String> = t.roots.iter().map(|r| r.display().to_string()).collect();
            let mut changed = one_of(ui, "Folder", &names, &mut t.at);
            let field = egui::TextEdit::multiline(&mut t.paths)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text("build/app.log")
                .font(egui::TextStyle::Monospace);
            let field = workflows::named(ui.add(field), "Paths");
            if t.said.is_none() {
                field.request_focus();
            }
            changed |= field.changed();
            if (changed || t.said.is_none())
                && let Some(root) = t.roots.get(t.at)
            {
                t.said = Some(self.ide.test_ignore_rules(root, &t.paths));
            }
            match &t.said {
                Some(Ok(all)) => self.verdicts(ui, all),
                Some(Err(why)) => said(ui, c.warning, why),
                None => {}
            }
            open &= !ui.button("Close").clicked();
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
        });
        open.then_some(Dialog::TestIgnoreRules(t))
    }

    fn verdicts(&self, ui: &mut egui::Ui, all: &[Verdict]) {
        egui::ScrollArea::vertical()
            .id_salt("ignore-verdicts")
            .max_height(style::sizes(ui.ctx()).list)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for v in all {
                    let (word, why) = model::verdict(v, |p| self.shown_path(p));
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(word);
                        ui.label(&why);
                    });
                }
            });
    }
}

/// The templates in their groups, those that the files ask for first.
fn templates(ui: &mut egui::Ui, g: &mut Generate) {
    let c = style::colors(ui.ctx());
    let mut row = |ui: &mut egui::Ui, t: &'static Template, by: Option<&str>| {
        let mut on = g.chosen.contains(&t.id);
        ui.horizontal_wrapped(|ui| {
            let r = ui.checkbox(&mut on, t.name);
            r.on_hover_text(format!("{}\n\n{}", t.rules.join("\n"), t.source));
            if let Some(by) = by {
                ui.colored_label(c.muted, format!("for {by}"));
            }
        });
        if on && let Some(note) = t.note {
            said(ui, c.muted, note);
        }
        g.chosen.retain(|id| *id != t.id);
        if on {
            g.chosen.push(t.id);
        }
    };
    egui::ScrollArea::vertical()
        .id_salt("ignore-templates")
        .max_height(style::sizes(ui.ctx()).list)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if !g.asked_for.is_empty() {
                ui.colored_label(c.muted, "Used here");
                for (t, by) in &g.asked_for {
                    row(ui, t, Some(by));
                }
            }
            let mut group = None;
            for t in TEMPLATES {
                if g.asked_for.iter().any(|(asked, _)| asked.id == t.id) {
                    continue;
                }
                if group != Some(t.group) {
                    group = Some(t.group);
                    ui.colored_label(c.muted, t.group.title());
                }
                row(ui, t, None);
            }
        });
}
