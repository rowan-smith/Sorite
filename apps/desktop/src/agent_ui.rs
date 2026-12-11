//! The agent panel and debugger sharing in the desktop app.
//!
//! The panel shows the objective, the plan to approve, every tool call and
//! its outcome, the files touched, usage against the limits and the
//! actual task results; it offers Stop at every state. The run advances
//! only while the app polls it (`AgentRun::tick`, in the core's
//! `ide_core::ai_session`), never in the background, and it acts only
//! through the core's tool host (`ide_core::ai_tools`): proposals open the
//! normal review, and tasks run only after the user approves the exact
//! configuration.

use eframe::egui::{self, RichText};
use ide_ai::agent::{ActivityKind, AgentLimits, AgentRun, AgentState};
use ide_ai::commands::AiCommand;
use ide_core::Notice;
use ide_core::ai_session::DebuggerGate;

use super::{AxiomApp, Dialog};
use crate::workflows;

/// The agent panel's own state (the run is the core's).
#[derive(Default)]
pub(super) struct AgentPanel {
    pub open: bool,
    pub objective: String,
    pub accept_unknown_cost: bool,
}

enum AgentAction {
    Start,
    ApprovePlan,
    ApproveTask,
    DeclineTask,
    Review,
    Stop,
    Revoke,
    Close,
    New,
}

fn panel(
    ui: &mut egui::Ui,
    agent: &mut AgentPanel,
    run: Option<&AgentRun>,
    cost_known: Option<bool>,
) -> Option<AgentAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.strong("AI Agent");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Close").clicked() {
                action = Some(AgentAction::Close);
            }
        });
    });
    let Some(run) = run else {
        ui.label("Describe what the agent should do. It first proposes a plan; nothing from your workspace is sent until you approve it. Changes are proposals you review, and build or test tasks run only when you approve each one.");
        let field = ui.add(
            egui::TextEdit::multiline(&mut agent.objective)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        workflows::named(field, "Agent objective");
        let limits = AgentLimits::default();
        ui.label(
            RichText::new(format!(
                "Limits: {} steps, {} tool calls, {} tokens, {} files, {} minutes.",
                limits.max_iterations,
                limits.max_tool_calls,
                limits.max_tokens,
                limits.max_files,
                limits.max_wall.as_secs() / 60
            ))
            .small(),
        );
        match cost_known {
            Some(false) => {
                ui.checkbox(
                    &mut agent.accept_unknown_cost,
                    "I accept that the cost of this run cannot be calculated (no prices configured, or usage not reported)",
                );
            }
            Some(true) => {}
            None => {
                ui.label("The agent needs an `agent` route in the [ai] settings, with a model marked as supporting tools.");
            }
        }
        if ui.button("Start").clicked() {
            action = Some(AgentAction::Start);
        }
        return action;
    };
    ui.label(RichText::new(run.objective()).strong());
    ui.label(RichText::new(format!("Sent to {}", run.destination())).small());
    ui.label(format!("State: {}", run.state().label()));
    let limits = run.limits();
    ui.label(
        RichText::new(format!(
            "Steps {}/{} · tool calls {}/{} · files {}/{} · {}",
            run.iterations(),
            limits.max_iterations,
            run.tool_calls(),
            limits.max_tool_calls,
            run.files().count(),
            limits.max_files,
            run.usage().summary(run.pricing())
        ))
        .small(),
    );
    match run.state() {
        AgentState::PlanReady { plan } => {
            ui.separator();
            ui.label(RichText::new("Proposed plan (the model's words)").strong());
            ui.add(egui::Label::new(plan.as_str()).wrap());
            ui.label("Approving lets the agent read files in this folder (not ignored or secret files) and send what it reads to the provider above.");
            ui.horizontal(|ui| {
                if ui.button("Approve plan").clicked() {
                    action = Some(AgentAction::ApprovePlan);
                }
                if ui.button("Stop").clicked() {
                    action = Some(AgentAction::Stop);
                }
            });
        }
        AgentState::NeedsApproval { plan, .. } => {
            ui.separator();
            ui.label(RichText::new(format!("Run “{}”?", plan.label)).strong());
            for detail in &plan.details {
                ui.label(format!("• {detail}"));
            }
            ui.label("It runs with your workspace trust. Its actual exit status and test results are reported back.");
            ui.horizontal(|ui| {
                if ui.button("Run task").clicked() {
                    action = Some(AgentAction::ApproveTask);
                }
                if ui.button("Decline").clicked() {
                    action = Some(AgentAction::DeclineTask);
                }
                if ui.button("Stop").clicked() {
                    action = Some(AgentAction::Stop);
                }
            });
        }
        AgentState::ReviewingProposal { .. } => {
            ui.separator();
            ui.label("The agent proposed changes. Nothing changes until you apply them.");
            ui.horizontal(|ui| {
                if ui.button("Review proposal").clicked() {
                    action = Some(AgentAction::Review);
                }
                if ui.button("Stop").clicked() {
                    action = Some(AgentAction::Stop);
                }
            });
        }
        AgentState::Finished { summary } => {
            ui.separator();
            ui.label(
                RichText::new("Summary (the model's words; task results below are actual)")
                    .strong(),
            );
            ui.add(egui::Label::new(summary.as_str()).wrap());
        }
        state if state.is_terminal() => {}
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.button("Stop").clicked() {
                    action = Some(AgentAction::Stop);
                }
            });
        }
    }
    if !run.state().is_terminal()
        && ui
            .small_button("Revoke agent permission")
            .on_hover_text("Withdraw the permission you gave this run; it stops at once")
            .clicked()
    {
        action = Some(AgentAction::Revoke);
    }
    if run.state().is_terminal() && ui.button("New run").clicked() {
        action = Some(AgentAction::New);
    }
    ui.separator();
    ui.label(RichText::new("Activity").strong());
    egui::ScrollArea::vertical()
        .id_salt("agent-activity")
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for entry in run.activity() {
                let prefix = match entry.kind {
                    ActivityKind::Model => "model",
                    ActivityKind::Tool => "tool",
                    ActivityKind::Decision => "you",
                    ActivityKind::Note => "note",
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "[{:>4}s {prefix}] {}",
                            entry.at.as_secs(),
                            entry.text
                        ))
                        .monospace(),
                    )
                    .wrap(),
                );
            }
            let files: Vec<&str> = run.files().collect();
            if !files.is_empty() {
                ui.label(RichText::new(format!("Files: {}", files.join(", "))).small());
            }
        });
    action
}
impl AxiomApp {
    pub(super) fn toggle_agent(&mut self) {
        self.agent.open = !self.agent.open;
        if self.agent.open {
            self.show_view("ai");
        }
    }

    pub(super) fn agent_panel(&mut self, ui: &mut egui::Ui) {
        let cost_known = self.ide.with_ai(|ai, ide| ai.agent_cost_known(ide));
        let Some(action) = panel(
            ui,
            &mut self.agent,
            self.ide.ai().agent.run.as_ref(),
            cost_known,
        ) else {
            return;
        };
        self.agent_action(action);
    }

    fn agent_action(&mut self, action: AgentAction) {
        let result = match action {
            AgentAction::Close => {
                self.stop_agent("closed by you");
                self.agent.open = false;
                Ok(())
            }
            AgentAction::New => {
                self.ide.ai_mut().agent_new();
                Ok(())
            }
            AgentAction::Start => {
                let objective = self.agent.objective.clone();
                self.ide.with_ai(|ai, ide| {
                    ai.agent_start(ide, &objective, self.agent.accept_unknown_cost)
                })
            }
            AgentAction::ApprovePlan => self.ide.with_ai(|ai, ide| ai.agent_approve_plan(ide)),
            AgentAction::ApproveTask => self.ide.with_ai(|ai, ide| ai.agent_approve_task(ide)),
            AgentAction::DeclineTask => self.ide.with_ai(|ai, ide| ai.agent_decline_task(ide)),
            AgentAction::Stop => {
                self.stop_agent("stopped by you");
                Ok(())
            }
            AgentAction::Revoke => {
                self.ide.with_ai(|ai, ide| ai.agent_revoke(ide));
                Ok(())
            }
            AgentAction::Review => {
                if let Some((proposal, preview)) = self.ide.with_ai(|ai, ide| ai.agent_review(ide))
                {
                    self.dialog = Some(Dialog::Review(Box::new(workflows::Review::new(
                        proposal, preview,
                    ))));
                }
                Ok(())
            }
        };
        if let Err(message) = result {
            self.notify(Notice::Info(message));
        }
    }

    pub(super) fn stop_agent(&mut self, reason: &str) {
        self.ide.with_ai(|ai, ide| ai.agent_stop(ide, reason));
    }

    /// The user finished reviewing an agent proposal.
    pub(super) fn agent_review_done(&mut self, applied: Option<Vec<String>>) {
        self.ide.ai_mut().agent_review_done(applied);
    }

    // ---- debugger sharing ------------------------------------------------------

    /// Ask before any debugger state is shared; `then` runs afterwards.
    pub(super) fn offer_debugger_sharing(&mut self, then: Option<AiCommand>) {
        match self.ide.with_ai(|ai, ide| ai.debugger_destinations(ide)) {
            Ok(destinations) => self.dialog = Some(Dialog::AllowDebugger { destinations, then }),
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    pub(super) fn allow_debugger_sharing(&mut self) {
        match self.ide.with_ai(|ai, ide| ai.allow_debugger(ide)) {
            Ok(message) => self.notify(Notice::Info(message)),
            Err(message) => self.notify(Notice::Warning(message)),
        }
    }

    pub(super) fn stop_debugger_sharing(&mut self) {
        self.ide.ai_mut().stop_debugger();
        self.notify(Notice::Info(
            "Debugger state is no longer shared with AI".into(),
        ));
    }

    /// A debugger command: ask for the separate permission first.
    pub(super) fn debugger_command(&mut self, command: AiCommand) {
        match self.ide.with_ai(|ai, ide| ai.debugger_gate(ide, command)) {
            DebuggerGate::NotPaused(message) => self.notify(Notice::Info(message)),
            DebuggerGate::NeedsConsent => self.offer_debugger_sharing(Some(command)),
            DebuggerGate::Ready => self.ai_command(command),
        }
    }
}
