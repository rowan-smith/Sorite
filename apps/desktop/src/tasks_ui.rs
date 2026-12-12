//! The Run window's tasks (NF-016) and the task editor. The model is
//! `ide_workbench::model::tasks`; output is drawn by the editor view.
//!
//! Everything here renders core state and sends intents: running,
//! cancelling and configuring go through `Ide`, which checks trust and
//! limits. Nothing is language-specific.

use std::path::PathBuf;

use eframe::egui::{self, Key};
use ide_core::Ide;
use ide_core::languages::provider::{TaskAction, TaskSeverity, TestOutcome};
use ide_core::tasks::{EnvOverride, RunId, TaskCommand, TaskConfig, TaskId};
use ide_editor_view::View;
use ide_workbench::model::icons::Icon;
use ide_workbench::model::tasks::{OutputSource, Tab, Tasks, state_text};
use ide_workbench::model::terminal::LinkTarget;

use crate::components::{self, ToolItem};
use crate::editor_host::Host;
use crate::present::OUTPUT_SLOT;
use crate::text_view;
use crate::workflows::named;

#[derive(Default)]
pub struct TasksPanel {
    pub model: Tasks,
    /// The selected task's toolchain line and the toolchains its project
    /// can use. Re-read every few seconds; reading them touches the disk
    /// (nothing is run).
    toolchain: Option<ToolchainLine>,
    /// The output, drawn by the editor view.
    output: Option<View>,
    /// Keep the end of the output in view.
    follow: bool,
}

impl std::fmt::Debug for TasksPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TasksPanel")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct ToolchainLine {
    project: String,
    read_at: std::time::Instant,
    text: String,
    candidates: Vec<ide_core::languages::provider::ToolchainCandidate>,
    selected: Option<PathBuf>,
}

impl TasksPanel {
    /// Re-read the toolchain line on the next frame.
    pub fn refresh_toolchain(&mut self) {
        self.toolchain = None;
    }

    /// Show a run just started, following its output.
    pub fn show_run(&mut self, run: RunId) {
        self.model.show_run(run);
        self.follow = true;
    }
}

/// What the Run window asks the app to do.
#[derive(Debug)]
pub enum TasksAction {
    Run(TaskId),
    Cancel(RunId),
    Configure(Option<TaskId>),
    NewCustom,
    OpenProblem(RunId, usize),
    OpenTest(RunId, usize),
    /// Use this toolchain for the project (`None`: forget the choice).
    SelectToolchain(String, Option<PathBuf>),
    /// Ctrl+click on a file:line in the output.
    OpenLink(LinkTarget),
}

pub fn tasks_panel(
    ui: &mut egui::Ui,
    ide: &Ide,
    panel: &mut TasksPanel,
    host: &mut Host,
    font_size: f32,
) -> Vec<TasksAction> {
    let mut actions = Vec::new();
    let view = panel.model.view(ide);
    let configs = &view.configs;
    let selected = panel.model.selected.clone();
    ui.horizontal(|ui| {
        let selected_label = selected
            .as_ref()
            .and_then(|id| configs.iter().find(|c| &c.id == id))
            .map_or_else(|| "No tasks".to_owned(), |c| c.label.clone());
        let label = ui.label("Task:");
        egui::ComboBox::from_id_salt("task-select")
            .selected_text(selected_label)
            .show_ui(ui, |ui| {
                for config in configs {
                    let text = format!("{} ({})", config.label, config.action.label());
                    ui.selectable_value(&mut panel.model.selected, Some(config.id.clone()), text);
                }
            })
            .response
            .labelled_by(label.id);
        let rerun = Tasks::rerun_target(&view);
        let stop = Tasks::stoppable(&view);
        let items = [
            ToolItem {
                icon: Icon::Play,
                name: "Run Task",
                shortcut: None,
                priority: 5,
                enabled: selected.is_some(),
            },
            ToolItem {
                icon: Icon::Restart,
                name: "Run Task Again",
                shortcut: None,
                priority: 4,
                enabled: rerun.is_some() && stop.is_none(),
            },
            ToolItem {
                icon: Icon::Stop,
                name: "Stop Task",
                shortcut: None,
                priority: 4,
                enabled: stop.is_some(),
            },
            ToolItem {
                icon: Icon::Settings,
                name: "Edit Task…",
                shortcut: None,
                priority: 2,
                enabled: selected.is_some(),
            },
            ToolItem {
                icon: Icon::Plus,
                name: "New Command…",
                shortcut: None,
                priority: 1,
                enabled: true,
            },
        ];
        match components::toolbar(ui, "run", &items) {
            Some(0) => actions.extend(selected.clone().map(TasksAction::Run)),
            Some(1) => actions.extend(rerun.map(TasksAction::Run)),
            Some(2) => actions.extend(stop.map(TasksAction::Cancel)),
            Some(3) => actions.push(TasksAction::Configure(selected.clone())),
            Some(4) => actions.push(TasksAction::NewCustom),
            _ => {}
        }
    });
    let project = panel
        .model
        .selected
        .as_ref()
        .and_then(|id| ide.task_config(id))
        .and_then(|c| c.project.clone());
    if let Some(project) = project {
        let stale = panel.toolchain.as_ref().is_none_or(|line| {
            // A line read while the projects were being found again (a
            // toolchain discovery finished) is incomplete: read it again
            // soon rather than in 5 s.
            let again = if line.text.is_empty() || line.candidates.is_empty() {
                std::time::Duration::from_millis(250)
            } else {
                std::time::Duration::from_secs(5)
            };
            line.project != project || line.read_at.elapsed() > again
        });
        if stale {
            use ide_core::languages::provider::ToolchainStatus;
            let text = match ide.toolchain_status(&project) {
                Some(Ok(ToolchainStatus::Found { name, version, .. })) => {
                    format!("Toolchain: {name} {}", version.unwrap_or_default())
                }
                Some(Ok(ToolchainStatus::Missing { name, guidance })) => {
                    format!("Toolchain missing ({name}): {guidance}")
                }
                Some(Err(err)) => format!("Toolchain unknown: {err}"),
                None => String::new(),
            };
            panel.toolchain = Some(ToolchainLine {
                candidates: ide.toolchain_candidates(&project),
                selected: ide.selected_toolchain(&project).map(PathBuf::from),
                project,
                read_at: std::time::Instant::now(),
                text,
            });
        }
        if let Some(line) = &panel.toolchain {
            // The status wraps on its own line: a long one (a missing
            // toolchain's guidance) must not push the selector off screen.
            if !line.text.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(&line.text).weak()).wrap());
            }
            ui.horizontal(|ui| {
                if line.candidates.is_empty() && line.selected.is_none() {
                    return;
                }
                let current = line.selected.as_ref().map_or_else(
                    || "Default".to_owned(),
                    |path| {
                        line.candidates
                            .iter()
                            .find(|c| &c.path == path)
                            .map_or_else(|| path.display().to_string(), |c| c.label.clone())
                    },
                );
                let label = ui.label("Use:");
                egui::ComboBox::from_id_salt("toolchain-select")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(line.selected.is_none(), "Default (from PATH)")
                            .clicked()
                        {
                            actions.push(TasksAction::SelectToolchain(line.project.clone(), None));
                        }
                        for candidate in &line.candidates {
                            let chosen = line.selected.as_ref() == Some(&candidate.path);
                            let response = ui
                                .add_enabled(
                                    candidate.problem.is_none(),
                                    egui::Button::selectable(chosen, &candidate.label),
                                )
                                .on_hover_text(candidate.path.display().to_string());
                            let response = match &candidate.problem {
                                Some(problem) => response.on_disabled_hover_text(problem),
                                None => response,
                            };
                            if response.clicked() {
                                actions.push(TasksAction::SelectToolchain(
                                    line.project.clone(),
                                    Some(candidate.path.clone()),
                                ));
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        }
    }
    if configs.is_empty() {
        ui.weak(
            "No tasks yet. Projects offer tasks once their language support provides them; \
             add your own with New Command….",
        );
    }
    let Some(run) = view.run() else {
        return actions;
    };
    ui.horizontal(|ui| {
        if view.runs.len() > 1 {
            egui::ComboBox::from_id_salt("task-runs")
                .selected_text(format!("Run {}", run.id.0))
                .show_ui(ui, |ui| {
                    for r in view.runs.iter().rev() {
                        ui.selectable_value(
                            &mut panel.model.run,
                            Some(r.id),
                            format!("Run {}: {} - {}", r.id.0, r.label, state_text(&r.state)),
                        );
                    }
                });
        }
        let duration = run
            .duration
            .map(|d| format!(" in {:.1} s", d.as_secs_f64()))
            .unwrap_or_default();
        ui.label(format!(
            "{}: {}{duration}",
            run.label,
            state_text(&run.state)
        ));
        ui.weak(format!("({})", run.provenance));
    });
    let passed = run
        .tests
        .iter()
        .filter(|t| t.result.outcome == TestOutcome::Passed)
        .count();
    let failed = run
        .tests
        .iter()
        .filter(|t| t.result.outcome == TestOutcome::Failed)
        .count();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut panel.model.tab, Tab::Output, "Output");
        ui.selectable_value(&mut panel.model.tab, Tab::Errors, "Errors");
        ui.selectable_value(
            &mut panel.model.tab,
            Tab::Problems,
            format!("Problems ({})", run.problems.len()),
        );
        ui.selectable_value(
            &mut panel.model.tab,
            Tab::Tests,
            format!("Tests ({passed} passed, {failed} failed)"),
        );
    });
    ui.separator();
    match panel.model.tab {
        Tab::Output | Tab::Errors => {
            if panel.model.sync_output(ide) {
                ui.ctx().request_repaint();
            }
            let Some(buffer) = panel.model.output() else {
                return actions;
            };
            let ppp = ui.ctx().pixels_per_point();
            let theme = ide_workbench::model::tokens::editor_theme(ide.theme());
            host.prepare(ppp, font_size, &theme);
            let muted = crate::style::tokens(ui.ctx()).palette.text_muted.0;
            let src = OutputSource { buffer, muted };
            let label = if panel.model.tab == Tab::Output {
                format!("Output: {}", run.label)
            } else {
                format!("Errors: {}", run.label)
            };
            let view = panel.output.get_or_insert_with(text_view::new_view);
            let line_text = |i: usize| buffer.line(i).to_owned();
            if let Some(link) = text_view::show(
                ui,
                host,
                view,
                &src,
                &line_text,
                &label,
                OUTPUT_SLOT,
                &mut panel.follow,
            ) {
                actions.push(TasksAction::OpenLink(link));
            }
        }
        Tab::Problems => {
            egui::ScrollArea::vertical()
                .id_salt("task-problems")
                .show(ui, |ui| {
                    if run.problems.is_empty() {
                        ui.weak("The tool reported no problems Sorite could read.");
                    }
                    for (i, p) in run.problems.iter().enumerate() {
                        let d = &p.diagnostic;
                        let severity = match d.severity {
                            TaskSeverity::Error => "error",
                            TaskSeverity::Warning => "warning",
                            TaskSeverity::Note => "note",
                        };
                        let text = format!(
                            "{severity} {}:{}{}  {}",
                            d.path.display(),
                            d.line,
                            d.column.map(|c| format!(":{c}")).unwrap_or_default(),
                            d.message
                        );
                        if p.location.is_some() {
                            if ui.selectable_label(false, text).clicked() {
                                actions.push(TasksAction::OpenProblem(run.id, i));
                            }
                        } else {
                            ui.label(text).on_hover_text("Outside the open folder");
                        }
                    }
                    for line in &run.malformed {
                        ui.weak(format!("unreadable: {line}"));
                    }
                    if run.dropped_items > 0 {
                        ui.weak(format!("{} more results were not kept", run.dropped_items));
                    }
                });
        }
        Tab::Tests => {
            egui::ScrollArea::vertical()
                .id_salt("task-tests")
                .show(ui, |ui| {
                    if run.tests.is_empty() {
                        ui.weak("No test results were reported.");
                    }
                    for (i, t) in run.tests.iter().enumerate() {
                        let outcome = match t.result.outcome {
                            TestOutcome::Passed => "PASS",
                            TestOutcome::Failed => "FAIL",
                            TestOutcome::Skipped => "SKIP",
                            TestOutcome::Errored => "ERROR",
                        };
                        let text = format!(
                            "{outcome} {}{}",
                            t.result.name,
                            t.result
                                .message
                                .as_deref()
                                .map(|m| format!("  {m}"))
                                .unwrap_or_default()
                        );
                        if t.location.is_some() {
                            if ui.selectable_label(false, text).clicked() {
                                actions.push(TasksAction::OpenTest(run.id, i));
                            }
                        } else {
                            ui.label(text);
                        }
                    }
                });
        }
    }
    actions
}

// ---- task editor ---------------------------------------------------------------

/// A task being edited. Arguments are one per line, passed exactly as
/// written (no shell quoting or expansion).
#[derive(Debug, Clone)]
pub struct TaskDraft {
    pub id: Option<TaskId>,
    pub provider: bool,
    pub label: String,
    pub action: TaskAction,
    pub program: String,
    pub args: String,
    pub cwd: String,
    pub env: Vec<(String, String, bool)>,
    pub error: Option<String>,
}

impl TaskDraft {
    pub fn new_custom() -> Self {
        Self {
            id: None,
            provider: false,
            label: String::new(),
            action: TaskAction::Run,
            program: String::new(),
            args: String::new(),
            cwd: String::new(),
            env: Vec::new(),
            error: None,
        }
    }

    pub fn from_config(config: &TaskConfig) -> Self {
        let (provider, program, args) = match &config.command {
            TaskCommand::Custom { program, args } => (false, program.clone(), args.join("\n")),
            TaskCommand::Provider { provider, .. } => (
                true,
                format!("provided by {provider}"),
                config.extra_args.join("\n"),
            ),
        };
        Self {
            id: Some(config.id.clone()),
            provider,
            label: config.label.clone(),
            action: config.action,
            program,
            args,
            cwd: config
                .cwd
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            env: config
                .env
                .iter()
                // A secret's value never reaches the editor: it is kept
                // when the field is left empty (as in the WebView).
                .map(|e| {
                    let value = if e.secret {
                        String::new()
                    } else {
                        e.value.clone()
                    };
                    (e.name.clone(), value, e.secret)
                })
                .collect(),
            error: None,
        }
    }

    /// The configuration to save, on top of `base` for an existing task.
    pub fn to_config(&self, base: Option<&TaskConfig>) -> TaskConfig {
        let args: Vec<String> = if self.args.is_empty() {
            Vec::new()
        } else {
            ide_workbench::model::tasks::args_from_text(&self.args)
        };
        let mut config = base.cloned().unwrap_or_else(|| {
            TaskConfig::custom(self.label.clone(), self.action, self.program.clone())
        });
        config.label = self.label.trim().to_owned();
        if self.provider {
            config.extra_args = args;
        } else {
            config.action = self.action;
            config.command = TaskCommand::Custom {
                program: self.program.trim().to_owned(),
                args,
            };
        }
        config.cwd = (!self.cwd.trim().is_empty()).then(|| PathBuf::from(self.cwd.trim()));
        config.env = self
            .env
            .iter()
            .filter(|(name, ..)| !name.trim().is_empty())
            .map(|(name, value, secret)| {
                let name = name.trim().to_owned();
                // An empty secret keeps the value saved under its name.
                let kept = (*secret && value.is_empty())
                    .then(|| {
                        base.and_then(|b| b.env.iter().find(|e| e.secret && e.name == name))
                            .map(|e| e.value.clone())
                    })
                    .flatten();
                EnvOverride {
                    value: kept.unwrap_or_else(|| value.clone()),
                    name,
                    secret: *secret,
                }
            })
            .collect();
        config
    }
}

pub enum DraftAction {
    None,
    Save,
    Delete,
    Cancel,
}

pub fn task_editor(ui: &mut egui::Ui, draft: &mut TaskDraft) -> DraftAction {
    let mut action = DraftAction::None;
    ui.heading(if draft.id.is_some() {
        "Edit Task"
    } else {
        "New Command"
    });
    egui::Grid::new("task-editor")
        .num_columns(2)
        .show(ui, |ui| {
            let label = ui.label("Name:");
            ui.text_edit_singleline(&mut draft.label)
                .labelled_by(label.id);
            ui.end_row();
            let label = ui.label("Kind:");
            if draft.provider {
                ui.label(draft.action.label());
            } else {
                egui::ComboBox::from_id_salt("task-kind")
                    .selected_text(draft.action.label())
                    .show_ui(ui, |ui| {
                        for action in TaskAction::ALL {
                            ui.selectable_value(&mut draft.action, action, action.label());
                        }
                    })
                    .response
                    .labelled_by(label.id);
            }
            ui.end_row();
            let label = ui.label("Program:");
            if draft.provider {
                ui.label(&draft.program);
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut draft.program)
                        .hint_text("a name on PATH, or a path")
                        .desired_width(crate::style::sizes(ui.ctx()).field_wide),
                )
                .labelled_by(label.id);
            }
            ui.end_row();
            let label = ui.label(if draft.provider {
                "Extra arguments\n(one per line):"
            } else {
                "Arguments\n(one per line):"
            });
            ui.add(
                egui::TextEdit::multiline(&mut draft.args)
                    .desired_rows(3)
                    .desired_width(crate::style::sizes(ui.ctx()).field_wide)
                    .font(egui::TextStyle::Monospace),
            )
            .labelled_by(label.id);
            ui.end_row();
            let label = ui.label("Folder:");
            ui.add(
                egui::TextEdit::singleline(&mut draft.cwd)
                    .hint_text("relative to the workspace (empty: default)")
                    .desired_width(crate::style::sizes(ui.ctx()).field_wide),
            )
            .labelled_by(label.id);
            ui.end_row();
        });
    ui.label("Environment:");
    let mut remove = None;
    for (i, (name, value, secret)) in draft.env.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            named(
                ui.add(
                    egui::TextEdit::singleline(name)
                        .desired_width(crate::style::sizes(ui.ctx()).field_narrow)
                        .hint_text("NAME"),
                ),
                &format!("Variable {} name", i + 1),
            );
            named(
                ui.add(
                    egui::TextEdit::singleline(value)
                        .desired_width(crate::style::sizes(ui.ctx()).field_narrow)
                        .password(*secret)
                        .hint_text(if *secret { "unchanged" } else { "value" }),
                ),
                &format!("Variable {} value", i + 1),
            );
            ui.checkbox(secret, "Secret");
            if ui.small_button("×").on_hover_text("Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        draft.env.remove(i);
    }
    if ui.small_button("+ Variable").clicked() {
        draft.env.push((String::new(), String::new(), false));
    }
    ui.weak("Arguments are passed exactly as written; nothing is run through a shell. Secret values are hidden here and never logged or shared.");
    if let Some(error) = &draft.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            action = DraftAction::Save;
        }
        if draft.id.is_some() && !draft.provider && ui.button("Delete").clicked() {
            action = DraftAction::Delete;
        }
        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            action = DraftAction::Cancel;
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The editor never holds a secret's value; saving it unchanged keeps
    /// the value (the WebView's `…without_revealing_secrets`).
    #[test]
    fn the_editor_never_holds_a_secret_and_keeps_it_when_unchanged() {
        let mut config = TaskConfig::custom("greet", TaskAction::Run, "sh");
        config.env = vec![
            EnvOverride {
                name: "GREETING".into(),
                value: "hello".into(),
                secret: false,
            },
            EnvOverride {
                name: "TOKEN".into(),
                value: "s3cret".into(),
                secret: true,
            },
        ];
        let mut draft = TaskDraft::from_config(&config);
        assert_eq!(draft.env[0].1, "hello");
        assert_eq!(draft.env[1].1, "", "the secret is not in the editor");
        assert!(format!("{draft:?}").find("s3cret").is_none());
        draft.label = "greet twice".into();
        let saved = draft.to_config(Some(&config));
        assert_eq!(saved.env[1].value, "s3cret", "kept when left empty");
        draft.env[1].1 = "new".into();
        assert_eq!(draft.to_config(Some(&config)).env[1].value, "new");
    }
}
