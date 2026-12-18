//! The AI workbench's first-party views and commands in the native window
//! (AW-004): drawn by renderers chosen by id, offered only while the core
//! registers them (AI on). Drawing one of the views or running one of the
//! commands is the workbench's first use and activates it; restoring a
//! layout does not, because a view hidden in a restored layout is never
//! drawn. The views' contents arrive with AW-007 (Sessions) and AW-009
//! (Agents); until then they say so.

use eframe::egui;
use ide_core::Notice;
use ide_core::ai_workbench::{self, ActivationCause};

use super::SoriteApp;

impl SoriteApp {
    /// Draw `sorite.ai.sessions` or `sorite.ai.agents`.
    pub(super) fn ai_workbench_view(&mut self, ui: &mut egui::Ui, id: &str) {
        if let Err(err) = self
            .ide
            .activate_ai_workbench(ActivationCause::View(id.to_owned()))
        {
            ui.weak(err);
            return;
        }
        let what = if id == ai_workbench::SESSIONS_VIEW {
            "Conversations of this workspace will be listed here."
        } else {
            "Agent runs and their controls will be listed here."
        };
        ui.weak(what);
        if ui.button("Open AI Assistant").clicked() {
            self.show_view("ai");
        }
    }

    /// Carry out an AI workbench command (the core lists them only while
    /// AI is on). Returns whether `id` was one.
    pub(super) fn run_ai_workbench_command(&mut self, id: &str) -> bool {
        if !ai_workbench::COMMANDS.iter().any(|(c, _)| *c == id) {
            return false;
        }
        if let Err(err) = self
            .ide
            .activate_ai_workbench(ActivationCause::Command(id.to_owned()))
        {
            self.notify(Notice::Info(err));
            return true;
        }
        match id {
            "sorite.ai.showSessions" => self.show_view(ai_workbench::SESSIONS_VIEW),
            "sorite.ai.showAgents" => self.show_view(ai_workbench::AGENTS_VIEW),
            // The conversation tab arrives with AW-008; until then a new
            // conversation starts in the assistant view.
            _ => self.show_view("ai"),
        }
        true
    }
}
