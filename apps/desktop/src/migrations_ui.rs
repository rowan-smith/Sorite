//! The Migrations window (P4E-015): draws
//! `ide_workbench::model::migrations`. The lists are read from the source.
//! The framework's tool runs only from the dialog, which says what will
//! run, and what it writes is reviewed like any other change.

use std::time::Duration;

use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::architecture_graphs::Scope;
use ide_core::migrations::contract::Answer;
use ide_core::migrations::{ADD, Ended, Found, SHOW, Set, VIEW};
use ide_workbench::model::migrations::{self as model, Ask, List, WANTS, Want};

use super::code_health_ui::{Pressed, rows, status};
use super::ignore_files_ui::one_of;
use super::{Dialog, Notice, SoriteApp};
use crate::{components, style};

/// How often the time of a run is drawn again.
const TICK: Duration = Duration::from_millis(500);

enum Act {
    Read,
    Stop,
    Ask(Want),
    StopRun,
    Review,
    Diagram,
    Row(Pressed),
}

impl SoriteApp {
    /// Carry out a command of the extension. Returns whether `id` was one.
    pub(super) fn run_migrations_command(&mut self, id: &str) -> bool {
        match id {
            SHOW => {
                self.show_view(VIEW);
                self.read_migrations();
            }
            ADD => {
                self.show_view(VIEW);
                match self
                    .ide
                    .migrations()
                    .is_some_and(|(f, _)| !f.sets.is_empty())
                {
                    true => self.ask_migration(Want::Add),
                    false => {
                        self.read_migrations();
                        let text = "Choose Add when the migrations are read.";
                        self.notify(Notice::Info(text.into()));
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn read_migrations(&mut self) {
        if let Err(why) = self.ide.read_migrations() {
            self.notify(Notice::Warning(why));
        }
    }

    fn ask_migration(&mut self, want: Want) {
        self.migrations.view(&self.ide);
        let mut ask = self.migrations.ask(want);
        ask.follow(&mut self.ide);
        self.dialog = Some(Dialog::AskMigration(Box::new(ask)));
    }

    /// Each frame: take up what a run ended with, and let go of everything
    /// when the extension is off.
    pub(super) fn follow_migrations(&mut self) {
        if self.ide.migrations().is_none() {
            self.migrations.view(&self.ide);
        }
        let Some(ran) = self.migrations.ended(&self.ide) else {
            return;
        };
        match &ran.ended {
            Ended::Proposed(proposal) if self.dialog.is_none() => {
                self.review((**proposal).clone());
            }
            Ended::Answered(Answer::Script(sql)) => {
                let doc = self.ide.migration_script_document(sql);
                self.show_document(doc);
            }
            _ => {}
        }
    }

    pub(super) fn migrations_view(&mut self, ui: &mut egui::Ui) {
        match self.migrations_contents(ui) {
            None | Some(Act::Row(Pressed::Other(_))) => {}
            Some(Act::Read) => self.read_migrations(),
            Some(Act::Stop) => self.ide.cancel_migration_reading(),
            Some(Act::Ask(want)) => self.ask_migration(want),
            Some(Act::StopRun) => self.ide.cancel_migration_run(),
            Some(Act::Review) => {
                let proposal = self.ide.migration_ran().and_then(|ran| match &ran.ended {
                    Ended::Proposed(p) => Some((**p).clone()),
                    _ => None,
                });
                if let Some(proposal) = proposal {
                    self.review(proposal);
                }
            }
            Some(Act::Diagram) if !self.ide.architecture_on() => {
                let text = "Sorite Architecture draws the diagram, and it is off. Switch it on in \
                            Extensions.";
                self.notify(Notice::Info(text.into()));
            }
            Some(Act::Diagram) => {
                self.show_graph_of(Scope::Entities(self.migrations.set));
                self.architecture.view.everything();
            }
            Some(Act::Row(Pressed::Toggle(line))) => self.migrations.toggle(&line),
            Some(Act::Row(Pressed::Open(path, line))) => {
                self.open_at(&path, Some(line as usize));
            }
        }
    }

    fn migrations_contents(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        let found = self.ide.migrations().map(|(f, _)| f.clone());
        ui.horizontal_wrapped(|ui| {
            if self.ide.reading_migrations() {
                status(ui, c.muted, "Reading…");
                if ui.button("Cancel").clicked() {
                    act = Some(Act::Stop);
                }
            } else {
                let text = match found {
                    Some(_) => "Read Again",
                    None => "Read the Projects",
                };
                if ui.button(text).clicked() {
                    act = Some(Act::Read);
                }
            }
        });
        if let Some(why) = self.ide.migrations_failure() {
            status(ui, c.warning, why);
        }
        let Some(found) = found else {
            let text = "Lists the migrations of Entity Framework Core, what each can do to stored \
                        data, and the model. The source is only read.";
            status(ui, c.muted, text);
            return act;
        };
        self.migrations.view(&self.ide);
        for note in model::notes(&found) {
            status(ui, c.warning, &note);
        }
        let Some(set) = found.sets.get(self.migrations.set) else {
            let text = "No project here has a context of Entity Framework Core.";
            status(ui, c.muted, text);
            return act;
        };
        self.migration_choices(ui, &found, set);
        status(ui, c.muted, &model::about(set));
        act = self.migration_actions(ui, set).or(act);
        act = self.migration_result(ui).or(act);

        let model = &mut self.migrations;
        ui.horizontal(|ui| {
            for (list, text) in [(List::Migrations, "Migrations"), (List::Model, "Model")] {
                if ui.selectable_label(model.list == list, text).clicked() {
                    model.list = list;
                }
            }
            if set.model.is_some() && ui.button("Diagram").clicked() {
                act = Some(Act::Diagram);
            }
        });
        let said = match (model.list, &set.model) {
            (List::Migrations, _) => model::NOT_ASKED.to_owned(),
            (List::Model, Some(_)) => {
                "As the last migration wrote it down, not as the source is now.".to_owned()
            }
            (List::Model, None) => "The first migration writes the model down.".to_owned(),
        };
        status(ui, c.muted, &said);
        components::hinted(ui, "Filter by name", &mut model.filter, "Filter by name");
        model.view(&self.ide);
        if model.lines().is_empty() {
            let text = match (model.filter.trim().is_empty(), model.list) {
                (false, _) => "Nothing here has such a name.",
                (true, List::Migrations) => "There is no migration yet.",
                (true, List::Model) => "There is no model.",
            };
            status(ui, c.muted, text);
            return act;
        }
        rows(ui, "migration-rows", model.lines())
            .map(Act::Row)
            .or(act)
    }

    /// Which context, and which program is started for it.
    fn migration_choices(&mut self, ui: &mut egui::Ui, found: &Found, set: &Set) {
        let names: Vec<String> = (found.sets.iter())
            .map(|s| model::set_name(found, s))
            .collect();
        let mut chosen = self.migrations.set;
        ui.horizontal_wrapped(|ui| {
            ui.label("Context");
            match names.as_slice() {
                [only] => drop(ui.strong(only)),
                _ => drop(one_of(ui, "Context", &names, &mut chosen)),
            }
        });
        let programs: Vec<String> = (set.programs.iter())
            .map(|p| found.units[*p].name.clone())
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.label("Started with");
            match programs.as_slice() {
                [] => drop(ui.label("no project that can be started")),
                [only] => drop(ui.strong(only)),
                _ => drop(one_of(
                    ui,
                    "Started with",
                    &programs,
                    &mut self.migrations.program,
                )),
            }
        });
        self.migrations.choose(chosen);
    }

    fn migration_actions(&self, ui: &mut egui::Ui, set: &Set) -> Option<Act> {
        let busy = self.ide.migration_running().is_some();
        let mut act = None;
        ui.horizontal_wrapped(|ui| {
            for (want, text) in WANTS {
                let can = !busy
                    && match want {
                        Want::Remove | Want::Script | Want::Bundle => !set.migrations.is_empty(),
                        Want::Add | Want::Pending | Want::Describe => true,
                    };
                let button = egui::Button::new(text);
                if ui.add_enabled(can, button).clicked() {
                    act = Some(Act::Ask(want));
                }
            }
        });
        act
    }

    /// The run that is going on, or how the last one ended.
    fn migration_result(&mut self, ui: &mut egui::Ui) -> Option<Act> {
        let c = style::colors(ui.ctx());
        let mut act = None;
        if let Some(progress) = self.ide.migration_running() {
            ui.ctx().request_repaint_after(TICK);
            let (step, all) = (progress.step.max(1), progress.view.commands.len());
            let label = &progress.view.label;
            let text = format!("{label}: step {step} of {all}");
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Spinner::new());
                status(ui, c.text, &text);
                ui.weak(format!("{} s", progress.since.as_secs()));
                if ui.button("Stop").clicked() {
                    act = Some(Act::StopRun);
                }
            });
            return act;
        }
        let ran = self.ide.migration_ran()?;
        let (text, bad) = model::outcome(ran);
        status(ui, if bad { c.warning } else { c.text }, &text);
        if let Ended::Answered(Answer::Described(said)) = &ran.ended {
            for (name, value) in said {
                status(ui, c.text, &format!("{name}: {value}"));
            }
        }
        ui.horizontal(|ui| {
            if matches!(ran.ended, Ended::Proposed(_)) && ui.button("Review…").clicked() {
                act = Some(Act::Review);
            }
            if !ran.output.is_empty() {
                ui.checkbox(&mut self.migrations.output, "What the tool printed");
            }
        });
        if self.migrations.output {
            printed(ui, "What the tool printed", &ran.output.join("\n"));
        }
        act
    }

    /// What will run, and the question for it.
    pub(super) fn ask_migration_dialog(
        &mut self,
        ctx: &egui::Context,
        modal: egui::Modal,
        mut ask: Box<Ask>,
    ) -> Option<Dialog> {
        let (mut run, mut open) = (false, true);
        ask.follow(&mut self.ide);
        let ids: Vec<String> = (self.ide.migrations())
            .and_then(|(f, _)| f.sets.get(self.migrations.set))
            .map(|s| s.migrations.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        modal.show(ctx, |ui| {
            let sizes = style::sizes(ui.ctx());
            let c = style::colors(ui.ctx());
            ui.set_width(sizes.dialog_wide);
            ui.heading(ask.title());
            status(ui, c.muted, ask.about());
            match ask.want {
                Want::Add => {
                    let name = components::hinted(ui, "Name", &mut ask.name, "AddPrices");
                    if ask.name.is_empty() && ui.memory(|m| m.focused().is_none()) {
                        name.request_focus();
                    }
                }
                Want::Script => {
                    end(ui, "After", "the beginning", &ids, &mut ask.from);
                    end(ui, "Up to", "the last one", &ids, &mut ask.to);
                    let text = "For a database in any state (checks each migration first)";
                    ui.checkbox(&mut ask.any_state, text);
                }
                _ => {}
            }
            match &ask.plan {
                Err(why) => status(ui, c.warning, why),
                Ok(plan) => {
                    ui.strong("This runs");
                    printed(ui, "Commands", &plan.commands.join("\n"));
                    let mut said = vec![format!("This is code of your projects: {}.", plan.runs)];
                    if plan.network {
                        said.push("It can use the network to restore packages.".into());
                    }
                    if let Some(name) = &plan.environment {
                        said.push(format!("The program is told that it runs in {name}."));
                    }
                    for text in &said {
                        status(ui, c.text, text);
                    }
                    if plan.reads_database {
                        let text = "It connects to the database of the context and asks it which \
                                    migrations it has.";
                        status(ui, c.warning, text);
                    }
                    for note in &plan.notes {
                        status(ui, c.muted, note);
                    }
                }
            }
            if let Some(why) = &ask.why {
                status(ui, c.warning, why);
            }
            ui.horizontal(|ui| {
                run = components::granting_button(ui, "Run the Tool", ask.plan.is_ok()).1;
                open &= !ui.button("Cancel").clicked();
            });
            open &= !ui.input(|i| i.key_pressed(Key::Escape));
        });
        if run && let Ok(plan) = &ask.plan {
            match self.ide.run_migration_plan(plan.id) {
                Ok(()) => return None,
                Err(why) => ask.why = Some(why),
            }
        }
        if !open {
            self.ide.discard_migration_plan();
            return None;
        }
        Some(Dialog::AskMigration(ask))
    }
}

/// One end of a range of migrations; `None` is what `none` says.
fn end(ui: &mut egui::Ui, name: &str, none: &str, ids: &[String], value: &mut Option<String>) {
    let mut names = vec![none.to_owned()];
    names.extend(ids.iter().cloned());
    let at = |v: &String| ids.iter().position(|id| id == v).map(|n| n + 1);
    let mut chosen = value.as_ref().and_then(at).unwrap_or(0);
    ui.horizontal(|ui| {
        ui.label(name);
        if one_of(ui, name, &names, &mut chosen) {
            *value = chosen.checked_sub(1).map(|n| ids[n].clone());
        }
    });
}

/// Text of a program, as it is.
fn printed(ui: &mut egui::Ui, name: &str, text: &str) {
    egui::ScrollArea::vertical()
        .id_salt(name)
        .max_height(style::sizes(ui.ctx()).list_short)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let text = egui::RichText::new(text).monospace();
            let r = ui.add(egui::Label::new(text).wrap().selectable(true));
            r.widget_info(|| WidgetInfo::labeled(Role::Document, true, name));
        });
}
