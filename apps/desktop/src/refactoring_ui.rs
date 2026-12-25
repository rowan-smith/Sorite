//! The Refactoring Preview tool window (P4-013) in the bottom dock, the
//! confirmation of a refactoring's protected or destructive parts in the
//! shared modal, and the review of interrupted changes. The session,
//! checks and commit are the core's (`ide_core::refactoring`); this file
//! draws them and sends the person's choices back.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::proposals::{InterruptedChoice, InterruptedKind, OpOutcome};
use ide_core::refactoring::Approval;
use ide_core::transaction::ChangeKind;
use ide_core::vcs::diff::DiffSide;
use ide_workbench::model::shell::REFACTORING_VIEW;

use super::{Dialog, SoriteApp};

/// What a click in the preview asks for (carried out after drawing).
enum Ask {
    File(usize, bool),
    Edit(usize, usize, bool),
    Diff(usize),
    Apply,
    Cancel,
}

impl SoriteApp {
    /// Preview a refactoring in the bottom dock (replacing the one shown).
    pub(super) fn preview_refactoring(&mut self, proposal: ide_core::transaction::EditProposal) {
        let title = proposal.title.clone();
        match self.ide.open_refactoring(proposal) {
            Ok(())
                if self
                    .ide
                    .refactoring()
                    .is_some_and(|s| s.files.is_empty() && s.resources.is_empty()) =>
            {
                self.ide.close_refactoring();
                self.notify(Notice::Info("Nothing to change".into()));
            }
            Ok(()) => self.show_view(REFACTORING_VIEW),
            Err(conflicts) => self.notify(Notice::Warning(format!(
                "“{title}” cannot be applied: {}",
                conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            ))),
        }
    }

    pub(super) fn refactoring_view(&mut self, ui: &mut egui::Ui) {
        let Some(session) = self.ide.refactoring() else {
            ui.weak("No refactoring is being previewed. Rename a symbol or choose a code action to see its changes here before they apply.");
            return;
        };
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        let shown = |p: &std::path::Path| {
            root.as_deref()
                .and_then(|r| p.strip_prefix(r).ok())
                .unwrap_or(p)
                .display()
                .to_string()
        };
        let summary = &session.summary;
        let mut ask = None;
        ui.horizontal(|ui| {
            ui.strong(&session.proposal.title);
            let kind = ui.label(summary.kind.label());
            kind.widget_info(|| WidgetInfo::labeled(Role::Label, true, summary.kind.label()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::components::safe_button(ui, "Cancel").clicked() {
                    ask = Some(Ask::Cancel);
                }
                let any = summary.files > 0 || !summary.operations.is_empty();
                if ui
                    .add_enabled(any, egui::Button::new("Apply Changes"))
                    .clicked()
                {
                    ask = Some(Ask::Apply);
                }
            });
        });
        let mut counts = format!("{} file(s), {} change(s)", summary.files, summary.edits);
        if summary.new_files > 0 {
            counts.push_str(&format!(", {} new file(s)", summary.new_files));
        }
        if !summary.symbols.is_empty() {
            counts.push_str(&format!(". {}", summary.symbols.join(", ")));
        }
        if summary.kind == ChangeKind::Textual {
            counts.push_str(". Matched by text, not by meaning: check each change, including comments and strings");
        }
        if summary.kind == ChangeKind::Syntactic {
            counts.push_str(". Matched by syntax, not by meaning: check each change");
        }
        ui.weak(counts);
        for approval in &summary.approvals {
            ui.colored_label(
                crate::style::colors(ui.ctx()).warning,
                format!("Needs your approval: {}", approval.text()),
            );
        }
        ui.separator();
        // Leave room for the Impact section below while the experiment
        // is on (a share of the tab, not a size).
        let room = if self.ide.change_impact_enabled() {
            ui.available_height() * 0.6
        } else {
            f32::INFINITY
        };
        egui::ScrollArea::vertical()
            .id_salt("refactoring-preview")
            .auto_shrink([false, false])
            .max_height(room)
            .show(ui, |ui| {
                for file in &session.files {
                    let name = shown(&file.path);
                    let name = if file.is_new {
                        format!("{name} (new file)")
                    } else {
                        name
                    };
                    ui.horizontal(|ui| {
                        let mut on = session.file_included(file.change);
                        let r = ui.checkbox(&mut on, "");
                        if super::workflows::named(r, &format!("Include {name}")).changed() {
                            ask = Some(Ask::File(file.change, on));
                        }
                        ui.strong(&name);
                        if ui.small_button("Open Diff").clicked() {
                            ask = Some(Ask::Diff(file.change));
                        }
                    });
                    for edit in &file.edits {
                        ui.horizontal(|ui| {
                            ui.add_space(crate::style::spacing(ui.ctx()).xl);
                            let mut on = session.is_included(file.change, edit.edit);
                            let label = format!("line {} of {name}", edit.line + 1);
                            let r = ui.checkbox(&mut on, "");
                            if super::workflows::named(r, &format!("Include {label}")).changed() {
                                ask = Some(Ask::Edit(file.change, edit.edit, on));
                            }
                            // One line per change; Open Diff shows it whole.
                            let first = |t: &str| t.lines().next().unwrap_or("").trim().to_owned();
                            ui.label(format!(
                                "line {}: {}  becomes  {}",
                                edit.line + 1,
                                first(&edit.before),
                                first(&edit.after)
                            ));
                        });
                    }
                }
                for op in &summary.operations {
                    ui.label(format!("• {op}"));
                }
                if !session.proposal.explanation.is_empty() {
                    ui.weak(&session.proposal.explanation);
                }
                for line in &session.proposal.evidence {
                    ui.weak(line);
                }
            });
        // What the refactoring may affect, before applying (P4-030).
        self.change_impact_section(ui, super::change_impact_ui::Place::Refactoring);
        match ask {
            Some(Ask::File(change, on)) => self.ide.set_refactoring_included(change, None, on),
            Some(Ask::Edit(change, edit, on)) => {
                self.ide.set_refactoring_included(change, Some(edit), on);
            }
            Some(Ask::Diff(change)) => self.open_refactoring_diff(change),
            Some(Ask::Apply) => self.confirm_refactoring(),
            Some(Ask::Cancel) => {
                self.ide.close_refactoring();
                self.hide_view(REFACTORING_VIEW);
                self.agent_review_done(None);
            }
            None => {}
        }
    }

    /// The file against the text the preview proposes, in a comparison
    /// tab in the editor area.
    fn open_refactoring_diff(&mut self, change: usize) {
        let Some(session) = self.ide.refactoring() else {
            return;
        };
        let accepted = |c: usize, e: usize| session.is_included(c, e);
        match self.ide.proposed_text(&session.proposal, &accepted, change) {
            Ok((path, text)) => {
                let left = if self.ide.editor_documents().any(|d| d.path == path) {
                    DiffSide::Buffer
                } else {
                    DiffSide::Disk
                };
                let label = format!(
                    "{} and proposed",
                    if left == DiffSide::Buffer {
                        "Editor"
                    } else {
                        "Disk"
                    }
                );
                if !self.open_core_comparison(
                    path,
                    left,
                    DiffSide::Proposed(text.into()),
                    "proposed",
                    &label,
                ) {
                    self.notify(Notice::Info("This file cannot be compared".into()));
                }
            }
            Err(conflicts) => self.notify(Notice::Warning(
                conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            )),
        }
    }

    /// Apply, after the shared confirmation when the preview needs one.
    fn confirm_refactoring(&mut self) {
        let Some(session) = self.ide.refactoring() else {
            return;
        };
        if session.needs_confirmation() {
            let mut reasons: Vec<String> = session
                .summary
                .approvals
                .iter()
                .map(Approval::text)
                .collect();
            if session.summary.kind.is_unresolved() && session.summary.files > 1 {
                reasons.push(format!(
                    "it changes {} files by matching text or syntax, not meaning",
                    session.summary.files
                ));
            }
            let approvals = session.summary.approvals.clone();
            self.offer_dialog(Dialog::ConfirmRefactoring { reasons, approvals });
        } else {
            self.apply_refactoring_now(&[]);
        }
    }

    pub(super) fn apply_refactoring_now(&mut self, approvals: &[Approval]) {
        let title = self
            .ide
            .refactoring()
            .map(|s| s.proposal.title.clone())
            .unwrap_or_default();
        let files = self
            .ide
            .refactoring()
            .map(|s| self.proposal_files(&s.proposal))
            .unwrap_or_default();
        match self.ide.apply_refactoring(approvals) {
            Ok(_) => {
                self.hide_view(REFACTORING_VIEW);
                self.notify(Notice::Info(format!(
                    "Applied “{title}” in the editors (nothing is saved yet). Edit > Save Last Multi-File Change writes it as one recoverable change; Edit > Undo Last Multi-File Change reverts it."
                )));
                self.agent_review_done(Some(files));
            }
            Err(conflicts) => self.notify(Notice::Warning(format!(
                "Nothing was changed: {}",
                conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            ))),
        }
    }

    /// The shared modal for a refactoring's confirmation.
    pub(super) fn refactoring_confirm_dialog(
        &mut self,
        ui: &mut egui::Ui,
        reasons: &[String],
    ) -> Option<bool> {
        let mut answer = None;
        ui.heading("Apply this refactoring?");
        ui.label("Check these parts of the change before it applies:");
        for reason in reasons {
            ui.label(format!("• {reason}"));
        }
        ui.horizontal(|ui| {
            let cancel = crate::components::safe_button(ui, "Cancel");
            if ui.memory(|m| m.focused().is_none()) {
                cancel.request_focus();
            }
            if cancel.clicked() {
                answer = Some(false);
            }
            if ui.button("Apply Anyway").clicked() {
                answer = Some(true);
            }
        });
        answer
    }

    /// The interrupted changes and the person's choice for each.
    pub(super) fn interrupted_dialog(&mut self, ui: &mut egui::Ui) -> bool {
        let changes = self.ide.interrupted_changes().to_vec();
        let mut chosen = None;
        let mut later = false;
        ui.heading("Interrupted changes");
        if changes.is_empty() {
            ui.label("No change was interrupted.");
        } else {
            ui.label("Sorite stopped while these changes were being written. Choose for each: put the files back as they were, finish writing them, or keep them as they are now. A file that was changed since is never touched.");
        }
        for change in &changes {
            ui.separator();
            ui.strong(&change.title);
            for (what, state) in &change.ops {
                let state = match state {
                    OpOutcome::Pending => "not done",
                    OpOutcome::Applied => "done",
                    OpOutcome::NotApplied(_) => "failed",
                    OpOutcome::RolledBack => "put back",
                    OpOutcome::NotRolledBack(_) => "could not be put back",
                };
                ui.weak(format!("{what}: {state}"));
            }
            ui.horizontal(|ui| {
                if ui.button("Roll Back").clicked() {
                    chosen = Some((change.key.clone(), InterruptedChoice::RollBack));
                }
                if change.kind == InterruptedKind::Save && ui.button("Complete").clicked() {
                    chosen = Some((change.key.clone(), InterruptedChoice::Complete));
                }
                if ui.button("Keep as Is").clicked() {
                    chosen = Some((change.key.clone(), InterruptedChoice::Keep));
                }
            });
        }
        ui.separator();
        if crate::components::safe_button(ui, "Later").clicked() {
            later = true;
        }
        if let Some((key, choice)) = chosen
            && let Err(err) = self.ide.resolve_interrupted_change(&key, choice)
        {
            self.notify(Notice::Warning(err));
        }
        !later
    }
}
