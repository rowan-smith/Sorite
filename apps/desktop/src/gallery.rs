//! The component gallery (UI-003): every shared component on one page,
//! in the current theme, for developers (`sorite --gallery` in a debug
//! build) and for the gallery snapshots and component tests. Its data is
//! made up by design and never reaches a workspace: the gallery opens no
//! folder and runs no command; a control's result is shown as text.

use eframe::egui;
use ide_workbench::model::components::{Action, Progress, Splitter, ViewState};
use ide_workbench::model::icons::Icon;

use crate::components::{self, Level, SearchOptions, ToolItem};
use crate::style;

/// Entries the gallery's list setting may hold.
const MAX_LIST: usize = 8;

/// The gallery's own state.
#[derive(Debug)]
pub struct Gallery {
    pub search: String,
    pub options: SearchOptions,
    pub pinned: bool,
    pub selected_tool: usize,
    pub split: f32,
    pub switch: bool,
    pub choice: usize,
    pub number: f64,
    pub text: String,
    pub path: String,
    pub list: Vec<String>,
    pub binding: Option<String>,
    pub cell: (usize, usize),
    pub dialog_open: bool,
    /// What the last control did, for the person trying it.
    pub last: String,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            search: String::new(),
            options: SearchOptions::default(),
            pinned: false,
            selected_tool: 0,
            split: 260.0, // not a size: sample value
            switch: true,
            choice: 0,
            number: 13.0, // not a size: sample value
            text: String::new(),
            path: String::new(),
            list: vec!["target".into()],
            binding: Some("Ctrl+Shift+F5".into()),
            cell: (0, 0),
            dialog_open: false,
            last: String::new(),
        }
    }
}

/// Rows of the gallery's grid: enough to show that only visible rows
/// are built.
pub const GRID_ROWS: usize = 1_000_000;

pub fn show(ui: &mut egui::Ui, g: &mut Gallery) {
    let space = style::spacing(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("gallery")
        .show(ui, |ui| {
            ui.heading("Component gallery");
            ui.label(format!(
                "Last action: {}",
                if g.last.is_empty() { "none" } else { &g.last }
            ));
            ui.add_space(space.m);

            components::tool_window_header(ui, "Tool window", |ui| {
                if crate::icons::button(ui, Icon::Close, "Close tool window").clicked() {
                    g.last = "close tool window".into();
                }
                components::icon_toggle(ui, Icon::Pin, "Pin tool window", &mut g.pinned);
            });
            ui.separator();

            ui.horizontal(|ui| {
                for (i, (icon, name, badge)) in [
                    (Icon::Folder, "Project", None),
                    (Icon::Search, "Search", None),
                    (Icon::Problems, "Problems", Some("12")),
                ]
                .into_iter()
                .enumerate()
                {
                    let r =
                        components::activity_button(ui, icon, name, g.selected_tool == i, badge);
                    if r.clicked() {
                        g.selected_tool = i;
                    }
                    components::context_menu(ui, &r, |ui| {
                        if ui.button("Hide").clicked() {
                            g.last = format!("hide {name}");
                            ui.close();
                        }
                    });
                }
            });

            let items = [
                ToolItem {
                    icon: Icon::Play,
                    name: "Run",
                    shortcut: Some("Shift+F10"),
                    priority: 9,
                    enabled: true,
                },
                ToolItem {
                    icon: Icon::Bug,
                    name: "Debug",
                    shortcut: Some("F5"),
                    priority: 9,
                    enabled: true,
                },
                ToolItem {
                    icon: Icon::Box,
                    name: "Build",
                    shortcut: None,
                    priority: 5,
                    enabled: true,
                },
                ToolItem {
                    icon: Icon::Check,
                    name: "Test",
                    shortcut: None,
                    priority: 5,
                    enabled: true,
                },
                ToolItem {
                    icon: Icon::Stop,
                    name: "Stop",
                    shortcut: None,
                    priority: 7,
                    enabled: false,
                },
            ];
            if let Some(i) = components::toolbar(ui, "gallery", &items) {
                g.last = items[i].name.to_lowercase();
            }

            components::search_input(ui, &mut g.search, "Search text", "Search", &mut g.options);

            for state in [
                ViewState::Loading {
                    what: "history".into(),
                },
                ViewState::Empty {
                    message: "No problems found.".into(),
                    action: None,
                },
                ViewState::Error {
                    message: "The search could not run: the pattern is not valid.".into(),
                    action: Some(Action::new("gallery.retry", "Edit Pattern")),
                },
                ViewState::Unavailable {
                    reason: "Open a folder to search it.".into(),
                    action: Some(Action::new("workspace.openFolder", "Open Folder…")),
                },
            ] {
                if let Some(command) = components::state(ui, &state) {
                    g.last = command;
                }
            }

            for p in [
                Progress {
                    title: "Indexing".into(),
                    fraction: Some(0.42), // not a size: sample value
                    cancel: Some(Action::new("gallery.cancel", "Cancel")),
                },
                Progress {
                    title: "Starting the language server".into(),
                    fraction: None,
                    cancel: None,
                },
            ] {
                if let Some(command) = components::progress(ui, &p) {
                    g.last = command;
                }
            }

            for (level, text) in [
                (Level::Info, "Rust analysis is ready."),
                (Level::Warning, "This folder is in restricted mode."),
                (Level::Error, "The build failed."),
            ] {
                if let Some(choice) = components::notification(ui, level, "", text, None, &["Show"])
                {
                    g.last = match choice {
                        Some(_) => format!("show: {text}"),
                        None => format!("dismiss: {text}"),
                    };
                }
            }

            ui.separator();
            components::setting_toggle(ui, "Format on save", &mut g.switch);
            components::setting_select(
                ui,
                "Theme",
                &mut g.choice,
                &["Sorite Dark", "Sorite Light"],
            );
            let font_range = 6.0..=72.0; // not a size: the setting's range
            components::setting_number(ui, "Font size", &mut g.number, font_range);
            components::setting_text(ui, "Ruler columns", &mut g.text);
            if components::setting_path(ui, "Java home", &mut g.path) {
                g.last = "browse".into();
            }
            components::setting_list(ui, "Excluded folders", &mut g.list, MAX_LIST);
            if components::key_binding(ui, "Run", &mut g.binding) {
                g.last = format!("binding {}", g.binding.as_deref().unwrap_or("cleared"));
            }

            ui.separator();
            if ui.button("Open Dialog…").clicked() {
                g.dialog_open = true;
            }

            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(g.split, style::sizes(ui.ctx()).list_short),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(rect, 0.0, style::colors(ui.ctx()).panel);
            let s = style::sizes(ui.ctx());
            if let Some(size) = components::splitter(
                ui,
                ui.make_persistent_id("gallery-splitter"),
                "Resize gallery panel",
                rect,
                components::Grows::Right,
                Splitter {
                    size: g.split,
                    min: s.side_min,
                    max: s.side_max,
                },
            ) {
                g.split = size;
            }

            ui.allocate_ui(egui::vec2(ui.available_width(), s.list), |ui| {
                let columns = [
                    ("Row", s.field_narrow),
                    ("Name", s.field),
                    ("Value", s.field_narrow),
                ];
                components::grid(
                    ui,
                    "Results",
                    &columns,
                    GRID_ROWS,
                    &mut g.cell,
                    |r, c| match c {
                        0 => (r + 1).to_string(),
                        1 => format!("item {r}"),
                        _ => (r % 7).to_string(),
                    },
                );
            });
        });

    if g.dialog_open {
        let mut close = false;
        let response = components::dialog(
            ui.ctx(),
            egui::Id::unique("gallery-dialog"),
            "Rename",
            |ui| {
                ui.label("New name:");
                let r = ui.text_edit_singleline(&mut g.text);
                if !ui.ctx().memory(|m| m.focused().is_some()) {
                    r.request_focus();
                }
                r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            },
            |ui| {
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                if ui.button("Rename").clicked() {
                    close = true;
                }
            },
        );
        if close || response.escape || response.inner {
            g.dialog_open = false;
        }
    }
}
