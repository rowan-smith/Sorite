//! The native workbench shell (NF-011): rails, three docks with their
//! splitters, editor groups with tab strips, the status bar, the run
//! toolbar and the pickers. Everything it draws comes from
//! `ide_workbench::model` (layout, groups, focus, the open picker) and
//! the core (views, commands, status items); input goes back to the
//! model. egui keeps only interaction state (hover, a drag in progress).

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Key, Role, Sense, WidgetInfo};
use ide_core::Notice;
use ide_core::commands::{MenuLocation, ids};
use ide_core::documents::DocumentId;
use ide_core::presentation::Side;
use ide_workbench::model::commands::{self as wb_commands, Scene};
use ide_workbench::model::components::Splitter;
use ide_workbench::model::file_icons::{self, FileIcon};
use ide_workbench::model::focus::Region;
use ide_workbench::model::palette::{self, Mode, Outcome, Palette};
use ide_workbench::model::shell::{ShellRun, TabKey, offered};
use ide_workbench::model::status;
use ide_workbench::model::views::{self, Dock};

use super::{NameKind, SoriteApp};
use crate::components;
use crate::explorer::{self, ExplorerAction};
use crate::icons;
use crate::labels::Labels;
use crate::style;
use ide_editor_view::Label;
use ide_workbench::model::explorer::Key as TreeKey;
use ide_workbench::model::icons::Icon;

/// Views the native workbench draws so far; the others arrive with their
/// packages (outline NF-014, development environment
/// NF-023, Markdown preview NF-021) and are not offered until then.
pub(super) const NATIVE_VIEWS: &[&str] = &[
    "explorer",
    // The AI workbench's (AW-004): registered by the core only while AI
    // is on, so offered only then.
    ide_core::ai_workbench::SESSIONS_VIEW,
    ide_core::ai_workbench::AGENTS_VIEW,
    // Registered by the core while TODO Highlights is on (P4E-035).
    ide_core::markers::VIEW,
    // And this one while Scratchpad is on (P4E-044).
    ide_core::scratchpads::VIEW,
    // And this one while Bookmarks Plus is on (P4E-036).
    ide_core::bookmarks::VIEW,
    // And this one while OpenAPI is on (P4E-017).
    ide_core::api_contracts::VIEW,
    // And this one while JSON Schema Studio is on (P4E-059).
    ide_core::json_schema::VIEW,
    ide_core::snapshots::VIEW,
    ide_core::build_reports::VIEW,
    ide_core::generated_code::VIEW,
    // And this one while the Dependency Injection Explorer is on (P4E-061).
    ide_core::injection::VIEW,
    ide_core::components::VIEW,
    ide_core::stylesheets::VIEW,
    ide_core::accessibility::VIEW,
    ide_core::gherkin::VIEW,
    ide_core::localization::VIEW,
    // And this one while Binary Explorer is on (P4E-012).
    ide_core::binary_explorer::VIEW,
    // And this one while Memory Layout is on (P4E-056).
    ide_core::memory_layout::VIEW,
    // And this one while Code Health is on (P4E-004).
    ide_core::code_health::VIEW,
    // And this one while Sorite Documentation is on (P4E-008).
    ide_core::documentation_checks::VIEW,
    // And this one while Sorite EF Core is on (P4E-015).
    ide_core::migrations::VIEW,
    // And this one while Crash Lab is on (P4E-055).
    ide_core::crash_lab::VIEW,
    // And this one while Test Lab is on (P4E-014).
    ide_core::test_lab::VIEW,
    // And this one while Data Tools is on (P4E-007).
    ide_core::data_tools::VIEW,
    // And this one while Regular expressions is on (P4E-009).
    ide_core::regex_play::VIEW,
    ide_core::schedules::VIEW,
    "history",
    "search",
    "vcs",
    "debug",
    "problems",
    "locations",
    "tasks",
    "terminal",
    "output",
    "notifications",
    "outline",
    "extensions",
    "resources",
    "tests",
    "dependencies",
    "profiler",
    "http",
    "documentation",
    // Offered while a hierarchy is open (P4-012).
    ide_workbench::model::hierarchy::HIERARCHY_VIEW,
    // Offered while a framework report exists (P4-020).
    ide_workbench::model::frameworks::FRAMEWORKS_VIEW,
    // Offered while the model has more than one unit (P4-031).
    ide_workbench::model::architecture::ARCHITECTURE_VIEW,
    // Offered while queries are inspected (ADR 0108).
    ide_workbench::model::queries::QUERIES_VIEW,
    // Offered while an extension declares a service (DS-002).
    ide_workbench::model::services::SERVICES_VIEW,
    // Offered while a refactoring is previewed (P4-013).
    ide_workbench::model::shell::REFACTORING_VIEW,
];

/// A tab being dragged: its group and document.
#[derive(Debug, Clone, Copy)]
pub(super) struct TabDrag {
    group: usize,
    doc: TabKey,
}

/// The tab menu (Phase 3 035): the core registry's tab commands in its
/// groups (extensions' entries among them), then the native Compare with
/// Saved. Every entry runs on this tab, not the active one.
fn tab_menu(
    ui: &mut egui::Ui,
    group: usize,
    doc: TabKey,
    pinned: bool,
    menu: &[Vec<wb_commands::Entry>],
    actions: &mut Vec<TabAction>,
) {
    for (i, entries) in menu.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for e in entries {
            let label = if e.id == ids::PIN_TAB && pinned {
                "Unpin Tab"
            } else {
                e.label.as_str()
            };
            if ui
                .add_enabled(e.enabled, egui::Button::new(label))
                .clicked()
            {
                actions.push(TabAction::Command(e.id.clone(), group, doc));
                ui.close();
            }
        }
    }
    if let TabKey::Document(id) = doc {
        ui.separator();
        if ui.button("Compare with Saved").clicked() {
            actions.push(TabAction::CompareWithSaved(id));
            ui.close();
        }
        if ui.button("Compare with Clipboard").clicked() {
            actions.push(TabAction::CompareWithClipboard(id));
            ui.close();
        }
    }
}

/// What an editor tab shows.
struct EditorTab {
    name: String,
    icon: FileIcon,
    pinned: bool,
    dirty: bool,
    selected: bool,
}

/// An editor tab as the prototype draws it: `height` high, the pin, the
/// name, and a close button that shows a dot while the file has unsaved
/// changes and the tab is not hovered; the selected tab has the editor's
/// background and an accent line on top. Returns the tab's response and
/// whether its close button was pressed.
fn editor_tab(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    tab: &EditorTab,
    height: f32,
) -> (egui::Response, bool) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let color = if tab.selected { c.strong } else { c.muted };
    let icon = t.sizes.icon;
    let close_side = icon + t.spacing.s;
    let pin = if tab.pinned { icon + t.spacing.s } else { 0.0 };
    // The whole tab is at most `max_tab` wide: the name is cut first.
    let badge = t.sizes.file_icon + t.spacing.s;
    let chrome = t.spacing.l + pin + badge + t.spacing.m + close_side + t.spacing.m;
    let label = labels.lay(
        ui.ctx(),
        &tab.name,
        color,
        (t.sizes.max_tab - chrome).max(icon),
    );
    let text = Labels::size(ui.ctx(), &label);
    let width = chrome + text.x;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
    let a11y = format!(
        "{}{}{}",
        tab.name,
        if tab.dirty { ", modified" } else { "" },
        if tab.pinned { ", pinned" } else { "" }
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Tab, true, &a11y));
    components::mark_selected(ui, &response, tab.selected);
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.right() - t.spacing.m - close_side / 2.0,
            rect.center().y,
        ),
        egui::vec2(close_side, close_side),
    );
    let close_id = response.id.with("close");
    let close = ui.interact(close_rect, close_id, Sense::click());
    let name = format!("Close {}", tab.name);
    close.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if !ui.is_rect_visible(rect) {
        // Scrolled out of sight: there for the keyboard and for screen
        // readers, not drawn.
        return (response, close.clicked());
    }
    let painter = ui.painter();
    if tab.selected {
        painter.rect_filled(rect, 0.0, c.editor);
        let top =
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 2.0 * t.shape.border));
        painter.rect_filled(top, 0.0, c.accent);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, c.hover);
    }
    painter.line_segment(
        [rect.right_top(), rect.right_bottom()],
        egui::Stroke::new(t.shape.border, c.border),
    );
    if response.has_focus() {
        components::focus_ring(ui, rect, &response);
    }
    let mut x = rect.left() + t.spacing.l;
    if tab.pinned {
        let at = egui::Rect::from_min_size(
            egui::pos2(x, rect.center().y - icon / 2.0),
            egui::vec2(icon, icon),
        );
        icons::paint(ui.painter(), at, Icon::Pin, c.muted);
        x += pin;
    }
    let at = egui::Rect::from_min_size(
        egui::pos2(x, rect.center().y - icon / 2.0),
        egui::vec2(t.sizes.file_icon, icon),
    );
    icons::paint_file(ui.painter(), labels, at, &tab.icon);
    x += badge;
    labels.paint(
        ui.painter(),
        egui::pos2(x, rect.center().y - text.y / 2.0),
        &label,
    );
    let over = close.hovered() || response.hovered();
    if close.hovered() {
        ui.painter()
            .rect_filled(close_rect, style::radius(t.shape.radius), c.hover);
    }
    let glyph =
        egui::Rect::from_center_size(close_rect.center(), egui::Vec2::splat(icon - t.spacing.s));
    if tab.dirty && !over {
        ui.painter()
            .circle_filled(close_rect.center(), t.spacing.s, color);
    } else if over || tab.selected || tab.dirty {
        icons::paint(ui.painter(), glyph, Icon::Close, c.muted);
    }
    (response, close.clicked())
}

/// What a tab strip asks for.
pub(super) enum TabAction {
    Activate(usize, TabKey),
    Close(usize, TabKey),
    Pin(usize, TabKey, bool),
    Split(TabKey),
    Reorder(usize, TabKey, TabKey),
    Move(TabDrag, usize, Option<usize>),
    /// Run a command of the tab menu on that tab: a built-in one (Phase 3
    /// 035) or one an extension adds (NF-022).
    Command(String, usize, TabKey),
    /// Compare the tab's text with the file on disk.
    CompareWithSaved(DocumentId),
    CompareWithClipboard(DocumentId),
}

/// What a view header or rail asks for.
pub(super) enum ViewAction {
    Toggle(&'static str),
    Show(&'static str),
    Move(&'static str, Dock),
    Reorder(&'static str, isize),
    Hide(&'static str),
    CloseDock(Dock),
    /// Put a view on its activity bar or take it off.
    Bar(&'static str, bool),
    /// A crumb of a tool window's frame header: show the page at that
    /// depth (0 is the view's own root page).
    Back(&'static str, usize),
}

impl SoriteApp {
    /// Frontend capabilities the core's view conditions ask about.
    /// Local history is drawn natively (NF-012). The AI view is always
    /// offered: without a provider it explains the setup (as the
    /// WebView's does).
    fn has_capability(&self, name: &str) -> bool {
        match name {
            "ai" | "localHistory" => true,
            // Offered where a project has a tests provider (Phase 3 026).
            // Also for an imported coverage report alone.
            "tests" => self.ide.has_test_projects() || self.ide.has_coverage_runs(),
            // Where a project has a dependencies provider (Phase 3 028).
            "dependencies" => self.ide.has_dependency_projects(),
            _ => false,
        }
    }

    /// The views this window can show now, in the default order.
    pub(super) fn available_views(&self) -> HashSet<&'static str> {
        // First-party views drawn natively, and every contributed one
        // (drawn by the window's own components), when the core offers it.
        views::all_views()
            .into_iter()
            .filter(|v| v.declarative.is_some() || NATIVE_VIEWS.contains(&v.id))
            .map(|v| v.id)
            .filter(|id| offered(&self.ide, id, &|c| self.has_capability(c)))
            .collect()
    }

    pub(super) fn shell_view_shown(&self, id: &str) -> bool {
        let available = self.available_views();
        views::is_shown(self.shell.layout(), id, &|v| available.contains(v))
    }

    /// Show view `id` (in its dock) if this window can.
    pub(super) fn show_view(&mut self, id: &str) {
        if self.available_views().contains(id) {
            self.shell.show_view(id);
        }
    }

    pub(super) fn hide_view(&mut self, id: &str) {
        self.shell.hide_view(id);
    }

    /// Carry out a shell command; false when it is not one.
    pub(super) fn run_shell_command(&mut self, id: &str) -> bool {
        if id == ids::GO_BACK || id == ids::GO_FORWARD {
            self.go_history(id == ids::GO_FORWARD);
            return true;
        }
        let available = self.available_views();
        let open: HashSet<PathBuf> = self
            .ide
            .editor_documents()
            .map(|d| d.path.clone())
            .collect();
        let before = self.active();
        let run = self
            .shell
            .run(id, &|v| available.contains(v), &|p| open.contains(p));
        match run {
            ShellRun::NotShell => return false,
            ShellRun::Done | ShellRun::Nothing => {}
            ShellRun::Reopen(path) => self.open_file(&path),
            ShellRun::ReopenTab { tab_type, token } => {
                if let Err(why) = self.open_contributed_tab(&tab_type, &token) {
                    self.notify(super::Notice::Warning(why));
                }
            }
            ShellRun::FocusView(view) => {
                if view == "search" {
                    self.search.focus = true;
                }
            }
            ShellRun::SymbolPicker => {
                if self.ide.workspace().is_some() {
                    self.open_palette(Palette::everywhere(palette::Category::Symbols, ""));
                }
            }
        }
        if (self.active() != before
            || matches!(id, "view.splitEditor" | ids::NEXT_TAB | ids::PREVIOUS_TAB))
            && let Some(doc) = self.active()
        {
            let group = self.shell.groups.active;
            let view = self.views.entry(doc).or_default();
            view.focus_pane(group);
            view.scroll_to_caret = true;
        }
        true
    }

    pub(super) fn open_palette(&mut self, palette: Palette) {
        // Search Everywhere lists files: the core lists them once, in the
        // background, and keeps the list fresh.
        if palette.category().is_some()
            && self.ide.workspace().is_some()
            && let Err(err) = self.ide.request_file_list()
        {
            self.notify(Notice::Error(err.to_string()));
        }
        if self
            .shell
            .focus
            .open_modal(ide_workbench::model::focus::Modal::Palette)
            || self.shell.palette.is_some()
        {
            self.shell.palette = Some(palette);
        }
    }

    pub(super) fn open_quick_open(&mut self, initial: &str) {
        if self.ide.workspace().is_none() {
            return;
        }
        self.open_palette(Palette::quick_open(initial));
    }

    fn close_palette(&mut self) {
        if let Some(p) = self.shell.palette.take()
            && p.used_symbols()
        {
            self.ide.clear_workspace_symbols();
        }
        self.shell.focus.close_modal();
        if let Some(doc) = self.active() {
            let group = self.shell.groups.active;
            self.views.entry(doc).or_default().focus_pane(group);
        }
    }

    /// The whole frame around the editors, then the editors.
    pub(super) fn shell_frame(&mut self, ui: &mut egui::Ui) {
        self.labels.begin_frame(ui.ctx());
        let available = self.available_views();
        let avail = |v: &str| available.contains(v);
        let chrome = crate::style::colors(ui.ctx());
        egui::Panel::top("toolbar")
            .exact_size(crate::style::sizes(ui.ctx()).toolbar)
            .frame(egui::Frame::side_top_panel(ui.style()).fill(chrome.toolbar))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| self.toolbar(ui));
            });
        egui::Panel::bottom("status")
            .exact_size(crate::style::sizes(ui.ctx()).status_bar)
            .frame(egui::Frame::side_top_panel(ui.style()).fill(chrome.status))
            .show(ui, |ui| self.status_bar(ui));

        let layout = self.shell.layout().clone();
        let mut actions = Vec::new();
        if !layout.zen {
            let bars = self.shell.activity_bars(&avail);
            let unread = self.notifications.unread();
            // Runs waiting for the person: on Sessions and Agents (AW-009).
            let waiting = if self.ide.ai_workbench_activation().is_some() {
                ide_workbench::model::agents::Agents::waiting(&self.ide)
            } else {
                0
            };
            let badges = &self.badges;
            let badge = move |id: &str| {
                if id == "notifications" {
                    return (unread > 0)
                        .then(|| (unread.to_string(), components::BadgeTone::Accent));
                }
                if id == ide_core::ai_workbench::AGENTS_VIEW
                    || id == ide_core::ai_workbench::SESSIONS_VIEW
                {
                    return (waiting > 0).then(|| {
                        (
                            ide_workbench::model::badges::count_text(waiting),
                            components::BadgeTone::from(
                                ide_core::presentation::BadgeLevel::Warning,
                            ),
                        )
                    });
                }
                badges.get(id).map(|b| {
                    (
                        ide_workbench::model::badges::count_text(b.count),
                        components::BadgeTone::from(b.level),
                    )
                })
            };
            activity_bar(ui, &layout, &bars, Dock::Left, &avail, &badge, &mut actions);
            if !bars.right.is_empty() {
                activity_bar(
                    ui,
                    &layout,
                    &bars,
                    Dock::Right,
                    &avail,
                    &badge,
                    &mut actions,
                );
            }
        }

        let shown = self.shell.views.frame(&layout, &avail);
        self.contributed_shown(&shown);
        for s in &shown {
            if s.build && matches!(s.id, "tasks" | "debug") {
                self.discover_tasks();
            }
            if s.id == "output" && (s.build || s.refresh) {
                self.output.pull(&self.ide);
            }
        }
        // Small windows: the tool windows, then the dock, give way before
        // the editor (U4). Stored sizes are kept for a larger window.
        let sizes = crate::style::sizes(ui.ctx());
        let room = ui.available_rect_before_wrap();
        let is_shown = |dock| shown.iter().any(|s: &views::Shown| s.dock == dock);
        let (fit_left, fit_right) = ide_workbench::model::components::fit_sides(
            room.width(),
            is_shown(Dock::Left).then_some(layout.sidebar_width as f32),
            is_shown(Dock::Right).then_some(layout.right_width as f32),
            sizes.side_min,
            sizes.editor_min_width,
        );
        let fit_bottom = ide_workbench::model::components::fit_dock(
            room.height() - sizes.editor_tabs - sizes.breadcrumbs,
            layout.panel_height as f32,
            sizes.dock_min,
            sizes.editor_min_height,
        );
        for dock in [Dock::Left, Dock::Right, Dock::Bottom] {
            let Some(s) = shown.iter().find(|s| s.dock == dock) else {
                continue;
            };
            // Splitter ranges (the WebView workbench's), from the tokens.
            let side_range = (sizes.side_min, sizes.side_max);
            let dock_range = (sizes.dock_min, sizes.dock_max);
            let (salt, fit, stored, range) = match dock {
                Dock::Left => ("dock-left", fit_left, layout.sidebar_width, side_range),
                Dock::Right => ("dock-right", fit_right, layout.right_width, side_range),
                Dock::Bottom => ("dock-bottom", fit_bottom, layout.panel_height, dock_range),
            };
            let Some(want) = fit else {
                continue;
            };
            // Squeezed by a small window: it cannot be dragged wider than
            // the room it has.
            let range = if want < stored as f32 {
                (range.0.min(want), want)
            } else {
                range
            };
            forget_stale_size(ui, salt, want, dock);
            let panel = match dock {
                Dock::Left => egui::Panel::left(salt),
                Dock::Right => egui::Panel::right(salt),
                Dock::Bottom => egui::Panel::bottom(salt),
            };
            let listed = views::views_in(&layout, dock, &avail);
            let response = panel
                .resizable(true)
                .default_size(want)
                .size_range(range.0..=range.1)
                .show(ui, |ui| {
                    // egui sizes a panel to its contents: claim the whole
                    // size, or a short view would shrink its tool window
                    // (and the shrunk size would be stored).
                    if dock == Dock::Bottom {
                        ui.set_min_height(ui.available_height());
                    } else {
                        ui.set_min_width(ui.available_width());
                    }
                    if dock == Dock::Bottom {
                        if let Some(a) = panel_tabs(ui, &listed, s.id) {
                            actions.push(a);
                        }
                    } else {
                        let own = s.id == "explorer";
                        let crumbs = self.frame_crumbs(s.id);
                        let mut tools = |ui: &mut egui::Ui, part: HeaderPart| {
                            if own {
                                self.explorer_tools(ui, part);
                            }
                        };
                        if let Some(a) =
                            view_header(ui, s.id, dock, own, crumbs.as_deref(), &mut tools)
                        {
                            actions.push(a);
                        }
                    }
                    ui.separator();
                    self.render_view(s.id, ui);
                });
            let mut got = match dock {
                Dock::Bottom => response.response.rect.height(),
                _ => response.response.rect.width(),
            };
            // The panel's resize handle takes the keyboard too (U21): Tab
            // to it, then arrows, Shift+arrows, Home and End.
            let title = views::view_def(s.id).map_or(s.id, |v| v.title);
            let grows = match dock {
                Dock::Left => components::Grows::Right,
                Dock::Right => components::Grows::Left,
                Dock::Bottom => components::Grows::Up,
            };
            let split = Splitter {
                size: got,
                min: range.0,
                max: range.1,
            };
            let panel_id = ui.scope_id().with_salt(egui::IdSalt::new(salt));
            if let Some(size) =
                components::panel_splitter(ui, panel_id, &format!("Resize {title}"), grows, split)
            {
                got = size;
            }
            if (got - want).abs() >= 1.0 {
                let got = got.round().max(0.0) as u32;
                self.shell.change_layout(|l| match dock {
                    Dock::Left => l.sidebar_width = got,
                    Dock::Right => l.right_width = got,
                    Dock::Bottom => l.panel_height = got,
                });
            }
        }
        if !self.shell.views.is_built("terminal") || !self.shell_view_shown("terminal") {
            self.terminal.focused = false;
        }
        for action in actions {
            self.view_action(action, &avail);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).fill(chrome.editor))
            .show(ui, |ui| self.editor_area(ui));
        self.palette_popup(ui.ctx());

        // Sizes are written when a drag ends, not on every frame of it.
        if !ui.ctx().input(|i| i.pointer.any_down())
            && let Err(err) = self.shell.save_layout()
        {
            self.notify(Notice::Warning(format!(
                "The layout could not be saved: {err}"
            )));
        }
    }

    fn view_action(&mut self, action: ViewAction, avail: &dyn Fn(&str) -> bool) {
        match action {
            ViewAction::Toggle(id) => {
                self.shell.toggle_view(id, avail);
                // Opening Search puts the keyboard in its field.
                if id == "search" && self.shell_view_shown(id) {
                    self.search.focus = true;
                }
            }
            ViewAction::Show(id) => {
                self.shell.show_view(id);
                if id == "search" {
                    self.search.focus = true;
                }
            }
            ViewAction::Move(id, dock) => self.shell.move_view(id, dock),
            ViewAction::Reorder(id, delta) => self.shell.reorder_view(id, delta, avail),
            ViewAction::Hide(id) => self.hide_view(id),
            ViewAction::Bar(id, on) => self.shell.set_on_bar(id, on),
            ViewAction::Back(id, depth) => self.frame_back(id, depth),
            ViewAction::CloseDock(dock) => self.shell.change_layout(|l| match dock {
                Dock::Left => l.sidebar_visible = false,
                Dock::Right => l.right_visible = false,
                Dock::Bottom => l.panel_visible = false,
            }),
        }
    }

    fn render_view(&mut self, id: &str, ui: &mut egui::Ui) {
        match id {
            "explorer" => self.explorer_view(ui),
            "search" => self.search_panel(ui),
            "debug" => self.debug_panel(ui),
            "problems" => self.problems_panel(ui),
            "locations" => self.references_panel(ui),
            "tasks" => self.tasks_panel(ui),
            "terminal" => self.terminal_panel(ui),
            "output" => self.output_view(ui),
            "history" => self.history_view(ui),
            "notifications" => self.notifications_view(ui),
            "resources" => self.resources_view(ui),
            "tests" => self.tests_view(ui),
            "dependencies" => self.dependencies_view(ui),
            "profiler" => self.profiler_view(ui),
            "http" => self.http_view(ui),
            "documentation" => self.documentation_view(ui),
            "outline" => self.structure_view(ui),
            ide_workbench::model::hierarchy::HIERARCHY_VIEW => self.hierarchy_view(ui),
            ide_workbench::model::frameworks::FRAMEWORKS_VIEW => self.frameworks_view(ui),
            ide_workbench::model::architecture::ARCHITECTURE_VIEW => self.architecture_view(ui),
            ide_workbench::model::queries::QUERIES_VIEW => self.queries_view(ui),
            ide_workbench::model::shell::REFACTORING_VIEW => self.refactoring_view(ui),
            ide_workbench::model::services::SERVICES_VIEW => self.services_view(ui),
            "extensions" => self.extensions_view(ui),
            "vcs" => self.vcs_view(ui),
            ide_core::ai_workbench::SESSIONS_VIEW | ide_core::ai_workbench::AGENTS_VIEW => {
                self.ai_workbench_view(ui, id);
            }
            ide_core::markers::VIEW => self.markers_view(ui),
            ide_core::scratchpads::VIEW => self.scratchpads_view(ui),
            ide_core::bookmarks::VIEW => self.bookmarks_view(ui),
            ide_core::api_contracts::VIEW => self.api_view(ui),
            ide_core::json_schema::VIEW => self.json_schema_view(ui),
            ide_core::snapshots::VIEW => self.snapshots_view(ui),
            ide_core::build_reports::VIEW => self.build_reports_view(ui),
            ide_core::generated_code::VIEW => self.generated_code_view(ui),
            ide_core::injection::VIEW => self.injection_view(ui),
            ide_core::components::VIEW => self.components_view(ui),
            ide_core::stylesheets::VIEW => self.style_sheets_view(ui),
            ide_core::accessibility::VIEW => self.accessibility_view(ui),
            ide_core::gherkin::VIEW => self.gherkin_view(ui),
            ide_core::localization::VIEW => self.localization_view(ui),
            ide_core::binary_explorer::VIEW => self.binary_explorer_view(ui),
            ide_core::memory_layout::VIEW => self.memory_layout_view(ui),
            ide_core::crash_lab::VIEW => self.crash_lab_view(ui),
            ide_core::code_health::VIEW => self.code_health_view(ui),
            ide_core::documentation_checks::VIEW => self.documentation_checks_view(ui),
            ide_core::migrations::VIEW => self.migrations_view(ui),
            ide_core::test_lab::VIEW => self.test_lab_view(ui),
            ide_core::data_tools::VIEW => self.data_tools_view(ui),
            ide_core::regex_play::VIEW => self.regex_play_view(ui),
            ide_core::schedules::VIEW => self.cron_studio_view(ui),
            _ if views::view_def(id).is_some_and(|v| v.declarative.is_some()) => {
                self.contributed_view(ui, id);
            }
            _ => {
                ui.weak("This view is not available in the native workbench yet.");
            }
        }
    }

    fn output_view(&mut self, ui: &mut egui::Ui) {
        let channels = self.output.channels(&self.ide);
        let current = self.output.channel().to_owned();
        let label = channels
            .iter()
            .find(|(id, _)| *id == current)
            .map_or(current.clone(), |(_, l)| l.clone());
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label("Channel");
            let combo = egui::ComboBox::from_id_salt("output-channel")
                .selected_text(&label)
                .show_ui(ui, |ui| {
                    for (id, l) in &channels {
                        if ui.selectable_label(*id == current, l).clicked() {
                            chosen = Some(id.clone());
                        }
                    }
                });
            combo.response.widget_info(|| {
                WidgetInfo::labeled(Role::ComboBox, true, format!("Output channel: {label}"))
            });
        });
        if let Some(id) = chosen {
            self.output.select(&id);
            self.output.pull(&self.ide);
        }
        if self.output.truncated {
            ui.weak("Older lines were dropped.");
        }
        if self.output.lines().next().is_none() {
            ui.weak("No messages.");
            return;
        }
        let c = style::colors(ui.ctx());
        egui::ScrollArea::vertical()
            .id_salt("output")
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in self.output.lines() {
                    use ide_core::output::OutputLevel;
                    let color = match line.level {
                        OutputLevel::Error | OutputLevel::Stderr => Some(c.error),
                        OutputLevel::Warning => Some(c.warning),
                        OutputLevel::Info | OutputLevel::Log => None,
                    };
                    let time = line
                        .at
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| {
                            let s = d.as_secs() % 86_400;
                            format!("{:02}:{:02}:{:02} UTC", s / 3600, s / 60 % 60, s % 60)
                        })
                        .unwrap_or_default();
                    let mut text = egui::RichText::new(format!("{time}  {}", line.text));
                    if let Some(c) = color {
                        text = text.color(c);
                    }
                    ui.label(text);
                }
            });
    }

    /// The project tool window's toolbar and menu items (UI-007): the
    /// three views, Follow Active File, Reveal Active File, Collapse All,
    /// New File and New Folder.
    pub(crate) fn explorer_tools(&mut self, ui: &mut egui::Ui, part: HeaderPart) {
        use ide_workbench::model::explorer::View;
        let icon_of = |v: View| match v {
            View::Project => Icon::Layers,
            View::Files => Icon::Files,
            View::Open => Icon::File,
        };
        let name_of = |v: View| match v {
            View::Project => "Project View",
            View::Files => "All Files View",
            View::Open => "Open Files View",
        };
        let mut view = None;
        let mut follow = None;
        let mut reveal = false;
        let mut collapse = false;
        let mut create = None;
        match part {
            HeaderPart::Toolbar => {
                // As many as fit, in this order of priority: the views,
                // Follow, Collapse All, Reveal. The rest are in the menu,
                // which has them all.
                let side = icons::button_side(ui) + ui.spacing().item_spacing.x;
                let fit = (ui.available_width() / side).max(0.0) as usize;
                let fit = fit.min(TOOLBAR_BUTTONS);
                if fit > 5 && icons::button(ui, Icon::Eye, "Reveal Active File").clicked() {
                    reveal = true;
                }
                if fit > 4 && icons::button(ui, Icon::Collapse, "Collapse All").clicked() {
                    collapse = true;
                }
                let mut on = self.explorer.follow;
                if fit > 3
                    && components::icon_toggle(ui, Icon::Target, "Follow Active File", &mut on)
                        .clicked()
                {
                    follow = Some(on);
                }
                if fit > 2 {
                    for v in View::ALL.into_iter().rev() {
                        let mut on = self.explorer.view() == v;
                        if components::icon_toggle(ui, icon_of(v), name_of(v), &mut on).clicked() {
                            view = Some(v);
                        }
                    }
                }
            }
            HeaderPart::Menu => {
                for v in View::ALL {
                    let shown = self.explorer.view() == v;
                    if ui
                        .add(egui::Button::new(v.title()).selected(shown))
                        .clicked()
                    {
                        view = Some(v);
                        ui.close();
                    }
                }
                ui.separator();
                let mut on = self.explorer.follow;
                if ui.checkbox(&mut on, "Follow Active File").clicked() {
                    follow = Some(on);
                }
                if ui.button("Reveal Active File").clicked() {
                    reveal = true;
                    ui.close();
                }
                if ui.button("Collapse All").clicked() {
                    collapse = true;
                    ui.close();
                }
                if !self.ide.roots().is_empty() {
                    ui.separator();
                    if ui.button("New File…").clicked() {
                        create = Some(NameKind::NewFile);
                        ui.close();
                    }
                    if ui.button("New Folder…").clicked() {
                        create = Some(NameKind::NewFolder);
                        ui.close();
                    }
                }
            }
        }
        let mut changed = false;
        if let Some(v) = view {
            self.explorer.set_view(v);
            changed = true;
        }
        if let Some(on) = follow {
            self.explorer.follow = on;
            changed = true;
        }
        if changed {
            let explorer = &self.explorer;
            self.shell
                .change_layout(|l| explorer.save_options(&mut l.options));
        }
        if reveal {
            let active = self.active();
            self.explorer.reveal_active(&self.ide, active);
        }
        if collapse {
            self.explorer.collapse_all();
        }
        if let Some(kind) = create
            && let Some(first) = self.ide.roots().first()
        {
            let dir = first.root().to_path_buf();
            self.ask_name(kind, dir);
        }
    }

    /// The Structure tool window: the active editor's outline, the symbol
    /// at the caret selected while "Follow caret" is on.
    fn structure_view(&mut self, ui: &mut egui::Ui) {
        use ide_workbench::model::structure::Go;
        let doc = self.active();
        let caret = doc
            .and_then(|d| self.ide.document(d))
            .map(|d| d.selection.head);
        // With the symbols of embedded regions (SQL in a string) under the
        // host symbol that holds them.
        let outline = doc.and_then(|d| {
            self.views
                .get(&d)
                .and_then(|v| v.semantic().outline(&self.ide, d))
                .map(|o| {
                    ide_workbench::model::semantics::with_embedded(o, &self.ide.embedded_outline(d))
                })
        });
        let go = crate::structure_ui::show(
            ui,
            &mut self.structure,
            &mut self.labels,
            outline.as_ref(),
            caret,
        );
        if let (Some(doc), Some(Go::Reveal { range, focus })) = (doc, go) {
            self.ide.set_selection(
                doc,
                ide_core::text::Selection {
                    anchor: range.start,
                    head: range.end,
                },
            );
            let view = self.views.entry(doc).or_default();
            view.scroll_to_caret = true;
            if focus {
                view.request_focus = true;
            }
        }
    }

    fn explorer_view(&mut self, ui: &mut egui::Ui) {
        use ide_workbench::model::explorer::View;
        if self.ide.roots().is_empty() {
            ui.weak("Open a folder to see its files.");
            return;
        }
        if self.explorer.view() != View::Files
            && let Err(err) = self.ide.request_projects()
        {
            log::debug!("project discovery deferred: {err}");
        }
        self.explorer.retain_roots(&self.ide);
        let active = self.active();
        self.explorer.follow_active(&self.ide, active);
        for (root, node) in self.explorer.refresh_with(&self.ide, &self.shell.groups) {
            if let Err(err) = self.ide.expand_root_directory(root, node) {
                log::debug!("directory listing deferred: {err}");
            }
        }
        if self.explorer.view() == View::Files && self.ide.roots().len() == 1 {
            // One folder: its entries are the top level, so its name is
            // shown above them, cut to the tool window's width.
            let roots = ide_workbench::model::explorer::root_rows(&self.ide);
            let title = ide_workbench::model::roots::workspace_title(&roots, None);
            let color = ui.visuals().strong_text_color();
            let room = ui.available_width().max(1.0);
            self.labels.show_within(ui, &title, color, room);
        }
        let c = style::colors(ui.ctx());
        let vcs_color = move |change: &str| match change {
            "added" | "untracked" => c.success,
            "deleted" | "conflicted" => c.error,
            "ignored" => c.muted,
            _ => c.warning,
        };
        let actions = explorer::show(
            ui,
            &self.ide,
            &mut self.explorer,
            &mut self.labels,
            active,
            &vcs_color,
        );
        for action in actions {
            let local = |k: &TreeKey| k.to_local(&self.ide);
            match action {
                ExplorerAction::Open(key) => {
                    if let Some(path) = local(&key) {
                        self.open_file(&path);
                    }
                }
                ExplorerAction::NewFile(dir) => {
                    if let Some(p) = local(&dir) {
                        self.ask_name(NameKind::NewFile, p);
                    }
                }
                ExplorerAction::NewFromTemplate(dir) => {
                    if let Some(p) = local(&dir) {
                        self.new_from_template(Some(&p));
                    }
                }
                ExplorerAction::NewFolder(dir) => {
                    if let Some(p) = local(&dir) {
                        self.ask_name(NameKind::NewFolder, p);
                    }
                }
                ExplorerAction::Rename(key) => {
                    if let Some(p) = local(&key) {
                        self.ask_name(NameKind::Rename, p);
                    }
                }
                ExplorerAction::Delete(key) => {
                    if let Some(p) = local(&key) {
                        self.ask_delete(p);
                    }
                }
                ExplorerAction::Root(action) => self.root_action(action),
                ExplorerAction::Duplicate(key) => {
                    let ran =
                        ide_workbench::model::files::duplicate(&self.ide, &key).and_then(|plan| {
                            ide_workbench::model::files::run(&mut self.ide, &plan)
                                .map(|_| ())
                                .map_err(|p| match p {
                                    ide_workbench::model::files::Preview::Refused(why) => {
                                        why.join("; ")
                                    }
                                    ide_workbench::model::files::Preview::Unsaved(name) => {
                                        format!("{name} has unsaved changes")
                                    }
                                    ide_workbench::model::files::Preview::Steps(_) => String::new(),
                                })
                        });
                    if let Err(err) = ran {
                        self.notify(Notice::Warning(err));
                    }
                }
                ExplorerAction::Transfer(key, copy) => {
                    let input = ide_workbench::model::files::place_text(&self.ide, &key);
                    self.dialog = Some(super::Dialog::Transfer { key, copy, input });
                }
                ExplorerAction::Inspect(key) => match key.to_local(&self.ide) {
                    Some(path) => self.inspect_artifact_path(&path),
                    None => self.notify(Notice::Info("Only local files can be inspected.".into())),
                },
                ExplorerAction::ExploreBinary(key) => match key.to_local(&self.ide) {
                    Some(path) => self.explore_binary(&path),
                    None => self.notify(Notice::Info("Only local files can be explored.".into())),
                },
                ExplorerAction::ShowCrash(key) => match key.to_local(&self.ide) {
                    Some(path) => self.show_crash(&path),
                    None => self.notify(Notice::Info("Only local files can be read.".into())),
                },
                ExplorerAction::ShowLayouts(key) => match key.to_local(&self.ide) {
                    Some(path) => self.show_layouts(&path),
                    None => self.notify(Notice::Info("Only local files can be read.".into())),
                },
                ExplorerAction::OpenBuildReport(key) => match key.to_local(&self.ide) {
                    Some(path) => self.open_build_report(&path),
                    None => self.notify(Notice::Info("Only local files can be read.".into())),
                },
                ExplorerAction::OpenBytes(key) => match key.to_local(&self.ide) {
                    Some(path) => {
                        self.open_bytes(&path);
                    }
                    None => self.notify(Notice::Info("Only local files can be shown.".into())),
                },
                ExplorerAction::History(key, is_dir) => match key.to_local(&self.ide) {
                    Some(path) => {
                        let _ = self.open_history(&path, is_dir);
                    }
                    None => self.notify(Notice::Info(
                        "Only local files have version control history.".into(),
                    )),
                },
                ExplorerAction::Vcs(key, is_dir, ask) => match key.to_local(&self.ide) {
                    Some(path) => self.explorer_vcs(&path, is_dir, ask),
                    None => self.notify(Notice::Info(
                        "Only local files are under version control.".into(),
                    )),
                },
                ExplorerAction::Command(id, key, folder) if !self.is_extension_command(&id) => {
                    self.run_on_entry(&id, &key, folder, ui.ctx());
                }
                ExplorerAction::Command(id, _, folder) => {
                    let scene = Scene {
                        explorer_file: !folder,
                        explorer_folder: folder,
                        ..self.command_scene()
                    };
                    self.run_contributed(&id, self.active(), &scene, ui.ctx());
                }
                ExplorerAction::CopyPath(key) => {
                    let text = ide_workbench::model::files::place_text(&self.ide, &key);
                    ui.ctx().copy_text(text);
                }
                ExplorerAction::OpenDocument(doc) => {
                    let group = self.group_of(doc);
                    self.tab_action(TabAction::Activate(group, doc.into()), ui.ctx());
                }
                ExplorerAction::CloseDocument(doc) => {
                    // Closed in every group that shows it, as the row
                    // stands for the document.
                    let doc = TabKey::Document(doc);
                    while let Some(group) = self
                        .shell
                        .groups
                        .groups
                        .iter()
                        .position(|g| g.tabs.contains(&doc))
                    {
                        let before = self.shell.groups.groups.len();
                        self.tab_action(TabAction::Close(group, doc), ui.ctx());
                        if self.shell.groups.groups.len() == before
                            && self.shell.groups.groups[group].tabs.contains(&doc)
                        {
                            // Kept open (unsaved changes asked about).
                            break;
                        }
                    }
                }
                ExplorerAction::PinDocument(doc, pinned) => {
                    let group = self.group_of(doc);
                    self.tab_action(TabAction::Pin(group, doc.into(), pinned), ui.ctx());
                }
                ExplorerAction::SplitDocument(doc) => {
                    self.tab_action(TabAction::Split(doc.into()), ui.ctx())
                }
                ExplorerAction::ShowInFiles(key) => {
                    self.explorer.set_view(View::Files);
                    let explorer = &self.explorer;
                    self.shell
                        .change_layout(|l| explorer.save_options(&mut l.options));
                    let multi = self.ide.roots().len() > 1;
                    self.explorer.reveal(key, multi);
                }
            }
        }
    }

    /// A workspace folder's own menu item (multi-root). Grants are
    /// confirmed first; revocations, order and removal apply at once.
    pub(super) fn root_action(
        &mut self,
        action: ide_workbench::model::roots::RootAction<ide_core::workspace::RootId>,
    ) {
        use ide_core::trust::Permission;
        use ide_workbench::model::roots::RootAction;
        let result = match action {
            RootAction::SetTrust(root, true) | RootAction::SetSharing(root, true) => {
                let permission = if matches!(action, RootAction::SetTrust(..)) {
                    Permission::WorkspaceExecution
                } else {
                    Permission::ExternalSharing
                };
                if let Some(reason) = self.ide.trust_unavailable_reason() {
                    Err(reason.to_owned())
                } else if let Some(folder) = self.ide.root(root).map(|w| w.root().to_path_buf()) {
                    self.dialog = Some(super::Dialog::ConfirmRootPermission {
                        root,
                        folder,
                        permission,
                    });
                    Ok(())
                } else {
                    Ok(())
                }
            }
            RootAction::SetTrust(root, false) => {
                self.ide
                    .set_root_permission(root, Permission::WorkspaceExecution, false)
            }
            RootAction::SetSharing(root, false) => {
                self.ide
                    .set_root_permission(root, Permission::ExternalSharing, false)
            }
            RootAction::Move(root, index) => {
                self.ide.move_root(root, index).map_err(|e| e.to_string())
            }
            RootAction::Remove(root) => self.ide.remove_root(root).map_err(|e| e.to_string()),
        };
        if let Err(err) = result {
            self.notify(Notice::Error(err));
        }
    }

    /// The core's status items in its order; clicking one runs its
    /// command.
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let mut entries = status::shown_entries(
            &self.ide,
            self.active(),
            &self.shell.layout().options,
            &self.status_texts,
        );
        // Running operations (UI-006), first on the left.
        if let Some(e) = ide_workbench::model::notifications::status_entry(&self.notifications)
            && status::visible(&e.id, &self.shell.layout().options)
        {
            entries.insert(0, e);
        }
        // The run item says why the selection cannot start (worked out on
        // change, not every frame).
        self.run_cache.refresh(&self.ide);
        if let Some(item) = &self.run_cache.status
            && let Some(e) = entries.iter_mut().find(|e| e.id == "sorite.status.run")
        {
            e.tooltip = item.tooltip.clone();
            e.problem = item.problem;
        }
        let mut run = None;
        let agent_sessions = self.indicator_sessions();
        let mut agent_acts = Vec::new();
        let labels = &mut self.labels;
        let mut plain = |ui: &mut egui::Ui, e: &status::Entry| {
            let color = if e.problem {
                style::colors(ui.ctx()).error
            } else {
                ui.visuals().text_color()
            };
            let response = label_button(ui, labels, &e.text, color, e.command.is_some());
            let response = if e.tooltip.is_empty() {
                response
            } else {
                response.on_hover_text(&e.tooltip)
            };
            if response.clicked()
                && let Some(c) = &e.command
            {
                run = Some(c.clone());
            }
        };
        let mut item = |ui: &mut egui::Ui, e: &status::Entry| {
            if status::PROTECTED.contains(&e.id.as_str()) {
                crate::components::protected_area(ui, |ui| plain(ui, e));
            } else {
                plain(ui, e);
            }
        };
        // The bar's own menu (which items it shows, kept per workspace):
        // on the empty bar, under the items, so their clicks stay theirs.
        let menu = ui.interact(
            ui.available_rect_before_wrap(),
            ui.scope_id().with("status bar menu"),
            Sense::click(),
        );
        ui.horizontal(|ui| {
            if self.ide.workspace().is_none() {
                ui.label("No folder open");
            }
            // Reserved first-party chrome, first and never hidden (AG-010).
            if !agent_sessions.is_empty() {
                crate::components::protected_area(ui, |ui| {
                    super::agent_session_ui::agent_session_indicator(
                        ui,
                        &agent_sessions,
                        &mut agent_acts,
                    );
                });
            }
            for e in entries.iter().filter(|e| e.side == Side::Left) {
                item(ui, e);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for e in entries.iter().filter(|e| e.side == Side::Right).rev() {
                    item(ui, e);
                }
            });
        });
        let mut change = None;
        menu.context_menu(|ui| {
            let options = &self.shell.layout().options;
            for (id, title) in status::choices(&self.ide) {
                let mut on = status::visible(&id, options);
                if ui.checkbox(&mut on, title).changed() {
                    change = Some((id, on));
                }
            }
        });
        if let Some((id, on)) = change {
            self.shell
                .change_layout(|l| status::set_visible(&id, on, &mut l.options));
        }
        for act in agent_acts {
            self.agent_session_act(act);
        }
        if let Some(id) = run {
            self.run_command(&id, &ui.ctx().clone());
        }
    }

    /// The editor groups side by side: draws each tab strip and returns
    /// the rect below it, where the caller draws the group's editor.
    pub(super) fn tab_strips(&mut self, ui: &mut egui::Ui) -> Vec<(usize, egui::Rect)> {
        let count = self.shell.groups.groups.len();
        let area = ui.available_rect_before_wrap();
        let width = area.width() / count as f32;
        let mut actions = Vec::new();
        let mut panes = Vec::new();
        let mut reveal = None;
        for g in 0..count {
            let rect = egui::Rect::from_min_size(
                egui::pos2(area.min.x + width * g as f32, area.min.y),
                egui::vec2(width - if g + 1 < count { 2.0 } else { 0.0 }, area.height()),
            );
            let mut gui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .id_salt(("group", g))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            actions.extend(self.tab_strip(&mut gui, g));
            if let Some(TabKey::Document(doc)) = self.shell.groups.groups[g].active
                && let Some(key) = self.breadcrumb_row(&mut gui, doc)
            {
                reveal = Some(key);
            }
            panes.push((g, gui.available_rect_before_wrap()));
        }
        for action in actions {
            self.tab_action(action, ui.ctx());
        }
        if let Some(key) = reveal {
            // A place in the breadcrumbs: shown in the Project tool window.
            self.shell.show_view("explorer");
            if key.rel.is_empty()
                && self.explorer.view() != ide_workbench::model::explorer::View::Files
            {
                self.explorer
                    .set_view(ide_workbench::model::explorer::View::Files);
            }
            let multi = self.ide.roots().len() > 1;
            self.explorer.reveal(key, multi);
        }
        panes
    }

    /// The breadcrumb row of `doc` (UI-007): its places from the
    /// workspace folder down. Returns a place that was chosen.
    fn breadcrumb_row(&mut self, ui: &mut egui::Ui, doc: DocumentId) -> Option<TreeKey> {
        use ide_workbench::model::breadcrumbs::{self, CrumbKind, breadcrumbs};
        let d = self.ide.document(doc)?;
        let crumbs = breadcrumbs(&self.ide, &d.path, d.untitled);
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let width = ui.available_width();
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(width, t.sizes.breadcrumbs), Sense::hover());
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            egui::Stroke::new(t.shape.border, c.border),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(egui::vec2(t.spacing.l, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.spacing_mut().item_spacing.x = t.spacing.s;
        let mut chosen = None;
        // Smaller and muted (the prototype's row: `small` text, glyphs
        // scaled to match, every crumb in the secondary text colour).
        let icon = t.sizes.icon * t.text.small / t.text.ui;
        for (i, crumb) in crumbs.iter().enumerate() {
            if i > 0 {
                let (at, _) = child.allocate_exact_size(egui::vec2(icon, icon), Sense::hover());
                icons::paint(child.painter(), at, Icon::Chevron, c.muted);
            }
            let glyph = breadcrumbs::icon(&self.ide, crumb.kind);
            if let Some(glyph) = glyph {
                let (at, _) = child.allocate_exact_size(egui::vec2(icon, icon), Sense::hover());
                icons::paint(child.painter(), at, glyph, c.muted);
            }
            let color = c.muted;
            let room = child.available_width().max(t.spacing.m);
            let small = self.labels.small(child.ctx());
            let label = small.lay(child.ctx(), &crumb.label, color, room);
            let size = Labels::size(child.ctx(), &label);
            let sense = if crumb.key.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (at, response) = child.allocate_exact_size(size, sense);
            if response.hovered() && crumb.key.is_some() {
                child.painter().rect_filled(
                    at.expand(t.spacing.xs),
                    style::radius(t.shape.radius),
                    c.hover,
                );
            }
            self.labels
                .small(child.ctx())
                .paint(child.painter(), at.min, &label);
            let name = match crumb.kind {
                CrumbKind::Elided => "More folders".to_string(),
                _ => crumb.label.clone(),
            };
            let enabled = crumb.key.is_some();
            response.widget_info(|| WidgetInfo::labeled(Role::Link, enabled, &name));
            if response.clicked() {
                chosen = crumb.key.clone();
            }
        }
        // NF-014: the symbols that contain the caret, outermost first,
        // from the language server's outline. Choosing one moves the caret
        // to its name.
        let caret = self.ide.document(doc).map(|d| d.selection.head);
        let outline = self
            .views
            .get(&doc)
            .and_then(|v| v.semantic().outline(&self.ide, doc));
        let mut reveal = None;
        if let (Some(outline), Some(caret)) = (&outline, caret) {
            for symbol in ide_workbench::model::semantics::symbols_at(outline, caret) {
                let room = child.available_width();
                if room < icon + t.spacing.l {
                    break;
                }
                let (at, _) = child.allocate_exact_size(egui::vec2(icon, icon), Sense::hover());
                icons::paint(child.painter(), at, Icon::Chevron, c.muted);
                let room = (child.available_width()).max(t.spacing.m);
                let small = self.labels.small(child.ctx());
                let label = small.lay(child.ctx(), &symbol.name, c.muted, room);
                let size = Labels::size(child.ctx(), &label);
                let (at, response) = child.allocate_exact_size(size, Sense::click());
                if response.hovered() {
                    child.painter().rect_filled(
                        at.expand(t.spacing.xs),
                        style::radius(t.shape.radius),
                        c.hover,
                    );
                }
                self.labels
                    .small(child.ctx())
                    .paint(child.painter(), at.min, &label);
                let kind = ide_workbench::model::structure::kind_name(symbol.kind);
                let name = format!("{kind} {}", symbol.name);
                response.widget_info(|| WidgetInfo::labeled(Role::Link, true, &name));
                if response.clicked() {
                    reveal = Some(symbol.name_range.clone());
                }
            }
        }
        if let Some(range) = reveal {
            self.ide.set_selection(
                doc,
                ide_core::text::Selection {
                    anchor: range.start,
                    head: range.end,
                },
            );
            let view = self.views.entry(doc).or_default();
            view.scroll_to_caret = true;
            view.request_focus = true;
        }
        chosen
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui, group: usize) -> Vec<TabAction> {
        let mut actions = Vec::new();
        let g = self.shell.groups.groups[group].clone();
        let t = style::tokens(ui.ctx());
        let c = style::colors(ui.ctx());
        let height = t.sizes.editor_tabs;
        let (strip, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect_filled(strip, 0.0, c.panel);
        ui.painter().line_segment(
            [strip.left_bottom(), strip.right_bottom()],
            egui::Stroke::new(t.shape.border, c.border),
        );
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(strip)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 0.0;
        let seen = egui::Id::unique(("tab shown", group));
        let shown = ui.data(|d| d.get_temp::<Option<TabKey>>(seen)).flatten();
        ui.data_mut(|d| d.insert_temp(seen, g.active));
        egui::ScrollArea::horizontal()
            .id_salt(("tabs", group))
            .max_width(ui.available_width() - t.sizes.icon_button - t.spacing.m)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for doc in &g.tabs {
                        let Some((name, icon, dirty)) = self.tab_info(*doc) else {
                            continue;
                        };
                        let tab = EditorTab {
                            name,
                            icon,
                            pinned: g.pinned.contains(doc),
                            dirty,
                            selected: g.active == Some(*doc),
                        };
                        let (response, close) = editor_tab(ui, &mut self.labels, &tab, height);
                        // A tab chosen elsewhere may be out of sight.
                        if tab.selected && shown != Some(*doc) {
                            ui.scroll_to_rect(response.rect, None);
                        }
                        let hover = response.hovered().then(|| self.tab_hover(*doc));
                        let response = match hover.flatten() {
                            Some(path) => {
                                let labels = &mut self.labels;
                                response.on_hover_ui(|ui| {
                                    labels.show(ui, &path, ui.visuals().text_color());
                                })
                            }
                            _ => response,
                        };
                        if response.drag_started() {
                            response.dnd_set_drag_payload(TabDrag { group, doc: *doc });
                        }
                        if let Some(drag) = response.dnd_release_payload::<TabDrag>() {
                            if drag.group == group {
                                actions.push(TabAction::Reorder(group, drag.doc, *doc));
                            } else {
                                let at = g.tabs.iter().position(|t| t == doc);
                                actions.push(TabAction::Move(*drag, group, at));
                            }
                        }
                        if close {
                            actions.push(TabAction::Close(group, *doc));
                        } else if response.clicked() {
                            actions.push(TabAction::Activate(group, *doc));
                        }
                        if response.middle_clicked() {
                            actions.push(TabAction::Close(group, *doc));
                        }
                        let pinned = tab.pinned;
                        components::context_menu(ui, &response, |ui| {
                            let menu = self.tab_menu_entries(*doc);
                            tab_menu(ui, group, *doc, pinned, &menu, &mut actions);
                        });
                    }
                });
            });
        // Every tab, also those scrolled out of sight.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(t.spacing.s);
            let all = icons::button(ui, Icon::Down, "Open editors");
            egui::Popup::menu(&all).show(|ui| {
                for doc in &g.tabs {
                    if let Some((name, ..)) = self.tab_info(*doc)
                        && ui.button(name).clicked()
                    {
                        actions.push(TabAction::Activate(group, *doc));
                        ui.close();
                    }
                }
            });
            // Dropped past the last tab: move to the end of this group.
            let rest = ui.allocate_response(ui.available_size(), Sense::hover());
            if let Some(drag) = rest.dnd_release_payload::<TabDrag>()
                && drag.group != group
            {
                actions.push(TabAction::Move(*drag, group, None));
            }
        });
        actions
    }

    /// The menu of a tab (the core registry's, extensions' entries among
    /// them), judged for the tab's document. Built while it is open.
    fn tab_menu_entries(&self, key: TabKey) -> Vec<Vec<wb_commands::Entry>> {
        let doc = match key {
            TabKey::Document(doc) => self.ide.document(doc),
            _ => None,
        };
        let scene = Scene {
            editor: doc.is_some(),
            selection: doc.is_some_and(|d| !d.selection.is_empty()),
            ..self.command_scene()
        };
        self.registry_entries(MenuLocation::TabContext, &scene)
    }

    /// A tab's name, icon and whether it has unsaved changes. Read for
    /// every tab of a strip in every frame.
    fn tab_info(&self, key: TabKey) -> Option<(String, FileIcon, bool)> {
        let plain = |name: String| Some((name, FileIcon::file(), false));
        match key {
            TabKey::Document(doc) => {
                let d = self.ide.document(doc)?;
                let icon = if d.untitled {
                    FileIcon::file()
                } else {
                    file_icons::of_file(&self.ide, &d.path)
                };
                Some((d.file_name(), icon, d.is_dirty()))
            }
            TabKey::Artifact(id) => plain(self.ide.artifact(id)?.name.clone()),
            TabKey::Comparison(id) => plain(self.comparison_tab_info(id)?.0),
            TabKey::History(id) => plain(self.history_tab_info(id).0),
            TabKey::Preview(doc) => plain(self.preview_tab_info(doc)?.0),
            TabKey::Documentation(n) => plain(self.documentation.tab(n)?.title.clone()),
            TabKey::Contributed(tab) => {
                let (name, icon, dirty, _) = self.contributed_tab_info(tab)?;
                Some((name, icon, dirty))
            }
            TabKey::Architecture => plain("Architecture".into()),
            TabKey::Bytes(id) => {
                let file = self.ide.bytes(id)?;
                let icon = file_icons::of_file(&self.ide, &file.path);
                Some((format!("{} (hex)", file.name()), icon, false))
            }
            TabKey::Restored(key) => {
                let (name, icon, dirty, _) = self.restored_tab_info(key)?;
                Some((name, icon, dirty))
            }
        }
    }

    /// What a tab's tooltip says: its path, for a file. An artifact's says
    /// that it is read-only.
    fn tab_hover(&self, key: TabKey) -> Option<String> {
        Some(match key {
            TabKey::Document(doc) => self.ide.document(doc)?.path.display().to_string(),
            TabKey::Artifact(id) => {
                format!("{} (read-only)", self.ide.artifact(id)?.path.display())
            }
            TabKey::Comparison(id) => self.comparison_tab_info(id)?.1,
            TabKey::History(id) => self.history_tab_info(id).1,
            TabKey::Preview(doc) => self.preview_tab_info(doc)?.1,
            TabKey::Documentation(n) => {
                format!("Documentation: {}", self.documentation.tab(n)?.title)
            }
            TabKey::Contributed(tab) => self.contributed_tab_info(tab)?.3,
            TabKey::Architecture => "Architecture diagram of the projects".into(),
            TabKey::Bytes(id) => {
                format!(
                    "{} as bytes (read-only)",
                    self.ide.bytes(id)?.path.display()
                )
            }
            TabKey::Restored(key) => self.restored_tab_info(key)?.3,
        })
    }

    /// The group that shows `doc`: the active one when it does, else the
    /// first that does.
    fn group_of(&self, doc: DocumentId) -> usize {
        let doc = TabKey::Document(doc);
        let groups = &self.shell.groups;
        if groups.groups[groups.active].tabs.contains(&doc) {
            return groups.active;
        }
        groups
            .groups
            .iter()
            .position(|g| g.tabs.contains(&doc))
            .unwrap_or(groups.active)
    }

    pub(super) fn tab_action(&mut self, action: TabAction, ctx: &egui::Context) {
        match action {
            TabAction::Activate(group, key) => {
                self.shell.groups.focus_group(group);
                self.shell.open(key);
                if let TabKey::Document(doc) = key {
                    self.views.entry(doc).or_default().focus_pane(group);
                }
            }
            TabAction::Close(group, TabKey::Document(doc)) => self.close_tab(group, doc, false),
            TabAction::Close(group, TabKey::Artifact(id)) => self.close_artifact_tab(group, id),
            TabAction::Close(group, TabKey::Comparison(id)) => self.close_comparison_tab(group, id),
            TabAction::Close(group, TabKey::History(id)) => self.close_history_tab(group, id),
            TabAction::Close(group, TabKey::Preview(doc)) => self.close_preview_tab(group, doc),
            TabAction::Close(group, TabKey::Documentation(n)) => {
                self.close_documentation_tab(group, n);
            }
            TabAction::Close(group, TabKey::Contributed(tab)) => {
                self.close_contributed_tab(group, tab, false);
            }
            TabAction::Close(group, TabKey::Restored(key)) => self.close_restored_tab(group, key),
            TabAction::Close(group, TabKey::Bytes(id)) => self.close_bytes_tab(group, id),
            TabAction::Close(group, TabKey::Architecture) => self.close_architecture_tab(group),
            TabAction::Pin(group, doc, pinned) => self.shell.groups.pin(group, &doc, pinned),
            TabAction::CompareWithSaved(doc) => self.open_compare(doc),
            TabAction::CompareWithClipboard(doc) => {
                let text = crate::clipboard::system_text().ok();
                self.open_clipboard_comparison(doc, text);
            }
            TabAction::Command(id, group, key) if !self.is_extension_command(&id) => {
                self.run_on_tab(&id, group, key, ctx);
            }
            TabAction::Command(id, _, key) => {
                let doc = match key {
                    TabKey::Document(doc) => Some(doc),
                    _ => None,
                };
                let d = doc.and_then(|d| self.ide.document(d));
                let scene = Scene {
                    editor: d.is_some(),
                    selection: d.is_some_and(|d| !d.selection.is_empty()),
                    ..self.command_scene()
                };
                self.run_contributed(&id, doc, &scene, ctx);
            }
            TabAction::Split(doc) => {
                if self.shell.groups.split(doc) {
                    let group = self.shell.groups.active;
                    self.shell.focus.focus(Region::Editors(group));
                    if let TabKey::Document(doc) = doc {
                        self.views.entry(doc).or_default().focus_pane(group);
                    }
                } else {
                    self.notify(Notice::Info(format!(
                        "At most {} editor groups",
                        ide_workbench::model::tabs::MAX_GROUPS
                    )));
                }
            }
            TabAction::Reorder(group, doc, target) => {
                self.shell.groups.reorder(group, &doc, &target);
            }
            TabAction::Move(drag, to, at) => {
                self.shell
                    .groups
                    .move_to_group(drag.group, &drag.doc, to, at);
            }
        }
    }

    /// The open picker: command palette, quick open or a chooser.
    fn palette_popup(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.shell.palette.take() else {
            return;
        };
        let now = Instant::now();
        if let Some(text) = p.symbol_request(now)
            && let Err(err) = self.ide.request_symbols(&text, p.symbol_scope())
        {
            self.notify(Notice::Warning(err));
        }
        if let Some(at) = p.next_wakeup() {
            ctx.request_repaint_after(at.saturating_duration_since(now));
        }
        // Rows: (label, detail) and what choosing one does.
        enum Row {
            Command(String),
            File(PathBuf),
            Symbol(u64, usize),
            /// The hand-over to workspace search.
            Search(String),
            /// A setting or settings page.
            Setting(ide_workbench::model::settings::Category, String),
        }
        let mut rows: Vec<(String, String, Row)> = Vec::new();
        let mut empty: Option<String> = None;
        let workspace = self.ide.workspace().is_some();
        let present = palette::categories(workspace);
        // In All every category adds a few rows, named in their detail.
        let (all, limit) = match p.mode() {
            Mode::All(_) => (true, palette::ALL_LIMIT),
            _ => (false, palette::LIMIT),
        };
        let tag = |kind: &str, detail: String| -> String {
            match (all, detail.is_empty()) {
                (false, _) => detail,
                (true, true) => kind.to_owned(),
                (true, false) => format!("{kind} · {detail}"),
            }
        };
        let (commands_text, files_text, symbols_text) = match p.mode() {
            Mode::All(t) => (Some(t), Some(t), Some(t)),
            Mode::Commands => (Some(p.query()), None, None),
            Mode::Files(t) => (None, Some(t), None),
            Mode::Symbols(t) => (None, None, Some(t)),
            Mode::Choose(_) => (None, None, None),
        };
        if let Some(text) = commands_text {
            let scene = self.command_scene();
            self.keymap.get(&self.ide);
            let registry = self.ide.commands();
            let listed = wb_commands::listed_in(registry.iter(), MenuLocation::Palette);
            let platform = ide_workbench::keys::Platform::current();
            for c in wb_commands::filter(listed, text) {
                if rows.len() >= limit {
                    break;
                }
                if !wb_commands::enabled_in(c, &scene) {
                    continue;
                }
                let key = self.keymap.label(&c.id, platform).unwrap_or_default();
                rows.push((
                    c.title.clone(),
                    tag("Action", key),
                    Row::Command(c.id.clone()),
                ));
            }
            let room = limit.saturating_sub(rows.len()).min(palette::ALL_LIMIT);
            for found in ide_workbench::model::settings::search(&self.ide, text, room) {
                rows.push((
                    found.title.clone(),
                    tag("Setting", found.category.title().to_owned()),
                    Row::Setting(found.category, found.title),
                ));
            }
            if rows.is_empty() && !all {
                empty = Some("No matching commands".into());
            }
        }
        if let Some(text) = files_text.filter(|t| !all || !t.trim().is_empty()) {
            let root = self.ide.workspace().map(|w| w.root().to_path_buf());
            let before = rows.len();
            let note =
                palette::files_note(self.ide.file_list_from_index(), self.ide.file_list_stale());
            for (i, path) in self.ide.quick_open(text, limit).into_iter().enumerate() {
                let shown = root
                    .as_ref()
                    .and_then(|r| path.strip_prefix(r).ok())
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                // Said once, on the first file.
                let detail = note.filter(|_| i == 0).unwrap_or_default().to_owned();
                rows.push((shown, tag("File", detail), Row::File(path)));
            }
            if rows.len() == before && !all {
                empty = Some(if self.ide.file_list_ready() {
                    "No matching files".into()
                } else {
                    "Listing files…".into()
                });
            }
        }
        if let Some(text) = symbols_text.filter(|t| !all || !t.trim().is_empty()) {
            let search = self.ide.workspace_symbols();
            let root = self.ide.workspace().map(|w| w.root().to_path_buf());
            if let Some(s) = search.filter(|s| s.query == text.trim()) {
                let note = palette::symbol_note(s);
                for (i, item) in s.items.iter().take(limit).enumerate() {
                    let mut detail = item.kind.to_owned();
                    if item.external {
                        detail.push_str(" · outside the workspace");
                    }
                    if let Some(class) = palette::symbol_class(item) {
                        detail.push_str(&format!(" · {class}"));
                    }
                    if let Some(note) = note {
                        detail.push_str(&format!(" · {note}"));
                    }
                    // Workspace files the way Quick Open shows them.
                    let shown = root
                        .as_ref()
                        .and_then(|r| item.path.strip_prefix(r).ok())
                        .unwrap_or(&item.path)
                        .display();
                    rows.push((
                        format!("{}  {shown}", item.name),
                        tag("Symbol", detail),
                        Row::Symbol(s.generation, i),
                    ));
                }
            }
            if !all {
                empty = palette::symbol_status(search, text.trim());
            }
        }
        if p.category().is_some()
            && let Some(text) = palette::handover(p.query(), workspace)
        {
            rows.push((
                text,
                "Search".into(),
                Row::Search(p.query().trim().to_owned()),
            ));
        }
        if all && rows.is_empty() {
            empty = Some("Type to search files, symbols and actions".into());
        }
        p.clamp(rows.len());

        let (label, hint) = {
            let (l, h) = p.label();
            (l.to_owned(), h.to_owned())
        };
        let mut outcome = Outcome::Stay;
        let modal = egui::Modal::new(egui::Id::unique("sorite-palette")).show(ctx, |ui| {
            ui.set_width(crate::style::sizes(ui.ctx()).dialog);
            if let Some(current) = p.category() {
                ui.horizontal(|ui| {
                    for c in &present {
                        let on = *c == current;
                        let r = ui.add(egui::Button::selectable(on, c.title()));
                        r.widget_info(|| WidgetInfo::labeled(Role::Tab, true, c.title()));
                        components::mark_selected(ui, &r, on);
                        if r.clicked() {
                            p.set_category(*c, now);
                        }
                    }
                    ui.weak("Tab switches");
                });
                // Tab and Shift+Tab move between categories.
                ui.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::SHIFT, Key::Tab) {
                        p.cycle_category(&present, -1, now);
                    } else if i.consume_key(egui::Modifiers::NONE, Key::Tab) {
                        p.cycle_category(&present, 1, now);
                    }
                });
            }
            let mut query = p.query().to_owned();
            let field = ui.add(
                egui::TextEdit::singleline(&mut query)
                    .hint_text(&hint)
                    .desired_width(f32::INFINITY),
            );
            field.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, &label);
                info.current_text_value = Some(query.clone());
                info
            });
            field.request_focus();
            if query != p.query() {
                p.set_query(&query, now);
            }
            // Keys are taken, so a dialog the choice opens this frame does
            // not see the same Enter.
            ui.input_mut(|i| {
                for (key, k) in [
                    (Key::ArrowUp, palette::Key::Up),
                    (Key::ArrowDown, palette::Key::Down),
                    (Key::PageUp, palette::Key::PageUp),
                    (Key::PageDown, palette::Key::PageDown),
                    (Key::Enter, palette::Key::Enter),
                    (Key::Escape, palette::Key::Escape),
                ] {
                    if outcome == Outcome::Stay && i.consume_key(egui::Modifiers::NONE, key) {
                        outcome = p.key(k, rows.len());
                    }
                }
            });
            egui::ScrollArea::vertical()
                .max_height(crate::style::sizes(ui.ctx()).list)
                .show(ui, |ui| {
                    // Set only when the category itself has no rows (the
                    // hand-over row may still be listed).
                    if let Some(text) = &empty {
                        ui.weak(text);
                    }
                    for (i, (text, detail, _)) in rows.iter().enumerate() {
                        let selected = i == p.selected;
                        let r = ui.add(
                            egui::Button::selectable(selected, text.as_str())
                                .right_text(detail.as_str()),
                        );
                        r.widget_info(|| {
                            WidgetInfo::selected(Role::ListBoxOption, true, selected, text)
                        });
                        if selected {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            outcome = Outcome::Chosen(i);
                        }
                    }
                });
        });
        if modal.should_close() && outcome == Outcome::Stay {
            outcome = Outcome::Closed;
        }
        match outcome {
            Outcome::Stay => self.shell.palette = Some(p),
            Outcome::Closed => {
                self.shell.palette = Some(p);
                self.close_palette();
            }
            Outcome::Chosen(i) => {
                self.shell.palette = Some(p);
                let row = rows.swap_remove(i).2;
                self.close_palette();
                match row {
                    Row::Command(id) => self.run_command(&id, ctx),
                    Row::File(path) => self.open_file(&path),
                    Row::Symbol(generation, index) => {
                        match self.ide.open_workspace_symbol(generation, index) {
                            Ok(events) => self.handle_ide_events(events),
                            Err(err) => self.notify(Notice::Warning(err)),
                        }
                    }
                    Row::Search(query) => self.search_for(&query),
                    Row::Setting(category, title) => {
                        self.dialog = Some(super::Dialog::Settings(Box::new(
                            ide_workbench::model::settings::Settings::open_at(
                                &self.ide, category, &title,
                            ),
                        )));
                    }
                }
            }
        }
    }

    /// Where commands are invoked from, for enablement.
    pub(super) fn command_scene(&self) -> Scene {
        let active = self.active();
        Scene {
            workspace: self.ide.workspace().is_some(),
            editor: active.is_some(),
            selection: active
                .and_then(|d| self.ide.document(d))
                .is_some_and(|d| !d.selection.is_empty()),
            explorer_file: false,
            explorer_folder: false,
        }
    }
}

/// A tab: its text on a selectable background, named for assistive
/// technology with `selected` (egui's selectable button reports a toggle).
fn tab_widget(
    ui: &mut egui::Ui,
    mut labels: Option<&mut Labels>,
    text: &str,
    name: &str,
    selected: bool,
    sense: Sense,
) -> egui::Response {
    let padding = ui.spacing().button_padding;
    // User text (a file name) is laid out by the editor view's layout;
    // fixed interface words by the toolkit.
    enum Text {
        User(Label),
        Ui(std::sync::Arc<egui::Galley>),
    }
    let text = match labels.as_deref_mut() {
        Some(labels) => {
            let color = ui.visuals().strong_text_color();
            Text::User(labels.lay(ui.ctx(), text, color, crate::style::sizes(ui.ctx()).max_tab))
        }
        None => Text::Ui(egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )),
    };
    let inner = match &text {
        Text::User(label) => Labels::size(ui.ctx(), label),
        Text::Ui(galley) => galley.size(),
    };
    let (rect, response) = ui.allocate_exact_size(inner + 2.0 * padding, sense);
    let visuals = ui.style().interact_selectable(&response, selected);
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 2.0, visuals.weak_bg_fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            2.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    match (text, labels) {
        (Text::User(label), Some(labels)) => {
            labels.paint(ui.painter(), rect.min + padding, &label);
        }
        (Text::Ui(galley), _) => {
            ui.painter()
                .galley(rect.min + padding, galley, visuals.text_color());
        }
        (Text::User(_), None) => unreachable!("laid out by labels"),
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Tab, true, name));
    components::mark_selected(ui, &response, selected);
    response
}

/// A status bar item: user text laid out by the editor view's layout, a
/// flat button when it runs a command.
fn label_button(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    text: &str,
    color: egui::Color32,
    button: bool,
) -> egui::Response {
    let label = labels.lay(ui.ctx(), text, color, ui.available_width().max(1.0));
    let padding = egui::vec2(ui.spacing().button_padding.x / 2.0, 1.0);
    let sense = if button {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) =
        ui.allocate_exact_size(Labels::size(ui.ctx(), &label) + 2.0 * padding, sense);
    if button && (response.hovered() || response.has_focus()) {
        let visuals = ui.style().interact(&response);
        ui.painter().rect_filled(rect, 2.0, visuals.weak_bg_fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            2.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    labels.paint(ui.painter(), rect.min + padding, &label);
    let role = if button { Role::Button } else { Role::Label };
    response.widget_info(|| WidgetInfo::labeled(role, true, text));
    response
}

/// AccessKit `selected` for a tab (egui reports `selected` as toggled).
/// egui keeps a panel's size in its memory; the model's layout is the
/// one of record, so a size that differs (another workspace's layout,
/// a reset) is dropped and the panel starts from the layout's size.
fn forget_stale_size(ui: &egui::Ui, salt: &str, want: f32, dock: Dock) {
    let id = ui.scope_id().with_salt(egui::IdSalt::new(salt));
    let Some(state) = egui::PanelState::load(ui.ctx(), id) else {
        return;
    };
    let size = match dock {
        Dock::Bottom => state.size().y,
        _ => state.size().x,
    };
    if (size - want).abs() >= 1.0 && !ui.ctx().input(|i| i.pointer.any_down()) {
        ui.ctx().data_mut(|d| d.remove::<egui::PanelState>(id));
    }
}

/// One activity bar (U6, U7). The left bar has the left tool window's
/// views at the top and the bottom dock's at its foot; the right bar
/// the right tool window's. A click on the bar itself (or Shift+F10 on
/// an entry's menu) chooses which views sit on it.
fn activity_bar(
    ui: &mut egui::Ui,
    layout: &ide_core::config::WorkbenchLayout,
    bars: &views::ActivityBars,
    side: Dock,
    avail: &dyn Fn(&str) -> bool,
    badge: &dyn Fn(&str) -> Option<(String, components::BadgeTone)>,
    actions: &mut Vec<ViewAction>,
) {
    let t = crate::style::tokens(ui.ctx());
    let fill = crate::style::colors(ui.ctx()).rail;
    let right = side == Dock::Right;
    let panel = if right {
        egui::Panel::right("rail-right")
    } else {
        egui::Panel::left("rail-left")
    };
    let shown_in = |dock| {
        views::dock_visible(layout, dock)
            .then(|| views::active_in(layout, dock, avail))
            .flatten()
    };
    panel
        .resizable(false)
        .exact_size(t.sizes.activity_bar)
        .frame(egui::Frame::side_top_panel(ui.style()).fill(fill))
        .show(ui, |ui| {
            let background = ui.interact(
                ui.max_rect(),
                ui.scope_id().with("bar-menu"),
                Sense::click(),
            );
            let mut entry = |ui: &mut egui::Ui, v: views::ViewDef, dock| {
                let selected = shown_in(dock) == Some(v.id);
                let b = badge(v.id);
                let b = b.as_ref().map(|(text, tone)| (text.as_str(), *tone));
                if let Some(a) = rail_button(ui, v, selected, right, b) {
                    actions.push(a);
                }
            };
            ui.vertical_centered(|ui| {
                let groups: [(&[views::ViewDef], Dock); 2] = if right {
                    [(&bars.right, Dock::Right), (&[], Dock::Bottom)]
                } else {
                    [(&bars.left, Dock::Left), (&bars.bottom, Dock::Bottom)]
                };
                for v in groups[0].0 {
                    entry(ui, *v, groups[0].1);
                }
                let foot = groups[1].0;
                if !foot.is_empty() {
                    // The bottom group sits at the bar's foot.
                    let step = t.sizes.activity_bar - t.spacing.m + ui.spacing().item_spacing.y;
                    let gap = ui.available_height() - step * foot.len() as f32;
                    if gap > 0.0 {
                        ui.add_space(gap);
                    }
                    for v in foot {
                        entry(ui, *v, groups[1].1);
                    }
                }
            });
            let docks: &[Dock] = if right {
                &[Dock::Right]
            } else {
                &[Dock::Left, Dock::Bottom]
            };
            components::context_menu(ui, &background, |ui| {
                for dock in docks {
                    for v in views::views_in(layout, *dock, avail) {
                        let mut on = views::on_bar(layout, v.id);
                        if ui.checkbox(&mut on, v.title).changed() {
                            actions.push(ViewAction::Bar(v.id, on));
                            ui.close();
                        }
                    }
                }
            });
        });
}

fn rail_button(
    ui: &mut egui::Ui,
    v: views::ViewDef,
    shown: bool,
    right: bool,
    badge: Option<(&str, components::BadgeTone)>,
) -> Option<ViewAction> {
    let response =
        components::activity_button_toned(ui, icons::of_view(&v), v.title, shown, badge, right);
    let mut action = None;
    if response.clicked() {
        action = Some(ViewAction::Toggle(v.id));
    }
    components::context_menu(ui, &response, |ui| {
        if let Some(a) = view_menu(ui, v.id) {
            action = Some(a);
        }
        if ui.button("Remove from Activity Bar").clicked() {
            action = Some(ViewAction::Bar(v.id, false));
            ui.close();
        }
    });
    action
}

/// Move to another dock, reorder, hide (the WebView's view menu).
fn view_menu(ui: &mut egui::Ui, id: &'static str) -> Option<ViewAction> {
    let mut action = None;
    for (dock, name) in [
        (Dock::Left, "Move to Left Side"),
        (Dock::Right, "Move to Right Side"),
        (Dock::Bottom, "Move to Bottom Panel"),
    ] {
        if ui.button(name).clicked() {
            action = Some(ViewAction::Move(id, dock));
            ui.close();
        }
    }
    if ui.button("Move Up").clicked() {
        action = Some(ViewAction::Reorder(id, -1));
        ui.close();
    }
    if ui.button("Move Down").clicked() {
        action = Some(ViewAction::Reorder(id, 1));
        ui.close();
    }
    if ui.button("Hide").clicked() {
        action = Some(ViewAction::Hide(id));
        ui.close();
    }
    action
}

/// Buttons of the project tool window's toolbar.
const TOOLBAR_BUTTONS: usize = 6;

/// Where a view's own controls go in its tool window header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderPart {
    /// The compact toolbar, right to left (the first item is rightmost).
    Toolbar,
    /// The top of the header's menu: every toolbar command again, so a
    /// narrow tool window that has no room for its toolbar loses nothing.
    Menu,
}

fn view_header(
    ui: &mut egui::Ui,
    id: &'static str,
    dock: Dock,
    own_toolbar: bool,
    crumbs: Option<&[ide_workbench::model::frames::Crumb]>,
    tools: &mut dyn FnMut(&mut egui::Ui, HeaderPart),
) -> Option<ViewAction> {
    let title = views::view_def(id).map_or(id, |v| v.title);
    let mut action = None;
    let toolbar = |ui: &mut egui::Ui| {
        // A view with its own toolbar has Close in its menu, as in the
        // prototype, so the toolbar fits the default width.
        if !own_toolbar && icons::button(ui, Icon::Close, "Close side bar").clicked() {
            action = Some(ViewAction::CloseDock(dock));
        }
        let more = icons::button(ui, Icon::More, &format!("{title} view actions"));
        egui::Popup::menu(&more).show(|ui| {
            tools(ui, HeaderPart::Menu);
            if own_toolbar {
                ui.separator();
                if ui.button("Close Side Bar").clicked() {
                    action = Some(ViewAction::CloseDock(dock));
                    ui.close();
                }
                ui.separator();
            }
            if let Some(a) = view_menu(ui, id) {
                action = Some(a);
            }
        });
        tools(ui, HeaderPart::Toolbar);
    };
    // A page shown over the view's own (frame replacement): the
    // breadcrumb names the way back in place of the title.
    match crumbs {
        Some(crumbs) if crumbs.len() > 1 => {
            let (back, ()) = components::frame_header(ui, crumbs, toolbar);
            if let Some(depth) = back {
                action = Some(ViewAction::Back(id, depth));
            }
        }
        _ => components::tool_window_header(ui, title, toolbar),
    }
    action
}

pub(super) fn panel_tabs(
    ui: &mut egui::Ui,
    listed: &[views::ViewDef],
    shown: &str,
) -> Option<ViewAction> {
    let mut action = None;
    // The dock's tabs are its tool window header: the header's height.
    let height = style::sizes(ui.ctx()).panel_header;
    let row = egui::vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(
        row,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            // The tabs have the room the two buttons leave, and scroll in
            // it when the dock is narrow. The shown one is brought into
            // view when it or the room changes, not while the person
            // scrolls.
            let (button, gap) = {
                let t = style::tokens(ui.ctx());
                (t.sizes.icon_button, ui.spacing().item_spacing.x)
            };
            let room = (ui.available_width() - 2.0 * (button + gap)).max(0.0);
            let seen = ui.scope_id().with("sorite-shown-panel-tab");
            let new = (views::view_def(shown).map(|v| v.id), room);
            let reveal = ui.data_mut(|d| {
                let before = d.get_temp::<(Option<&'static str>, f32)>(seen);
                d.insert_temp(seen, new);
                before != Some(new)
            });
            egui::ScrollArea::horizontal()
                .id_salt("panel-tabs")
                .content_margin(0.0)
                .max_width(room)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    for v in listed {
                        let selected = v.id == shown;
                        let r = tab_widget(ui, None, v.title, v.title, selected, Sense::click());
                        if selected && reveal || r.gained_focus() {
                            // egui adds the gap between items around it,
                            // which would push the first tab inwards.
                            ui.scroll_to_rect(r.rect.shrink2(egui::vec2(gap, 0.0)), None);
                        }
                        if r.clicked() {
                            action = Some(ViewAction::Show(v.id));
                        }
                        components::context_menu(ui, &r, |ui| {
                            if let Some(a) = view_menu(ui, v.id) {
                                action = Some(a);
                            }
                        });
                    }
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::button(ui, Icon::Close, "Close panel").clicked() {
                    action = Some(ViewAction::CloseDock(Dock::Bottom));
                }
                // The shown view's menu, as a side tool window's header has.
                if let Some(v) = listed.iter().find(|v| v.id == shown) {
                    let more = icons::button(ui, Icon::More, &format!("{} view actions", v.title));
                    egui::Popup::menu(&more).show(|ui| {
                        if let Some(a) = view_menu(ui, v.id) {
                            action = Some(a);
                        }
                    });
                }
            });
        },
    );
    action
}
