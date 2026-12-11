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
use ide_workbench::model::focus::Region;
use ide_workbench::model::palette::{self, Mode, Outcome, Palette};
use ide_workbench::model::shell::{ShellRun, offered};
use ide_workbench::model::status;
use ide_workbench::model::views::{self, Dock, VIEWS};

use super::{AxiomApp, NameKind};
use crate::explorer::{self, ExplorerAction};
use crate::labels::Labels;
use crate::style;
use ide_editor_view::Label;
use ide_workbench::model::explorer::Key as TreeKey;

/// Views the native workbench draws so far; the others arrive with their
/// packages (outline NF-014, development environment
/// NF-023, Markdown preview NF-021) and are not offered until then.
pub(super) const NATIVE_VIEWS: &[&str] = &[
    "explorer",
    "history",
    "search",
    "debug",
    "ai",
    "problems",
    "locations",
    "tasks",
    "terminal",
    "output",
];

/// Width of a rail.
const RAIL: f32 = 40.0;

/// Splitter ranges (the WebView workbench's).
const SIDE_RANGE: (f32, f32) = (120.0, 800.0);
const PANEL_RANGE: (f32, f32) = (60.0, 1200.0);

/// A tab being dragged: its group and document.
#[derive(Debug, Clone, Copy)]
struct TabDrag {
    group: usize,
    doc: DocumentId,
}

/// What a tab strip asks for.
enum TabAction {
    Activate(usize, DocumentId),
    Close(usize, DocumentId),
    Pin(usize, DocumentId, bool),
    Split(DocumentId),
    Reorder(usize, DocumentId, DocumentId),
    Move(TabDrag, usize, Option<usize>),
}

/// What a view header or rail asks for.
enum ViewAction {
    Toggle(&'static str),
    Show(&'static str),
    Move(&'static str, Dock),
    Reorder(&'static str, isize),
    Hide(&'static str),
    CloseDock(Dock),
}

impl AxiomApp {
    /// Frontend capabilities the core's view conditions ask about.
    /// Local history is drawn natively (NF-012). The AI view is always
    /// offered: without a provider it explains the setup (as the
    /// WebView's does).
    fn has_capability(&self, name: &str) -> bool {
        matches!(name, "ai" | "localHistory")
    }

    /// The views this window can show now, in the default order.
    pub(super) fn available_views(&self) -> HashSet<&'static str> {
        VIEWS
            .iter()
            .map(|v| v.id)
            .filter(|id| NATIVE_VIEWS.contains(id))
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
        let available = self.available_views();
        let open: HashSet<PathBuf> = self.ide.documents().map(|d| d.path.clone()).collect();
        let before = self.active();
        let run = self
            .shell
            .run(id, &|v| available.contains(v), &|p| open.contains(p));
        match run {
            ShellRun::NotShell => return false,
            ShellRun::Done | ShellRun::Nothing => {}
            ShellRun::Reopen(path) => self.open_file(&path),
            ShellRun::FocusView(view) => {
                if view == "search" {
                    self.search.focus = true;
                }
            }
            ShellRun::SymbolPicker => self.open_quick_open("#"),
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
        if let Err(err) = self.ide.request_file_list() {
            self.notify(Notice::Error(err.to_string()));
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
        egui::Panel::top("menu").show(ui, |ui| {
            ui.horizontal(|ui| {
                self.menu_bar(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.run_toolbar(ui);
                });
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));

        let layout = self.shell.layout().clone();
        let zen = layout.zen;
        let mut actions = Vec::new();
        for dock in [Dock::Left, Dock::Right] {
            let listed = views::views_in(&layout, dock, &avail);
            if zen || listed.is_empty() {
                continue;
            }
            let shown = views::dock_visible(&layout, dock)
                .then(|| views::active_in(&layout, dock, &avail))
                .flatten();
            let panel = match dock {
                Dock::Left => egui::Panel::left("rail-left"),
                _ => egui::Panel::right("rail-right"),
            };
            panel.resizable(false).exact_size(RAIL).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    for v in &listed {
                        if let Some(a) = rail_button(ui, v.id, v.title, shown == Some(v.id)) {
                            actions.push(a);
                        }
                    }
                });
            });
        }

        let shown = self.shell.views.frame(&layout, &avail);
        for s in &shown {
            if s.build && s.id == "ai" {
                self.ai.load_history(&self.ide);
            }
            if s.build && matches!(s.id, "tasks" | "debug") {
                self.discover_tasks();
            }
            if s.id == "output" && (s.build || s.refresh) {
                self.output.pull(&self.ide);
            }
        }
        for dock in [Dock::Left, Dock::Right, Dock::Bottom] {
            let Some(s) = shown.iter().find(|s| s.dock == dock) else {
                continue;
            };
            let (salt, want, range) = match dock {
                Dock::Left => ("dock-left", layout.sidebar_width as f32, SIDE_RANGE),
                Dock::Right => ("dock-right", layout.right_width as f32, SIDE_RANGE),
                Dock::Bottom => ("dock-bottom", layout.panel_height as f32, PANEL_RANGE),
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
                    if dock == Dock::Bottom {
                        if let Some(a) = panel_tabs(ui, &listed, s.id) {
                            actions.push(a);
                        }
                    } else if let Some(a) = view_header(ui, s.id, dock) {
                        actions.push(a);
                    }
                    ui.separator();
                    self.render_view(s.id, ui);
                });
            let got = match dock {
                Dock::Bottom => response.response.rect.height(),
                _ => response.response.rect.width(),
            };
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
        egui::CentralPanel::default().show(ui, |ui| self.editor_area(ui));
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
            ViewAction::Toggle(id) => self.shell.toggle_view(id, avail),
            ViewAction::Show(id) => self.shell.show_view(id),
            ViewAction::Move(id, dock) => self.shell.move_view(id, dock),
            ViewAction::Reorder(id, delta) => self.shell.reorder_view(id, delta, avail),
            ViewAction::Hide(id) => self.hide_view(id),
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
            "ai" => {
                if self.agent.open {
                    self.agent_panel(ui);
                } else {
                    self.ai_panel(ui);
                }
            }
            "problems" => self.problems_panel(ui),
            "locations" => self.references_panel(ui),
            "tasks" => self.tasks_panel(ui),
            "terminal" => self.terminal_panel(ui),
            "output" => self.output_view(ui),
            "history" => self.history_view(ui),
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
        let theme = self.ide.theme().app.clone();
        egui::ScrollArea::vertical()
            .id_salt("output")
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in self.output.lines() {
                    use ide_core::output::OutputLevel;
                    let color = match line.level {
                        OutputLevel::Error | OutputLevel::Stderr => Some(style::color(theme.error)),
                        OutputLevel::Warning => Some(style::color(theme.accent)),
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

    fn explorer_view(&mut self, ui: &mut egui::Ui) {
        if self.ide.roots().is_empty() {
            ui.weak("Open a folder to see its files.");
            return;
        }
        self.explorer.retain_roots(&self.ide);
        for (root, node) in self.explorer.refresh(&self.ide) {
            if let Err(err) = self.ide.expand_root_directory(root, node) {
                log::debug!("directory listing deferred: {err}");
            }
        }
        let roots = ide_workbench::model::explorer::root_rows(&self.ide);
        let title = ide_workbench::model::roots::workspace_title(&roots, None);
        let first = TreeKey::new(roots[0].id, "");
        let mut header_action = None;
        ui.horizontal(|ui| {
            let color = ui.visuals().strong_text_color();
            self.labels.show(ui, &title, color);
            let file = ui.small_button("+").on_hover_text("New File…");
            file.widget_info(|| WidgetInfo::labeled(Role::Button, true, "New File…"));
            if file.clicked() {
                header_action = Some(NameKind::NewFile);
            }
            let folder = ui.small_button("+ Folder").on_hover_text("New Folder…");
            folder.widget_info(|| WidgetInfo::labeled(Role::Button, true, "New Folder…"));
            if folder.clicked() {
                header_action = Some(NameKind::NewFolder);
            }
        });
        let theme = self.ide.theme().clone();
        let vcs_color = move |change: &str| match change {
            "added" | "untracked" => style::color(theme.editor.info),
            "deleted" | "conflicted" => style::color(theme.app.error),
            "ignored" => style::color(theme.app.text_muted),
            _ => style::color(theme.editor.warning),
        };
        let active = self.active();
        let actions = explorer::show(
            ui,
            &self.ide,
            &mut self.explorer,
            &mut self.labels,
            active,
            &vcs_color,
        );
        if let Some(kind) = header_action
            && let Some(dir) = first.to_local(&self.ide)
        {
            self.ask_name(kind, dir);
        }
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
                ExplorerAction::CopyPath(key) => {
                    let text = ide_workbench::model::files::place_text(&self.ide, &key);
                    ui.ctx().copy_text(text);
                }
            }
        }
    }

    /// A workspace folder's own menu item (multi-root). Grants are
    /// confirmed first; revocations, order and removal apply at once.
    fn root_action(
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

    /// Build, test and debug, bound to the existing commands.
    fn run_toolbar(&mut self, ui: &mut egui::Ui) {
        if self.ide.workspace().is_none() {
            return;
        }
        let live = self
            .ide
            .debug_session()
            .is_some_and(|s| s.state().is_live());
        let titles: std::collections::HashMap<String, (String, Option<String>)> = self
            .ide
            .commands()
            .iter()
            .map(|c| (c.id.clone(), (c.title.clone(), c.shortcut.clone())))
            .collect();
        let mut run = None;
        // Right to left: the last button first.
        let mut button = |ui: &mut egui::Ui, id: &str, text: &str, enabled: bool| {
            let (title, shortcut) = titles.get(id).cloned().unwrap_or_default();
            let hover = match shortcut {
                Some(s) => format!("{title} ({s})"),
                None => title,
            };
            let response = ui
                .add_enabled(enabled, egui::Button::new(text))
                .on_hover_text(&hover);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &hover));
            if response.clicked() {
                run = Some(id.to_owned());
            }
        };
        if live {
            button(ui, ids::DEBUG_STOP, "Stop", true);
            button(ui, ids::DEBUG_PAUSE, "Pause", true);
        }
        button(
            ui,
            ids::DEBUG_START,
            if live { "Continue" } else { "Debug" },
            true,
        );
        button(ui, ids::TEST_TASK, "Test", true);
        button(ui, ids::BUILD_TASK, "Build", true);
        if let Some(id) = run {
            self.run_command(&id, &ui.ctx().clone());
        }
    }

    /// The core's status items in its order; clicking one runs its
    /// command.
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let entries = status::entries(&self.ide, self.active());
        let theme = self.ide.theme().app.clone();
        let mut run = None;
        let labels = &mut self.labels;
        let mut item = |ui: &mut egui::Ui, e: &status::Entry| {
            let color = if e.problem {
                style::color(theme.error)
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
        ui.horizontal(|ui| {
            if self.ide.workspace().is_none() {
                ui.label("No folder open");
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
            gui.separator();
            panes.push((g, gui.available_rect_before_wrap()));
        }
        for action in actions {
            self.tab_action(action);
        }
        panes
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui, group: usize) -> Vec<TabAction> {
        let mut actions = Vec::new();
        let g = self.shell.groups.groups[group].clone();
        ui.horizontal(|ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("tabs", group))
                .max_width(ui.available_width() - 28.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for doc in &g.tabs {
                            let Some(d) = self.ide.document(*doc) else {
                                continue;
                            };
                            let pinned = g.pinned.contains(doc);
                            let dirty = d.is_dirty();
                            let name = d.file_name();
                            let path = d.path.display().to_string();
                            let selected = g.active == Some(*doc);
                            let label = format!(
                                "{name}{}{}",
                                if pinned { " (pinned)" } else { "" },
                                if dirty { " •" } else { "" }
                            );
                            let a11y = format!(
                                "{name}{}{}",
                                if dirty { ", modified" } else { "" },
                                if pinned { ", pinned" } else { "" }
                            );
                            let labels = &mut self.labels;
                            let response = tab_widget(
                                ui,
                                Some(&mut *labels),
                                &label,
                                &a11y,
                                selected,
                                Sense::click_and_drag(),
                            );
                            let response = response.on_hover_ui(|ui| {
                                labels.show(ui, &path, ui.visuals().text_color());
                            });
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
                            if response.clicked() {
                                actions.push(TabAction::Activate(group, *doc));
                            }
                            if response.middle_clicked() {
                                actions.push(TabAction::Close(group, *doc));
                            }
                            response.context_menu(|ui| {
                                if ui.button(if pinned { "Unpin" } else { "Pin" }).clicked() {
                                    actions.push(TabAction::Pin(group, *doc, !pinned));
                                    ui.close();
                                }
                                if ui.button("Split Right").clicked() {
                                    actions.push(TabAction::Split(*doc));
                                    ui.close();
                                }
                                if ui.button("Close").clicked() {
                                    actions.push(TabAction::Close(group, *doc));
                                    ui.close();
                                }
                            });
                            let close = ui.small_button("×").on_hover_text(format!("Close {name}"));
                            close.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, format!("Close {name}"))
                            });
                            if close.clicked() {
                                actions.push(TabAction::Close(group, *doc));
                            }
                        }
                    });
                });
            // Every tab, also those scrolled out of sight.
            let all = egui::containers::menu::MenuButton::new("Tabs").ui(ui, |ui| {
                for doc in &g.tabs {
                    if let Some(d) = self.ide.document(*doc)
                        && ui.button(d.file_name()).clicked()
                    {
                        actions.push(TabAction::Activate(group, *doc));
                        ui.close();
                    }
                }
            });
            all.0
                .widget_info(|| WidgetInfo::labeled(Role::Button, true, "Open editors"));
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

    fn tab_action(&mut self, action: TabAction) {
        match action {
            TabAction::Activate(group, doc) => {
                self.shell.groups.focus_group(group);
                self.shell.open(doc);
                self.views.entry(doc).or_default().focus_pane(group);
            }
            TabAction::Close(group, doc) => self.close_tab(group, doc, false),
            TabAction::Pin(group, doc, pinned) => self.shell.groups.pin(group, &doc, pinned),
            TabAction::Split(doc) => {
                if self.shell.groups.split(doc) {
                    let group = self.shell.groups.active;
                    self.shell.focus.focus(Region::Editors(group));
                    self.views.entry(doc).or_default().focus_pane(group);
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
            && let Err(err) = self.ide.request_workspace_symbols(&text)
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
        }
        let mut rows: Vec<(String, String, Row)> = Vec::new();
        let mut empty: Option<String> = None;
        match p.mode() {
            Mode::Commands => {
                let scene = self.command_scene();
                let registry = self.ide.commands();
                let listed = wb_commands::listed_in(registry.iter(), MenuLocation::Palette);
                for c in wb_commands::filter(listed, p.query()) {
                    if !wb_commands::enabled_in(c, &scene) {
                        continue;
                    }
                    rows.push((
                        c.title.clone(),
                        c.shortcut.clone().unwrap_or_default(),
                        Row::Command(c.id.clone()),
                    ));
                }
                if rows.is_empty() {
                    empty = Some("No matching commands".into());
                }
            }
            Mode::Files(text) => {
                let root = self.ide.workspace().map(|w| w.root().to_path_buf());
                for path in self.ide.quick_open(text, palette::LIMIT) {
                    let shown = root
                        .as_ref()
                        .and_then(|r| path.strip_prefix(r).ok())
                        .unwrap_or(&path)
                        .display()
                        .to_string();
                    rows.push((shown, String::new(), Row::File(path)));
                }
                if rows.is_empty() {
                    empty = Some(if self.ide.file_list_ready() {
                        "No matching files".into()
                    } else {
                        "Listing files…".into()
                    });
                }
            }
            Mode::Symbols(text) => {
                let search = self.ide.workspace_symbols();
                if let Some(s) = search.filter(|s| s.query == text) {
                    for (i, item) in s.items.iter().take(palette::LIMIT).enumerate() {
                        let mut detail = item.kind.to_owned();
                        if item.external {
                            detail.push_str(" · outside the workspace");
                        }
                        rows.push((
                            format!("{}  {}", item.name, item.path.display()),
                            detail,
                            Row::Symbol(s.generation, i),
                        ));
                    }
                }
                empty = palette::symbol_status(search, text);
            }
            Mode::Choose(_) => {}
        }
        p.clamp(rows.len());

        let (label, hint) = {
            let (l, h) = p.label();
            (l.to_owned(), h.to_owned())
        };
        let mut outcome = Outcome::Stay;
        let modal = egui::Modal::new(egui::Id::unique("sorite-palette")).show(ctx, |ui| {
            ui.set_width(560.0);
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
                .max_height(360.0)
                .show(ui, |ui| {
                    if let Some(text) = &empty
                        && rows.is_empty()
                    {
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
            Text::User(labels.lay(ui.ctx(), text, color, MAX_TAB_WIDTH))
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
    mark_selected(ui, &response, selected);
    response
}

/// Widest tab title, in points: a longer one ends in an ellipsis.
pub(super) const MAX_TAB_WIDTH: f32 = 240.0;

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
fn mark_selected(ui: &egui::Ui, response: &egui::Response, selected: bool) {
    ui.ctx()
        .accesskit_node_builder(response.id, |b| b.set_selected(selected));
}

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

fn rail_button(
    ui: &mut egui::Ui,
    id: &'static str,
    title: &str,
    shown: bool,
) -> Option<ViewAction> {
    let size = egui::vec2(RAIL - 8.0, RAIL - 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Tab, true, title));
    mark_selected(ui, &response, shown);
    let visuals = ui.style().interact_selectable(&response, shown);
    if shown || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            4.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    paint_icon(
        ui.painter(),
        rect.shrink(8.0),
        id,
        title,
        visuals.fg_stroke.color,
    );
    let response = response.on_hover_text(title);
    let mut action = None;
    if response.clicked() {
        action = Some(ViewAction::Toggle(id));
    }
    response.context_menu(|ui| {
        if let Some(a) = view_menu(ui, id) {
            action = Some(a);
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

fn view_header(ui: &mut egui::Ui, id: &'static str, dock: Dock) -> Option<ViewAction> {
    let title = views::view_def(id).map_or(id, |v| v.title);
    let mut action = None;
    ui.horizontal(|ui| {
        ui.strong(title.to_uppercase());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = ui.small_button("×").on_hover_text("Close side bar");
            close.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close side bar"));
            if close.clicked() {
                action = Some(ViewAction::CloseDock(dock));
            }
            let (more, _) = egui::containers::menu::MenuButton::new("...").ui(ui, |ui| {
                if let Some(a) = view_menu(ui, id) {
                    action = Some(a);
                }
            });
            more.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, format!("{title} view actions"))
            });
        });
    });
    action
}

fn panel_tabs(
    ui: &mut egui::Ui,
    listed: &[&'static views::ViewDef],
    shown: &str,
) -> Option<ViewAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        for v in listed {
            let selected = v.id == shown;
            let r = tab_widget(ui, None, v.title, v.title, selected, Sense::click());
            if r.clicked() {
                action = Some(ViewAction::Show(v.id));
            }
            r.context_menu(|ui| {
                if let Some(a) = view_menu(ui, v.id) {
                    action = Some(a);
                }
            });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = ui.small_button("×").on_hover_text("Close panel");
            close.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close panel"));
            if close.clicked() {
                action = Some(ViewAction::CloseDock(Dock::Bottom));
            }
        });
    });
    action
}

/// The WebView's rail icons, drawn as strokes; other views show their
/// initial.
fn paint_icon(painter: &egui::Painter, r: egui::Rect, id: &str, title: &str, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.6, color);
    let p = |x: f32, y: f32| egui::pos2(r.min.x + r.width() * x, r.min.y + r.height() * y);
    let line = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    match id {
        "explorer" => line(&[
            (0.0, 0.1),
            (0.4, 0.1),
            (0.5, 0.25),
            (1.0, 0.25),
            (1.0, 0.95),
            (0.0, 0.95),
            (0.0, 0.1),
        ]),
        "search" => {
            painter.circle_stroke(p(0.42, 0.42), r.width() * 0.32, stroke);
            line(&[(0.66, 0.66), (1.0, 1.0)]);
        }
        "debug" => line(&[(0.2, 0.05), (0.2, 0.95), (0.95, 0.5), (0.2, 0.05)]),
        "ai" => line(&[
            (0.0, 0.05),
            (1.0, 0.05),
            (1.0, 0.7),
            (0.3, 0.7),
            (0.0, 0.95),
            (0.0, 0.05),
        ]),
        _ => {
            let initial = title.chars().next().unwrap_or('?').to_string();
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                initial,
                egui::FontId::proportional(r.height()),
                color,
            );
        }
    }
}
