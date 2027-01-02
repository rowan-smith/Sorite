//! The Memory Layout window (P4E-056): draws
//! `ide_workbench::model::memory_layout`. A program is read when the person
//! asks for it, and nothing of it is run.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::memory_layout::tools::Detail;
use ide_core::memory_layout::{AGAIN, AT_CARET, Pick, SHOW, VIEW};
use ide_workbench::model::icons::Icon;
use ide_workbench::model::memory_layout::{
    self as model, Line, Map, MemoryLayoutModel, Order, Run,
};

use super::data_tools_ui::line;
use super::{Dialog, Notice, SoriteApp};
use crate::components::{self, TreeKey};
use crate::{icons, style};

/// How much of the window the type that is looked at takes.
const DETAILS: f32 = 0.62; // not a size: a share
/// How strong the colour of every other field is.
const STRONG: f32 = 0.45; // not a size: a share
const FAINT: f32 = 0.25; // not a size: a share

enum Act {
    Choose,
    Compare,
    Again,
    Cancel,
    Forget,
    Close,
    Pick(Pick),
    Source(PathBuf, u32),
}

fn status(ui: &mut egui::Ui, colour: egui::Color32, text: &str) {
    let r = ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_memory_layout_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => self.choose_layouts(false),
            AGAIN => {
                self.show_view(VIEW);
                self.read_layouts_again();
            }
            AT_CARET => self.show_layout_at_caret(),
            _ => return false,
        }
        true
    }

    /// Ask for a program: one to show, or one to compare it with.
    fn choose_layouts(&mut self, compare: bool) {
        let input = match compare {
            true => String::new(),
            false => (self.ide.layouts())
                .map(|b| b.path.display().to_string())
                .unwrap_or_default(),
        };
        self.dialog = Some(Dialog::ShowLayouts { input, compare });
    }

    /// Read a program and list its types.
    pub(super) fn show_layouts(&mut self, path: &Path) {
        match self.ide.show_layouts(path) {
            Ok(()) => self.show_view(VIEW),
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    fn read_layouts_again(&mut self) {
        if let Err(why) = self.ide.show_layouts_again() {
            self.notify(Notice::Info(why));
        }
    }

    fn show_layout_at_caret(&mut self) {
        let name = self
            .active()
            .and_then(|d| self.ide.document(d))
            .and_then(|doc| {
                let at = doc.selection.head;
                let line = doc.text.char_to_line(at);
                let column = at - doc.text.line_to_char(line);
                let text = doc
                    .text
                    .line(line)?
                    .chars()
                    .take(10_000)
                    .collect::<String>();
                model::name_at(&text, column)
            });
        let Some(name) = name else {
            self.notify(Notice::Info("Put the caret on the name of a type.".into()));
            return;
        };
        self.memory_layout.ask = Some(name);
        // Without a program, the question waits for one.
        if self.ide.layouts().is_none() && self.ide.layouts_reading().is_none() {
            self.choose_layouts(false);
        }
    }

    /// Each frame: show the type that was asked for, once the program is
    /// read, and let go of everything when the extension is off.
    pub(super) fn follow_memory_layout(&mut self) {
        if !self.ide.memory_layout_on() {
            if !self.memory_layout.is_empty() {
                self.memory_layout.clear();
            }
            return;
        }
        if self.ide.layouts_reading().is_some() {
            return;
        }
        // Given up, or the program could not be read.
        let asking = matches!(self.dialog, Some(Dialog::ShowLayouts { .. }));
        if self.ide.layouts().is_none() {
            if !asking {
                self.memory_layout.ask = None;
            }
            return;
        }
        let Some(name) = self.memory_layout.ask.take_if(|_| !asking) else {
            return;
        };
        match self.ide.layouts_named(&name).as_slice() {
            [] => {
                let program = self
                    .ide
                    .layouts()
                    .map(|p| p.path.clone())
                    .unwrap_or_default();
                let program = program.file_name().unwrap_or_default().to_string_lossy();
                self.notify(Notice::Info(format!(
                    "{program} records no type with the name {name}. Types that a program does \
                     not use are left out by compilers."
                )));
            }
            [only] => {
                self.show_view(VIEW);
                self.ide.forget_layout_comparison();
                self.memory_layout.filter = name;
                self.pick_layout(Pick {
                    new: Some(*only),
                    old: None,
                });
            }
            [..] => {
                self.show_view(VIEW);
                self.ide.forget_layout_comparison();
                self.memory_layout.filter = name;
            }
        }
    }

    fn pick_layout(&mut self, pick: Pick) {
        match self.ide.pick_layout(pick) {
            Ok(()) => self.memory_layout.forget_lines(),
            Err(why) => self.notify(Notice::Warning(why)),
        }
    }

    pub(super) fn show_layouts_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut input: String,
        compare: bool,
    ) -> Option<Dialog> {
        let (mut open, mut keep) = (None, true);
        let (title, ask, go) = match compare {
            true => (
                "Compare Layouts With Another Program",
                "An older build, or one for another system, in an open folder:",
                "Compare",
            ),
            false => (
                "Show Memory Layouts",
                "A program or library with debug information, in an open folder:",
                "Show",
            ),
        };
        modal.show(ctx, |ui| {
            ui.heading(title);
            let label = ui.label(ask);
            let field = egui::TextEdit::singleline(&mut input);
            let response = ui
                .add(field.desired_width(style::sizes(ui.ctx()).field_wide))
                .labelled_by(label.id);
            response.request_focus();
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button(go).clicked() || enter {
                    open = Some(super::expand_home(input.trim()));
                }
                if ui.button("Browse…").clicked()
                    && let Some(file) = rfd::FileDialog::new().pick_file()
                {
                    open = Some(file);
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        match open {
            Some(path) if compare => {
                if let Err(why) = self.ide.compare_layouts(&path) {
                    self.notify(Notice::Warning(why));
                }
                None
            }
            Some(path) => {
                self.show_layouts(&path);
                None
            }
            None => keep.then_some(Dialog::ShowLayouts { input, compare }),
        }
    }

    pub(super) fn memory_layout_view(&mut self, ui: &mut egui::Ui) {
        match self.memory_layout_contents(ui) {
            None => {}
            Some(Act::Choose) => self.choose_layouts(false),
            Some(Act::Compare) => self.choose_layouts(true),
            Some(Act::Again) => self.read_layouts_again(),
            Some(Act::Cancel) => self.ide.cancel_layouts(),
            Some(Act::Forget) => self.ide.forget_layout_comparison(),
            Some(Act::Close) => {
                self.ide.close_layouts();
                self.memory_layout.clear();
            }
            Some(Act::Pick(pick)) => self.pick_layout(pick),
            Some(Act::Source(path, line)) => self.open_at(&path, Some(line as usize)),
        }
    }

    fn memory_layout_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let outdated = self.ide.layouts_outdated(Instant::now());
        let Self {
            ide,
            memory_layout: model,
            ..
        } = self;
        let ide = &*ide;
        let mut act = None;
        let reading = ide.layouts_reading().is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose Program…").clicked() {
                act = Some(Act::Choose);
            }
            if reading {
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Cancel);
                }
            } else if ide.layouts().is_some() {
                if ui.button("Compare With…").clicked() {
                    act = Some(Act::Compare);
                }
                if icons::button(ui, Icon::Close, "Close the Program").clicked() {
                    act = Some(Act::Close);
                }
            }
        });
        if let Some(path) = ide.layouts_reading() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            status(ui, c.muted, &format!("Reading {name}…"));
        }
        if let Some(why) = ide.layout_failure() {
            status(ui, c.error, why);
        }
        let Some(read) = ide.layouts() else {
            if !reading {
                status(
                    ui,
                    c.muted,
                    "Choose a program to see how its types lie in memory, as its compiler \
                     recorded it. It needs debug information. It is read, and never run.",
                );
            }
            return act;
        };
        let name = read.path.file_name().unwrap_or_default().to_string_lossy();
        ui.strong(&*name)
            .on_hover_text(read.path.display().to_string());
        status(ui, c.text, &model::summary(read));
        for text in model::method(read) {
            status(ui, c.muted, &text);
        }
        if outdated && !reading {
            status(ui, c.warning, "The program was built again since.");
            if ui.button("Read Again and Compare").clicked() {
                act = Some(Act::Again);
            }
        }
        let compared = ide.layout_comparison();
        if let Some(compared) = compared {
            ui.horizontal_wrapped(|ui| {
                status(ui, c.text, &model::compared_text(compared));
                if ui.button("End Comparison").clicked() {
                    act = Some(Act::Forget);
                }
            });
        }
        ui.horizontal(|ui| {
            let order = egui::ComboBox::from_id_salt("memory-layout-order")
                .selected_text(model.order.label())
                .show_ui(ui, |ui| {
                    for order in Order::ALL {
                        ui.selectable_value(&mut model.order, order, order.label());
                    }
                });
            (order.response).widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Order"));
            let label = "Filter by name";
            let field = ui.add(
                egui::TextEdit::singleline(&mut model.filter)
                    .hint_text(label)
                    .desired_width(f32::INFINITY),
            );
            field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, label));
        });
        model.view(read, compared);
        let shown = ide.picked_layout();
        if let Some(shown) = shown {
            let high = ui.available_height() * DETAILS;
            let named = (shown.pick.new.and_then(|n| read.layouts.types.get(n)))
                .or_else(|| compared?.with.layouts.types.get(shown.pick.old?));
            egui::Panel::bottom("memory-layout-details")
                .resizable(false)
                .frame(egui::Frame::NONE)
                .exact_size(high)
                .show(ui, |ui| {
                    ui.add_space(style::spacing(ui.ctx()).s);
                    egui::ScrollArea::vertical()
                        .id_salt("memory-layout-details-scroll")
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            if let Some(named) = named {
                                let r = ui.add(
                                    egui::Label::new(egui::RichText::new(&named.name).strong())
                                        .wrap(),
                                );
                                r.on_hover_text(named.language);
                            }
                            if let Some(note) = model::note(shown, compared, ide.picking_layout()) {
                                status(ui, c.muted, &note);
                            }
                            if let Some(new) = &shown.new {
                                act = details(ui, model, new, true).or(act.take());
                            }
                            if let Some(old) = &shown.old {
                                let title = match compared.is_some_and(|c| c.before) {
                                    true => "Before",
                                    false => "In the Other Program",
                                };
                                ui.add_space(style::spacing(ui.ctx()).s);
                                ui.strong(title);
                                act = details(ui, model, old, false).or(act.take());
                            }
                            if ide.picking_layout() {
                                status(ui, c.muted, "Reading its fields…");
                            }
                        });
                });
        }
        act = rows(ui, model, shown.map(|s| s.pick)).or(act);
        // A new build is noticed while the window is shown.
        ui.ctx()
            .request_repaint_after(ide_core::memory_layout::LOOK);
        act
    }
}

/// A type: what it is, its bytes, and its fields.
fn details(
    ui: &mut egui::Ui,
    model: &mut MemoryLayoutModel,
    detail: &Detail,
    now: bool,
) -> Option<Act> {
    let c = style::colors(ui.ctx());
    let mut act = None;
    status(ui, c.text, &model::detail_text(detail));
    if let Some((path, line)) = &detail.source {
        let name = Path::new(path).file_name().unwrap_or_default();
        let text = format!("{}:{line}", name.to_string_lossy());
        if ui.link(text).on_hover_text(path).clicked() {
            act = Some(Act::Source(path.into(), *line));
        }
    }
    draw(ui, &model.map(detail));
    lines(ui, model, detail, now);
    if detail.cut {
        status(ui, c.muted, "There is more in it than is listed.");
    }
    act
}

/// The bytes, each in a cell. The list of fields says the same in words.
fn draw(ui: &mut egui::Ui, map: &Map) {
    if map.lines.is_empty() {
        return;
    }
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let font = egui::TextStyle::Small.resolve(ui.style());
    let row_h = components::row_height(ui);
    let titled = map.lines.iter().any(|l| !l.title.is_empty());
    let high: f32 = map.lines.len() as f32 * row_h
        + if titled {
            map.lines.iter().filter(|l| !l.title.is_empty()).count() as f32 * row_h
        } else {
            0.0
        };
    let size = egui::vec2(ui.available_width(), high);
    let (area, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &map.said));
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    // The number of the first byte of a line, before it.
    let digits = ui
        .painter()
        .layout_no_wrap("0000".into(), font.clone(), c.muted);
    let left = area.left() + digits.size().x + t.spacing.s;
    let cell = (area.right() - left) / map.wide as f32;
    let mut top = area.top();
    let mut over: Option<&Run> = None;
    let pointer = response.hover_pos();
    for l in &map.lines {
        if !l.title.is_empty() {
            let rect = egui::Rect::from_min_max(
                egui::pos2(area.left(), top),
                egui::pos2(area.right(), top + row_h),
            );
            line(ui, rect, &font, &[(&l.title, c.muted)]);
            top += row_h;
        }
        let number = egui::pos2(left - t.spacing.s, top + row_h / 2.0);
        let at = (l.at / 8).to_string();
        painter.text(
            number,
            egui::Align2::RIGHT_CENTER,
            at,
            font.clone(),
            c.muted,
        );
        for run in &l.runs {
            let x = |bits: u64| left + (bits - l.at) as f32 / 8.0 * cell;
            let rect = egui::Rect::from_min_max(
                egui::pos2(x(run.at), top),
                egui::pos2(x(run.at + run.len), top + row_h),
            )
            .shrink(t.shape.border);
            if pointer.is_some_and(|p| rect.contains(p)) {
                over = Some(run);
            }
            match run.field {
                Some(n) => {
                    let share = if n % 2 == 0 { STRONG } else { FAINT };
                    painter.rect_filled(rect, 0.0, c.panel);
                    painter.rect_filled(rect, 0.0, c.accent.gamma_multiply(share));
                    let inner = rect.shrink2(egui::vec2(t.spacing.xs, 0.0));
                    let text = if run.from_above {
                        ""
                    } else {
                        run.name.as_str()
                    };
                    if inner.width() > t.sizes.icon {
                        line(ui, inner, &font, &[(text, c.text)]);
                    }
                }
                None => {
                    // An outline with a line through it: not by colour alone.
                    painter.rect_filled(rect, 0.0, c.panel);
                    let stroke = egui::Stroke::new(t.shape.border, c.warning);
                    painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
                    painter.line_segment([rect.left_bottom(), rect.right_top()], stroke);
                }
            }
        }
        top += row_h;
    }
    if let Some(run) = over {
        let name = if run.field.is_some() {
            run.name.as_str()
        } else {
            "Unused"
        };
        response.on_hover_text(name);
    }
    if map.cut {
        status(
            ui,
            c.muted,
            "The map shows the beginning; the list has the rest.",
        );
    }
}

fn lines(ui: &mut egui::Ui, model: &mut MemoryLayoutModel, detail: &Detail, now: bool) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let all = model.lines(detail);
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut change: Option<Line> = None;
    for (i, l) in all.iter().enumerate() {
        let here = l.variant.is_some() && l.variant == Some(model.variant);
        let r = components::tree_row(
            ui,
            ui.scope_id().with(("memory-field", now, &l.key)),
            row_h,
            &l.said(),
            l.level,
            l.expanded,
            here,
            i == 0,
        );
        let mut rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
        let icon = t.sizes.icon;
        *rect.left_mut() += t.sizes.indent * (l.level - 1) as f32;
        if let Some(expanded) = l.expanded {
            let at = egui::Rect::from_center_size(
                egui::pos2(rect.left() + icon / 2.0, rect.center().y),
                egui::vec2(icon, icon),
            );
            let sign = if expanded { Icon::Down } else { Icon::Chevron };
            icons::paint(ui.painter(), at, sign, c.muted);
        }
        *rect.left_mut() += icon + t.spacing.s;
        let ink = if l.unused { c.warning } else { c.text };
        let place = format!("  {}", l.at);
        let size = match l.size.is_empty() {
            true => String::new(),
            false => format!(", {}", l.size),
        };
        let kind = match l.type_name.is_empty() {
            true => String::new(),
            false => format!("  {}", l.type_name),
        };
        let parts = [
            (l.name.as_str(), ink),
            (place.as_str(), c.muted),
            (size.as_str(), c.muted),
            (kind.as_str(), c.muted),
        ];
        line(ui, rect, &font, &parts);
        let open = matches!(
            (r.key, l.expanded),
            (Some(TreeKey::Enter), _)
                | (Some(TreeKey::Left), Some(true))
                | (Some(TreeKey::Right), Some(false))
        );
        if r.response.on_hover_text(l.said()).clicked() || open {
            change = Some(l.clone());
        }
    }
    if let Some(l) = change {
        model.toggle(&l);
        ui.ctx().request_repaint();
    }
}

fn rows(ui: &mut egui::Ui, model: &mut MemoryLayoutModel, chosen: Option<Pick>) -> Option<Act> {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    if model.rows().is_empty() {
        status(ui, c.muted, "Nothing fits.");
        return None;
    }
    let row_h = components::row_height(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let chosen = model.rows().iter().position(|r| Some(r.pick) == chosen);
    let all = model.rows();
    let more = usize::from(model.left > 0);
    let mut act = None;
    egui::ScrollArea::vertical()
        .id_salt("memory-layout-rows")
        .auto_shrink(false)
        .show_rows(ui, row_h, all.len() + more, |ui, range| {
            for i in range {
                let Some(row) = all.get(i) else {
                    let text = format!("{} more types. Filter to see them.", model.left);
                    status(ui, c.muted, &text);
                    continue;
                };
                let r = components::tree_row(
                    ui,
                    ui.scope_id().with(("memory-type", i)),
                    row_h,
                    &row.said(),
                    1,
                    None,
                    Some(i) == chosen,
                    Some(i) == chosen || (chosen.is_none() && i == 0),
                );
                let rect = r.rect.shrink2(egui::vec2(t.spacing.s, 0.0));
                let size = format!("{}  ", row.size);
                let ink = match row.grew {
                    Some(true) => c.warning,
                    Some(false) => c.success,
                    None => c.muted,
                };
                let more = format!("  {}", row.more);
                // The size first: a long name must not push it out.
                let parts = [(size.as_str(), ink), (&row.name, c.text), (&more, c.muted)];
                line(ui, rect, &font, &parts);
                let response = r.response.on_hover_text(row.said());
                components::context_menu(ui, &response, |ui| {
                    if ui.button("Copy Name").clicked() {
                        ui.ctx().copy_text(row.name.clone());
                        ui.close();
                    }
                });
                let to = match r.key {
                    Some(TreeKey::Down) => Some(i + 1),
                    Some(TreeKey::Up) => i.checked_sub(1),
                    Some(TreeKey::Enter) => Some(i),
                    _ => response.clicked().then_some(i),
                };
                if let Some(to) = to.and_then(|n| all.get(n)) {
                    act = Some(Act::Pick(to.pick));
                }
            }
        });
    act
}
