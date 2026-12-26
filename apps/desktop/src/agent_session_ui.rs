//! Native agent session views (AG-010, ADR 0076): the charter dialog in
//! fixed first-party chrome, the always-visible agent session indicator in
//! the status bar, and the session part of an Agents window run card
//! (charter, owned breakpoints, audit with JSON export, evidence by kind,
//! late results). Agent sessions exist only in test builds until the owner
//! accepts AG-012, so in a product build none of this is ever drawn.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::agent_builds::{
    BUILDING_RUNS_CODE, DEFAULT_BUILD_MINUTES, DEFAULT_BUILDS, MAX_BUILD_MINUTES, MAX_BUILDS,
    OFFLINE_IS_NOT_ISOLATION,
};
use ide_core::agent_sessions::{AgentSessionState, CharterDraft};
use ide_core::ai::run::RunId;
use ide_core::contracts::wire::{AgentSessionId, CharterBudgets, OperationClass};
use ide_workbench::model::agents::{BuildRow, BuildRunRow, SessionRow};

use ide_core::Notice;

use super::SoriteApp;
use crate::style;

/// What the person did in an agent session's part of a run card.
pub(super) enum SessionAct {
    Interrupt(AgentSessionId),
    Resume(AgentSessionId),
    TakeOver(AgentSessionId),
    End(AgentSessionId),
    ExportAudit(AgentSessionId),
    UseCommit(AgentSessionId, u64),
    DismissCommit(AgentSessionId, u64),
    ApproveHttp(AgentSessionId, u64),
    /// The highlighted evidence row was shown: highlight once.
    Highlighted,
    DeclineHttp(AgentSessionId, u64),
    ApproveBuild {
        session: AgentSessionId,
        approval: u64,
        builds: u32,
        minutes: u32,
    },
    DeclineBuild(AgentSessionId, u64),
    StopBuild(AgentSessionId, u64),
}

/// What an operation class lets the agent do, in the person's words.
fn class_words(class: OperationClass) -> &'static str {
    match class {
        OperationClass::DebugObserve => "Read its own debug sessions (threads, frames, variables)",
        OperationClass::DebugObserveUser => {
            "Read a debug session you started, once you allow that one"
        }
        OperationClass::DebugLaunch => "Debug the run configurations listed below",
        OperationClass::DebugBreakpoints => "Add and remove its own unconditional breakpoints",
        OperationClass::DebugExecution => "Continue, pause and step its own debug sessions",
        OperationClass::DebugDisassembly => "Read disassembly of its own debug sessions",
        OperationClass::DebugTerminate => "Stop its own debug sessions",
        OperationClass::PredictionCompare => "Compare Sorite's predictions with what it observed",
        OperationClass::TestsRun => "Run the tests listed below",
        OperationClass::ProfileCapture => {
            "Profile the profile configurations listed below, for a limited time"
        }
        OperationClass::ArtifactsInspect => {
            "Inspect the outputs of the configurations listed below and make compiler listings of their sources"
        }
        OperationClass::HttpSend => {
            "Send saved HTTP requests to this computer (loopback), each only after you approve it"
        }
        OperationClass::BuildRun => {
            "Build the programs of the run configurations listed below, each only after you approve what its build runs"
        }
        _ => "An operation this version does not describe",
    }
}

/// The charter dialog's body. `asked` is the host's draft as the request
/// arrived; `draft` is what the person edits. Returns `Some(true)` to
/// approve, `Some(false)` to decline, `None` to keep it open (or, with
/// `close`, to leave it for later).
pub(super) fn charter_dialog(
    ui: &mut egui::Ui,
    app_roots: &[(ide_core::workspace::RootId, String)],
    run: RunId,
    asked: &CharterDraft,
    draft: &mut CharterDraft,
    files: &[String],
    close: &mut bool,
) -> Option<bool> {
    let c = style::colors(ui.ctx());
    let t = style::tokens(ui.ctx());
    ui.heading("Agent session request");
    ui.label(format!(
        "Agent run {} asks to work in an agent session. It gets only what you leave checked, until the session ends or you end it.",
        run.0
    ));
    ui.add_space(t.spacing.s);
    // The agent's words, framed as such: they grant nothing.
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let r = ui.label(egui::RichText::new("The agent says:").color(c.muted));
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, "The agent's words"));
        let words = if asked.purpose.is_empty() {
            "(nothing)".to_owned()
        } else {
            format!("“{}”", asked.purpose)
        };
        ui.label(egui::RichText::new(words).italics());
    });
    if !files.is_empty() {
        ui.add(
            egui::Label::new(format!(
                "This run was given {}. Their text may have shaped the request. It grants nothing.",
                files.join(", ")
            ))
            .wrap(),
        );
    }
    ui.add_space(t.spacing.s);
    egui::ScrollArea::vertical()
        .max_height(360.0)
        .show(ui, |ui| {
            ui.strong("It may");
            for class in &asked.classes {
                let mut on = draft.classes.contains(class);
                let r = ui.checkbox(&mut on, class_words(*class));
                r.widget_info(|| {
                    WidgetInfo::selected(Role::CheckBox, true, on, class_words(*class))
                });
                if on {
                    draft.classes.insert(*class);
                } else {
                    draft.classes.remove(class);
                }
            }
            if [OperationClass::TestsRun, OperationClass::BuildRun]
                .iter()
                .any(|class| asked.classes.contains(class))
            {
                ui.label(egui::RichText::new(BUILDING_RUNS_CODE).color(c.muted));
            }
            if asked.classes.is_empty() {
                ui.weak("Nothing: the request names no operation.");
            }
            ui.add_space(t.spacing.s);
            ui.strong("Folders");
            for root in &asked.roots {
                let name = app_roots
                    .iter()
                    .find(|(id, _)| *id == root.0)
                    .map_or_else(|| format!("folder {}", root.0 .0), |(_, n)| n.clone());
                let mut on = draft.roots.contains(root);
                ui.checkbox(&mut on, name);
                draft.roots.retain(|r| r != root || on);
                if on && !draft.roots.contains(root) {
                    draft.roots.push(*root);
                }
            }
            if asked.roots.is_empty() {
                ui.weak("None");
            }
            if !asked.configurations.is_empty() {
                ui.add_space(t.spacing.s);
                ui.strong("Run configurations, exactly as they are now");
                for config in &asked.configurations {
                    let mut on = draft.configurations.contains(config);
                    ui.checkbox(&mut on, &config.id);
                    draft.configurations.retain(|c| c != config || on);
                    if on && !draft.configurations.contains(config) {
                        draft.configurations.push(config.clone());
                    }
                }
            }
            if !asked.tests.is_empty() {
                ui.add_space(t.spacing.s);
                ui.strong("Tests");
                for test in &asked.tests {
                    let mut on = draft.tests.contains(test);
                    ui.checkbox(&mut on, test);
                    draft.tests.retain(|x| x != test || on);
                    if on && !draft.tests.contains(test) {
                        draft.tests.push(test.clone());
                    }
                }
            }
            if !asked.unknown.is_empty() {
                ui.add_space(t.spacing.s);
                ui.colored_label(c.warning, "Not found here (never granted):");
                for what in &asked.unknown {
                    ui.label(format!("• {what}"));
                }
            }
            ui.add_space(t.spacing.s);
            ui.strong("Limits");
            budgets(ui, &mut draft.budgets);
            ui.add_space(t.spacing.s);
            ui.checkbox(
                &mut draft.record_values,
                "Record runtime values in the audit (off: only sizes and hashes)",
            );
            ui.checkbox(
                &mut draft.include_conditional_breakpoints,
                "Include my conditional breakpoints and logpoints in its debug sessions (the debugger evaluates them during its runs)",
            );
        });
    ui.add_space(t.spacing.s);
    let mut decided = None;
    ui.horizontal(|ui| {
        if crate::components::granting_button(ui, "Approve Session", !draft.classes.is_empty()).1 {
            decided = Some(true);
        }
        if ui.button("Decline").clicked() {
            decided = Some(false);
        }
        if crate::components::safe_button(ui, "Later").clicked() {
            *close = true;
        }
    });
    decided
}

fn budgets(ui: &mut egui::Ui, b: &mut CharterBudgets) {
    let m = CharterBudgets::MAX;
    egui::Grid::new("charter-budgets")
        .num_columns(2)
        .show(ui, |ui| {
            let row = |ui: &mut egui::Ui, label: &str, value: &mut u32, max: u32| {
                ui.label(label);
                let r = ui.add(egui::DragValue::new(value).range(1..=max));
                r.widget_info(|| {
                    let mut info = WidgetInfo::labeled(Role::SpinButton, true, label);
                    info.value = Some(f64::from(*value));
                    info
                });
                ui.end_row();
            };
            row(ui, "Minutes", &mut b.expiry_minutes, m.expiry_minutes);
            row(ui, "Operations", &mut b.operations, m.operations);
            row(
                ui,
                "State-changing operations",
                &mut b.state_changing,
                m.state_changing,
            );
            row(ui, "Breakpoints at once", &mut b.breakpoints, m.breakpoints);
            row(ui, "Launches", &mut b.launches, m.launches);
            row(ui, "Stops", &mut b.stops, m.stops);
        });
}

/// A build the agent asked for: what it runs, and how often it may.
fn build_approval(
    ui: &mut egui::Ui,
    session: AgentSessionId,
    build: &BuildRow,
    acts: &mut Vec<SessionAct>,
) {
    let c = style::colors(ui.ctx());
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(format!("Agent build ({})", build.state));
        ui.strong(&build.title);
        if let Some(why) = &build.reason {
            ui.label(why);
        }
        if !build.changed.is_empty() {
            ui.colored_label(
                c.warning,
                format!("Changed since you approved: {}", build.changed.join(", ")),
            );
        }
        if !build.waiting {
            return;
        }
        if let Some(command) = &build.command {
            ui.monospace(command);
        }
        for line in &build.makes {
            ui.label(egui::RichText::new(line).color(c.muted));
        }
        if !build.code.is_empty() {
            ui.label("Runs while it builds:");
            for line in &build.code {
                ui.label(format!("• {line}"));
            }
        }
        if !build.tools.is_empty() {
            egui::CollapsingHeader::new(format!("Tools it starts ({})", build.tools.len()))
                .id_salt(("agent-build-tools", session.0, build.id))
                .show(ui, |ui| {
                    for line in &build.tools {
                        ui.label(egui::RichText::new(line).monospace().color(c.muted));
                    }
                });
        }
        ui.label(egui::RichText::new(BUILDING_RUNS_CODE).color(c.muted));
        ui.label(egui::RichText::new(OFFLINE_IS_NOT_ISOLATION).color(c.muted));
        let key = egui::Id::unique(("agent-build-limits", session.0, build.id));
        let (mut builds, mut minutes) = ui
            .data(|d| d.get_temp(key))
            .unwrap_or((DEFAULT_BUILDS, DEFAULT_BUILD_MINUTES));
        if !build.tests {
            ui.horizontal_wrapped(|ui| {
                for (label, value, max) in [
                    ("Builds", &mut builds, MAX_BUILDS),
                    ("Minutes each", &mut minutes, MAX_BUILD_MINUTES),
                ] {
                    ui.label(label);
                    let r = ui.add(egui::DragValue::new(value).range(1..=max));
                    r.widget_info(|| {
                        let mut info = WidgetInfo::labeled(Role::SpinButton, true, label);
                        info.value = Some(f64::from(*value));
                        info
                    });
                }
            });
            ui.data_mut(|d| d.insert_temp(key, (builds, minutes)));
        }
        ui.horizontal_wrapped(|ui| {
            let (label, hint) = if build.tests {
                (
                    "Approve Test Build",
                    "Let the agent's test runs build with these files. Any change asks again.",
                )
            } else {
                (
                    "Approve Build",
                    "Let the agent run exactly this build. A change to what it runs asks again; ordinary source files may change.",
                )
            };
            let (r, chosen) = crate::components::granting_button(ui, label, true);
            r.on_hover_text(hint);
            if chosen {
                acts.push(SessionAct::ApproveBuild {
                    session,
                    approval: build.id,
                    builds,
                    minutes,
                });
            }
            if ui.button("Decline").clicked() {
                acts.push(SessionAct::DeclineBuild(session, build.id));
            }
        });
    });
}

/// One build of the agent, with a way to stop it.
fn build_run(
    ui: &mut egui::Ui,
    session: AgentSessionId,
    build: &BuildRunRow,
    acts: &mut Vec<SessionAct>,
) {
    let c = style::colors(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.label(&build.text);
        if build.running && ui.button("Stop Build").clicked() {
            acts.push(SessionAct::StopBuild(session, build.build));
        }
    });
    if let Some(note) = &build.note {
        ui.label(egui::RichText::new(note).color(c.muted));
    }
}

/// The session part of a run card in the Agents window.
pub(super) fn session_card(
    ui: &mut egui::Ui,
    session: &SessionRow,
    highlight: Option<(AgentSessionId, u64)>,
    acts: &mut Vec<SessionAct>,
) {
    let c = style::colors(ui.ctx());
    let t = style::tokens(ui.ctx());
    ui.add_space(t.spacing.s);
    ui.strong(format!("Agent session {}", session.id.0));
    ui.label(format!(
        "{} · {} min left · {} in flight",
        session.state, session.minutes_left, session.in_flight
    ));
    if session.audit_full {
        ui.colored_label(
            c.warning,
            "Paused: its audit is full. End the session, or export the audit and end it.",
        );
    }
    ui.label(egui::RichText::new(&session.budget).color(c.muted));
    for line in &session.charter {
        ui.label(egui::RichText::new(line).color(c.muted));
    }
    for resource in &session.resources {
        ui.label(egui::RichText::new(format!("Owns {resource}")).color(c.muted));
    }
    if !session.breakpoints.is_empty() {
        ui.label(format!(
            "Agent breakpoints: {}",
            session.breakpoints.join("; ")
        ));
    }
    if session.withheld > 0 {
        ui.label(
            egui::RichText::new(format!(
                "{} of your conditional breakpoints or logpoints are withheld from its debug sessions",
                session.withheld
            ))
            .color(c.muted),
        );
    }
    if !session.late.is_empty() {
        ui.colored_label(c.warning, "After you stopped it:");
        for line in &session.late {
            ui.label(format!("• {line}"));
        }
    }
    if session.live {
        ui.horizontal_wrapped(|ui| {
            if session.paused {
                if ui.button("Resume").clicked() {
                    acts.push(SessionAct::Resume(session.id));
                }
            } else if ui.button("Interrupt").clicked() {
                acts.push(SessionAct::Interrupt(session.id));
            }
            if ui.button("Take Over").clicked() {
                acts.push(SessionAct::TakeOver(session.id));
            }
            if ui.button("End Session").clicked() {
                acts.push(SessionAct::End(session.id));
            }
        });
    }
    for commit in &session.commits {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(format!("Proposed commit ({})", commit.state));
            ui.strong(&commit.summary);
            if !commit.body.is_empty() {
                ui.label(&commit.body);
            }
            ui.label(
                egui::RichText::new(format!(
                    "Stage {}: {}",
                    if commit.files.len() == 1 {
                        "1 file"
                    } else {
                        "these files"
                    },
                    commit.files.join(", ")
                ))
                .color(c.muted),
            );
            if commit.waiting {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Use in Commit")
                        .on_hover_text(
                            "Stage these files and put the message in the commit box. You commit.",
                        )
                        .clicked()
                    {
                        acts.push(SessionAct::UseCommit(session.id, commit.id));
                    }
                    if ui.button("Dismiss").clicked() {
                        acts.push(SessionAct::DismissCommit(session.id, commit.id));
                    }
                });
            }
        });
    }
    for request in &session.http {
        crate::components::protected_area(ui, |ui| {
            let c = style::colors(ui.ctx());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(format!("HTTP request ({})", request.state));
                ui.strong(format!("{} in {}", request.title, request.file));
                ui.monospace(&request.line);
                for header in &request.headers {
                    ui.label(egui::RichText::new(header).monospace().color(c.muted));
                }
                if let Some(body) = &request.body {
                    ui.label(egui::RichText::new(body).monospace().color(c.muted));
                }
                if let Some(env) = &request.environment {
                    ui.label(egui::RichText::new(format!("Environment: {env}")).color(c.muted));
                }
                if request.waiting {
                    ui.horizontal_wrapped(|ui| {
                        let (r, chosen) =
                            crate::components::granting_button(ui, "Approve Request", true);
                        r.on_hover_text(
                            "Let the agent send exactly this request. Any change asks again.",
                        );
                        if chosen {
                            acts.push(SessionAct::ApproveHttp(session.id, request.id));
                        }
                        if ui.button("Decline").clicked() {
                            acts.push(SessionAct::DeclineHttp(session.id, request.id));
                        }
                    });
                }
            });
        });
    }
    for build in &session.approvals {
        crate::components::protected_area(ui, |ui| build_approval(ui, session.id, build, acts));
    }
    for build in &session.builds {
        build_run(ui, session.id, build, acts);
    }
    if !session.evidence.is_empty() {
        let wanted = highlight
            .filter(|(s, _)| *s == session.id)
            .map(|(_, id)| id);
        egui::CollapsingHeader::new(format!("Evidence ({})", session.evidence.len()))
            .id_salt(("agent-evidence", session.id.0))
            .open(wanted.is_some().then_some(true))
            .show(ui, |ui| {
                for e in &session.evidence {
                    let row = ui.horizontal_wrapped(|ui| {
                        // The provenance is an icon and a word, never only
                        // a colour (AW-011).
                        super::ai_workbench_ui::provenance_icon(ui, e.provenance);
                        let mut head = format!("{} #{}", e.kind, e.id);
                        if e.uncited {
                            head.push_str(" (uncited)");
                        }
                        let color = if e.uncited { c.warning } else { c.muted };
                        ui.colored_label(color, head);
                        ui.label(&e.text);
                    });
                    if wanted == Some(e.id) {
                        row.response
                            .highlight()
                            .scroll_to_me(Some(egui::Align::Center));
                        acts.push(SessionAct::Highlighted);
                    }
                }
            });
    }
    egui::CollapsingHeader::new(format!("Audit ({} records)", session.audit.len() + session.audit_hidden))
        .id_salt(("agent-audit", session.id.0))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(
                    "“Audit” records say what was asked and decided, not runtime values; “Runtime value” records exist only when you opted in.",
                )
                .color(c.muted),
            );
            if session.audit_hidden > 0 {
                ui.weak(format!("{} older records are in the export", session.audit_hidden));
            }
            for line in &session.audit {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(line.kind).strong());
                    ui.label(format!("{}: {}", line.operation, line.outcome));
                    if !line.targets.is_empty() {
                        ui.label(egui::RichText::new(&line.targets).color(c.muted));
                    }
                });
            }
            if ui.button("Export Audit…").clicked() {
                acts.push(SessionAct::ExportAudit(session.id));
            }
        });
}

impl SoriteApp {
    pub(super) fn agent_session_act(&mut self, act: SessionAct) {
        let result = match act {
            SessionAct::Interrupt(id) => self.ide.interrupt_agent_session(id, false),
            SessionAct::Resume(id) => self.ide.resume_agent_session(id),
            SessionAct::TakeOver(id) => self.ide.take_over_agent_session(id),
            SessionAct::End(id) => {
                self.ide.end_agent_session(id);
                Ok(())
            }
            SessionAct::ExportAudit(id) => self.export_agent_audit(id),
            SessionAct::UseCommit(id, commit) => self.use_agent_commit(id, commit),
            SessionAct::DismissCommit(id, commit) => {
                self.ide.dismiss_agent_commit_proposal(id, commit);
                Ok(())
            }
            SessionAct::Highlighted => {
                self.agents.highlight = None;
                Ok(())
            }
            SessionAct::ApproveHttp(id, request) => {
                self.ide.approve_agent_http(id, request);
                Ok(())
            }
            SessionAct::DeclineHttp(id, request) => {
                self.ide.decline_agent_http(id, request);
                Ok(())
            }
            SessionAct::ApproveBuild {
                session,
                approval,
                builds,
                minutes,
            } => {
                self.ide
                    .approve_agent_build(session, approval, builds, minutes);
                Ok(())
            }
            SessionAct::DeclineBuild(id, approval) => {
                self.ide.decline_agent_build(id, approval);
                Ok(())
            }
            SessionAct::StopBuild(id, build) => {
                self.ide.stop_agent_build(id, build);
                Ok(())
            }
        };
        if let Err(err) = result {
            self.notify(Notice::Info(err));
        }
    }

    /// Stage a proposed change set's files and put its message in the
    /// Version Control window's commit box; the person commits.
    pub(super) fn use_agent_commit(
        &mut self,
        id: AgentSessionId,
        commit: u64,
    ) -> Result<(), String> {
        let (message, skipped) = self.ide.use_agent_commit_proposal(id, commit)?;
        self.vcs.message = message;
        self.show_view("vcs");
        if !skipped.is_empty() {
            self.notify(Notice::Info(format!(
                "Not staged, no longer changed: {}",
                skipped.join(", ")
            )));
        }
        Ok(())
    }

    fn export_agent_audit(&mut self, id: AgentSessionId) -> Result<(), String> {
        let name = format!("agent-session-{}-audit.json", id.0);
        if let Some(dest) = rfd::FileDialog::new()
            .set_file_name(&name)
            .add_filter("JSON", &["json"])
            .save_file()
        {
            self.export_agent_audit_to(id, &dest)?;
        }
        Ok(())
    }

    /// Write session `id`'s audit to `dest` (the person chose it).
    pub(super) fn export_agent_audit_to(
        &mut self,
        id: AgentSessionId,
        dest: &std::path::Path,
    ) -> Result<(), String> {
        self.ide.agent_audit_export_to(id, dest)?;
        self.notify(Notice::Info(format!(
            "Exported the audit to {}",
            dest.display()
        )));
        Ok(())
    }

    /// Open the charter dialog for run `run`'s request.
    pub(super) fn review_charter(&mut self, run: RunId) {
        match self.ide.agent_charter_request(run) {
            Some(draft) => {
                self.dialog = Some(super::Dialog::AgentCharter {
                    run,
                    draft: Box::new(draft.clone()),
                });
            }
            None => self.notify(Notice::Info("That request is no longer waiting".into())),
        }
    }

    /// Draw the charter dialog; returns it to keep it open.
    pub(super) fn charter_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        run: RunId,
        mut draft: Box<CharterDraft>,
    ) -> Option<super::Dialog> {
        // The request may have been replaced or withdrawn meanwhile.
        let asked = self.ide.agent_charter_request(run)?.clone();
        if asked.run != draft.run {
            draft = Box::new(asked.clone());
        }
        let roots: Vec<(ide_core::workspace::RootId, String)> = self
            .ide
            .roots()
            .iter()
            .map(|w| {
                let name = w.root().file_name().map_or_else(
                    || w.root().display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                (w.id(), name)
            })
            .collect();
        let files: Vec<String> = self
            .ide
            .ai()
            .agent_slot(run)
            .and_then(|s| s.agent.run.as_ref())
            .map(|r| {
                r.guidance()
                    .files()
                    .iter()
                    .map(|f| f.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut close = false;
        let mut decided = None;
        modal.show(ctx, |ui| {
            ui.set_max_width(560.0);
            decided = charter_dialog(ui, &roots, run, &asked, &mut draft, &files, &mut close);
        });
        match decided {
            Some(true) => {
                match self.ide.agent_approve_charter_request(run, *draft) {
                    Ok(id) => self.notify(Notice::Info(format!("Agent session {} started", id.0))),
                    Err(err) => self.notify(Notice::Info(err)),
                }
                None
            }
            Some(false) => {
                self.ide.agent_decline_charter(run);
                None
            }
            None if close => None,
            None => Some(super::Dialog::AgentCharter { run, draft }),
        }
    }

    /// Agent sessions the status bar indicator shows: every live one.
    pub(super) fn indicator_sessions(&self) -> Vec<(AgentSessionId, AgentSessionState)> {
        self.ide
            .agent_session_states()
            .into_iter()
            .filter(|(_, state)| {
                !matches!(
                    state,
                    AgentSessionState::Draining(_) | AgentSessionState::Closed(_)
                )
            })
            .collect()
    }
}

/// The always-visible agent session indicator: reserved first-party status
/// chrome, drawn by the shell (never by agent output and not hidden by the
/// status bar's menu), with Interrupt, Take Over and End for each live
/// session. Draws nothing without one, so a product build never shows it.
pub(super) fn agent_session_indicator(
    ui: &mut egui::Ui,
    live: &[(AgentSessionId, AgentSessionState)],
    acts: &mut Vec<SessionAct>,
) {
    let c = style::colors(ui.ctx());
    for (id, state) in live {
        let id = *id;
        let words = ide_workbench::model::agents::session_state(state);
        let text = format!("Agent session {}: {words}", id.0);
        let r = ui.colored_label(c.warning, &text);
        r.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Status, true, "Agent session");
            info.current_text_value = Some(text.clone());
            info
        });
        let name = |what: &str| format!("{what} agent session {}", id.0);
        let taken = matches!(state, AgentSessionState::TakenOver);
        if matches!(state, AgentSessionState::Paused { .. }) {
            let b = ui.small_button("Resume");
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name("Resume")));
            if b.clicked() {
                acts.push(SessionAct::Resume(id));
            }
        } else if !taken {
            let b = ui.small_button("Interrupt");
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name("Interrupt")));
            if b.clicked() {
                acts.push(SessionAct::Interrupt(id));
            }
        }
        if !taken {
            let b = ui.small_button("Take Over");
            b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name("Take over")));
            if b.clicked() {
                acts.push(SessionAct::TakeOver(id));
            }
        }
        let b = ui.small_button("End");
        b.widget_info(|| WidgetInfo::labeled(Role::Button, true, name("End")));
        if b.clicked() {
            acts.push(SessionAct::End(id));
        }
    }
}
