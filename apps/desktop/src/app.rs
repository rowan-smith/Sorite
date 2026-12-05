//! Application shell: layout, menus, tabs, dialogs and status bar.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, RichText};
use ide_ai::host::ContextRequest;
use ide_ai::registry::{AiRegistry, Purpose, default_factory};
use ide_ai::service::{AiJobId, AiService, Prepared, SchedulerLimits};
use ide_ai::{AiAction, AiError, AiEvent};
use ide_core::commands::ids;
use ide_core::config::ConfigPaths;
use ide_core::documents::{DiskState, DocumentId, ExternalVersion, SaveError, Severity};
use ide_core::extensions::ExtensionState;
use ide_core::languages::Capability;
use ide_core::languages::lsp::ServiceState;
use ide_core::metrics::{ProcessTreeMemory, process_tree_memory};
use ide_core::text::Selection;
use ide_core::trust::{DecisionSource, Permission, Resolved};
use ide_core::{CommandOutcome, Ide, IdeEvent, IdeOptions, Notice, OpenRequest, SemanticStatus};

use crate::editor::{self, ViewState};
use crate::explorer::{self, ExplorerAction, ExplorerState};
use crate::{Args, style};

const NOTICE_TTL: Duration = Duration::from_secs(8);
const MEMORY_REFRESH: Duration = Duration::from_secs(2);

enum ConflictAction {
    Overwrite(ExternalVersion),
    Compare,
    Reload,
    SaveAs,
}

/// Status-bar label and hover detail for execution trust.
fn trust_label(resolved: Option<Resolved>) -> (&'static str, String) {
    let Some(resolved) = resolved else {
        return ("restricted", String::new());
    };
    let label = if resolved.is_granted() {
        "trusted"
    } else {
        "restricted"
    };
    let detail = match resolved.source {
        DecisionSource::Explicit => format!("{label}: set for this folder"),
        DecisionSource::Inherited(from) => {
            format!("{label}: inherited from {}", from.display())
        }
        DecisionSource::Default => "restricted: folders are restricted until you trust them".into(),
        DecisionSource::Unavailable => {
            "restricted: trust settings could not be read, so everything is restricted".into()
        }
    };
    (label, detail)
}

/// One line describing how the disk version differs from the buffer.
fn compare_summary(disk: &str, mine: &str) -> String {
    if disk == mine {
        return "The contents are identical.".into();
    }
    let first = disk
        .lines()
        .zip(mine.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| disk.lines().count().min(mine.lines().count()));
    format!(
        "First difference at line {}. On disk: {} lines, yours: {} lines.",
        first + 1,
        disk.lines().count(),
        mine.lines().count()
    )
}

enum Dialog {
    OpenFolder {
        input: String,
    },
    ConfirmClose(DocumentId),
    ConfirmExit,
    SaveConflict {
        id: DocumentId,
        external: Option<ExternalVersion>,
    },
    ConfirmReload(DocumentId),
    ConfirmTrust,
    Compare {
        id: DocumentId,
        disk: String,
        /// Buffer text captured when the dialog opened, not on every frame.
        mine: String,
    },
    SaveAs {
        id: DocumentId,
        input: String,
    },
    Palette {
        query: String,
    },
    AiPreview {
        prepared: Box<Prepared>,
    },
    Extensions,
}

struct AiPanel {
    title: String,
    sent_to: String,
    text: String,
    job: Option<AiJobId>,
    status: String,
}

struct Perf {
    process_start: Instant,
    startup: bool,
    idle_memory: Option<u64>,
    typing: Option<usize>,
    typing_samples: Vec<(f64, Option<f32>, f64)>,
    frame_started: Option<Instant>,
    /// A benchmark keystroke was applied this frame.
    synthetic_input: bool,
    frames: u64,
    first_ui_done: Option<Duration>,
    reported: bool,
}

pub struct AxiomApp {
    ide: Ide,
    tabs: Vec<DocumentId>,
    active: Option<DocumentId>,
    views: HashMap<DocumentId, ViewState>,
    explorer: ExplorerState,
    notices: Vec<(Notice, Instant)>,
    dialog: Option<Dialog>,
    ai: Option<AiPanel>,
    /// Built on first use from the global settings; never contacts a
    /// provider until the user sends a previewed request.
    ai_service: Option<AiService>,
    show_problems: bool,
    applied_theme: String,
    was_focused: bool,
    memory: Option<(Instant, Option<ProcessTreeMemory>)>,
    allow_close: bool,
    perf: Perf,
}

impl AxiomApp {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args, process_start: Instant) -> Self {
        let ctx = cc.egui_ctx.clone();
        let mut options = IdeOptions::new(ConfigPaths::discover());
        options.profile = args.profile.clone();
        options.waker = Box::new(move || ctx.request_repaint());
        let ide = Ide::new(options);
        let mut app = Self {
            ide,
            tabs: Vec::new(),
            active: None,
            views: HashMap::new(),
            explorer: ExplorerState::default(),
            notices: Vec::new(),
            dialog: None,
            ai: None,
            ai_service: None,
            show_problems: false,
            applied_theme: String::new(),
            was_focused: true,
            memory: None,
            allow_close: false,
            perf: Perf {
                process_start,
                startup: args.perf_startup,
                idle_memory: args.perf_idle_memory,
                typing: args.perf_typing,
                typing_samples: Vec::new(),
                frame_started: None,
                synthetic_input: false,
                frames: 0,
                first_ui_done: None,
                reported: false,
            },
        };
        if let Some(path) = args.path {
            app.open_path(&path);
        }
        app
    }

    fn notify(&mut self, notice: Notice) {
        match &notice {
            Notice::Error(t) => log::error!("{t}"),
            Notice::Warning(t) => log::warn!("{t}"),
            Notice::Info(t) => log::info!("{t}"),
        }
        self.notices.push((notice, Instant::now()));
        if self.notices.len() > 6 {
            self.notices.remove(0);
        }
    }

    /// Open a folder, or a file together with its parent folder.
    fn open_path(&mut self, path: &Path) {
        let (folder, file) = if path.is_file() {
            (self.ide.project_root_for(path), Some(path.to_path_buf()))
        } else {
            (path.to_path_buf(), None)
        };
        match self.ide.open_workspace(&folder) {
            Ok(()) => {
                self.tabs.clear();
                self.active = None;
                self.views.clear();
                self.explorer = ExplorerState::default();
                if let Some(file) = file {
                    self.open_file(&file);
                }
            }
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    /// Open without blocking the frame: the file is read in the background
    /// and shown when `poll` reports it.
    fn open_file(&mut self, path: &Path) {
        match self.ide.open_file_async(path) {
            Ok(OpenRequest::Existing(id)) => self.show_document(id),
            Ok(OpenRequest::Started) => {}
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    /// Ctrl+S: write in the background; typing continues meanwhile.
    fn save_in_background(&mut self, id: DocumentId) {
        if let Err(err) = self.ide.save_async(id) {
            self.notify(Notice::Error(err.to_string()));
        }
    }

    fn show_document(&mut self, id: DocumentId) {
        if !self.tabs.contains(&id) {
            self.tabs.push(id);
        }
        self.active = Some(id);
        self.views.entry(id).or_default().scroll_to_caret = true;
    }

    fn close_document(&mut self, id: DocumentId, force: bool) {
        match self.ide.close_document(id, force) {
            Ok(()) => {
                let index = self.tabs.iter().position(|t| *t == id);
                self.tabs.retain(|t| *t != id);
                self.views.remove(&id);
                if self.active == Some(id) {
                    self.active = index.and_then(|i| {
                        self.tabs
                            .get(i.min(self.tabs.len().saturating_sub(1)))
                            .copied()
                    });
                }
            }
            Err(_) => self.dialog = Some(Dialog::ConfirmClose(id)),
        }
    }

    fn save(&mut self, id: DocumentId) -> bool {
        match self.ide.save(id) {
            Ok(()) => true,
            Err(SaveError::Conflict { external, .. }) => {
                self.dialog = Some(Dialog::SaveConflict { id, external });
                false
            }
            Err(err) => {
                self.notify(Notice::Error(err.to_string()));
                false
            }
        }
    }

    fn open_compare(&mut self, id: DocumentId) {
        match self.ide.disk_text(id) {
            Ok(disk) => {
                let mine = self
                    .ide
                    .document(id)
                    .map(|d| d.text.text())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Compare { id, disk, mine });
            }
            Err(err) => self.notify(Notice::Error(err.to_string())),
        }
    }

    fn open_save_as(&mut self, id: DocumentId) {
        let input = self
            .ide
            .document(id)
            .map(|d| d.path.display().to_string())
            .unwrap_or_default();
        self.dialog = Some(Dialog::SaveAs { id, input });
    }

    fn run_command(&mut self, id: &str, ctx: &egui::Context) {
        match id {
            ids::OPEN_FOLDER => {
                let input = self
                    .ide
                    .workspace()
                    .map(|w| w.root().display().to_string())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::OpenFolder { input });
            }
            ids::SAVE => {
                if let Some(doc) = self.active {
                    self.save_in_background(doc);
                }
            }
            ids::SAVE_AS => {
                if let Some(doc) = self.active {
                    self.open_save_as(doc);
                }
            }
            ids::CLOSE => {
                if let Some(doc) = self.active {
                    self.close_document(doc, false);
                }
            }
            ids::COMMAND_PALETTE => {
                self.dialog = Some(Dialog::Palette {
                    query: String::new(),
                })
            }
            ids::TOGGLE_PROBLEMS => self.show_problems = !self.show_problems,
            ids::TRUST_WORKSPACE => {
                if self.ide.workspace().is_some() {
                    self.dialog = Some(Dialog::ConfirmTrust);
                }
            }
            ids::EXPLAIN_SELECTION => self.prepare_explain(ctx),
            ids::MANAGE_EXTENSIONS => self.dialog = Some(Dialog::Extensions),
            _ => match self.ide.execute_command(id, self.active) {
                Ok(CommandOutcome::Done) => {
                    if let Some(doc) = self.active {
                        self.views.entry(doc).or_default().scroll_to_caret = true;
                    }
                }
                Ok(CommandOutcome::NotHandledByCore) => {
                    self.notify(Notice::Warning(format!(
                        "command `{id}` is not available here"
                    )));
                }
                Err(message) => self.notify(Notice::Error(message)),
            },
        }
        ctx.request_repaint();
    }

    /// The AI service, created from the global settings the first time it
    /// is needed. No provider is contacted here.
    fn ensure_ai_service(&mut self, ctx: &egui::Context) -> Result<(), String> {
        if self.ai_service.is_none() {
            let Some(settings) = self.ide.settings().ai.clone() else {
                return Err(format!(
                    "AI is not configured. Add an [ai] section to {} (see the AI documentation).",
                    self.ide.config_paths().settings().display()
                ));
            };
            let config = settings.to_config().map_err(|e| e.to_string())?;
            let registry =
                AiRegistry::new(config, default_factory(), Arc::new(ide_ai::process_env))
                    .map_err(|e| e.to_string())?;
            let ctx = ctx.clone();
            self.ai_service = Some(AiService::new(
                registry,
                SchedulerLimits::default(),
                Arc::new(move || ctx.request_repaint()),
            ));
        }
        Ok(())
    }

    fn prepare_explain(&mut self, ctx: &egui::Context) {
        let Some(doc_id) = self.active else {
            self.notify(Notice::Info(
                "Open a document and select code to explain".into(),
            ));
            return;
        };
        if let Err(message) = self.ensure_ai_service(ctx) {
            self.notify(Notice::Info(message));
            return;
        }
        let result = match self.ai_service.as_mut() {
            Some(service) => service.prepare(
                &self.ide,
                Purpose::Chat,
                AiAction::ExplainSelection,
                &ContextRequest::Selection {
                    document: doc_id.as_u64(),
                },
            ),
            None => return,
        };
        match result {
            Ok(prepared) => {
                self.dialog = Some(Dialog::AiPreview {
                    prepared: Box::new(prepared),
                });
            }
            Err(AiError::Disabled) => self.notify(Notice::Info(
                "AI is turned off. Turn it on in View → AI Enabled.".into(),
            )),
            Err(err) => self.notify(Notice::Info(format!("AI is unavailable here: {err}"))),
        }
    }

    /// The global AI switch: off cancels running requests at once.
    fn set_ai_enabled(&mut self, enabled: bool) {
        self.ide.set_ai_enabled(enabled);
        if let Some(service) = &mut self.ai_service {
            service.set_enabled(enabled);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let shortcuts: [(Modifiers, Key, &str); 14] = [
            (Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z, ids::REDO),
            (
                Modifiers::COMMAND.plus(Modifiers::SHIFT),
                Key::P,
                ids::COMMAND_PALETTE,
            ),
            (
                Modifiers::COMMAND.plus(Modifiers::SHIFT),
                Key::M,
                ids::TOGGLE_PROBLEMS,
            ),
            (
                Modifiers::COMMAND.plus(Modifiers::ALT),
                Key::S,
                ids::SAVE_ALL,
            ),
            (
                Modifiers::COMMAND.plus(Modifiers::SHIFT),
                Key::S,
                ids::SAVE_AS,
            ),
            (Modifiers::COMMAND, Key::S, ids::SAVE),
            (Modifiers::COMMAND, Key::Z, ids::UNDO),
            (Modifiers::COMMAND, Key::Y, ids::REDO),
            (Modifiers::COMMAND, Key::W, ids::CLOSE),
            (Modifiers::COMMAND, Key::O, ids::OPEN_FOLDER),
            (Modifiers::COMMAND, Key::A, ids::SELECT_ALL),
            (Modifiers::NONE, Key::F12, ids::GOTO_DEFINITION),
            (Modifiers::COMMAND, Key::Tab, "app.nextTab"),
            (
                Modifiers::COMMAND.plus(Modifiers::SHIFT),
                Key::Tab,
                "app.previousTab",
            ),
        ];
        if self.dialog.is_some() {
            return; // dialogs own the keyboard
        }
        for (modifiers, key, command) in shortcuts {
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key))) {
                match command {
                    "app.nextTab" | "app.previousTab" => self.cycle_tab(command == "app.nextTab"),
                    _ => self.run_command(command, ctx),
                }
            }
        }
    }

    fn cycle_tab(&mut self, forward: bool) {
        let Some(active) = self.active else { return };
        let Some(index) = self.tabs.iter().position(|t| *t == active) else {
            return;
        };
        let len = self.tabs.len();
        let next = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        self.active = Some(self.tabs[next]);
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        for event in self.ide.poll(Instant::now()) {
            match event {
                IdeEvent::Notice(notice) => self.notify(notice),
                IdeEvent::Navigate(doc) => self.show_document(doc),
                IdeEvent::Saved(_) | IdeEvent::Changed => {}
                IdeEvent::SaveFailed {
                    id,
                    error: SaveError::Conflict { external, .. },
                } => self.dialog = Some(Dialog::SaveConflict { id, external }),
                IdeEvent::SaveFailed { error, .. } => self.notify(Notice::Error(error.to_string())),
            }
        }
        // Language-service timers (idle eviction, restarts) without polling loops.
        if let Some(deadline) = self.ide.next_wakeup() {
            ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
        }
        // AI events. The service re-checks the workspace, permission epoch
        // and sharing permission first, and cancels work that lost them.
        if let Some(service) = &mut self.ai_service {
            let now = Instant::now();
            for (job, event) in service.poll(&self.ide, now) {
                let Some(panel) = &mut self.ai else { continue };
                if panel.job != Some(job) {
                    continue;
                }
                match event {
                    AiEvent::Chunk(text) => panel.text.push_str(&text),
                    AiEvent::Finished => panel.status = "Done".into(),
                    AiEvent::Cancelled => panel.status = "Cancelled".into(),
                    AiEvent::Failed(message) => panel.status = format!("Failed: {message}"),
                }
                if panel.status != "Receiving…" {
                    panel.job = None;
                }
            }
            if let Some(deadline) = service.next_deadline() {
                ctx.request_repaint_after(deadline.saturating_duration_since(now));
            }
        }
        // External changes are checked when the window regains focus (no polling).
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            // Probed on background threads; outcomes arrive through `poll`.
            self.ide.check_external_changes_async();
        }
        self.was_focused = focused;
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && self.ide.has_unsaved_documents()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::ConfirmExit);
        }
    }

    // ---- panels -----------------------------------------------------------------

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut command: Option<String> = None;
        egui::MenuBar::new().ui(ui, |ui| {
            let mut item = |ui: &mut egui::Ui, id: &str, label: &str| {
                if ui.button(label).clicked() {
                    command = Some(id.to_owned());
                    ui.close();
                }
            };
            ui.menu_button("File", |ui| {
                item(ui, ids::OPEN_FOLDER, "Open Folder…   Ctrl+O");
                item(ui, ids::SAVE, "Save   Ctrl+S");
                item(ui, ids::SAVE_AS, "Save As…   Ctrl+Shift+S");
                item(ui, ids::SAVE_ALL, "Save All   Ctrl+Alt+S");
                item(ui, ids::CLOSE, "Close Editor   Ctrl+W");
            });
            ui.menu_button("Edit", |ui| {
                item(ui, ids::UNDO, "Undo   Ctrl+Z");
                item(ui, ids::REDO, "Redo   Ctrl+Shift+Z");
                item(ui, ids::SELECT_ALL, "Select All   Ctrl+A");
            });
            ui.menu_button("View", |ui| {
                item(ui, ids::COMMAND_PALETTE, "Command Palette   Ctrl+Shift+P");
                item(ui, ids::TOGGLE_PROBLEMS, "Problems   Ctrl+Shift+M");
                item(ui, ids::TOGGLE_THEME, "Toggle Light/Dark Theme");
                ui.menu_button("Theme", |ui| {
                    let current = self.ide.theme().id.clone();
                    let themes: Vec<_> = self
                        .ide
                        .themes()
                        .iter()
                        .map(|t| (t.id.clone(), t.label.clone()))
                        .collect();
                    for (id, label) in themes {
                        if ui.radio(current == id, label).clicked() {
                            if let Err(err) = self.ide.set_theme(&id) {
                                self.notices.push((Notice::Error(err), Instant::now()));
                            }
                            ui.close();
                        }
                    }
                });
                item(ui, ids::MANAGE_EXTENSIONS, "Extensions…");
                if let Some(ai) = self.ide.settings().ai.as_ref() {
                    let mut enabled = ai.enabled;
                    if ui.checkbox(&mut enabled, "AI Enabled").changed() {
                        self.set_ai_enabled(enabled);
                    }
                }
            });
            ui.menu_button("Workspace", |ui| {
                item(ui, ids::TRUST_WORKSPACE, "Trust This Folder");
                item(ui, ids::RESTRICT_WORKSPACE, "Restrict This Folder");
                item(ui, ids::ALLOW_SHARING, "Allow Sharing with AI");
                item(ui, ids::DENY_SHARING, "Turn Off Sharing with AI");
                item(ui, ids::RESTART_SERVERS, "Restart Language Servers");
                if ui.button("Refresh Explorer").clicked() {
                    if let Err(err) = self.ide.refresh_tree() {
                        self.notices
                            .push((Notice::Error(err.to_string()), Instant::now()));
                    }
                    ui.close();
                }
            });
            ui.menu_button("Code", |ui| {
                item(
                    ui,
                    ids::GOTO_DEFINITION,
                    "Go to Definition   F12 / Ctrl+Click",
                );
                item(ui, ids::EXPLAIN_SELECTION, "AI: Explain Selection…");
            });
        });
        if let Some(id) = command {
            self.run_command(&id, &ui.ctx().clone());
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            match self.ide.workspace() {
                Some(ws) => {
                    let name = ws.name().to_owned();
                    let (label, detail) = trust_label(
                        self.ide
                            .workspace_permission(Permission::WorkspaceExecution),
                    );
                    let sharing_off = self
                        .ide
                        .workspace_permission(Permission::ExternalSharing)
                        .is_some_and(|r| !r.is_granted());
                    let sharing = if sharing_off { ", AI sharing off" } else { "" };
                    ui.label(format!("{name} ({label}{sharing})"))
                        .on_hover_text(detail);
                }
                None => {
                    ui.label("No folder open");
                }
            }
            ui.separator();
            ui.label(format!("Profile: {}", self.ide.profile().name));
            if let Some(id) = self.active
                && let Some(doc) = self.ide.document(id)
            {
                ui.separator();
                if let Some((line, column)) = self.ide.caret_display(id) {
                    ui.label(format!("Ln {line}, Col {column}"));
                }
                ui.separator();
                let status = self.ide.language_status(id);
                ui.label(&status.language);
                ui.separator();
                // Syntax and semantic providers are shown separately.
                let syntax = match status.grammar {
                    Some(grammar) => format!("Syntax: Tree-sitter ({})", grammar.name()),
                    None if status.syntax_too_large => "Syntax: off (file over 1 MiB)".into(),
                    None => "Syntax: none".into(),
                };
                ui.label(syntax);
                ui.separator();
                let mut details = String::from(
                    "Semantic features come from a language server and need a trusted folder.",
                );
                let semantic = match &status.semantic {
                    SemanticStatus::NoServer => "Semantic: none".to_owned(),
                    SemanticStatus::DisabledByProfile { server } => {
                        format!("Semantic: {server} off (profile)")
                    }
                    SemanticStatus::RestrictedWorkspace { server } => {
                        format!("Semantic: {server} off (restricted)")
                    }
                    SemanticStatus::OutsideWorkspace => "Semantic: off (outside folder)".to_owned(),
                    SemanticStatus::Service {
                        server,
                        state,
                        capabilities,
                    } => {
                        let caps: Vec<_> = capabilities.iter().map(Capability::label).collect();
                        if !caps.is_empty() {
                            details = format!("{server} provides: {}", caps.join(", "));
                        }
                        if let ServiceState::Crashed { message }
                        | ServiceState::Failed { message } = state
                        {
                            details = message.clone();
                        }
                        format!("Semantic: {server} {}", state.label())
                    }
                };
                ui.label(semantic).on_hover_text(details);
                ui.separator();
                let errors = doc
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count();
                let warnings = doc.diagnostics.len() - errors;
                if ui
                    .link(format!("{errors} errors, {warnings} warnings"))
                    .on_hover_text("Diagnostics from the language server (Ctrl+Shift+M)")
                    .clicked()
                {
                    self.show_problems = !self.show_problems;
                }
                ui.separator();
                let encoding = if doc.text.encoding().bom {
                    "UTF-8 BOM"
                } else {
                    "UTF-8"
                };
                ui.label(format!("{encoding} · {}", doc.text.line_ending().label()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let stale = self
                    .memory
                    .as_ref()
                    .is_none_or(|(at, _)| at.elapsed() > MEMORY_REFRESH);
                if stale {
                    self.memory = Some((Instant::now(), process_tree_memory(std::process::id())));
                }
                if let Some((_, Some(tree))) = &self.memory {
                    let mib = |kib: u64| kib as f64 / 1024.0;
                    let (label, total) = match tree.total_pss_kib() {
                        Some(pss) => ("PSS", pss),
                        None => ("RSS", tree.total_rss_kib()),
                    };
                    ui.label(format!(
                        "{label} {:.0} MiB · {} proc",
                        mib(total),
                        tree.processes.len()
                    ))
                    .on_hover_text("Memory of the IDE and all child processes (language servers)");
                }
            });
        });
    }

    fn problems_panel(&mut self, ui: &mut egui::Ui) {
        let mut jump = None;
        ui.horizontal(|ui| {
            ui.strong("Problems");
            if ui.small_button("×").clicked() {
                self.show_problems = false;
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("problems")
            .show(ui, |ui| {
                let mut any = false;
                for doc in self.ide.documents() {
                    for diagnostic in &doc.diagnostics {
                        any = true;
                        let position = doc.text.char_to_position(diagnostic.range.start);
                        let icon = match diagnostic.severity {
                            Severity::Error => "error",
                            Severity::Warning => "warning",
                            Severity::Information => "info",
                            Severity::Hint => "hint",
                        };
                        let text = format!(
                            "{icon} {}:{}:{}  {}",
                            doc.file_name(),
                            position.line + 1,
                            position.column + 1,
                            diagnostic.message.lines().next().unwrap_or_default()
                        );
                        if ui.selectable_label(false, text).clicked() {
                            jump = Some((doc.id, diagnostic.range.start));
                        }
                    }
                }
                if !any {
                    ui.weak("No problems reported by language servers.");
                }
            });
        if let Some((doc, offset)) = jump {
            self.ide.set_selection(doc, Selection::caret(offset));
            self.show_document(doc);
        }
    }

    fn ai_panel(&mut self, ui: &mut egui::Ui) {
        let Some(panel) = &mut self.ai else { return };
        let mut close = false;
        let mut cancel = None;
        ui.horizontal(|ui| {
            ui.strong(&panel.title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    close = true;
                }
                if panel.job.is_some() && ui.small_button("Cancel").clicked() {
                    cancel = panel.job;
                }
                if !panel.text.is_empty() && ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(panel.text.clone());
                }
            });
        });
        ui.label(RichText::new(&panel.sent_to).small().weak());
        ui.label(RichText::new(&panel.status).small());
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("ai-response")
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.add(egui::Label::new(&panel.text).selectable(true).wrap());
            });
        if let (Some(job), Some(service)) = (
            cancel.or(close.then_some(panel.job).flatten()),
            &mut self.ai_service,
        ) {
            service.cancel(job);
        }
        if close {
            self.ai = None;
        }
    }

    fn editor_area(&mut self, ui: &mut egui::Ui) {
        let Some(workspace) = self.ide.workspace() else {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.35);
                ui.heading("Axiom");
                ui.label("Open a folder to start editing.");
                if ui.button("Open Folder…").clicked() {
                    self.run_command(ids::OPEN_FOLDER, &ui.ctx().clone());
                }
            });
            return;
        };
        if !workspace.trust().is_trusted() {
            let theme = self.ide.theme().app.clone();
            let mut trust = false;
            egui::Frame::new().fill(style::color(theme.warning_banner)).inner_margin(6).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Restricted mode: files are editable, but language servers and other tools that can run code from this folder are off.");
                    trust = ui.button("Trust this folder").clicked();
                });
            });
            if trust {
                self.dialog = Some(Dialog::ConfirmTrust);
            }
        }

        // Tab bar.
        let mut activate = None;
        let mut close = None;
        egui::ScrollArea::horizontal()
            .id_salt("tabs")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for id in &self.tabs {
                        let Some(doc) = self.ide.document(*id) else {
                            continue;
                        };
                        let dirty = if doc.is_dirty() { " ●" } else { "" };
                        let label = format!("{}{dirty}", doc.file_name());
                        let selected = self.active == Some(*id);
                        let response = ui
                            .selectable_label(selected, label)
                            .on_hover_text(doc.path.display().to_string());
                        if response.clicked() {
                            activate = Some(*id);
                        }
                        if response.middle_clicked()
                            || ui.small_button("×").on_hover_text("Close").clicked()
                        {
                            close = Some(*id);
                        }
                        ui.separator();
                    }
                });
            });
        if let Some(id) = activate {
            self.active = Some(id);
        }
        if let Some(id) = close {
            self.close_document(id, false);
        }
        ui.separator();

        let Some(active) = self.active else {
            ui.centered_and_justified(|ui| {
                ui.weak("Select a file in the explorer.");
            });
            return;
        };
        if let Some(doc) = self.ide.document(active)
            && doc.disk_state != DiskState::InSync
        {
            let theme = self.ide.theme().app.clone();
            let mut reload = false;
            let mut keep = false;
            let mut compare = false;
            let mut save_as = false;
            egui::Frame::new()
                .fill(style::color(theme.warning_banner))
                .inner_margin(6)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| match doc.disk_state {
                        DiskState::ModifiedOnDisk => {
                            ui.label("This file changed on disk and you have unsaved changes.");
                            compare = ui.button("Compare").clicked();
                            reload = ui.button("Reload from disk…").clicked();
                            keep = ui.button("Keep mine").clicked();
                            save_as = ui.button("Save As…").clicked();
                        }
                        DiskState::DeletedOnDisk => {
                            ui.label("This file was deleted on disk. Saving will recreate it.");
                            keep = ui.button("Dismiss").clicked();
                        }
                        DiskState::ReplacedOnDisk => {
                            ui.label(
                                "This path is now a link, folder or special file. Saving there is refused.",
                            );
                            save_as = ui.button("Save As…").clicked();
                        }
                        DiskState::Inaccessible => {
                            ui.label("This file can no longer be read. Your buffer is kept.");
                            save_as = ui.button("Save As…").clicked();
                        }
                        DiskState::InSync => {}
                    });
                });
            if reload {
                self.dialog = Some(Dialog::ConfirmReload(active));
            }
            if compare {
                self.open_compare(active);
            }
            if keep {
                self.ide.keep_buffer_over_disk(active);
            }
            if save_as {
                self.open_save_as(active);
            }
        }
        let font_size = self.ide.settings().font_size;
        let output = editor::show(ui, &mut self.ide, active, &mut self.views, font_size);
        if output.goto_definition {
            self.run_command(ids::GOTO_DEFINITION, &ui.ctx().clone());
        }
    }

    // ---- dialogs ----------------------------------------------------------------

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let mut keep_open = true;
        let mut next: Option<Dialog> = None;
        let modal = egui::Modal::new(egui::Id::unique("dialog"));
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        match dialog {
            Dialog::OpenFolder { mut input } => {
                let mut open = None;
                modal.show(ctx, |ui| {
                    ui.heading("Open Folder");
                    ui.label("Folder path:");
                    let response =
                        ui.add(egui::TextEdit::singleline(&mut input).desired_width(480.0));
                    response.request_focus();
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() || enter {
                            open = Some(input.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if let Some(path) = open {
                    self.open_path(&expand_home(path.trim()));
                } else if keep_open {
                    next = Some(Dialog::OpenFolder { input });
                }
            }
            Dialog::ConfirmClose(id) => {
                let name = self
                    .ide
                    .document(id)
                    .map(|d| d.file_name())
                    .unwrap_or_default();
                modal.show(ctx, |ui| {
                    ui.heading("Unsaved changes");
                    ui.label(format!("{name} has unsaved changes."));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            keep_open = false;
                            if self.save(id) {
                                self.close_document(id, false);
                            }
                        }
                        if ui.button("Discard changes").clicked() {
                            keep_open = false;
                            self.close_document(id, true);
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open {
                    next = Some(Dialog::ConfirmClose(id));
                }
            }
            Dialog::ConfirmExit => {
                let unsaved = self.ide.unsaved_paths();
                modal.show(ctx, |ui| {
                    ui.heading("Quit with unsaved changes?");
                    for path in &unsaved {
                        ui.label(path.display().to_string());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save all and quit").clicked() {
                            keep_open = false;
                            let errors = self.ide.save_all();
                            if errors.is_empty() {
                                self.allow_close = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            } else {
                                for err in errors {
                                    self.notify(Notice::Error(err.to_string()));
                                }
                            }
                        }
                        if ui.button("Quit without saving").clicked() {
                            keep_open = false;
                            self.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open {
                    next = Some(Dialog::ConfirmExit);
                }
            }
            Dialog::SaveConflict { id, external } => {
                let name = self
                    .ide
                    .document(id)
                    .map(|d| d.file_name())
                    .unwrap_or_default();
                let mut action = None;
                modal.show(ctx, |ui| {
                    ui.heading("File changed on disk");
                    ui.label(format!(
                        "{name} was modified by another program since it was opened."
                    ));
                    ui.horizontal(|ui| {
                        if let Some(external) = external
                            && ui.button("Overwrite that version").clicked()
                        {
                            action = Some(ConflictAction::Overwrite(external));
                        }
                        if ui.button("Compare").clicked() {
                            action = Some(ConflictAction::Compare);
                        }
                        if ui.button("Reload (discard mine)").clicked() {
                            action = Some(ConflictAction::Reload);
                        }
                        if ui.button("Save As…").clicked() {
                            action = Some(ConflictAction::SaveAs);
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                match action {
                    Some(ConflictAction::Overwrite(external)) => {
                        keep_open = false;
                        match self.ide.overwrite(id, external) {
                            Ok(()) => {}
                            // Changed again: ask about the new version.
                            Err(SaveError::Conflict { external, .. }) => {
                                next = Some(Dialog::SaveConflict { id, external });
                            }
                            Err(err) => self.notify(Notice::Error(err.to_string())),
                        }
                    }
                    Some(ConflictAction::Compare) => {
                        keep_open = false;
                        self.open_compare(id);
                        next = self.dialog.take();
                    }
                    Some(ConflictAction::Reload) => {
                        keep_open = false;
                        if let Err(err) = self.ide.reload_async(id) {
                            self.notify(Notice::Error(err.to_string()));
                        }
                    }
                    Some(ConflictAction::SaveAs) => {
                        keep_open = false;
                        self.open_save_as(id);
                        next = self.dialog.take();
                    }
                    None => {}
                }
                if keep_open {
                    next = Some(Dialog::SaveConflict { id, external });
                }
            }
            Dialog::ConfirmTrust => {
                let root = self
                    .ide
                    .workspace()
                    .map(|w| w.root().display().to_string())
                    .unwrap_or_default();
                modal.show(ctx, |ui| {
                    ui.heading("Trust this folder?");
                    ui.label(root.as_str());
                    ui.label(
                        "Trusting lets language servers and build tools run code from this folder, \
                         such as build scripts and procedural macros, with your user's permissions. \
                         Trust is not a sandbox. Only trust code you would run yourself.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Trust and run tools").clicked() {
                            keep_open = false;
                            if let Err(err) = self.ide.set_workspace_trust(true) {
                                self.notify(Notice::Error(err));
                            }
                        }
                        if ui.button("Stay restricted").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open && !escape {
                    next = Some(Dialog::ConfirmTrust);
                }
            }
            Dialog::ConfirmReload(id) => {
                let name = self
                    .ide
                    .document(id)
                    .map(|d| d.file_name())
                    .unwrap_or_default();
                modal.show(ctx, |ui| {
                    ui.heading("Discard your changes?");
                    ui.label(format!(
                        "Reloading {name} replaces your unsaved changes with the version on disk."
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Reload and discard mine").clicked() {
                            keep_open = false;
                            if let Err(err) = self.ide.reload_async(id) {
                                self.notify(Notice::Error(err.to_string()));
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if keep_open {
                    next = Some(Dialog::ConfirmReload(id));
                }
            }
            Dialog::Compare { id, disk, mine } => {
                modal.show(ctx, |ui| {
                    ui.heading("Compare with disk");
                    ui.label(compare_summary(&disk, &mine));
                    ui.columns(2, |columns| {
                        for (ui, (title, text)) in columns
                            .iter_mut()
                            .zip([("On disk", disk.as_str()), ("Yours", mine.as_str())])
                        {
                            ui.strong(title);
                            egui::ScrollArea::both()
                                .id_salt(title)
                                .max_height(420.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(text).monospace())
                                            .extend(),
                                    );
                                });
                        }
                    });
                    if ui.button("Close").clicked() {
                        keep_open = false;
                    }
                });
                if keep_open {
                    next = Some(Dialog::Compare { id, disk, mine });
                }
            }
            Dialog::SaveAs { id, mut input } => {
                let mut submit = false;
                modal.show(ctx, |ui| {
                    ui.heading("Save As");
                    ui.label("New file path (must not exist yet):");
                    let response =
                        ui.add(egui::TextEdit::singleline(&mut input).desired_width(480.0));
                    response.request_focus();
                    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() || enter {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if submit {
                    match self.ide.save_as(id, &expand_home(input.trim())) {
                        Ok(()) => keep_open = false,
                        Err(err) => self.notify(Notice::Error(err.to_string())),
                    }
                }
                if keep_open {
                    next = Some(Dialog::SaveAs { id, input });
                }
            }
            Dialog::Palette { mut query } => {
                let mut chosen = None;
                modal.show(ctx, |ui| {
                    ui.set_width(520.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .hint_text("Type a command")
                            .desired_width(f32::INFINITY),
                    );
                    response.request_focus();
                    let matches = self.ide.commands().search(&query);
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    if enter && let Some(first) = matches.first() {
                        chosen = Some(first.id.clone());
                    }
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            for command in matches {
                                let shortcut = command
                                    .shortcut
                                    .map(|s| format!("   {s}"))
                                    .unwrap_or_default();
                                let source = match &command.source {
                                    ide_core::commands::CommandSource::Extension(ext) => {
                                        format!("   [{ext}]")
                                    }
                                    ide_core::commands::CommandSource::BuiltIn => String::new(),
                                };
                                if ui
                                    .selectable_label(
                                        false,
                                        format!("{}{shortcut}{source}", command.title),
                                    )
                                    .clicked()
                                {
                                    chosen = Some(command.id.clone());
                                }
                            }
                        });
                });
                if let Some(id) = chosen {
                    self.run_command(&id, ctx);
                } else if !escape {
                    next = Some(Dialog::Palette { query });
                }
            }
            Dialog::AiPreview { prepared } => {
                let warnings = prepared.request.context.sensitive_content_warnings();
                let route = prepared.route.route.to_string();
                let endpoint = prepared.route.endpoint.to_string();
                let mut send = false;
                modal.show(ctx, |ui| {
                    ui.set_width(620.0);
                    ui.heading("Explain selection");
                    ui.label(format!(
                        "The text below will be sent to {endpoint}, model {route}. Nothing else from your workspace is sent, and no file will be changed."
                    ));
                    for warning in warnings {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("Warning: the selection {warning}."));
                    }
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(prepared.preview()).monospace()).selectable(true).wrap());
                    });
                    ui.horizontal(|ui| {
                        send = ui.button("Send").clicked();
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                    });
                });
                if send {
                    let title = prepared.request.action.title().to_owned();
                    let result = match &mut self.ai_service {
                        Some(service) => service.send(&self.ide, *prepared, Instant::now()),
                        None => Err(AiError::Disabled),
                    };
                    match result {
                        Ok(job) => {
                            self.ai = Some(AiPanel {
                                title,
                                sent_to: format!("{endpoint} · {route}"),
                                text: String::new(),
                                job: Some(job),
                                status: "Receiving…".into(),
                            });
                        }
                        // Sharing turned off, workspace switched, settings
                        // changed or AI switched off while the preview was open.
                        Err(err) => self.notify(Notice::Info(format!("Not sent: {err}"))),
                    }
                } else if keep_open && !escape {
                    next = Some(Dialog::AiPreview { prepared });
                }
            }
            Dialog::Extensions => {
                let mut toggle = None;
                modal.show(ctx, |ui| {
                    ui.set_width(560.0);
                    ui.heading("Extensions");
                    ui.label(format!(
                        "User extensions are read from {}",
                        self.ide.config_paths().extensions().display()
                    ));
                    ui.separator();
                    for record in self.ide.extensions().records() {
                        ui.horizontal(|ui| {
                            let name = record
                                .manifest
                                .as_ref()
                                .map_or(record.id.as_str(), |m| m.name.as_str());
                            let version = record
                                .manifest
                                .as_ref()
                                .map(|m| m.version.clone())
                                .unwrap_or_default();
                            match &record.state {
                                ExtensionState::Enabled
                                | ExtensionState::Disabled
                                | ExtensionState::MissingDependency(_) => {
                                    // A waiting extension is on; it activates
                                    // once what it requires is enabled.
                                    let mut enabled = record.state != ExtensionState::Disabled;
                                    if ui
                                        .checkbox(&mut enabled, format!("{name} {version}"))
                                        .changed()
                                    {
                                        toggle = Some((record.id.clone(), enabled));
                                    }
                                    ui.weak(&record.id);
                                    if let ExtensionState::MissingDependency(reason) = &record.state
                                    {
                                        ui.colored_label(ui.visuals().warn_fg_color, reason);
                                    }
                                }
                                ExtensionState::Incompatible(reason)
                                | ExtensionState::Invalid(reason) => {
                                    ui.label(format!("{name} {version}"));
                                    ui.colored_label(ui.visuals().warn_fg_color, reason);
                                }
                            }
                        });
                    }
                    ui.separator();
                    if ui.button("Close").clicked() {
                        keep_open = false;
                    }
                });
                if let Some((id, enabled)) = toggle
                    && let Err(err) = self.ide.set_extension_enabled(&id, enabled)
                {
                    self.notify(Notice::Error(err));
                }
                if keep_open && !escape {
                    next = Some(Dialog::Extensions);
                }
            }
        }
        if self.dialog.is_none() {
            self.dialog = next;
        }
    }

    fn notices_overlay(&mut self, ctx: &egui::Context) {
        self.notices
            .retain(|(notice, at)| matches!(notice, Notice::Error(_)) || at.elapsed() < NOTICE_TTL);
        if self.notices.is_empty() {
            return;
        }
        if self
            .notices
            .iter()
            .any(|(n, _)| !matches!(n, Notice::Error(_)))
        {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let mut dismiss = None;
        egui::Area::new(egui::Id::unique("notices"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -36.0))
            .show(ctx, |ui| {
                for (index, (notice, _)) in self.notices.iter().enumerate() {
                    let color = match notice {
                        Notice::Error(_) => ui.visuals().error_fg_color,
                        Notice::Warning(_) => ui.visuals().warn_fg_color,
                        Notice::Info(_) => ui.visuals().text_color(),
                    };
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(RichText::new(notice.text()).color(color)).wrap(),
                            );
                            if ui.small_button("×").clicked() {
                                dismiss = Some(index);
                            }
                        });
                    });
                }
            });
        if let Some(index) = dismiss {
            self.notices.remove(index);
        }
    }

    /// Called at the start of a frame: in typing mode, apply one keystroke so
    /// the frame includes re-highlighting and re-layout of the edited text.
    fn perf_before_frame(&mut self) {
        self.perf.frame_started = Some(Instant::now());
        self.perf.synthetic_input = false;
        if let (Some(remaining), Some(doc)) = (self.perf.typing, self.active)
            && remaining > 0
            && self.perf.frames >= 3
        {
            let ch = if remaining % 6 == 0 { " " } else { "x" };
            self.ide
                .edit(doc, ide_core::text::EditCommand::Type(ch.into()));
            self.perf.synthetic_input = true;
            self.views.entry(doc).or_default().scroll_to_caret = true;
        }
    }

    fn perf_hooks(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.perf.frames += 1;
        if self.perf.reported {
            return;
        }
        if let Some(remaining) = self.perf.typing {
            if self.active.is_none() {
                println!(
                    "{{\"metric\":\"typing\",\"error\":\"open a file: axiom --perf-typing N FILE\"}}"
                );
                self.perf.reported = true;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if self.perf.frames > 3 {
                let ui_ms = self
                    .perf
                    .frame_started
                    .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                // cpu_usage describes the previous frame (ui + tessellation + paint submission).
                // Parsing runs on the syntax worker; this is its latest
                // parse, not time spent in this frame.
                let parse_ms = self
                    .active
                    .and_then(|d| self.ide.syntax_parse_time(d))
                    .map_or(0.0, |d| d.as_secs_f64() * 1000.0);
                self.perf
                    .typing_samples
                    .push((ui_ms, frame.info().cpu_usage, parse_ms));
                self.perf.typing = Some(remaining - 1);
            }
            if remaining > 1 || self.perf.frames <= 3 {
                ctx.request_repaint();
                return;
            }
            let mut ui_times: Vec<f64> = self.perf.typing_samples.iter().map(|s| s.0).collect();
            let mut parse: Vec<f64> = self.perf.typing_samples.iter().map(|s| s.2).collect();
            let mut cpu: Vec<f64> = self
                .perf
                .typing_samples
                .iter()
                .filter_map(|s| s.1)
                .map(|c| f64::from(c) * 1000.0)
                .collect();
            let stats = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                if v.is_empty() {
                    return "null".to_owned();
                }
                let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
                format!(
                    "{{\"median_ms\":{:.3},\"p95_ms\":{:.3},\"max_ms\":{:.3},\"samples\":{}}}",
                    q(0.5),
                    q(0.95),
                    v[v.len() - 1],
                    v.len()
                )
            };
            let lines = self
                .active
                .and_then(|d| self.ide.document(d))
                .map_or(0, |d| d.text.len_lines());
            println!(
                "{{\"metric\":\"typing\",\"document_lines\":{lines},\"ui_pass\":{},\"frame_cpu\":{},\"syntax_reparse\":{}}}",
                stats(&mut ui_times),
                stats(&mut cpu),
                stats(&mut parse)
            );
            self.perf.reported = true;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.perf.startup {
            if self.perf.frames == 1 {
                self.perf.first_ui_done = Some(self.perf.process_start.elapsed());
                ctx.request_repaint();
            } else {
                // The previous frame has been presented.
                let presented = self.perf.process_start.elapsed();
                let memory = process_tree_memory(std::process::id());
                println!(
                    "{{\"metric\":\"startup\",\"first_ui_built_ms\":{:.1},\"first_frame_presented_ms\":{:.1},\"rss_kib\":{},\"pss_kib\":{}}}",
                    self.perf.first_ui_done.unwrap_or_default().as_secs_f64() * 1000.0,
                    presented.as_secs_f64() * 1000.0,
                    memory.as_ref().map_or(0, ProcessTreeMemory::total_rss_kib),
                    memory
                        .as_ref()
                        .and_then(ProcessTreeMemory::total_pss_kib)
                        .map_or_else(|| "null".into(), |v| v.to_string()),
                );
                self.perf.reported = true;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if let Some(seconds) = self.perf.idle_memory {
            let wait = Duration::from_secs(seconds);
            let elapsed = self.perf.process_start.elapsed();
            if elapsed >= wait {
                if let Some(tree) = process_tree_memory(std::process::id()) {
                    for p in &tree.processes {
                        println!(
                            "{{\"metric\":\"idle_memory_process\",\"pid\":{},\"name\":\"{}\",\"rss_kib\":{},\"pss_kib\":{}}}",
                            p.pid,
                            p.name,
                            p.rss_kib,
                            p.pss_kib.map_or_else(|| "null".into(), |v| v.to_string())
                        );
                    }
                    println!(
                        "{{\"metric\":\"idle_memory\",\"after_s\":{seconds},\"frames\":{},\"processes\":{},\"rss_kib\":{},\"pss_kib\":{}}}",
                        self.perf.frames,
                        tree.processes.len(),
                        tree.total_rss_kib(),
                        tree.total_pss_kib()
                            .map_or_else(|| "null".into(), |v| v.to_string())
                    );
                }
                self.perf.reported = true;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(wait - elapsed);
            }
        }
    }
}

/// Folder to open for a single file: the nearest ancestor that looks like a
/// project root (VCS or build manifest), else the file's own directory.
/// Only reads directory entries; nothing in the project is executed.
fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

impl eframe::App for AxiomApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.perf_before_frame();
        if std::env::var_os("AXIOM_DEBUG_REPAINT").is_some() {
            eprintln!(
                "frame {} at {:.0} ms causes {:?}",
                self.perf.frames,
                self.perf.process_start.elapsed().as_secs_f64() * 1000.0,
                ctx.repaint_causes()
            );
        }
        if self.applied_theme != self.ide.theme().id {
            style::apply(&ctx, self.ide.theme());
            self.applied_theme = self.ide.theme().id.clone();
        }
        self.process_events(&ctx);
        self.handle_close_request(&ctx);
        self.handle_shortcuts(&ctx);

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.show_problems {
            egui::Panel::bottom("problems")
                .resizable(true)
                .default_size(160.0)
                .show(ui, |ui| self.problems_panel(ui));
        }
        if self.ai.is_some() {
            egui::Panel::right("ai")
                .resizable(true)
                .default_size(360.0)
                .show(ui, |ui| self.ai_panel(ui));
        }
        if self.ide.workspace().is_some() {
            egui::Panel::left("explorer")
                .resizable(true)
                .default_size(240.0)
                .show(ui, |ui| {
                    let active_path = self
                        .active
                        .and_then(|id| self.ide.document(id))
                        .map(|d| d.path.clone());
                    let dirty: HashSet<PathBuf> = self
                        .ide
                        .documents()
                        .filter(|d| d.is_dirty())
                        .map(|d| d.path.clone())
                        .collect();
                    let Some(workspace) = self.ide.workspace_mut() else {
                        return;
                    };
                    ui.strong(workspace.name().to_owned());
                    ui.separator();
                    let actions = explorer::show(
                        ui,
                        &workspace.tree,
                        &mut self.explorer,
                        active_path.as_deref(),
                        &dirty,
                    );
                    for action in actions {
                        match action {
                            ExplorerAction::Open(path) => self.open_file(&path),
                            ExplorerAction::Load(node) => {
                                if let Err(err) = self.ide.expand_directory(node) {
                                    log::debug!("directory listing deferred: {err}");
                                }
                            }
                        }
                    }
                });
        }
        egui::CentralPanel::default().show(ui, |ui| self.editor_area(ui));

        self.dialogs(&ctx);
        self.notices_overlay(&ctx);
        self.perf_hooks(&ctx, frame);

        // Syntax and file work run in the background; their waker repaints.
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.ide.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::{DecisionSource, Resolved, compare_summary, trust_label};
    use ide_core::trust::Decision;

    #[test]
    fn trust_label_distinguishes_inherited_and_explicit() {
        let inherited = Resolved {
            decision: Decision::Granted,
            source: DecisionSource::Inherited("/work".into()),
        };
        let (label, detail) = trust_label(Some(inherited));
        assert_eq!(label, "trusted");
        assert!(detail.contains("inherited from /work"), "{detail}");
        let explicit = Resolved {
            decision: Decision::Denied,
            source: DecisionSource::Explicit,
        };
        assert_eq!(
            trust_label(Some(explicit)),
            ("restricted", "restricted: set for this folder".to_owned())
        );
        assert_eq!(trust_label(None).0, "restricted");
    }

    #[test]
    fn compare_summary_reports_the_first_differing_line() {
        assert_eq!(
            compare_summary("a\nb\n", "a\nb\n"),
            "The contents are identical."
        );
        assert_eq!(
            compare_summary("a\nb\nc\n", "a\nX\nc\n"),
            "First difference at line 2. On disk: 3 lines, yours: 3 lines."
        );
        assert_eq!(
            compare_summary("a\n", "a\nb\n"),
            "First difference at line 2. On disk: 1 lines, yours: 2 lines."
        );
    }
}
