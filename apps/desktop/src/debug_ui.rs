//! Debug panel: what to debug, the toolbar, call stack, variables, watch
//! expressions and the debug console.
//!
//! Everything shown is core state; every button is an intent the core
//! checks. Variables are fetched only when a scope or value is opened, and
//! watch expressions only when the user evaluates them. Nothing here knows
//! about a particular language or adapter.

use std::collections::BTreeSet;
use std::path::PathBuf;

use eframe::egui::{self, RichText};
use ide_core::Ide;
use ide_core::debug::{Children, SessionState, SourceMatch, WatchResult};
use ide_core::tasks::RunId;

/// Something the user can debug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugTarget {
    /// A source program of a project (for example a Python file).
    Program { project: String, path: PathBuf },
    /// An executable a build reported.
    Artifact { run: RunId, target: String },
}

impl DebugTarget {
    pub fn label(&self) -> String {
        match self {
            DebugTarget::Program { path, .. } => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            DebugTarget::Artifact { target, run } => format!("{target} (build run {})", run.0),
        }
    }
}

#[derive(Debug, Default)]
pub struct DebugPanel {
    pub open: bool,
    pub target: Option<DebugTarget>,
    watch_input: String,
    /// Variable references the user opened, for this stop.
    expanded: BTreeSet<i64>,
    suspend: Option<(u64, u64)>,
}

#[derive(Debug)]
pub enum DebugAction {
    Start(DebugTarget),
    Continue,
    Pause,
    StepOver,
    StepIn,
    StepOut,
    Stop,
    SelectFrame(i64),
    MoreFrames,
    Expand(i64),
    Collapse(i64),
    AddWatch(String),
    EvaluateWatch(u64),
    RemoveWatch(u64),
    /// Prediction on or off for every language without an override.
    SetPrediction(bool),
    /// Override prediction for one language (`None` follows the global
    /// setting).
    SetPredictionFor(ide_core::languages::LanguageId, Option<bool>),
    Close,
}

/// Targets available now: the active Python-like source file of a project
/// whose debug provider runs sources, and executables of finished builds.
pub fn targets(ide: &Ide, active_file: Option<PathBuf>) -> Vec<DebugTarget> {
    let mut targets = Vec::new();
    if let (Some(path), ide_core::ProjectsState::Ready(report)) = (active_file, ide.projects())
        && let Some(project) = report
            .projects
            .iter()
            .filter(|p| path.starts_with(&p.root) && p.language.as_str() == "python")
            .max_by_key(|p| p.root.components().count())
    {
        targets.push(DebugTarget::Program {
            project: project.id.clone(),
            path,
        });
    }
    let mut seen = BTreeSet::new();
    for run in ide.task_runs().iter().rev() {
        for artifact in run.artifacts.iter().filter(|a| !a.test) {
            if seen.insert(artifact.target.clone()) {
                targets.push(DebugTarget::Artifact {
                    run: run.id,
                    target: artifact.target.clone(),
                });
            }
        }
    }
    targets
}

pub fn debug_panel(
    ui: &mut egui::Ui,
    ide: &Ide,
    panel: &mut DebugPanel,
    targets: &[DebugTarget],
) -> Vec<DebugAction> {
    let mut actions = Vec::new();
    let session = ide.debug_session();
    let state = session.map(|s| s.state().clone());
    let live = state.as_ref().is_some_and(SessionState::is_live);
    let paused = state == Some(SessionState::Stopped);
    let running = state == Some(SessionState::Running);
    // References are only valid for one stop.
    let stop = ide
        .debug_label()
        .zip(session.map(|s| s.suspend_generation()))
        .map(|((id, _), g)| (id, g));
    if stop != panel.suspend {
        panel.expanded.clear();
        panel.suspend = stop;
    }
    if panel.target.as_ref().is_none_or(|t| !targets.contains(t)) {
        panel.target = targets.first().cloned();
    }

    ui.horizontal(|ui| {
        ui.strong("Debug");
        let label = ui.label("Target:");
        egui::ComboBox::from_id_salt("debug-target")
            .selected_text(
                panel
                    .target
                    .as_ref()
                    .map_or_else(|| "Nothing to debug".to_owned(), DebugTarget::label),
            )
            .show_ui(ui, |ui| {
                for target in targets {
                    ui.selectable_value(&mut panel.target, Some(target.clone()), target.label());
                }
            })
            .response
            .labelled_by(label.id);
        if !live {
            if ui
                .add_enabled(panel.target.is_some(), egui::Button::new("Start Debugging"))
                .on_hover_text("F5")
                .clicked()
                && let Some(target) = panel.target.clone()
            {
                actions.push(DebugAction::Start(target));
            }
        } else {
            let button = |ui: &mut egui::Ui, enabled: bool, text: &str, key: &str| {
                ui.add_enabled(enabled, egui::Button::new(text))
                    .on_hover_text(key)
                    .clicked()
            };
            if button(ui, paused, "Continue", "F5") {
                actions.push(DebugAction::Continue);
            }
            if button(ui, running, "Pause", "F6") {
                actions.push(DebugAction::Pause);
            }
            if button(ui, paused, "Step Over", "F10") {
                actions.push(DebugAction::StepOver);
            }
            if button(ui, paused, "Step Into", "F11") {
                actions.push(DebugAction::StepIn);
            }
            if button(ui, paused, "Step Out", "Shift+F11") {
                actions.push(DebugAction::StepOut);
            }
            if button(ui, true, "Stop", "Shift+F5") {
                actions.push(DebugAction::Stop);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("×").on_hover_text("Close").clicked() {
                actions.push(DebugAction::Close);
            }
        });
    });
    if targets.is_empty() && !live {
        ui.weak(
            "Nothing to debug yet. Build a Rust or .NET project (its executables appear here), \
             or open a Python file of a discovered project.",
        );
    }
    let Some(session) = session else {
        return actions;
    };
    // Status line.
    let mut status = format!(
        "{}: {}",
        ide.debug_label().map(|(_, l)| l).unwrap_or_default(),
        session.state().label()
    );
    if let Some(stop) = session.stop_info() {
        status.push_str(&format!(" ({})", stop.reason));
        if let Some(text) = stop.text.as_ref().or(stop.description.as_ref()) {
            status.push_str(&format!(": {text}"));
        }
    }
    if let Some(code) = session.exit_code() {
        status.push_str(&format!(" - exit code {code}"));
    }
    ui.label(status);
    if let Some(exception) = session.exception() {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "Exception {}: {}",
                exception.id,
                exception.description.as_deref().unwrap_or("")
            ),
        );
    }
    if let Some((path, _)) = ide.debug_position()
        && let SourceMatch::Changed(why) = ide.debug_source_match(path)
    {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("The source shown may not be the code that runs: {why}."),
        );
    }

    // Prediction of the next steps, from the source and observed values.
    ui.horizontal(|ui| {
        let mut on = ide.prediction_settings().enabled;
        if ui
            .checkbox(&mut on, "Predict next steps")
            .on_hover_text(
                "While paused, show what the next statements will do, worked out from the \
                 source and the values shown, without running anything.",
            )
            .changed()
        {
            actions.push(DebugAction::SetPrediction(on));
        }
        if let Some((path, _)) = ide.debug_position() {
            let language = ide.languages().detect(path);
            let id = language.id.clone();
            let overridden = ide
                .prediction_settings()
                .languages
                .get(id.as_str())
                .copied();
            let mut for_language = overridden.unwrap_or(on);
            if ui
                .checkbox(&mut for_language, format!("for {}", language.name))
                .changed()
            {
                let value = (for_language != on).then_some(for_language);
                actions.push(DebugAction::SetPredictionFor(id, value));
            }
        }
    });
    if let Some(status) = crate::prediction_ui::status(ide.prediction()) {
        let response = ui.label(status);
        if let ide_core::prediction::PredictionView::Ready { result, .. } = ide.prediction() {
            response.on_hover_text(crate::prediction_ui::explanation(result));
        }
    }

    ui.columns(3, |columns| {
        // Call stack.
        let ui = &mut columns[0];
        ui.strong("Call stack");
        egui::ScrollArea::vertical()
            .id_salt("debug-frames")
            .max_height(200.0)
            .show(ui, |ui| {
                if !paused {
                    ui.weak("Shown while paused.");
                }
                for frame in session.frames() {
                    let place = match (&frame.path, &frame.source_name) {
                        (Some(path), _) => format!(
                            "{}:{}",
                            path.file_name().unwrap_or_default().to_string_lossy(),
                            frame.line
                        ),
                        (None, Some(name)) => format!("{name}:{}", frame.line),
                        (None, None) => "no source".into(),
                    };
                    let selected = session.selected_frame() == Some(frame.id);
                    if ui
                        .selectable_label(selected, format!("{}  {place}", frame.name))
                        .clicked()
                    {
                        actions.push(DebugAction::SelectFrame(frame.id));
                    }
                }
                if paused && session.more_frames() && ui.button("Load more frames").clicked() {
                    actions.push(DebugAction::MoreFrames);
                }
            });

        // Variables.
        let ui = &mut columns[1];
        ui.strong("Variables");
        egui::ScrollArea::vertical()
            .id_salt("debug-variables")
            .max_height(200.0)
            .show(ui, |ui| {
                for scope in session.scopes() {
                    let title = if scope.expensive {
                        format!("{} (may be slow)", scope.name)
                    } else {
                        scope.name.clone()
                    };
                    variable_node(ui, session, panel, &mut actions, scope.reference, &title, 0);
                }
            });

        // Watch.
        let ui = &mut columns[2];
        ui.strong("Watch");
        ui.weak("Evaluating runs code in the program and can change its state.");
        ui.horizontal(|ui| {
            let input = crate::workflows::named(
                ui.add(
                    egui::TextEdit::singleline(&mut panel.watch_input)
                        .desired_width(160.0)
                        .hint_text("expression"),
                ),
                "Watch expression",
            );
            let submit = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Add").clicked() || submit) && !panel.watch_input.trim().is_empty() {
                actions.push(DebugAction::AddWatch(std::mem::take(
                    &mut panel.watch_input,
                )));
            }
        });
        for watch in session.watches() {
            ui.horizontal(|ui| {
                let result = match &watch.result {
                    WatchResult::NotEvaluated => "not evaluated".to_owned(),
                    WatchResult::Pending => "…".to_owned(),
                    WatchResult::Value { value, .. } => value.clone(),
                    WatchResult::Error(e) => format!("error: {e}"),
                };
                ui.label(format!("{} = {result}", watch.expression));
                if ui
                    .add_enabled(paused, egui::Button::new("Evaluate").small())
                    .clicked()
                {
                    actions.push(DebugAction::EvaluateWatch(watch.id));
                }
                if ui.small_button("×").on_hover_text("Remove").clicked() {
                    actions.push(DebugAction::RemoveWatch(watch.id));
                }
            });
        }
    });

    ui.separator();
    ui.strong("Debug console");
    egui::ScrollArea::vertical()
        .id_salt("debug-console")
        .max_height(120.0)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if session.console_dropped() > 0 {
                ui.weak(format!(
                    "({} earlier lines dropped)",
                    session.console_dropped()
                ));
            }
            let lines: Vec<_> = session.console().collect();
            for line in lines.iter().skip(lines.len().saturating_sub(500)) {
                let text = RichText::new(&line.text).monospace();
                if line.category == "stderr" || line.category == "important" {
                    ui.colored_label(ui.visuals().warn_fg_color, text);
                } else {
                    ui.label(text);
                }
            }
        });
    actions
}

fn variable_node(
    ui: &mut egui::Ui,
    session: &ide_core::debug::DebugSession,
    panel: &mut DebugPanel,
    actions: &mut Vec<DebugAction>,
    reference: i64,
    title: &str,
    depth: usize,
) {
    let open = panel.expanded.contains(&reference);
    let response = egui::CollapsingHeader::new(title)
        .id_salt(("var", reference, depth))
        .open(Some(open))
        .show(ui, |ui| match session.children(reference) {
            None | Some(Children::Loading) => {
                ui.weak("…");
            }
            Some(Children::Failed(e)) => {
                ui.weak(format!("unavailable: {e}"));
            }
            Some(Children::Loaded { items, truncated }) => {
                for item in items {
                    let mut text = format!("{} = {}", item.name, item.value);
                    if let Some(t) = &item.type_name {
                        text.push_str(&format!(": {t}"));
                    }
                    if item.reference > 0 && depth < 8 {
                        if item.lazy {
                            text.push_str(" (opening runs code)");
                        }
                        variable_node(
                            ui,
                            session,
                            panel,
                            actions,
                            item.reference,
                            &text,
                            depth + 1,
                        );
                    } else {
                        ui.label(text);
                    }
                }
                if *truncated {
                    ui.weak("(more values not shown)");
                }
            }
        });
    if response.header_response.clicked() {
        if open {
            panel.expanded.remove(&reference);
            actions.push(DebugAction::Collapse(reference));
        } else {
            panel.expanded.insert(reference);
            actions.push(DebugAction::Expand(reference));
        }
    }
}
