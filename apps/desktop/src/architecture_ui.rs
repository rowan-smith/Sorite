//! The Architecture tool window and diagram tab (P4-031): draw the
//! toolkit-free model of `ide_workbench::model::architecture` over the
//! core's unit graph and boundary report.
//!
//! The graph is built from memory only while the window or the tab is
//! drawn, and kept until the project model generation, the boundary
//! report or the packages choice changes. Nothing runs while both are
//! hidden.

use std::sync::Arc;

use eframe::egui;
use ide_core::architecture::{ArchGraph, BoundaryReport};
use ide_workbench::model::architecture::{
    self as model, ArchitectureView, Facts, Go, GraphKey, Layout, NODE_H, NODE_W, Step,
};
use ide_workbench::model::shell::TabKey;

use super::SoriteApp;

/// The graph and its layout, kept between frames.
pub(crate) struct Cached {
    key: GraphKey,
    pub(crate) graph: ArchGraph,
    pub(crate) report: Arc<BoundaryReport>,
    pub(crate) facts: Facts,
    /// The layout and the filter it was made for.
    layout: Option<((String, bool, bool), Layout)>,
}

/// The window's and the tab's state.
#[derive(Default)]
pub(crate) struct ArchitectureUi {
    pub(crate) view: ArchitectureView,
    pub(crate) cache: Option<Cached>,
    /// Show the tool window once it is offered (Show Architecture ran
    /// before the project model was ready).
    pub(crate) show_window: bool,
}

/// Space around the diagram.
const PAD: f32 = 16.0;

impl SoriteApp {
    /// Build the graph again when it is stale (bounded; from memory).
    fn architecture_cache(&mut self) {
        let report = self.ide.boundary_report();
        let key = GraphKey {
            generation: self.ide.project_model().generation,
            packages: self.architecture.view.packages,
            report: Arc::as_ptr(&report) as usize,
        };
        if self
            .architecture
            .cache
            .as_ref()
            .is_some_and(|c| c.key == key)
        {
            return;
        }
        let graph = self.ide.architecture_graph(key.packages);
        let facts = Facts::new(&graph, &report);
        if self
            .architecture
            .view
            .selected
            .is_some_and(|s| s >= graph.units.len())
        {
            self.architecture.view.selected = None;
        }
        self.architecture.cache = Some(Cached {
            key,
            graph,
            report,
            facts,
            layout: None,
        });
    }

    /// The controls both views share. Returns a request.
    fn architecture_controls(&mut self, ui: &mut egui::Ui, diagram: bool) -> Option<Go> {
        let mut go = None;
        let Some(cache) = &self.architecture.cache else {
            return None;
        };
        let c = crate::style::colors(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            ui.weak(model::summary(&cache.graph, &cache.report));
            if ui
                .button("Check Boundaries")
                .on_hover_text("Check the rules of .sorite/architecture.toml now")
                .clicked()
            {
                go = Some(Go::Check);
            }
            if !diagram && ui.button("Open Diagram").clicked() {
                go = Some(Go::OpenDiagram);
            }
        });
        for note in model::notes(&cache.graph, &cache.report, &self.architecture.view) {
            ui.colored_label(c.warning, note);
        }
        let view = &mut self.architecture.view;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut view.filter)
                    .hint_text("Filter units or groups")
                    .desired_width(180.0),
            );
            ui.checkbox(&mut view.packages, "Packages")
                .on_hover_text("Show external packages of resolved dependency graphs");
            ui.checkbox(&mut view.problems_only, "Cycles and violations only");
        });
        go
    }

    /// The tool window: the list alternative of the diagram.
    pub(crate) fn architecture_view(&mut self, ui: &mut egui::Ui) {
        self.architecture_cache();
        let go = self.architecture_controls(ui, false);
        let Some(cache) = &self.architecture.cache else {
            return;
        };
        let c = crate::style::colors(ui.ctx());
        let sections = model::list(&cache.graph, &cache.facts, &self.architecture.view);
        let mut go = go;
        let mut toggle = None;
        if sections.is_empty() {
            ui.weak("No units match.");
        }
        egui::ScrollArea::vertical()
            .id_salt("architecture")
            .auto_shrink(false)
            .show(ui, |ui| {
                for section in &sections {
                    let folded = self.architecture.view.collapsed.contains(&section.title);
                    let title =
                        format!("{} ({})", section.title, section.rows.len() + section.more);
                    let button =
                        egui::Button::new(egui::RichText::new(title).strong()).frame(false);
                    if ui
                        .add(button)
                        .on_hover_text(if folded { "Show" } else { "Hide" })
                        .clicked()
                    {
                        toggle = Some(section.title.clone());
                    }
                    if folded {
                        continue;
                    }
                    for row in &section.rows {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(ui.spacing().indent);
                            let mut text = egui::RichText::new(&row.name);
                            if row.violation {
                                text = text.color(c.warning);
                            } else if row.cycle {
                                text = text.color(c.error);
                            }
                            if ui.link(text).on_hover_text("Open the manifest").clicked() {
                                go = Some(Go::OpenUnit(row.unit));
                            }
                            ui.weak(&row.detail);
                            if row.cycle {
                                ui.colored_label(c.error, "in a cycle");
                            }
                        });
                        if row.uses.is_empty() {
                            continue;
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(ui.spacing().indent * 2.0);
                            ui.weak("uses");
                            for edge in &row.uses {
                                let mut text = egui::RichText::new(&edge.name);
                                let hover = if edge.violation {
                                    text = text.color(c.warning);
                                    "Forbidden by a boundary rule: open the reference"
                                } else if edge.cycle {
                                    text = text.color(c.error);
                                    "Part of a reference cycle: open the reference"
                                } else {
                                    "Open the reference"
                                };
                                if ui.link(text).on_hover_text(hover).clicked() {
                                    go = Some(Go::OpenEdge(row.unit, edge.to));
                                }
                            }
                        });
                    }
                    if section.more > 0 {
                        ui.weak(format!("{} more; filter to see them", section.more));
                    }
                }
            });
        if let Some(t) = toggle
            && !self.architecture.view.collapsed.remove(&t)
        {
            self.architecture.view.collapsed.insert(t);
        }
        if let Some(go) = go {
            self.architecture_go(go);
        }
    }

    /// The diagram tab.
    pub(super) fn architecture_pane(&mut self, ui: &mut egui::Ui, _pane: usize) {
        if self.architecture.show_window && self.ide.architecture_offered() {
            self.architecture.show_window = false;
            self.show_view(model::ARCHITECTURE_VIEW);
        }
        self.architecture_cache();
        let mut go = self.architecture_controls(ui, true);
        ui.separator();
        let c = crate::style::colors(ui.ctx());
        let Some(cache) = &mut self.architecture.cache else {
            return;
        };
        let view = &mut self.architecture.view;
        let key = (view.filter.clone(), view.packages, view.problems_only);
        if cache.layout.as_ref().is_none_or(|(k, _)| *k != key) {
            let layout = Layout::new(&cache.graph, &cache.facts, view);
            cache.layout = Some((key, layout));
        }
        let Some((_, layout)) = &cache.layout else {
            return;
        };
        if layout.nodes.is_empty() {
            ui.weak("No units match.");
            return;
        }
        let selected_node = view.selected.and_then(|u| layout.at.get(&u).copied());
        let label = format!(
            "Architecture diagram: {} units. Arrow keys move, Enter opens the manifest.{}",
            layout.nodes.len(),
            selected_node
                .map(|n| format!(" Selected {}", cache.graph.units[layout.nodes[n].unit].name))
                .unwrap_or_default()
        );
        let mut scroll_to = None;
        egui::ScrollArea::both()
            .id_salt("architecture-diagram")
            .auto_shrink(false)
            .show(ui, |ui| {
                let size = egui::vec2(layout.width + 2.0 * PAD, layout.height + 2.0 * PAD);
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, &label));
                let origin = rect.min + egui::vec2(PAD, PAD);
                let to_screen = |p: (f32, f32)| origin + egui::vec2(p.0, p.1);
                let clip = ui.clip_rect();
                let v = layout.visible(
                    ((clip.min - origin).x, (clip.min - origin).y),
                    ((clip.max - origin).x, (clip.max - origin).y),
                );
                let painter = ui.painter();
                for &(a, b) in &v.edges {
                    let (ua, ub) = (layout.nodes[a].unit, layout.nodes[b].unit);
                    let (color, width) = if cache.facts.violating.contains(&(ua, ub)) {
                        (c.warning, 2.0)
                    } else if cache.facts.edge_in_cycle(ua, ub) {
                        (c.error, 2.0)
                    } else if selected_node.is_some_and(|s| s == a || s == b) {
                        (c.accent, 1.5)
                    } else {
                        (c.muted.gamma_multiply(0.6), 1.0)
                    };
                    let p = to_screen(layout.anchor_out(a));
                    let q = to_screen(layout.anchor_in(b));
                    painter.line_segment([p, q], egui::Stroke::new(width, color));
                    // An arrowhead where the edge enters what is used.
                    let dir = (q - p).normalized();
                    let side = egui::vec2(-dir.y, dir.x) * 4.0;
                    let back = q - dir * 8.0;
                    painter.add(egui::Shape::convex_polygon(
                        vec![q, back + side, back - side],
                        color,
                        egui::Stroke::NONE,
                    ));
                }
                let font = egui::TextStyle::Small.resolve(ui.style());
                for &n in &v.nodes {
                    let b = layout.nodes[n];
                    let unit = &cache.graph.units[b.unit];
                    let r = egui::Rect::from_min_size(
                        to_screen((b.x, b.y)),
                        egui::vec2(NODE_W, NODE_H),
                    );
                    let stroke = if Some(n) == selected_node {
                        egui::Stroke::new(2.0, c.focus)
                    } else if cache.facts.offending.contains(&b.unit) {
                        egui::Stroke::new(1.5, c.warning)
                    } else if cache.facts.cycle[b.unit].is_some() {
                        egui::Stroke::new(1.5, c.error)
                    } else {
                        egui::Stroke::new(1.0, c.border)
                    };
                    painter.rect(r, 4.0, c.panel, stroke, egui::StrokeKind::Inside);
                    let text = match &unit.group {
                        Some(g) => format!("{}  [{g}]", unit.name),
                        None => unit.name.clone(),
                    };
                    let galley = painter.layout(text, font.clone(), c.text, NODE_W - 12.0);
                    let pos = r.left_center() + egui::vec2(6.0, -galley.size().y / 2.0);
                    painter
                        .with_clip_rect(r.shrink(2.0))
                        .galley(pos, galley, c.text);
                }
                if v.edges_left_out > 0 {
                    painter.text(
                        clip.left_bottom() + egui::vec2(8.0, -8.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!(
                            "{} references in view not drawn; filter to see them",
                            v.edges_left_out
                        ),
                        font.clone(),
                        c.warning,
                    );
                }
                // Pointer and keyboard.
                let hit = |pos: egui::Pos2| layout.hit(((pos - origin).x, (pos - origin).y));
                if response.clicked() || response.double_clicked() {
                    response.request_focus();
                    if let Some(n) = response.interact_pointer_pos().and_then(hit) {
                        view.selected = Some(layout.nodes[n].unit);
                        if response.double_clicked() {
                            go = Some(Go::OpenUnit(layout.nodes[n].unit));
                        }
                    }
                }
                if let Some(pos) = response.hover_pos()
                    && let Some(n) = hit(pos)
                {
                    let unit = &cache.graph.units[layout.nodes[n].unit];
                    response.clone().on_hover_text(format!(
                        "{} ({}){}\nDouble-click to open the manifest",
                        unit.name,
                        unit.kind.label(),
                        unit.group
                            .as_deref()
                            .map(|g| format!(", group {g}"))
                            .unwrap_or_default()
                    ));
                }
                if response.has_focus() {
                    let step = ui.input(|i| {
                        [
                            (egui::Key::ArrowLeft, Step::Left),
                            (egui::Key::ArrowRight, Step::Right),
                            (egui::Key::ArrowUp, Step::Up),
                            (egui::Key::ArrowDown, Step::Down),
                        ]
                        .into_iter()
                        .find(|(k, _)| i.key_pressed(*k))
                        .map(|(_, s)| s)
                    });
                    if let Some(step) = step
                        && let Some(n) = layout.step(selected_node, step)
                    {
                        view.selected = Some(layout.nodes[n].unit);
                        let b = layout.nodes[n];
                        scroll_to = Some(egui::Rect::from_min_size(
                            to_screen((b.x, b.y)),
                            egui::vec2(NODE_W, NODE_H),
                        ));
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && let Some(u) = view.selected
                    {
                        go = Some(Go::OpenUnit(u));
                    }
                    // Keep the arrow keys for the diagram.
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            response.id,
                            egui::EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                ..Default::default()
                            },
                        )
                    });
                }
                if let Some(r) = scroll_to {
                    ui.scroll_to_rect(r, None);
                }
            });
        if let Some(go) = go {
            self.architecture_go(go);
        }
    }

    pub(super) fn architecture_go(&mut self, go: Go) {
        let Some(cache) = &self.architecture.cache else {
            return;
        };
        match go {
            Go::OpenUnit(u) => match cache.graph.units.get(u).and_then(|u| u.manifest.clone()) {
                Some(path) => self.open_at(&path, None),
                None => self.notify(ide_core::Notice::Info(
                    "This unit has no manifest in the workspace".into(),
                )),
            },
            Go::OpenEdge(a, b) => {
                let place = self.ide.architecture_edge_place(&cache.graph, a, b);
                if let Some((path, line)) = place {
                    self.open_at(&path, Some(line as usize + 1));
                }
            }
            Go::OpenDiagram => self.shell.open(TabKey::Architecture),
            Go::Check => {
                if let Err(err) = self.ide.check_boundaries() {
                    self.notify(ide_core::Notice::Info(err));
                }
            }
        }
    }

    /// Close the diagram tab in `group`.
    pub(super) fn close_architecture_tab(&mut self, group: usize) {
        if !self.shell.close_tab(group, TabKey::Architecture, None) {
            // No group shows it: drop the layout, keep the person's choices.
            if let Some(c) = &mut self.architecture.cache {
                c.layout = None;
            }
        }
    }
}
