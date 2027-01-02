//! The Accessibility window (P4E-046): draws
//! `ide_workbench::model::accessibility`. A folder is looked at when the
//! person asks for it, and a fix is a change that they review.

use std::path::PathBuf;

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::accessibility::{ALLOW, Change, Rule, SHOW, VIEW};
use ide_core::frameworks::Place;
use ide_workbench::model::accessibility::{self as model, AccessibilityModel, Detail, LISTS, List};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::vcs_history::day;

use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style, workflows};

/// What may stay, and why.
#[derive(Debug, Clone)]
pub(crate) struct Allowing {
    path: PathBuf,
    rule: &'static Rule,
    at: (u32, u32),
    pub(crate) reason: String,
    problem: Option<String>,
}

enum Act {
    Look,
    Cancel,
    Report,
    Go(Place),
    Fix(PathBuf, &'static Rule, (u32, u32), usize),
    Allow(PathBuf, &'static Rule, (u32, u32)),
    Page(String),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the window. Returns whether `id` was one.
    pub(super) fn run_accessibility_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {
                let ide = &self.ide;
                if ide.accessibility_audit().is_none() && !ide.auditing_accessibility() {
                    self.look_at_accessibility();
                }
                self.show_view(VIEW);
            }
            ALLOW => {
                let doc = self.active();
                let found = doc.and_then(|d| {
                    let (rule, line, character) = self.ide.accessibility_at_caret(d)?;
                    let path = self.ide.document(d)?.path.clone();
                    Some((path, rule, (line, character)))
                });
                match found {
                    Some((path, rule, at)) => self.allow_accessibility(path, rule, at),
                    None => self.notify(Notice::Info(
                        "There is no accessibility finding at the caret".into(),
                    )),
                }
            }
            _ => return false,
        }
        true
    }

    fn look_at_accessibility(&mut self) {
        if let Err(why) = self.ide.audit_accessibility() {
            self.notify(Notice::Info(why));
        }
    }

    fn allow_accessibility(&mut self, path: PathBuf, rule: &'static Rule, at: (u32, u32)) {
        self.dialog = Some(Dialog::AllowAccessibility(Allowing {
            path,
            rule,
            at,
            reason: String::new(),
            problem: None,
        }));
    }

    /// Show the change that is ready to be reviewed.
    pub(super) fn follow_accessibility(&mut self) {
        if let Some(proposal) = self.ide.take_accessibility_proposal() {
            self.preview_refactoring(proposal);
        }
    }

    pub(super) fn allow_accessibility_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut allowing: Allowing,
    ) -> Option<Dialog> {
        let (mut submit, mut open) = (false, true);
        modal.show(ctx, |ui| {
            ui.heading(format!("Allow “{}” Here", allowing.rule.title));
            let width = style::sizes(ui.ctx()).field;
            let field = egui::TextEdit::singleline(&mut allowing.reason)
                .hint_text("Why may it stay?")
                .desired_width(width);
            let field = workflows::named(ui.add(field), "Why it may stay");
            field.request_focus();
            let c = style::colors(ui.ctx());
            status(
                ui,
                c.muted,
                "A comment with this reason is written at the element. You see the change before it is made.",
            );
            if let Some(why) = &allowing.problem {
                status(ui, c.warning, why);
            }
            submit = ui.input(|i| i.key_pressed(Key::Enter));
            open = !ui.input(|i| i.key_pressed(Key::Escape));
            ui.horizontal(|ui| {
                submit |= ui.button("Show Changes").clicked();
                open &= !ui.button("Cancel").clicked();
            });
        });
        if submit {
            let change = Change::Allow(allowing.reason.clone());
            let Allowing { path, rule, at, .. } = &allowing;
            match self.ide.change_accessibility(path, rule, *at, change) {
                Ok(()) => return None,
                Err(why) => allowing.problem = Some(why),
            }
        }
        open.then_some(Dialog::AllowAccessibility(allowing))
    }

    pub(super) fn accessibility_view(&mut self, ui: &mut egui::Ui) {
        if let Some(audit) = self.ide.accessibility_audit() {
            self.accessibility.view(audit);
        }
        let mut act = None;
        if let Some(detail) = self.accessibility.detail() {
            // Beside the rows where there is room for both, else below them.
            let least = style::sizes(ui.ctx()).field;
            let frame = egui::Frame::NONE.inner_margin(style::margin_small(ui.ctx()));
            let id = egui::IdSalt::new("accessibility-detail");
            let wide = ui.available_width();
            let panel = if wide >= least * 2.0 {
                egui::Panel::right(id).exact_size((wide * 0.4).max(least))
            } else {
                egui::Panel::bottom(id)
            };
            panel.resizable(false).frame(frame).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("accessibility-detail")
                    .show(ui, |ui| detail_view(ui, &detail, &mut act));
            });
        }
        let other = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.accessibility_contents(ui))
            .inner;
        match act.or(other) {
            None => {}
            Some(Act::Look) => self.look_at_accessibility(),
            Some(Act::Cancel) => self.ide.cancel_accessibility(),
            Some(Act::Report) => {
                let at = self.ide.accessibility_audit().map(|a| a.at);
                let since = at.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
                let seconds = since.map_or(0, |d| d.as_secs());
                let when = day(i64::try_from(seconds).unwrap_or(0));
                match self.ide.open_accessibility_report(&when) {
                    Ok(id) => self.show_document(id),
                    Err(why) => self.notify(Notice::Info(why)),
                }
            }
            Some(Act::Go(place)) => {
                let events = self.ide.open_framework_place(&place);
                self.handle_ide_events(events);
            }
            Some(Act::Fix(path, rule, at, n)) => {
                let asked = (self.ide).change_accessibility(&path, rule, at, Change::Fix(n));
                if let Err(why) = asked {
                    self.notify(Notice::Info(why));
                }
            }
            Some(Act::Allow(path, rule, at)) => self.allow_accessibility(path, rule, at),
            Some(Act::Page(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
        }
    }

    fn accessibility_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let Self {
            ide,
            accessibility: model,
            ..
        } = self;
        let ide = &*ide;
        let c = style::colors(ui.ctx());
        let mut act = None;
        if ide.roots().is_empty() {
            status(
                ui,
                c.muted,
                "Open files say in the editor what is found. Open a folder to look at all of its files.",
            );
            return None;
        }
        let looking = ide.auditing_accessibility();
        let audit = ide.accessibility_audit();
        ui.horizontal_wrapped(|ui| {
            if looking {
                status(ui, c.muted, "Looking at the files…");
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else if audit.is_none() {
                if ui.button("Look at the Folder").clicked() {
                    act = Some(Act::Look);
                }
            } else {
                if icons::button(ui, Icon::Refresh, "Look at the Folder Again").clicked() {
                    act = Some(Act::Look);
                }
                if ui.button("Open as Text").clicked() {
                    act = Some(Act::Report);
                }
            }
        });
        if let Some(why) = ide.accessibility_failure() {
            status(ui, c.error, why);
        }
        let Some(audit) = audit else {
            return act;
        };
        status(ui, c.muted, &model::summary(audit));
        for gap in model::gaps(audit) {
            status(ui, c.warning, &gap);
        }
        ui.horizontal_wrapped(|ui| {
            for (list, name) in LISTS {
                if ui.selectable_label(model.list == list, name).clicked() {
                    model.list = list;
                }
            }
            if audit.before.is_some() {
                ui.checkbox(&mut model.new, "New Since the Last Look");
            }
        });
        let field = ui.add(
            egui::TextEdit::singleline(&mut model.filter)
                .hint_text("Filter by rule, file or words")
                .desired_width(f32::INFINITY),
        );
        let label = "Filter the findings";
        field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        model.view(audit);
        rows(ui, model).or(act)
    }
}

/// What is chosen: what is so, why it matters, and what can be done.
fn detail_view(ui: &mut egui::Ui, detail: &Detail, act: &mut Option<Act>) {
    let c = style::colors(ui.ctx());
    let rule = detail.rule;
    ui.strong(rule.title);
    if let Some(found) = &detail.finding {
        ui.add(egui::Label::new(&found.message).wrap());
        if !found.sure {
            status(
                ui,
                c.muted,
                "The source alone does not tell this. Have a look.",
            );
        }
        ui.add(egui::Label::new(egui::RichText::new(&found.excerpt).monospace()).wrap());
        if let Some(why) = &found.allowed {
            status(ui, c.muted, &format!("Allowed: {why}"));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(format!("Go to {}", found.place)).clicked() {
                *act = Some(Act::Go(found.go()));
            }
            if found.allowed.is_none() {
                for (n, title) in found.fixes.iter().enumerate() {
                    if ui.button(format!("{title}…")).clicked() {
                        *act = Some(Act::Fix(found.path.clone(), rule, found.at, n));
                    }
                }
                if ui.button("Allow…").clicked() {
                    *act = Some(Act::Allow(found.path.clone(), rule, found.at));
                }
            }
        });
    }
    ui.add(egui::Label::new(rule.help).wrap());
    status(ui, c.muted, &detail.about);
    if let Some(url) = rule.address()
        && ui.link("The W3C's Rule").clicked()
    {
        *act = Some(Act::Page(url));
    }
}

fn rows(ui: &mut egui::Ui, model: &mut AccessibilityModel) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        let all = model.list == List::All && model.filter.trim().is_empty() && !model.new;
        let text = match all {
            true => {
                "Nothing was found. That does not say that the pages are accessible: try them with a keyboard and a screen reader."
            }
            false => "Nothing fits.",
        };
        status(ui, c.muted, text);
        return None;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| model.is_chosen(r));
    let (mut act, mut click, mut key) = (None, None, None);
    egui::ScrollArea::vertical()
        .id_salt("accessibility-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, model.rows().len(), |ui, range| {
            for i in range {
                let row = &model.rows()[i];
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("accessibility", &row.key)),
                    row_h,
                    &row.said(),
                    row.level,
                    row.expanded,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let icon = t.sizes.icon;
                *rect.left_mut() += t.sizes.indent * (row.level - 1) as f32;
                let place = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                    egui::vec2(icon, icon),
                );
                let (sign, colour) = match row.expanded {
                    Some(true) => (Icon::Down, c.muted),
                    Some(false) => (Icon::Chevron, c.muted),
                    None if row.sure => (Icon::Alert, c.warning),
                    None => (Icon::Info, c.muted),
                };
                icons::paint(ui.painter(), place, sign, colour);
                *rect.left_mut() += icon + t.spacing.s;
                let more = format!("  {}", row.more);
                line(ui, rect, &font, &[(&row.text, c.text), (&more, c.muted)]);
                let response = r.response.clone().on_hover_text(row.said());
                if response.clicked() {
                    click = Some((row.clone(), response.double_clicked()));
                }
                if let Some(k) = r.key {
                    key = Some((row.clone(), k));
                }
            }
        });
    let go = |model: &AccessibilityModel| {
        let found = model.detail().and_then(|d| d.finding);
        found.map(|f| Act::Go(f.go()))
    };
    if let Some((row, twice)) = click {
        model.choose(&row);
        if row.expanded.is_some() {
            model.toggle(&row);
        } else if twice {
            act = go(model);
        }
        ui.ctx().request_repaint();
    }
    if let Some((row, k)) = key {
        match (k, row.expanded) {
            (TreeKey::Down, _) => model.step(1),
            (TreeKey::Up, _) => model.step(-1),
            (TreeKey::Left, Some(true)) | (TreeKey::Right, Some(false)) => model.toggle(&row),
            (TreeKey::Left, _) => model.up(),
            (TreeKey::Right, _) => model.step(1),
            (TreeKey::Enter, Some(_)) => model.toggle(&row),
            (TreeKey::Enter, None) => {
                model.choose(&row);
                act = go(model);
            }
        }
        ui.ctx().request_repaint();
    }
    act
}
