//! The egui host: a window, tabs, one or two editor panes.
//!
//! egui is the first experimental host only. Everything the editor needs
//! from it is in this file: events in, one textured mesh out, an IME
//! rectangle and accessibility nodes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Event, Key, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2};
use editor_view::{Action, Colors, Inlay, Motion, Scene, Shared, Style, View};
use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::metrics::{ProcessTreeMemory, process_tree_memory};
use ide_core::{Ide, IdeOptions};

use crate::doc::{self, CoreSource, DecoCache};

#[derive(Debug, Clone)]
pub struct Args {
    pub files: Vec<PathBuf>,
    /// Configuration directory; the platform default when absent.
    pub config: Option<PathBuf>,
    pub wrap: bool,
    pub split: bool,
    pub blink: bool,
    pub blink_forever: bool,
    pub demo: bool,
    pub perf_startup: bool,
    pub perf_idle_memory: Option<u64>,
    pub perf_typing: Option<usize>,
    pub perf_tabs: Option<usize>,
    pub perf_scroll: Option<usize>,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            config: None,
            wrap: false,
            split: false,
            blink: true,
            blink_forever: false,
            demo: false,
            perf_startup: false,
            perf_idle_memory: None,
            perf_typing: None,
            perf_tabs: None,
            perf_scroll: None,
        }
    }
}

/// Lines on either side of the caret that assistive technology is given,
/// besides the visible ones.
const A11Y_MARGIN: usize = 200;

struct Pane {
    doc: Option<DocumentId>,
    /// One view per document shown in this pane: scroll position and
    /// selections survive a tab switch. A view holds no text.
    views: HashMap<DocumentId, View>,
    scene: Scene,
    last_press: Option<(Instant, Pos2, u8)>,
    /// What assistive technology was last given, to resolve its requests.
    a11y: Option<editor_view::A11yTree>,
}

impl Pane {
    fn new() -> Self {
        Self { doc: None, views: HashMap::new(), scene: Scene::default(), last_press: None, a11y: None }
    }
}

#[derive(Default)]
struct Perf {
    frames: u64,
    frame_started: Option<Instant>,
    first_ui_done: Option<Duration>,
    reported: bool,
    /// Per sample: time in this host's frame function, eframe's CPU time
    /// of the previous frame, time in the editor (input, core, scene).
    samples: Vec<(f64, Option<f32>, f64)>,
    editor_ms: f64,
    remaining: Option<usize>,
}

pub struct App {
    ide: Ide,
    shared: Shared,
    panes: Vec<Pane>,
    focused: usize,
    tabs: Vec<DocumentId>,
    decos: HashMap<DocumentId, RefCell<DecoCache>>,
    atlas: Option<(TextureHandle, u64)>,
    args: Args,
    wrap: bool,
    ppp: f32,
    last_input: Instant,
    process_start: Instant,
    perf: Perf,
    notice: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args, process_start: Instant) -> Self {
        let ctx = cc.egui_ctx.clone();
        let mut options = IdeOptions::new(args.config.clone().map_or_else(ConfigPaths::discover, ConfigPaths::at));
        options.waker = Box::new(move || ctx.request_repaint());
        let mut ide = Ide::new(options);
        let mut tabs = Vec::new();
        let mut notice = None;
        for file in &args.files {
            match ide.open_file(file) {
                Ok(id) => tabs.push(id),
                Err(err) => notice = Some(format!("{}: {err}", file.display())),
            }
        }
        let ppp = cc.egui_ctx.pixels_per_point();
        let shared = Shared::new(Style::new((14.0 * ppp).round()), Colors::default());
        let mut panes = vec![Pane::new()];
        if args.split {
            panes.push(Pane::new());
        }
        for p in &mut panes {
            p.doc = tabs.first().copied();
        }
        let remaining = args.perf_typing.or(args.perf_tabs).or(args.perf_scroll);
        let mut app = Self {
            ide,
            shared,
            panes,
            focused: 0,
            decos: tabs.iter().map(|id| (*id, RefCell::default())).collect(),
            tabs,
            atlas: None,
            wrap: args.wrap,
            args,
            ppp,
            last_input: Instant::now(),
            process_start,
            perf: Perf { remaining, ..Default::default() },
            notice,
        };
        if app.args.demo {
            app.demo();
        }
        app
    }

    /// Stand-ins for a language server and a completion provider, to show
    /// that the view takes them: hints after `let` names, one fold, and an
    /// inline completion at the caret.
    fn demo(&mut self) {
        let Some(id) = self.tabs.first().copied() else {
            return;
        };
        let Some(d) = self.ide.document(id) else {
            return;
        };
        let mut cache = self.decos[&id].borrow_mut();
        let mut fold = None;
        for line in 0..d.text.len_lines().min(400) {
            let text: String = d.text.line(line).map(|l| l.chars().collect()).unwrap_or_default();
            if let Some(at) = text.find("let ") {
                let name = text[at + 4..].find(|c: char| !c.is_alphanumeric() && c != '_').map_or(text.trim_end().len(), |n| at + 4 + n);
                cache.inlays.entry(line).or_default().push(Inlay {
                    at: name,
                    text: ": i32".into(),
                    color: self.shared.colors.hint,
                    caret_before: false,
                    underline: false,
                });
            }
            if fold.is_none() && text.trim_end().ends_with('{') && line > 0 {
                let end = (line + 1..d.text.len_lines()).find(|l| {
                    d.text.line(*l).is_some_and(|s| s.chars().next() == Some('}'))
                });
                fold = end.map(|e| line + 1..e);
            }
        }
        drop(cache);
        let pane = &mut self.panes[0];
        let view = pane.views.entry(id).or_default();
        if let Some(f) = fold {
            view.set_folds(vec![f]);
        }
        view.set_ghost(Some("// inline completion".into()));
    }

    pub fn ide(&self) -> &Ide {
        &self.ide
    }

    /// The view a pane shows.
    pub fn view(&self, pane: usize) -> Option<&View> {
        let p = self.panes.get(pane)?;
        p.views.get(&p.doc?)
    }

    pub fn view_mut(&mut self, pane: usize) -> Option<&mut View> {
        let p = self.panes.get_mut(pane)?;
        p.views.get_mut(&p.doc?)
    }

    pub fn document(&self, pane: usize) -> Option<DocumentId> {
        self.panes.get(pane)?.doc
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
    }

    fn poll_core(&mut self) {
        let events = self.ide.poll(Instant::now());
        if !events.is_empty() {
            // New highlights or diagnostics: colours are fetched again for
            // the lines on screen.
            for cache in self.decos.values() {
                cache.borrow_mut().invalidate();
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for id in self.tabs.clone() {
                let name = self.ide.document(id).and_then(|d| d.path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
                let dirty = self.ide.document(id).is_some_and(|d| d.text.is_dirty());
                let label = if dirty { format!("{name} •") } else { name };
                let focused = self.focused.min(self.panes.len() - 1);
                let pane = &mut self.panes[focused];
                if ui.selectable_label(pane.doc == Some(id), label).clicked() {
                    pane.doc = Some(id);
                }
            }
            ui.separator();
            ui.checkbox(&mut self.wrap, "Wrap");
            let mut split = self.panes.len() > 1;
            if ui.checkbox(&mut split, "Split").changed() {
                if split {
                    let mut p = Pane::new();
                    p.doc = self.panes[0].doc;
                    self.panes.push(p);
                } else {
                    self.panes.truncate(1);
                    self.focused = 0;
                }
            }
            if let Some(n) = &self.notice {
                ui.separator();
                ui.label(n);
            }
        });
    }

    fn upload_atlas(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let atlas = &mut self.shared.atlas;
        let size = [atlas.width as usize, atlas.height as usize];
        match &mut self.atlas {
            Some((tex, generation)) if *generation == atlas.generation => {
                if let Some((y0, y1)) = atlas.dirty.take() {
                    let rows = &atlas.pixels[(y0 * atlas.width * 4) as usize..(y1 * atlas.width * 4) as usize];
                    let image = egui::ColorImage::from_rgba_premultiplied([size[0], (y1 - y0) as usize], rows);
                    tex.set_partial([0, y0 as usize], image, TextureOptions::NEAREST);
                }
            }
            _ => {
                let image = egui::ColorImage::from_rgba_premultiplied(size, &atlas.pixels);
                let tex = ctx.load_texture("editor-glyphs", image, TextureOptions::NEAREST);
                atlas.dirty = None;
                self.atlas = Some((tex, atlas.generation));
            }
        }
        self.atlas.as_ref().expect("uploaded").0.id()
    }

    fn editor(&mut self, ui: &mut egui::Ui, index: usize) {
        let rect = ui.available_rect_before_wrap();
        // The editor is a `Ui` of its own that senses input, so that its
        // id is at once the focused widget, the text input node of the
        // accessibility tree and the parent of the text run nodes.
        let mut ed = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("editor", index)).sense(Sense::click_and_drag()));
        ed.expand_to_include_rect(rect);
        let id = ed.unique_id();
        let response = ed.response();
        let Some(doc_id) = self.panes[index].doc else {
            ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(0x1e, 0x1f, 0x22));
            return;
        };
        let ctx = ui.ctx().clone();
        let ppp = self.ppp;
        let started = Instant::now();
        // The view works in physical pixels, on the pixel grid.
        let origin = Pos2::new((rect.min.x * ppp).round(), (rect.min.y * ppp).round());
        let size = Vec2::new((rect.width() * ppp).floor(), (rect.height() * ppp).floor());
        let to_view = |p: Pos2| (p.x * ppp - origin.x, p.y * ppp - origin.y);

        if response.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
            response.request_focus();
            self.focused = index;
        }
        if self.perf.frames < 2 && index == self.focused {
            response.request_focus();
        }
        // Keyboard focus counts only while the window itself has focus:
        // an unfocused window draws no caret and schedules no blink.
        let focused = response.has_focus() && ui.input(|i| i.focused);
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
            });
        }

        let mut actions: Vec<Action> = Vec::new();
        let mut copy = None;
        if focused {
            ui.input(|i| {
                for event in &i.events {
                    match event {
                        Event::Text(t) => actions.push(Action::Text(t.clone())),
                        Event::Paste(t) => actions.push(Action::Paste(t.clone())),
                        Event::Copy => copy = Some(false),
                        Event::Cut => copy = Some(true),
                        Event::Ime(egui::ImeEvent::Preedit { text, .. }) => actions.push(Action::Preedit(text.clone())),
                        Event::Ime(egui::ImeEvent::Commit(t)) => actions.push(Action::Commit(t.clone())),
                        Event::Ime(_) => actions.push(Action::Preedit(String::new())),
                        Event::Key { key, pressed: true, modifiers: m, .. } => {
                            let word = m.command || m.alt && cfg!(target_os = "macos");
                            let action = match key {
                                Key::ArrowUp if m.command && m.alt => Some(Action::AddCaret(false)),
                                Key::ArrowDown if m.command && m.alt => Some(Action::AddCaret(true)),
                                Key::ArrowLeft => Some(Action::Move(if word { Motion::WordLeft } else { Motion::Left }, m.shift)),
                                Key::ArrowRight => Some(Action::Move(if word { Motion::WordRight } else { Motion::Right }, m.shift)),
                                Key::ArrowUp => Some(Action::Move(Motion::Up, m.shift)),
                                Key::ArrowDown => Some(Action::Move(Motion::Down, m.shift)),
                                Key::Home => Some(Action::Move(if m.command { Motion::DocStart } else { Motion::LineStart }, m.shift)),
                                Key::End => Some(Action::Move(if m.command { Motion::DocEnd } else { Motion::LineEnd }, m.shift)),
                                Key::PageUp => Some(Action::Move(Motion::PageUp, m.shift)),
                                Key::PageDown => Some(Action::Move(Motion::PageDown, m.shift)),
                                Key::Enter => Some(Action::Newline),
                                Key::Backspace if m.command => Some(Action::DeleteWordBack),
                                Key::Backspace => Some(Action::Backspace),
                                Key::Delete => Some(Action::Delete),
                                Key::Tab => Some(Action::Tab),
                                Key::Escape => Some(Action::Collapse),
                                Key::A if m.command => Some(Action::SelectAll),
                                Key::Z if m.command && m.shift => Some(Action::Redo),
                                Key::Z if m.command => Some(Action::Undo),
                                Key::Y if m.command => Some(Action::Redo),
                                _ => None,
                            };
                            actions.extend(action);
                        }
                        _ => {}
                    }
                }
            });
        }
        let (pressed, pointer, mods, scroll) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.interact_pos(), i.modifiers, i.smooth_scroll_delta));
        if let Some(p) = pointer {
            let (x, y) = to_view(p);
            if pressed && response.contains_pointer() {
                let pane = &mut self.panes[index];
                let clicks = match pane.last_press {
                    Some((t, at, n)) if t.elapsed() < Duration::from_millis(400) && at.distance(p) < 4.0 => n % 3 + 1,
                    _ => 1,
                };
                pane.last_press = Some((Instant::now(), p, clicks));
                actions.push(Action::Press { x, y, extend: mods.shift, add: mods.alt, clicks });
            } else if response.dragged() {
                actions.push(Action::Drag { x, y });
            }
        }
        if response.contains_pointer() && scroll != Vec2::ZERO {
            actions.push(Action::Scroll { dx: -scroll.x * ppp, dy: -scroll.y * ppp });
        }
        // Benchmarks drive the same path as real input.
        if index == 0 && self.perf.frames >= 3 && self.perf.remaining.is_some_and(|r| r > 0) {
            let r = self.perf.remaining.unwrap_or(0);
            if self.args.perf_typing.is_some() {
                actions.push(Action::Text(if r % 6 == 0 { " " } else { "x" }.into()));
            } else if self.args.perf_scroll.is_some() {
                actions.push(Action::Scroll { dx: 0.0, dy: self.shared.style.row_h * 3.0 });
            }
        }

        let wrap = self.wrap;
        // The view is taken out of its pane for the frame, so the views of
        // the other panes can follow an edit of a shared document.
        let mut view = self.panes[index].views.remove(&doc_id).unwrap_or_else(|| {
            let mut v = View::new();
            doc::pull_selections(&self.ide, doc_id, &mut v);
            v
        });
        view.set_size(size.x, size.y);
        view.set_wrap(wrap);
        let cache = self.decos.entry(doc_id).or_default();
        // An assistive client moves the caret or the selection, possibly to
        // a line that is not on screen. The accessible window follows.
        let requests: Vec<egui::accesskit::TextSelection> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::SetTextSelection,
                        target_node,
                        data: Some(egui::accesskit::ActionData::SetTextSelection(sel)),
                        ..
                    }) if *target_node == id.accesskit_id() => Some(*sel),
                    _ => None,
                })
                .collect()
        });
        if let (Some(sel), Some(tree)) = (requests.last(), &self.panes[index].a11y) {
            let resolve = |p: &egui::accesskit::TextPosition| {
                tree.lines.iter().find(|l| id.with(("line", l.line)).accesskit_id() == p.node).map(|l| View::a11y_position(l, p.character_index))
            };
            if let (Some(anchor), Some(head)) = (resolve(&sel.anchor), resolve(&sel.focus)) {
                view.set_selections(vec![editor_view::Sel::new(anchor, head)]);
                let src = CoreSource { ide: &self.ide, id: doc_id, cache };
                view.reveal(&mut self.shared, &src);
                self.last_input = Instant::now();
            }
        }
        if !actions.is_empty() {
            self.last_input = Instant::now();
        }
        let mut intents = Vec::new();
        for action in actions {
            let src = CoreSource { ide: &self.ide, id: doc_id, cache };
            let scrolled = matches!(action, Action::Scroll { .. } | Action::Press { .. } | Action::Drag { .. });
            match view.act(&mut self.shared, &src, action) {
                Some(intent) => intents.push(intent),
                None if scrolled => continue,
                None => {}
            }
            for intent in intents.drain(..) {
                let mut others: Vec<&mut View> = self.panes.iter_mut().filter_map(|p| p.views.get_mut(&doc_id)).collect();
                doc::apply_shared(&mut self.ide, doc_id, &mut view, intent, &mut others);
            }
            let src = CoreSource { ide: &self.ide, id: doc_id, cache };
            view.reveal(&mut self.shared, &src);
        }
        if let Some(cut) = copy {
            let text = self.ide.document(doc_id).map(|d| {
                let s = view.selections()[0];
                d.text.slice_to_string(doc::pos_to_char(&d.text, s.start())..doc::pos_to_char(&d.text, s.end()))
            });
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                ctx.copy_text(text);
                if cut {
                    let src = CoreSource { ide: &self.ide, id: doc_id, cache };
                    if let Some(intent) = view.act(&mut self.shared, &src, Action::Backspace) {
                        let mut others: Vec<&mut View> = self.panes.iter_mut().filter_map(|p| p.views.get_mut(&doc_id)).collect();
                        doc::apply_shared(&mut self.ide, doc_id, &mut view, intent, &mut others);
                    }
                }
            }
        }
        let src = CoreSource { ide: &self.ide, id: doc_id, cache };
        let pane = &mut self.panes[index];
        view.paint(&mut self.shared, &src, &mut pane.scene);
        let caret = view.caret_rect(&mut self.shared, &src);
        let tree = ctx
            .accesskit_node_builder(id, |_| ())
            .map(|()| view.a11y_window(&mut self.shared, &src, A11Y_MARGIN));
        pane.a11y = tree.clone();
        pane.views.insert(doc_id, view);
        self.perf.editor_ms += started.elapsed().as_secs_f64() * 1000.0;

        let texture = self.upload_atlas(&ctx);
        let atlas = &self.shared.atlas;
        let (aw, ah) = (atlas.width as f32, atlas.height as f32);
        let (wu, wv) = atlas.white();
        let white = Pos2::new(wu / aw, wv / ah);
        let scene = &self.panes[index].scene;
        let mut mesh = egui::Mesh::with_texture(texture);
        let at = |x: f32, y: f32| Pos2::new((origin.x + x) / ppp, (origin.y + y) / ppp);
        let rgba = |c: [u8; 4]| Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3]);
        let solid = |mesh: &mut egui::Mesh, r: &editor_view::Rect| {
            let rect = Rect::from_min_max(at(r.x, r.y), at(r.x + r.w, r.y + r.h));
            mesh.add_rect_with_uv(rect, Rect::from_min_max(white, white), rgba(r.color));
        };
        mesh.reserve_triangles((scene.below.len() + scene.glyphs.len() + scene.above.len() + 2) * 2);
        for r in &scene.below {
            solid(&mut mesh, r);
        }
        for g in &scene.glyphs {
            let rect = Rect::from_min_max(at(g.x, g.y), at(g.x + g.w, g.y + g.h));
            let uv = Rect::from_min_max(Pos2::new(g.u / aw, g.v / ah), Pos2::new((g.u + g.w) / aw, (g.v + g.h) / ah));
            mesh.add_rect_with_uv(rect, uv, rgba(g.color));
        }
        for r in &scene.above {
            solid(&mut mesh, r);
        }
        if focused {
            // Bounded blinking: one timer, only while the window has focus,
            // and the caret goes solid after ten seconds without input (as
            // the WebView editor does). egui repaints the whole window for
            // each blink; it cannot repaint the caret alone.
            let since = self.last_input.elapsed();
            let blinking = self.args.blink && (self.args.blink_forever || since < Duration::from_secs(10));
            let on = !blinking || (since.as_millis() / 530).is_multiple_of(2);
            if on {
                for r in &scene.carets {
                    solid(&mut mesh, r);
                }
            }
            if blinking {
                let next = 530 - (since.as_millis() % 530) as u64;
                ctx.request_repaint_after(Duration::from_millis(next.max(1)));
            }
            if let Some((x, y, w, h)) = caret {
                let cursor_rect = Rect::from_min_size(at(x, y), Vec2::new(w / ppp, h / ppp));
                ctx.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: Default::default(), rect, cursor_rect, should_interrupt_composition: false }));
            }
        }
        ui.painter_at(rect).add(egui::Shape::mesh(mesh));

        if let Some(tree) = tree {
            let run_id = |line: usize| id.with(("line", line));
            let position = |end: Option<(usize, usize)>| {
                end.map(|(i, ch)| egui::accesskit::TextPosition { node: run_id(tree.lines[i].line).accesskit_id(), character_index: ch })
            };
            let selection = match (position(tree.anchor), position(tree.focus)) {
                (Some(anchor), Some(focus)) => Some(egui::accesskit::TextSelection { anchor, focus }),
                (None, Some(focus)) => Some(egui::accesskit::TextSelection { anchor: focus, focus }),
                _ => None,
            };
            let name = self.ide.document(doc_id).map(|d| d.path.display().to_string()).unwrap_or_default();
            ctx.accesskit_node_builder(id, |node| {
                node.set_role(egui::accesskit::Role::MultilineTextInput);
                node.set_label(name);
                if let Some(s) = selection {
                    node.set_text_selection(s);
                }
            });
            for line in &tree.lines {
                let line_rect = Rect::from_min_size(at(0.0, line.y), Vec2::new(rect.width(), line.height / ppp));
                ed.interact(line_rect, run_id(line.line), Sense::hover());
                ctx.accesskit_node_builder(run_id(line.line), |node| {
                    use egui::accesskit as ak;
                    node.set_role(ak::Role::TextRun);
                    node.set_text_direction(if line.rtl { ak::TextDirection::RightToLeft } else { ak::TextDirection::LeftToRight });
                    // Every line ends in a line break character, as
                    // AccessKit expects of a multi-line text input.
                    let mut lengths = line.char_lengths.clone();
                    let mut positions: Vec<f32> = line.char_positions.iter().map(|x| x / ppp).collect();
                    let mut widths: Vec<f32> = line.char_widths.iter().map(|w| w / ppp).collect();
                    lengths.push(1);
                    positions.push(positions.last().copied().unwrap_or(0.0) + widths.last().copied().unwrap_or(0.0));
                    widths.push(0.0);
                    node.set_value(format!("{}\n", line.text));
                    node.set_character_lengths(lengths);
                    if line.visible {
                        node.set_character_positions(positions);
                        node.set_character_widths(widths);
                    }
                    node.set_word_starts(line.word_starts.clone());
                    let min = at(tree.x, line.y);
                    node.set_bounds(ak::Rect {
                        x0: f64::from(min.x),
                        y0: f64::from(min.y),
                        x1: f64::from(rect.max.x),
                        y1: f64::from(min.y + line.height / ppp),
                    });
                });
            }
        }
    }

    fn sample(v: &mut [f64]) -> String {
        v.sort_by(f64::total_cmp);
        if v.is_empty() {
            return "null".to_owned();
        }
        let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
        format!(
            "{{\"median_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3},\"samples\":{}}}",
            q(0.5),
            q(0.95),
            q(0.99),
            v[v.len() - 1],
            v.len()
        )
    }

    fn own_memory(&self) -> String {
        format!(
            "\"atlas_bytes\":{},\"atlas_glyphs\":{},\"layout_cache_pieces\":{},\"layout_cache_text_bytes\":{},\"layouts_built\":{}",
            self.shared.atlas.bytes(),
            self.shared.atlas.glyphs(),
            self.shared.cached(),
            self.shared.cached_text_bytes(),
            self.shared.built
        )
    }

    fn close(&mut self, ctx: &egui::Context) {
        self.perf.reported = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn perf_hooks(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.perf.frames += 1;
        if self.perf.reported {
            return;
        }
        if let Some(remaining) = self.perf.remaining {
            let metric = if self.args.perf_typing.is_some() {
                "typing"
            } else if self.args.perf_tabs.is_some() {
                "tabs"
            } else {
                "scroll"
            };
            if self.tabs.is_empty() {
                println!("{{\"metric\":\"{metric}\",\"error\":\"open a file\"}}");
                self.close(ctx);
                return;
            }
            if self.perf.frames > 3 {
                let ui_ms = self.perf.frame_started.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                self.perf.samples.push((ui_ms, frame.info().cpu_usage, self.perf.editor_ms));
                self.perf.remaining = Some(remaining.saturating_sub(1));
                if self.args.perf_tabs.is_some() {
                    let next = self.tabs[(self.perf.samples.len()) % self.tabs.len()];
                    self.panes[0].doc = Some(next);
                }
            }
            if remaining > 1 || self.perf.frames <= 3 {
                ctx.request_repaint();
                return;
            }
            let mut ui: Vec<f64> = self.perf.samples.iter().map(|s| s.0).collect();
            let mut cpu: Vec<f64> = self.perf.samples.iter().filter_map(|s| s.1).map(|c| f64::from(c) * 1000.0).collect();
            let mut editor: Vec<f64> = self.perf.samples.iter().map(|s| s.2).collect();
            let lines = self.tabs.first().and_then(|d| self.ide.document(*d)).map_or(0, |d| d.text.len_lines());
            let memory = process_tree_memory(std::process::id());
            println!(
                "{{\"metric\":\"{metric}\",\"document_lines\":{lines},\"documents\":{},\"editor\":{},\"ui_pass\":{},\"frame_cpu\":{},\"pss_kib\":{},{}}}",
                self.tabs.len(),
                Self::sample(&mut editor),
                Self::sample(&mut ui),
                Self::sample(&mut cpu),
                memory.as_ref().and_then(ProcessTreeMemory::total_pss_kib).map_or_else(|| "null".into(), |v| v.to_string()),
                self.own_memory(),
            );
            self.close(ctx);
            return;
        }
        if self.args.perf_startup {
            if self.perf.frames == 1 {
                self.perf.first_ui_done = Some(self.process_start.elapsed());
                ctx.request_repaint();
            } else {
                // The previous frame has been presented.
                let presented = self.process_start.elapsed();
                let memory = process_tree_memory(std::process::id());
                println!(
                    "{{\"metric\":\"startup\",\"first_ui_built_ms\":{:.1},\"first_frame_presented_ms\":{:.1},\"rss_kib\":{},\"pss_kib\":{}}}",
                    self.perf.first_ui_done.unwrap_or_default().as_secs_f64() * 1000.0,
                    presented.as_secs_f64() * 1000.0,
                    memory.as_ref().map_or(0, ProcessTreeMemory::total_rss_kib),
                    memory.as_ref().and_then(ProcessTreeMemory::total_pss_kib).map_or_else(|| "null".into(), |v| v.to_string()),
                );
                self.close(ctx);
            }
        } else if let Some(seconds) = self.args.perf_idle_memory {
            let wait = Duration::from_secs(seconds);
            let elapsed = self.process_start.elapsed();
            if elapsed >= wait {
                if let Some(tree) = process_tree_memory(std::process::id()) {
                    println!(
                        "{{\"metric\":\"idle_memory\",\"after_s\":{seconds},\"frames\":{},\"processes\":{},\"rss_kib\":{},\"pss_kib\":{},\"documents\":{},{}}}",
                        self.perf.frames,
                        tree.processes.len(),
                        tree.total_rss_kib(),
                        tree.total_pss_kib().map_or_else(|| "null".into(), |v| v.to_string()),
                        self.tabs.len(),
                        self.own_memory(),
                    );
                }
                self.close(ctx);
            } else {
                ctx.request_repaint_after(wait - elapsed);
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.perf.frame_started = Some(Instant::now());
        self.perf.editor_ms = 0.0;
        let ppp = ctx.pixels_per_point();
        if ppp != self.ppp {
            self.ppp = ppp;
            self.shared.set_style(Style::new((14.0 * ppp).round()));
        }
        self.poll_core();
        if let Some(at) = self.ide.next_wakeup() {
            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
        egui::Panel::top("tabs").show(ui, |ui| self.top_bar(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let n = self.panes.len();
            let full = ui.available_rect_before_wrap();
            let w = full.width() / n as f32;
            for i in 0..n {
                let rect = Rect::from_min_size(Pos2::new(full.min.x + w * i as f32, full.min.y), Vec2::new(w - if i + 1 < n { 1.0 } else { 0.0 }, full.height()));
                let mut pane_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("pane", i)));
                self.editor(&mut pane_ui, i);
            }
        });
        self.perf_hooks(&ctx, frame);
    }
}
