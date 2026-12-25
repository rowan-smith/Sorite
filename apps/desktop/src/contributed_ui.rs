//! Views that extensions contribute through the core's presentation
//! registry (PF-010, NF-022), drawn by the window's own components: the
//! tree of rows a capability returned, with the contributor named above
//! it. Contributor text is laid out by the editor view's labels as plain
//! text; nothing a contributor sends is markup or drawing code.
//!
//! The model is `ide_workbench::model::declarative`: data is asked for
//! only while a view is shown, released when it is hidden, and asked for
//! again when the registry or an invalidation in the view's `refresh_on`
//! says it changed.

use std::collections::BTreeSet;

use eframe::egui::{self, Role, WidgetInfo};
use ide_workbench::model::declarative::{
    self, Data, TreeKey as Key, TreeMove, accessible_name, accessible_table_name, cell_text,
    truncation_note, visible_rows,
};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::views;

use super::SoriteApp;
use crate::components::{self, TreeKey};
use crate::icons;
use crate::labels::Labels;
use crate::style;

impl SoriteApp {
    /// Once per frame, after the core's changes were routed: follow the
    /// registry, refresh shown views whose data changed, take answers.
    pub(super) fn follow_contributed(
        &mut self,
        ctx: &egui::Context,
        presentation: bool,
        kinds: &BTreeSet<String>,
    ) {
        if presentation {
            views::set_contributed(views::contributed_views(self.ide.presentation()));
        }
        let shown: Vec<String> = self.contributed.views().map(str::to_owned).collect();
        for view in shown {
            let refresh = presentation
                || self
                    .ide
                    .presentation()
                    .view(&view)
                    .is_some_and(|d| d.refresh_on.iter().any(|k| kinds.contains(k)));
            if refresh {
                self.contributed.refresh(&mut self.ide, &view);
            }
        }
        if self.contributed.poll(&mut self.ide) {
            ctx.request_repaint();
        }
        // Answers come through the core's turns; while one is awaited the
        // window looks again at a slow pace (each request has a deadline).
        if self.contributed.views().any(|v| {
            matches!(
                self.contributed.get(v).map(|p| &p.data),
                Some(Data::Pending)
            )
        }) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        // View badges: for the views on an activity bar whose entry names
        // a badge query, asked again only after their invalidations.
        let layout = self.shell.layout().clone();
        let on_bar: Vec<String> = self
            .ide
            .presentation()
            .views()
            .iter()
            .filter(|v| v.badge.is_some() && views::on_bar(&layout, &v.id))
            .map(|v| v.id.clone())
            .collect();
        let on_bar: Vec<&str> = on_bar.iter().map(String::as_str).collect();
        let before = self.badges.requests;
        if self
            .badges
            .follow(&mut self.ide, &on_bar, presentation, kinds)
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        } else if self.badges.requests != before {
            ctx.request_repaint();
        }
        // Contributed status items: asked when registered and again when
        // the registry or a presentation invalidation says they changed.
        let before = self.status_texts.requests;
        let waiting = self.status_texts.follow(&mut self.ide, presentation, kinds);
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        } else if self.status_texts.requests != before {
            ctx.request_repaint();
        }
    }

    /// The views shown this frame: contributed ones ask for data; hidden
    /// ones give it back.
    pub(super) fn contributed_shown(&mut self, shown: &[views::Shown]) {
        for s in shown {
            if views::view_def(s.id).is_some_and(|v| v.declarative.is_some()) {
                self.contributed.shown(&mut self.ide, s.id);
            }
        }
        // Declarative tabs' panels ("tab:…") live until their tab closes.
        self.contributed.release_hidden(&mut self.ide, &|v| {
            v.starts_with("tab:") || shown.iter().any(|s| s.id == v)
        });
    }

    /// Draw contributed view `id`.
    pub(super) fn contributed_view(&mut self, ui: &mut egui::Ui, id: &str) {
        let c = style::colors(ui.ctx());
        let Some(def) = views::view_def(id) else {
            return;
        };
        let origin = self
            .ide
            .presentation()
            .view(id)
            .map(|v| ide_core::capabilities::origin_label(&v.origin))
            .unwrap_or_else(|| "an unknown origin".to_owned());
        user_text(ui, &mut self.labels, &format!("From {origin}"), c.muted);
        if !def.declarative.is_some_and(declarative::drawable) {
            ui.weak(declarative::NOT_AVAILABLE);
            return;
        }
        self.declarative_rows(ui, id, def.title);
    }

    /// Draw the rows of declarative panel `id` (a contributed view, or a
    /// declarative tab's content), titled `title` for assistive tools.
    pub(super) fn declarative_rows(&mut self, ui: &mut egui::Ui, id: &str, title: &str) {
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let Some(panel) = self.contributed.get(id) else {
            return;
        };
        match &panel.data {
            Data::Idle | Data::Pending => {
                let r = ui.label(egui::RichText::new("Loading…").color(c.muted));
                r.widget_info(|| WidgetInfo::labeled(Role::Status, true, "Loading…"));
                return;
            }
            Data::Failed(why) => {
                let r = ui.colored_label(c.error, why);
                r.widget_info(|| WidgetInfo::labeled(Role::Alert, true, why));
                return;
            }
            Data::Ready(page) => {
                if let Some(note) = truncation_note(page) {
                    ui.colored_label(c.muted, note);
                }
            }
        }
        if let Data::Ready(page) = &panel.data
            && let Some(text) = &page.text
        {
            egui::ScrollArea::vertical()
                .id_salt(("contributed-text", id))
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                });
            return;
        }
        let columns = match &panel.data {
            Data::Ready(page) => page.columns.clone(),
            _ => Vec::new(),
        };
        let rows = panel.rows();
        let nested = rows.iter().any(|r| !r.children.is_empty());
        let expanded = panel.expanded.clone();
        let focused = panel.focused.clone();
        let more = panel.next_page().is_some();
        let shown = visible_rows(&rows, &expanded);
        let current = focused
            .clone()
            .filter(|f| shown.iter().any(|r| &r.key == f))
            .or_else(|| shown.first().map(|r| r.key.clone()));
        let row_h = t
            .sizes
            .row
            .max((ui.text_style_height(&egui::TextStyle::Body) + t.spacing.s).round());
        let icon = t.sizes.icon;
        let mut moved: Option<TreeMove> = None;
        let mut run: Option<String> = None;
        let mut focus_to: Option<String> = None;
        let tree = ui.make_persistent_id(("contributed", id));
        ui.ctx().accesskit_node_builder(tree, |b| {
            b.set_role(Role::Tree);
            b.set_label(title);
        });
        // A table's columns share the width; the headings stay in place.
        let column_w = |width: f32| (width - t.spacing.s) / columns.len().max(1) as f32;
        if !columns.is_empty() {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), row_h),
                egui::Sense::hover(),
            );
            let w = column_w(rect.width());
            for (i, heading) in columns.iter().enumerate() {
                let l = self.labels.lay(ui.ctx(), heading, c.muted, w - t.spacing.m);
                let y = rect.center().y - Labels::size(ui.ctx(), &l).y / 2.0;
                let x = rect.left() + t.spacing.s + w * i as f32;
                self.labels.paint(ui.painter(), egui::pos2(x, y), &l);
            }
        }
        // Room below the rows for Load More.
        let reserve = if more {
            row_h + t.spacing.s
        } else {
            0.0 // not a size: no room needed
        };
        egui::ScrollArea::vertical()
            .id_salt(("contributed-rows", id))
            .auto_shrink(false)
            .max_height((ui.available_height() - reserve).max(row_h))
            .show_rows(ui, row_h, shown.len(), |ui, range| {
                for i in range {
                    let r = &shown[i];
                    let name = if columns.is_empty() {
                        accessible_name(r.row)
                    } else {
                        accessible_table_name(r.row, &columns)
                    };
                    let row_id = tree.with(&r.key);
                    let is_current = current.as_deref() == Some(r.key.as_str());
                    let out = components::tree_row(
                        ui,
                        row_id,
                        row_h,
                        &name,
                        r.level,
                        r.expandable.then(|| expanded.contains(&r.key)),
                        is_current && focused.is_some(),
                        is_current,
                    );
                    let mid = out.rect.center().y;
                    let mut x =
                        out.rect.left() + t.spacing.s + (r.level - 1) as f32 * t.sizes.indent;
                    if r.expandable {
                        let at = egui::Rect::from_min_size(
                            egui::pos2(x, mid - icon / 2.0),
                            egui::vec2(icon, icon),
                        );
                        let open = expanded.contains(&r.key);
                        icons::paint(
                            ui.painter(),
                            at,
                            if open { Icon::Down } else { Icon::Chevron },
                            c.muted,
                        );
                        if ui
                            .interact(at, row_id.with("fold"), egui::Sense::CLICK)
                            .clicked()
                        {
                            moved = Some(if open {
                                TreeMove::Collapse(r.key.clone())
                            } else {
                                TreeMove::Expand(r.key.clone())
                            });
                        }
                    }
                    if nested {
                        x += icon + t.spacing.s;
                    }
                    let start = x;
                    let texts = std::iter::once((r.row.label.clone(), c.text)).chain(
                        r.row
                            .cells
                            .iter()
                            .map(cell_text)
                            .filter(|s| !columns.is_empty() || !s.is_empty())
                            .map(|s| (s, if columns.is_empty() { c.muted } else { c.text })),
                    );
                    for (at, (text, color)) in texts.enumerate() {
                        let mut room = out.rect.right() - x - t.spacing.s;
                        if !columns.is_empty() {
                            let w = column_w(out.rect.width());
                            x = start + w * at as f32;
                            room = w - t.spacing.m;
                        }
                        if room < t.spacing.m {
                            break;
                        }
                        let l = self.labels.lay(ui.ctx(), &text, color, room);
                        let s = Labels::size(ui.ctx(), &l);
                        self.labels
                            .paint(ui.painter(), egui::pos2(x, mid - s.y / 2.0), &l);
                        x += s.x + t.spacing.m;
                    }
                    if !r.row.actions.is_empty() {
                        let actions = r.row.actions.clone();
                        components::context_menu(ui, &out.response, |ui| {
                            for a in &actions {
                                if ui.button(&a.title).clicked() {
                                    run = Some(a.command.clone());
                                    ui.close();
                                }
                            }
                        });
                    }
                    if out.response.clicked() {
                        focus_to = Some(r.key.clone());
                        if out.response.double_clicked()
                            && let Some(a) = r.row.actions.first()
                        {
                            run = Some(a.command.clone());
                        }
                    }
                    if let Some(k) = out.key {
                        let k = match k {
                            TreeKey::Up => Key::Up,
                            TreeKey::Down => Key::Down,
                            TreeKey::Left => Key::Left,
                            TreeKey::Right => Key::Right,
                            TreeKey::Enter => Key::Enter,
                        };
                        moved = declarative::tree_key(&shown, Some(&r.key), k, &expanded);
                    }
                }
            });
        if more && ui.button("Load More").clicked() {
            self.contributed.more(&mut self.ide, id);
        }
        // Apply what the person did.
        let Some(panel) = self.contributed.get_mut(id) else {
            return;
        };
        if let Some(key) = focus_to {
            panel.focused = Some(key);
        }
        match moved {
            Some(TreeMove::Focus(key)) => {
                ui.memory_mut(|m| m.request_focus(tree.with(&key)));
                panel.focused = Some(key);
                ui.ctx().request_repaint();
            }
            Some(TreeMove::Expand(key)) => {
                panel.expanded.insert(key);
            }
            Some(TreeMove::Collapse(key)) => {
                panel.expanded.remove(&key);
            }
            Some(TreeMove::Activate(key)) => {
                run = shown
                    .iter()
                    .find(|r| r.key == key)
                    .and_then(|r| r.row.actions.first())
                    .map(|a| a.command.clone());
            }
            None => {}
        }
        if let Some(command) = run {
            let ctx = ui.ctx().clone();
            self.run_command(&command, &ctx);
        }
    }
}

/// A line of contributor text, laid out by the editor view's labels.
fn user_text(ui: &mut egui::Ui, labels: &mut Labels, text: &str, color: egui::Color32) {
    let room = ui.available_width();
    let l = labels.lay(ui.ctx(), text, color, room);
    let size = Labels::size(ui.ctx(), &l);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    labels.paint(ui.painter(), rect.min, &l);
}

impl SoriteApp {
    /// Show the view or tab contributed command `id` opens; false when it
    /// opens none.
    pub(super) fn open_contributed(&mut self, id: &str) -> bool {
        use ide_core::extension_surfaces::{Opens, opens};
        match opens(self.ide.commands(), id) {
            Some(Opens::View(view)) if self.available_views().contains(view.as_str()) => {
                self.show_view(&view);
            }
            Some(Opens::View(view)) => {
                let title = self.ide.presentation().view(&view).map(|v| v.title.clone());
                self.notify(super::Notice::Warning(match title {
                    Some(title) => format!("Open a folder to use {title}."),
                    None => format!("`{view}` is not available."),
                }));
            }
            Some(Opens::Tab(tab)) => {
                if let Err(why) = self.open_contributed_tab(&tab, "") {
                    self.notify(super::Notice::Warning(why));
                }
            }
            None => return false,
        }
        true
    }

    /// Run a command an extension contributed to a surface through the
    /// one command path: the core judges it for the surface's `scene` and
    /// runs it as its contributor; a frontend command comes back here.
    pub(super) fn run_contributed(
        &mut self,
        id: &str,
        active: Option<ide_core::documents::DocumentId>,
        scene: &ide_workbench::model::commands::Scene,
        ctx: &egui::Context,
    ) {
        use ide_workbench::model::commands::{Ran, run};
        match run(&mut self.ide, id, active, scene) {
            Ran::Done => {}
            Ran::Frontend(id) => self.run_command(&id, ctx),
            Ran::Refused(why) => self.notify(super::Notice::Warning(why)),
        }
        ctx.request_repaint();
    }
}
