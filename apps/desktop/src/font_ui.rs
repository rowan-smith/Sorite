//! An inspected font (Font Inspector, P4E-038) in the right part of its
//! tab: a text in several sizes, axes and features to try, the characters
//! that it has, and another font below it when the two are compared. The
//! core reads the file, `ide_editor_view::specimen_thread` draws away from
//! the frame, and words are `ide_workbench::model::fonts`.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Key, Pos2, Rect, Role, Sense, TextureHandle, TextureOptions, Vec2,
    WidgetInfo,
};
use ide_core::Notice;
use ide_core::artifacts::{ArtifactEntry, ArtifactId, FontView};
use ide_core::font_files::SELECTION;
use ide_editor_view::specimen::{Drawn, Setting};
use ide_editor_view::specimen_thread::{Job, Painter};
use ide_workbench::model::fonts::{self as model, Filter, Listed, Look, Part};
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;
use crate::style;

/// Size of a character in the table, and of the chosen one, in points.
const CHARACTER: f32 = 24.0; // not a size of the layout: text on show
const CHOSEN: f32 = 64.0; // the same

/// What is drawn, by artifact and editor group.
#[derive(Default)]
pub(super) struct Fonts {
    stages: HashMap<(ArtifactId, usize), Stage>,
    /// In which pass each was shown last.
    looked: HashMap<(ArtifactId, usize), u64>,
    /// The characters listed, and for what.
    listed: HashMap<(ArtifactId, usize), (ListKey, Arc<Listed>)>,
    /// How far the table was scrolled.
    scrolled: HashMap<(ArtifactId, usize), f32>,
}

/// Which font, which filter, and which other font.
type ListKey = (u32, Filter, Option<(ArtifactId, u32)>);

/// One font in sight.
struct Stage {
    index: u32,
    painter: Painter,
    /// What is being drawn, and what was drawn whole before it.
    pending: Vec<Job>,
    asked: Vec<Job>,
    drawn: Vec<(Job, Shown)>,
}

/// A drawing on the graphics card.
#[derive(Clone)]
struct Shown {
    texture: TextureHandle,
    /// In pixels.
    size: [u32; 2],
    cut: bool,
}

#[cfg(test)]
impl Fonts {
    pub fn len(&self) -> usize {
        self.stages.len()
    }

    /// Everything that is in sight is drawn: also a font beside another
    /// one whose file is still being read.
    pub fn settled(&self) -> bool {
        let done = |s: &Stage| !s.painter.busy() && s.pending.is_empty() && !s.asked.is_empty();
        let read = self.looked.keys().all(|k| self.stages.contains_key(k));
        read && !self.stages.is_empty() && self.stages.values().all(done)
    }
}

impl Stage {
    /// Ask for `jobs`, and return those that are there. What is wanted no
    /// more is freed, but the last drawing of a place stays until the next
    /// one is there, so that a moved slider does not blink.
    fn show(&mut self, ctx: &egui::Context, jobs: &[Job]) -> Vec<Option<Shown>> {
        for (job, drawn) in self.painter.take() {
            if jobs.contains(&job) || self.pending.contains(&job) {
                let image = texture(ctx, &drawn);
                self.drawn.push((job, image));
            }
        }
        let there = |all: &[(Job, Shown)], job: &Job| all.iter().any(|(j, _)| j == job);
        let complete = self.pending.iter().all(|j| there(&self.drawn, j));
        if complete && !self.pending.is_empty() {
            self.asked = std::mem::take(&mut self.pending);
        }
        let missing: Vec<Job> = (jobs.iter())
            .filter(|j| !there(&self.drawn, j))
            .cloned()
            .collect();
        // A text is finished before the next setting of it is drawn, so
        // that it follows a slider. Rows that were scrolled past are not.
        let text = matches!(self.pending.first(), Some(Job::Text { .. }))
            && matches!(jobs.first(), Some(Job::Text { .. }));
        if !missing.is_empty() && self.pending != jobs && !text {
            self.pending = jobs.to_vec();
            self.painter.want(missing);
        }
        let found = (jobs.iter().enumerate())
            .map(|(i, job)| {
                let exact = self.drawn.iter().find(|(j, _)| j == job);
                let before = || {
                    let old = self.asked.get(i).filter(|j| same_place(j, job))?;
                    self.drawn.iter().find(|(j, _)| j == old)
                };
                exact.or_else(before).map(|(_, s)| s.clone())
            })
            .collect();
        self.drawn.retain(|(j, _)| {
            jobs.contains(j) || self.asked.contains(j) || self.pending.contains(j)
        });
        found
    }
}

/// Whether `old` may stand where `new` will be: another setting of a text.
/// A row of other characters may not.
fn same_place(old: &Job, new: &Job) -> bool {
    match (old, new) {
        (Job::Text { .. }, Job::Text { .. }) => true,
        (Job::Cells { characters: a, .. }, Job::Cells { characters: b, .. }) => a == b,
        _ => false,
    }
}

fn texture(ctx: &egui::Context, drawn: &Drawn) -> Shown {
    let size = [drawn.width as usize, drawn.height as usize];
    let image = if drawn.rgba.is_empty() || drawn.rgba.len() != size[0] * size[1] * 4 {
        ColorImage::filled([1, 1], Color32::TRANSPARENT)
    } else {
        ColorImage::from_rgba_premultiplied(size, &drawn.rgba)
    };
    Shown {
        texture: ctx.load_texture("font-sample", image, TextureOptions::NEAREST),
        size: [drawn.width, drawn.height],
        cut: drawn.cut,
    }
}

impl SoriteApp {
    /// Show Selection in Font: in the font looked at last. Returns whether
    /// `id` was the command.
    pub(super) fn run_font_command(&mut self, id: &str) -> bool {
        if id != SELECTION {
            return false;
        }
        let text = (self.active()).and_then(|d| self.ide.selected_text(d));
        let Some(text) = text.filter(|t| !t.is_empty()) else {
            self.notify(Notice::Info("Select some text first.".into()));
            return true;
        };
        let fonts = self.ide.artifacts().iter().filter(|e| is_font(e));
        // The newest one that is open.
        let Some(font) = fonts.map(|e| e.id).max() else {
            self.notify(Notice::Info(
                "Open a font from the Project window first, to see the text in it.".into(),
            ));
            return true;
        };
        let look = &mut self.artifact_tabs.pages.page(font).font;
        look.sample = text.chars().take(model::MAX_SAMPLE).collect();
        look.part = Part::Text;
        self.shell.open(TabKey::Artifact(font));
        true
    }

    /// Once per frame: a font that is not in sight any more is freed, here
    /// and in the core, and its thread ends.
    pub(super) fn release_fonts(&mut self, ctx: &egui::Context) {
        let fonts = &mut self.artifact_tabs.fonts;
        let now = ctx.cumulative_pass_nr();
        fonts.looked.retain(|_, pass| *pass + 1 >= now);
        let looked = &fonts.looked;
        fonts.stages.retain(|key, _| looked.contains_key(key));
        fonts.listed.retain(|key, _| looked.contains_key(key));
        fonts.scrolled.retain(|key, _| looked.contains_key(key));
        let kept = |e: &ArtifactEntry| {
            let all = e.inspection().map_or(&[][..], |i| &i.fonts);
            all.iter().any(|f| e.font(f.index).is_some())
        };
        let left: Vec<ArtifactId> = (self.ide.artifacts().iter())
            .filter(|e| kept(e) && !looked.keys().any(|(id, _)| *id == e.id))
            .map(|e| e.id)
            .collect();
        for id in left {
            self.ide.release_artifact_picture(id);
        }
    }

    /// The drawings `jobs` of the font of `id`, or why there are none.
    fn font_drawings(
        &mut self,
        ctx: &egui::Context,
        id: ArtifactId,
        pane: usize,
        jobs: &[Job],
    ) -> Result<Vec<Option<Shown>>, String> {
        let none = || Ok(vec![None; jobs.len()]);
        let look = &self.artifact_tabs.pages.page(id).font;
        let Some(font) = self.ide.artifact(id).and_then(|e| model::shown(e, look)) else {
            return none();
        };
        if let Some(why) = &font.undrawn {
            return Err(why.clone());
        }
        let index = font.index;
        let fonts = &mut self.artifact_tabs.fonts;
        let key = (id, pane);
        fonts.looked.insert(key, ctx.cumulative_pass_nr());
        fonts.stages.retain(|k, s| *k != key || s.index == index);
        if !fonts.stages.contains_key(&key) {
            let file = match self.ide.artifact(id).and_then(|e| e.font(index)) {
                Some(FontView::Ready(file)) => Arc::clone(file),
                Some(FontView::Failed(why)) => return Err(why.clone()),
                Some(FontView::Loading) => return none(),
                None => {
                    // Refused only while much is waiting: asked again then.
                    if self.ide.open_artifact_font(id, index).is_err() {
                        ctx.request_repaint();
                    }
                    return none();
                }
            };
            let again = ctx.clone();
            let painter = Painter::new(Arc::new(file), move || again.request_repaint());
            let stage = Stage {
                index,
                painter,
                pending: Vec::new(),
                asked: Vec::new(),
                drawn: Vec::new(),
            };
            self.artifact_tabs.fonts.stages.insert(key, stage);
        }
        let stage = self.artifact_tabs.fonts.stages.get_mut(&key);
        let stage = stage.expect("was just made");
        if let Some(why) = stage.painter.broken() {
            return Err(why);
        }
        let found = stage.show(ctx, jobs);
        if stage.painter.busy() {
            // To notice one that never ends.
            ctx.request_repaint_after(ide_editor_view::specimen_thread::LONGEST);
        }
        Ok(found)
    }

    /// How text of `points` is set in the font of `id`, as its own tab says.
    fn font_setting(&mut self, ui: &egui::Ui, id: ArtifactId, points: f32) -> Setting {
        let [r, g, b, _] = style::colors(ui.ctx()).text.to_array();
        let look = &self.artifact_tabs.pages.page(id).font;
        let font = self.ide.artifact(id).and_then(|e| model::shown(e, look));
        let (axes, features) = font.map(|f| model::settings(f, look)).unwrap_or_default();
        Setting {
            px: points * ui.ctx().pixels_per_point(),
            axes,
            features,
            ink: [r, g, b],
            width: None,
        }
    }

    /// The right part of a font's tab.
    pub(super) fn font_view(&mut self, ui: &mut egui::Ui, id: ArtifactId, pane: usize) {
        let ctx = ui.ctx().clone();
        let t = style::tokens(&ctx);
        let c = style::colors(&ctx);
        let mut look = self.artifact_tabs.pages.page(id).font.clone();
        // The other one may have been closed meanwhile.
        look.against = (look.against).filter(|o| self.ide.artifact(*o).is_some_and(is_font));
        let Some(entry) = self.ide.artifact(id) else {
            return;
        };
        let Some(font) = model::shown(entry, &look).cloned() else {
            return;
        };
        let other = look.against.and_then(|o| {
            let look = &self.artifact_tabs.pages.get(o)?.font;
            Some((o, model::shown(self.ide.artifact(o)?, look)?.clone()))
        });
        if other.is_none() && matches!(look.filter, Filter::OnlyHere | Filter::OnlyThere) {
            look.filter = Filter::All;
        }

        ui.horizontal_wrapped(|ui| {
            let fonts = entry.inspection().map_or(&[][..], |i| &i.fonts);
            if fonts.len() > 1 {
                let list = egui::ComboBox::from_id_salt(("font-which", pane))
                    .selected_text(model::title(&font))
                    .show_ui(ui, |ui| {
                        for one in fonts {
                            let text = model::title(one);
                            if ui.selectable_label(one.index == font.index, text).clicked()
                                && one.index != font.index
                            {
                                look.index = one.index;
                                look.axes.clear();
                                look.features.clear();
                            }
                        }
                    });
                list.response.widget_info(|| {
                    let name = format!("Font {}", model::title(&font));
                    WidgetInfo::labeled(Role::ComboBox, true, name)
                });
            }
            ui.selectable_value(&mut look.part, Part::Text, "Sample Text");
            ui.selectable_value(&mut look.part, Part::Characters, "Characters");
            ui.separator();
            let changed = !look.axes.is_empty() || !look.features.is_empty();
            ui.add_enabled_ui(changed, |ui| {
                if ui
                    .button("Reset")
                    .on_hover_text("Axes and features as the font has them")
                    .clicked()
                {
                    look.axes.clear();
                    look.features.clear();
                }
            });
            if ui
                .button("Copy Details")
                .on_hover_text("Names, sizes, axes, features and how much of each script")
                .clicked()
                && let Some(text) = ide_workbench::model::images::details(entry)
            {
                ui.ctx().copy_text(text);
            }
        });
        egui::ScrollArea::vertical()
            .id_salt(("font-settings", pane))
            .max_height(t.sizes.list_short)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                axes(ui, &font, &mut look, pane);
                features(ui, &font, &mut look);
            });
        ui.separator();
        self.artifact_tabs.pages.page(id).font = look.clone();

        match look.part {
            Part::Text => {
                let edit = egui::TextEdit::multiline(&mut look.sample)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .char_limit(model::MAX_SAMPLE)
                    .hint_text("Write a text to see it in this font");
                let written = ui.add(edit);
                written.widget_info(|| {
                    WidgetInfo::labeled(Role::MultilineTextInput, true, "Sample text")
                });
                if look.sample.is_empty() {
                    self.artifact_tabs.pages.page(id).font = look;
                    return;
                }
                let lacks = model::missing(&font, &look.sample);
                let color = if lacks.is_empty() { c.muted } else { c.warning };
                ui.label(egui::RichText::new(model::missing_text(&lacks)).color(color));
                let mut both = vec![(id, model::title(&font))];
                if let Some((o, other)) = &other {
                    ui.label(
                        egui::RichText::new(model::difference_text(&font, other)).color(c.muted),
                    );
                    let lacks = model::missing(other, &look.sample);
                    if !lacks.is_empty() {
                        let text =
                            format!("{}: {}", model::title(other), model::missing_text(&lacks));
                        ui.label(egui::RichText::new(text).color(c.warning));
                    }
                    both.push((*o, model::title(other)));
                }
                self.font_sizes(ui, &look.sample, &both, pane);
            }
            Part::Characters => self.font_characters(ui, id, pane, &mut look, &font, &other),
        }
        self.artifact_tabs.pages.page(id).font = look;
    }

    /// The text in every size, each font below the other.
    fn font_sizes(
        &mut self,
        ui: &mut egui::Ui,
        sample: &str,
        fonts: &[(ArtifactId, String)],
        pane: usize,
    ) {
        let ctx = ui.ctx().clone();
        let t = style::tokens(&ctx);
        let c = style::colors(&ctx);
        let scale = ctx.pixels_per_point();
        let text: Arc<str> = sample.into();
        let wide = (ui.available_width() - t.sizes.scrollbar).max(1.0);
        let mut drawn = Vec::new();
        for (id, _) in fonts {
            let jobs: Vec<Job> = model::SIZES
                .iter()
                .map(|points| {
                    let mut setting = self.font_setting(ui, *id, *points);
                    // Room for what reaches out of its place.
                    setting.width = Some(((wide - points / 2.0) * scale).floor());
                    Job::Text {
                        text: Arc::clone(&text),
                        setting,
                    }
                })
                .collect();
            drawn.push(self.font_drawings(&ctx, *id, pane, &jobs));
        }
        for ((_, name), drawn) in fonts.iter().zip(&drawn) {
            if let Err(why) = drawn {
                let why = format!("{name} cannot be drawn: {why}");
                ui.label(egui::RichText::new(why).color(c.error));
            }
        }
        if drawn.iter().all(Result::is_err) {
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(("font-sizes", pane))
            .auto_shrink(false)
            .show(ui, |ui| {
                for (i, points) in model::SIZES.iter().enumerate() {
                    for ((_, name), drawn) in fonts.iter().zip(&drawn) {
                        let Ok(drawn) = drawn else { continue };
                        let what = match fonts.len() {
                            1 => format!("{points} pt"),
                            _ => format!("{points} pt  ·  {name}"),
                        };
                        ui.label(egui::RichText::new(what).color(c.muted));
                        let Some(shown) = &drawn[i] else {
                            ui.spinner();
                            continue;
                        };
                        let size = Vec2::new(shown.size[0] as f32, shown.size[1] as f32) / scale;
                        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                        response.widget_info(|| {
                            let name = format!("The text in {name}, {points} points");
                            WidgetInfo::labeled(Role::Image, true, name)
                        });
                        paint(ui, shown, rect);
                        if shown.cut {
                            ui.label(egui::RichText::new("The text goes on below.").color(c.muted));
                        }
                    }
                }
            });
    }

    /// The characters of the font, or those that only one of two has.
    fn font_characters(
        &mut self,
        ui: &mut egui::Ui,
        id: ArtifactId,
        pane: usize,
        look: &mut Look,
        font: &ide_core::artifacts::FontEntry,
        other: &Option<(ArtifactId, ide_core::artifacts::FontEntry)>,
    ) {
        let ctx = ui.ctx().clone();
        let t = style::tokens(&ctx);
        let c = style::colors(&ctx);
        let scale = ctx.pixels_per_point();
        let mut go = false;
        ui.horizontal_wrapped(|ui| {
            let label = |f: &Filter| match f {
                Filter::All => "All Characters".to_owned(),
                Filter::Script(name) => name.replace('_', " "),
                Filter::OnlyHere => format!("Only in {}", model::title(font)),
                Filter::OnlyThere => {
                    let name = other.as_ref().map(|(_, o)| model::title(o));
                    format!("Only in {}", name.unwrap_or_default())
                }
            };
            let now = label(&look.filter);
            let list = egui::ComboBox::from_id_salt(("font-filter", pane))
                .selected_text(&now)
                .show_ui(ui, |ui| {
                    let mut all = vec![Filter::All];
                    if other.is_some() {
                        all.extend([Filter::OnlyHere, Filter::OnlyThere]);
                    }
                    let scripts = model::scripts(font);
                    all.extend(scripts.into_iter().map(|s| Filter::Script(s.into())));
                    for filter in all {
                        let text = label(&filter);
                        ui.selectable_value(&mut look.filter, filter, text);
                    }
                });
            list.response
                .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &now));
            let label = ui.label("Find");
            let find = egui::TextEdit::singleline(&mut look.find)
                .desired_width(t.sizes.field_narrow)
                .hint_text("é or U+00E9");
            go = ui.add(find).labelled_by(label.id).changed();
        });
        let key = (
            font.index,
            look.filter.clone(),
            other.as_ref().map(|(o, f)| (*o, f.index)),
        );
        let kept = self.artifact_tabs.fonts.listed.get(&(id, pane));
        let listed = match kept {
            Some((of, listed)) if *of == key => Arc::clone(listed),
            _ => {
                let made = Arc::new(model::listed(
                    font,
                    &look.filter,
                    other.as_ref().map(|(_, f)| f),
                ));
                let fonts = &mut self.artifact_tabs.fonts;
                fonts.listed.insert((id, pane), (key, Arc::clone(&made)));
                made
            }
        };
        self.artifact_tabs
            .fonts
            .looked
            .insert((id, pane), ctx.cumulative_pass_nr());
        if listed.is_empty() {
            ui.label(egui::RichText::new("There are none.").color(c.muted));
            return;
        }
        let mut scroll = None;
        if go && let Some(c) = model::sought(&look.find) {
            look.chosen = Some(c);
            scroll = listed.place(c);
        }
        // Characters that only the other font has are drawn with that one.
        let of = match (&look.filter, other) {
            (Filter::OnlyThere, Some((o, _))) => *o,
            _ => id,
        };
        let chosen = look.chosen.unwrap_or_else(|| listed.get(0).unwrap_or(' '));
        let here = listed
            .place(chosen)
            .filter(|i| listed.get(*i) == Some(chosen));

        // The chosen one below the table, large and with its name.
        let cell = (CHARACTER * 1.5).ceil();
        let large = (CHOSEN * 1.5).ceil();
        let mut area = ui.available_rect_before_wrap();
        let below = area.with_min_y(area.max.y - large - t.spacing.s);
        area.max.y = below.min.y - t.spacing.s;
        let columns = (((area.width() - t.sizes.scrollbar) / cell) as usize).clamp(1, 64);
        let cells = |characters: Arc<[char]>, side: f32, setting: Setting| Job::Cells {
            characters,
            cell: [(side * scale) as u32; 2],
            setting,
        };
        let setting = self.font_setting(ui, of, CHARACTER);
        let big = self.font_setting(ui, of, CHOSEN);

        let mut upper = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .id_salt(("font-table", pane)),
        );
        let grid = upper.interact(
            area.with_max_x(area.max.x - t.sizes.scrollbar),
            upper.scope_id().with("grid"),
            Sense::click(),
        );
        grid.widget_info(|| {
            let name = format!("Characters, {} chosen", model::character(chosen));
            WidgetInfo::labeled(Role::Grid, true, name)
        });
        if grid.has_focus() {
            ctx.memory_mut(|m| {
                m.set_focus_lock_filter(
                    grid.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
            let last = listed.len() - 1;
            let at = here.unwrap_or(0);
            let screen = ((area.height() / cell) as usize).max(1) * columns;
            let to = ctx.input(|i| {
                [
                    (Key::ArrowLeft, at.saturating_sub(1)),
                    (Key::ArrowRight, at + 1),
                    (Key::ArrowUp, at.checked_sub(columns).unwrap_or(at)),
                    (Key::ArrowDown, at + columns),
                    (Key::PageUp, at.saturating_sub(screen)),
                    (Key::PageDown, at + screen),
                    (Key::Home, 0),
                    (Key::End, last),
                ]
                .into_iter()
                .find_map(|(key, to)| i.key_pressed(key).then_some(to.min(last)))
            });
            if let Some(to) = to {
                look.chosen = listed.get(to);
                scroll = Some(to);
            }
        }
        let mut list = egui::ScrollArea::vertical()
            .id_salt(("font-characters", pane))
            .auto_shrink(false);
        if let Some(place) = scroll {
            // Into the middle, unless it can be seen.
            let top = (place / columns) as f32 * cell;
            let scrolled = &self.artifact_tabs.fonts.scrolled;
            let now = scrolled.get(&(id, pane)).copied().unwrap_or(0.0);
            if top < now || top + cell > now + area.height() {
                list = list.vertical_scroll_offset((top - (area.height() - cell) / 2.0).max(0.0));
            }
        }
        upper.spacing_mut().item_spacing = Vec2::ZERO;
        let rows = listed.len().div_ceil(columns);
        let pointer = grid.interact_pointer_pos().filter(|_| grid.clicked());
        let shown = list.show_rows(&mut upper, cell, rows, |ui, range| {
            let mut jobs: Vec<Job> = range
                .clone()
                .map(|row| {
                    let first = row * columns;
                    let row = (first..first + columns).map_while(|i| listed.get(i));
                    cells(row.collect(), cell, setting.clone())
                })
                .collect();
            jobs.insert(0, cells([look.chosen.unwrap_or(chosen)].into(), large, big));
            let drawn = self.font_drawings(&ctx, of, pane, &jobs);
            let mut picked = None;
            for (i, row) in range.enumerate() {
                let size = Vec2::new(columns as f32 * cell, cell);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                for column in 0..columns {
                    let Some(one) = listed.get(row * columns + column) else {
                        break;
                    };
                    let corner = rect.min + Vec2::new(column as f32 * cell, 0.0);
                    let place = Rect::from_min_size(corner, Vec2::splat(cell));
                    if Some(one) == look.chosen || (look.chosen.is_none() && one == chosen) {
                        ui.painter().rect_filled(place, t.shape.radius, c.selection);
                    }
                    if pointer.is_some_and(|p| place.contains(p)) {
                        picked = Some(one);
                    }
                }
                if let Ok(drawn) = &drawn
                    && let Some(shown) = &drawn[i + 1]
                {
                    let size = Vec2::new(shown.size[0] as f32, shown.size[1] as f32);
                    paint(ui, shown, Rect::from_min_size(rect.min, size / scale));
                }
            }
            (drawn.map(|d| d.into_iter().next().flatten()), picked)
        });
        let offset = shown.state.clamped_offset().y;
        (self.artifact_tabs.fonts.scrolled).insert((id, pane), offset);
        let (problem, picked) = shown.inner;
        if let Some(one) = picked {
            look.chosen = Some(one);
            ctx.request_repaint();
        }
        if grid.clicked() {
            grid.request_focus();
        }
        if grid.has_focus() {
            let stroke = egui::Stroke::new(t.shape.focus_ring, c.focus);
            ui.painter()
                .rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
        }

        let mut lower = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(below)
                .id_salt(("font-chosen", pane))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let (rect, _) = lower.allocate_exact_size(Vec2::splat(large), Sense::hover());
        match problem {
            Ok(Some(shown)) => paint(&lower, &shown, rect),
            Ok(None) => {}
            Err(why) => {
                let text = format!("The characters cannot be drawn: {why}");
                lower.label(egui::RichText::new(text).color(c.error));
            }
        }
        lower.vertical(|ui| {
            let chosen = look.chosen.unwrap_or(chosen);
            ui.add_space(t.spacing.s);
            ui.label(model::character(chosen));
            let many = model::count_text(&listed, here);
            ui.label(egui::RichText::new(many).color(c.muted));
            if !font.has(chosen) {
                let text = format!("{} does not have it.", model::title(font));
                ui.label(egui::RichText::new(text).color(c.warning));
            }
        });
        ui.advance_cursor_after_rect(area.union(below));
    }
}

/// Whether `entry` is a font, read.
fn is_font(entry: &ArtifactEntry) -> bool {
    entry.inspection().is_some_and(|i| !i.fonts.is_empty())
}

/// Draw on whole pixels of the screen, so that text stays sharp.
fn paint(ui: &egui::Ui, shown: &Shown, rect: Rect) {
    let scale = ui.ctx().pixels_per_point();
    let corner = (rect.min.to_vec2() * scale).round() / scale;
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    ui.painter().image(
        shown.texture.id(),
        Rect::from_min_size(corner.to_pos2(), rect.size()),
        whole,
        Color32::WHITE,
    );
}

/// The axes of a variable font, and the styles that it names.
fn axes(ui: &mut egui::Ui, font: &ide_core::artifacts::FontEntry, look: &mut Look, pane: usize) {
    if font.axes.is_empty() {
        return;
    }
    let own = || font.axes.iter().map(|a| a.default).collect::<Vec<f32>>();
    let mut values = if look.axes.len() == font.axes.len() {
        look.axes.clone()
    } else {
        own()
    };
    let before = values.clone();
    ui.horizontal_wrapped(|ui| {
        if !font.instances.is_empty() {
            let now = (font.instances.iter().find(|i| i.values == values))
                .map_or("Own Values", |i| &i.name);
            let list = egui::ComboBox::from_id_salt(("font-style", pane))
                .selected_text(now)
                .show_ui(ui, |ui| {
                    for style in &font.instances {
                        ui.selectable_value(&mut values, style.values.clone(), &style.name);
                    }
                });
            list.response.widget_info(|| {
                WidgetInfo::labeled(Role::ComboBox, true, format!("Named style: {now}"))
            });
        }
        for (axis, value) in font.axes.iter().zip(&mut values) {
            if axis.hidden {
                continue;
            }
            ui.add(
                egui::Slider::new(value, axis.min..=axis.max)
                    .max_decimals(2)
                    .text(&axis.name),
            )
            .on_hover_text(format!(
                "{}, {} to {}, {} as it is",
                axis.tag, axis.min, axis.max, axis.default
            ));
        }
    });
    if values != before {
        look.axes = if values == own() { Vec::new() } else { values };
    }
}

/// The features that can be tried.
fn features(ui: &mut egui::Ui, font: &ide_core::artifacts::FontEntry, look: &mut Look) {
    if model::offered(font).next().is_none() {
        return;
    }
    let all = model::offered(font).count();
    let title = match look.features.len() {
        0 => format!("Features ({all})"),
        changed => format!("Features ({all}, {changed} changed)"),
    };
    let header = egui::CollapsingHeader::new(title).id_salt("font-features");
    header.show_unindented(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for feature in model::offered(font) {
                let usual = model::usual(&feature.tag);
                let mut on = look.features.get(&feature.tag).copied().unwrap_or(usual);
                let name = match &feature.name {
                    Some(name) => format!("{name} ({})", feature.tag),
                    None => feature.tag.clone(),
                };
                if ui.checkbox(&mut on, name).changed() {
                    if on == usual {
                        look.features.remove(&feature.tag);
                    } else {
                        look.features.insert(feature.tag.clone(), on);
                    }
                }
            }
        });
    });
}
