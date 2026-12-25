//! The AI management tabs (P4-035A): Agents & Skills, Capabilities and MCP
//! Connections. Each draws a toolkit-free model of
//! `ide_workbench::model::ai_management` as a list with details beside it.
//!
//! The guidance catalogue is open in the core only while its tab is (one
//! worker, freed on close); the capability report and the connections are
//! read when a tab is shown and again when the core says something
//! changed, never on a timer.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::ai_exposure::{CapabilityReport, Connection, Direction, MCP_FILE, McpFile};
use ide_core::ai_workbench;
use ide_core::guidance::{
    FindingLevel, GuidanceCatalogue, GuidanceEntry, GuidanceOrigin, GuidanceView, Validity,
};
use ide_workbench::model::ai_management::{
    self as model, CapabilitiesModel, Consumer, GuidanceModel,
};
use ide_workbench::model::components::ViewState;
use ide_workbench::model::contributed_tabs::ContributedTab;
use ide_workbench::model::icons::Icon;

use super::SoriteApp;
use crate::components::{self, TreeKey};
use crate::{icons, style};

/// What the tabs show, kept while they are open.
#[derive(Default)]
pub(crate) struct Management {
    pub guidance: GuidanceModel,
    pub capabilities: CapabilitiesModel,
    report: Option<CapabilityReport>,
    connections: Option<Vec<Connection>>,
    /// The scan and the file whose text was asked for: a later scan asks
    /// again, since the text may be another one.
    previewed: Option<(u64, String)>,
    /// Why the last choice was refused.
    refused: Option<String>,
}

impl Management {
    /// The core changed something the report rests on.
    pub fn stale(&mut self) {
        self.report = None;
        self.connections = None;
    }
}

/// What the person asked for in Agents & Skills.
enum Act {
    Refresh,
    AddFolder,
    RemoveFolder(std::path::PathBuf),
    Edit(std::path::PathBuf),
    Preview(u64, String),
    Use(String, String),
    Attach(String, String),
    StopUsing(std::path::PathBuf),
}

/// One row of a list: its text, a second quieter text and a mark.
struct Row<'a> {
    id: &'a str,
    name: &'a str,
    detail: &'a str,
    mark: Option<(Icon, egui::Color32)>,
    spoken: String,
}

/// What the list's keyboard and pointer asked for.
enum Pick {
    Row(String),
    Step(isize),
}

/// A list of `count` rows, of which only those in view are drawn. One row
/// is the tab stop; arrows move the selection, and focus goes with it.
fn list<'a>(
    ui: &mut egui::Ui,
    labels: &mut crate::labels::Labels,
    salt: &str,
    count: usize,
    selected: Option<&str>,
    row: impl Fn(usize) -> Row<'a>,
) -> Option<Pick> {
    let height = components::row_height(ui) * 2.0;
    let c = style::colors(ui.ctx());
    let t = style::tokens(ui.ctx());
    let follow = egui::Id::unique((salt, "follow"));
    let mut pick = None;
    let mut area = egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink(false);
    // The selection moved by a key: bring its row in view and focus it.
    let following = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<bool>(follow))
        .is_some();
    if following && let Some(at) = (0..count).find(|&i| selected == Some(row(i).id)) {
        let step = height + ui.spacing().item_spacing.y;
        let top = at as f32 * step;
        let seen: f32 = ui
            .ctx()
            .data(|d| d.get_temp(egui::Id::unique((salt, "offset"))))
            .unwrap_or(0.0);
        let room = (ui.available_height() - step).max(0.0);
        area = area.vertical_scroll_offset(seen.clamp((top - room).max(0.0), top));
    }
    let out = area.show_rows(ui, height, count, |ui, range| {
        for i in range {
            let r = row(i);
            let is = selected == Some(r.id);
            let id = egui::Id::unique((salt, r.id));
            let stop = is || selected.is_none() && i == 0;
            let drawn = components::tree_row(ui, id, height, &r.spoken, 1, None, is, stop);
            let (top, bottom) = drawn
                .rect
                .split_top_bottom_at_y(drawn.rect.top() + height / 2.0);
            let mut indent = 0.0;
            if let Some((icon, color)) = r.mark {
                let size = t.sizes.icon;
                let at = egui::Rect::from_center_size(
                    egui::pos2(top.left() + t.spacing.s + size / 2.0, top.center().y),
                    egui::vec2(size, size),
                );
                icons::paint(ui.painter(), at, icon, color);
                indent = size + t.spacing.s;
            }
            components::paint_texts(ui, labels, top, indent, &[(r.name, c.text)]);
            components::paint_texts(ui, labels, bottom, 0.0, &[(r.detail, c.muted)]);
            if is && following {
                drawn.response.request_focus();
            }
            if drawn.response.clicked() {
                pick = Some(Pick::Row(r.id.to_owned()));
            }
            match drawn.key {
                Some(TreeKey::Down) => pick = Some(Pick::Step(1)),
                Some(TreeKey::Up) => pick = Some(Pick::Step(-1)),
                _ => {}
            }
        }
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::unique((salt, "offset")),
            out.state.unclamped_offset().y,
        );
        if matches!(pick, Some(Pick::Step(_))) {
            d.insert_temp(follow, true);
        }
    });
    if pick.is_some() {
        ui.ctx().request_repaint();
    }
    pick
}

/// The list on the left and the details on the right; one above the other
/// where the tab is too narrow for both.
fn split(
    ui: &mut egui::Ui,
    salt: &str,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    let sizes = style::sizes(ui.ctx());
    // The panel colour, on which fields and checkboxes stand out.
    let frame = egui::Frame::NONE
        .fill(style::colors(ui.ctx()).panel)
        .inner_margin(style::margin_small(ui.ctx()));
    if ui.available_width() >= sizes.left_panel + sizes.editor_min_width {
        egui::Panel::left(egui::IdSalt::new((salt, "list")))
            .default_size(sizes.left_panel)
            .size_range(sizes.side_min..=sizes.side_max)
            .frame(frame)
            .show(ui, left);
    } else {
        egui::Panel::top(egui::IdSalt::new((salt, "list")))
            .default_size(sizes.list)
            .frame(frame)
            .show(ui, left);
    }
    let margin = style::margin(ui.ctx());
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.inner_margin(margin))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt((salt, "details"))
                .auto_shrink(false)
                .show(ui, right);
        });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    let h = ui.heading(text);
    h.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
}

fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(style::spacing(ui.ctx()).m);
    let h = ui.strong(text);
    h.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
}

/// "Format  Agent Skill in .skills": a muted label and a wrapped value.
fn facts(ui: &mut egui::Ui, salt: &str, rows: &[(&'static str, String)]) {
    let c = style::colors(ui.ctx());
    egui::Grid::new(salt).num_columns(2).show(ui, |ui| {
        for (label, value) in rows {
            ui.colored_label(c.muted, *label);
            ui.add(egui::Label::new(value).wrap());
            ui.end_row();
        }
    });
}

impl SoriteApp {
    pub(super) fn open_management(&mut self, tab: &str) {
        if let Err(err) = self.open_contributed_tab(tab, "") {
            self.notify(Notice::Info(err));
        }
    }

    /// Whether a management tab may draw: AI on and its workbench awake.
    fn management_ready(&mut self, ui: &mut egui::Ui, tab: &str) -> bool {
        ui.add_space(style::spacing(ui.ctx()).s);
        match self
            .ide
            .activate_ai_workbench(ai_workbench::ActivationCause::View(tab.to_owned()))
        {
            Ok(_) => true,
            Err(err) => {
                ui.weak(err);
                false
            }
        }
    }

    /// A management tab closed: the core stops and forgets its reading.
    pub(super) fn management_tab_closed(&mut self, tab: ContributedTab) {
        match self.contributed_tabs.type_of(tab) {
            Some(ai_workbench::GUIDANCE_TAB) => {
                self.ide.close_guidance();
                self.management.previewed = None;
                self.management.refused = None;
            }
            Some(ai_workbench::CAPABILITIES_TAB) => self.management.report = None,
            Some(ai_workbench::CONNECTIONS_TAB) => {
                self.management.connections = None;
                self.ide.forget_mcp_files();
            }
            _ => {}
        }
    }

    // ---- Agents & Skills ----------------------------------------------------

    pub(super) fn guidance_tab(&mut self, ui: &mut egui::Ui, _token: &str, _pane: usize) {
        if !self.management_ready(ui, ai_workbench::GUIDANCE_TAB) {
            return;
        }
        if let Err(err) = self.ide.open_guidance() {
            ui.weak(err);
            return;
        }
        let mut acts = Vec::new();
        let (catalogue, updating) = match self.ide.guidance() {
            GuidanceView::Ready {
                catalogue,
                updating,
            } => (Some(catalogue), updating),
            _ => (None, true),
        };
        guidance_header(ui, self.ide.guidance_folders(), updating, &mut acts);
        ui.separator();
        let Some(catalogue) = catalogue else {
            let what = "agent files".into();
            components::state(ui, &ViewState::Loading { what });
            self.management_acts(acts);
            return;
        };
        for notice in &catalogue.notices {
            ui.colored_label(style::colors(ui.ctx()).warning, notice);
        }
        let choices = self.ide.guidance_choices();
        let mut state = std::mem::take(&mut self.management.guidance);
        let rows = state.rows(&catalogue, &choices);
        state.settle(&rows);
        let selected = state.selected.clone();
        let entry = selected.as_deref().and_then(|id| catalogue.get(id));
        // The whole text is read once a file is selected, and again when
        // its row changed.
        if let Some(e) = entry
            && self.management.previewed.as_ref() != Some(&(catalogue.scan, e.id.clone()))
        {
            acts.push(Act::Preview(catalogue.scan, e.id.clone()));
        }
        let (ide, labels) = (&self.ide, &mut self.labels);
        let refused = self.management.refused.as_deref();
        let mut pick = None;
        let c = style::colors(ui.ctx());
        split(
            ui,
            "guidance",
            |ui| {
                guidance_filters(ui, &mut state, &catalogue);
                if rows.is_empty() {
                    let none = state.count(&catalogue, state.kind) == 0;
                    ui.label(if none {
                        model::nothing_found(state.kind)
                    } else {
                        "No file passes the filter."
                    });
                    return;
                }
                let shown = selected.as_deref();
                pick = list(ui, labels, "guidance-files", rows.len(), shown, |i| {
                    let r = &rows[i];
                    Row {
                        id: &r.id,
                        name: &r.name,
                        detail: &r.place,
                        mark: match r.validity {
                            Validity::Valid if r.chosen => Some((Icon::Check, c.success)),
                            Validity::Valid => None,
                            Validity::Incomplete => Some((Icon::Alert, c.warning)),
                            Validity::Invalid => Some((Icon::Alert, c.error)),
                        },
                        spoken: r.spoken(),
                    }
                });
            },
            |ui| match entry {
                None => {
                    ui.weak("Select a file to see what it says.");
                }
                Some(e) => guidance_details(ui, ide, &catalogue, e, refused, &mut acts),
            },
        );
        match pick {
            Some(Pick::Row(id)) => state.selected = Some(id),
            Some(Pick::Step(by)) => state.step(&rows, by),
            None => {}
        }
        if state.selected != selected {
            self.management.refused = None;
            ui.ctx().request_repaint();
        }
        self.management.guidance = state;
        self.management_acts(acts);
    }

    fn management_acts(&mut self, acts: Vec<Act>) {
        for act in acts {
            let done = match act {
                Act::Refresh => {
                    self.management.previewed = None;
                    self.ide.refresh_guidance();
                    Ok(())
                }
                Act::AddFolder => match rfd::FileDialog::new().pick_folder() {
                    Some(folder) => self.ide.add_guidance_folder(&folder),
                    None => Ok(()),
                },
                Act::RemoveFolder(folder) => {
                    self.ide.remove_guidance_folder(&folder);
                    Ok(())
                }
                Act::Edit(path) => {
                    self.open_path(&path);
                    Ok(())
                }
                Act::Preview(scan, id) => {
                    let asked = self.ide.request_guidance_preview(&id);
                    self.management.previewed = Some((scan, id));
                    if asked.is_ok() {
                        // Keeps what an earlier refusal said.
                        continue;
                    }
                    asked
                }
                Act::Use(id, digest) => self.ide.choose_guidance(&id, &digest),
                Act::Attach(id, digest) => {
                    let attached = self
                        .ide
                        .with_ai(|ai, ide| ai.attach_guidance(ide, &id, &digest));
                    if attached.is_ok() {
                        self.notify(Notice::Info(
                            "Attached to the next message of the AI chat".into(),
                        ));
                    }
                    attached
                }
                Act::StopUsing(path) => {
                    self.ide.drop_guidance_choice(&path);
                    Ok(())
                }
            };
            if done.is_err() {
                // Show the text as it is now.
                self.management.previewed = None;
            }
            self.management.refused = done.err();
        }
    }

    // ---- Capabilities -------------------------------------------------------

    pub(super) fn capabilities_tab(&mut self, ui: &mut egui::Ui, _token: &str, _pane: usize) {
        if !self.management_ready(ui, ai_workbench::CAPABILITIES_TAB) {
            return;
        }
        let report = match self.management.report.take() {
            Some(r) => r,
            None => self.ide.with_ai(|ai, ide| ai.capability_report(ide)),
        };
        heading(ui, "Capabilities");
        ui.weak(
            "What Sorite can do for itself, for its own agent and for external agents. Looking here runs nothing.",
        );
        let c = style::colors(ui.ctx());
        match &report.agent_model {
            Ok((model, true)) => ui.label(format!("Agent runs use {model}.")),
            Ok((model, false)) => ui.colored_label(
                c.warning,
                format!("Agent runs use {model}, which is not marked as able to call tools."),
            ),
            Err(why) => ui.colored_label(c.warning, format!("Agent runs cannot start: {why}.")),
        };
        for why in &report.external_missing {
            ui.weak(format!("External agents cannot start: {why}."));
        }
        ui.separator();
        let mut state = std::mem::take(&mut self.management.capabilities);
        let rows = state.rows(&report);
        state.settle(&rows);
        let selected = state.selected.clone();
        let entry = rows
            .iter()
            .find(|r| Some(&r.id) == selected.as_ref())
            .copied();
        let labels = &mut self.labels;
        let mut pick = None;
        split(
            ui,
            "capabilities",
            |ui| {
                capability_filters(ui, &mut state, &report, rows.len());
                let shown = selected.as_deref();
                pick = list(ui, labels, "capability-rows", rows.len(), shown, |i| {
                    let r = rows[i];
                    Row {
                        id: &r.id,
                        name: &r.id,
                        detail: r.access,
                        mark: (!r.missing.is_empty()).then_some((Icon::Alert, c.warning)),
                        spoken: if r.missing.is_empty() {
                            format!("{}, {}", r.id, r.access)
                        } else {
                            format!("{}, {}, cannot answer now", r.id, r.access)
                        },
                    }
                });
            },
            |ui| {
                match entry {
                    None => {
                        ui.weak("No capability passes the filter.");
                    }
                    Some(r) => {
                        heading(ui, &r.id);
                        ui.add(egui::Label::new(&r.description).wrap());
                        ui.add_space(style::spacing(ui.ctx()).s);
                        facts(ui, "capability-states", &model::states(r));
                        section(ui, "Contract");
                        facts(
                            ui,
                            "capability-contract",
                            &[
                                ("Kind", r.role.label().to_owned()),
                                ("Access", r.access.to_owned()),
                                ("Version", format!("{} of {}", r.version, r.contract)),
                                ("Limits", r.limits.clone()),
                                (
                                    "Answers",
                                    if r.may_wait {
                                        "May wait for a tool or a server".to_owned()
                                    } else {
                                        "At once".to_owned()
                                    },
                                ),
                                ("Result", r.output.clone()),
                            ],
                        );
                        section(ui, "Input");
                        text_lines(ui, "capability-schema", &r.schema);
                    }
                }
                section(ui, "Use since Sorite started");
                ui.weak(
                    "Tool calls and context reads together. Sorite does not count them per tool.",
                );
                for (title, counted) in [
                    ("By provider", &report.by_origin),
                    ("By caller", &report.by_caller),
                ] {
                    if counted.is_empty() {
                        ui.label(format!("{title}: none"));
                    }
                    for (who, n) in counted {
                        ui.label(format!("{title}: {who}, {}", model::counters(n)));
                    }
                }
            },
        );
        match pick {
            Some(Pick::Row(id)) => state.selected = Some(id),
            Some(Pick::Step(by)) => state.step(&rows, by),
            None => {}
        }
        self.management.capabilities = state;
        self.management.report = Some(report);
    }

    // ---- MCP Connections ----------------------------------------------------

    pub(super) fn connections_tab(&mut self, ui: &mut egui::Ui, _token: &str, _pane: usize) {
        if !self.management_ready(ui, ai_workbench::CONNECTIONS_TAB) {
            return;
        }
        let connections = match self.management.connections.take() {
            Some(c) => c,
            None => self.ide.with_ai(|ai, ide| ai.connections(ide)),
        };
        let mut open = None;
        let mut look = false;
        egui::ScrollArea::vertical()
            .id_salt("ai-connections")
            .auto_shrink(false)
            .show(ui, |ui| {
                heading(ui, "MCP Connections");
                ui.weak(
                    "Sorite does not run MCP servers or connect to them, and offers no MCP server of its own. This page shows what this Sorite knows about.",
                );
                section(ui, "Connected to this Sorite");
                if connections.is_empty() {
                    ui.label("None. External agents and tool sources only appear in development builds that register one.");
                }
                for c in &connections {
                    connection(ui, c);
                }
                section(ui, "Configured for other clients");
                ui.label(format!(
                    "Projects can hold a {MCP_FILE} file for clients such as Claude Code. Sorite can show which servers it names. It keeps no command, address or secret from it and starts nothing.",
                ));
                look = ui.button("Look at the Project's File").clicked();
                for file in self.ide.mcp_files().unwrap_or_default() {
                    mcp_file(ui, file, &mut open);
                }
            });
        if look && let Err(err) = self.ide.inspect_mcp_files() {
            self.notify(Notice::Info(err));
        }
        if let Some(path) = open {
            self.open_path(&path);
        }
        self.management.connections = Some(connections);
    }
}

fn guidance_header(
    ui: &mut egui::Ui,
    folders: &[std::path::PathBuf],
    updating: bool,
    acts: &mut Vec<Act>,
) {
    heading(ui, "Agents & Skills");
    ui.weak(
        "Files that tell AI tools how to work here. Reading them runs nothing and gives them no access.",
    );
    ui.horizontal_wrapped(|ui| {
        if ui.button("Refresh").clicked() {
            acts.push(Act::Refresh);
        }
        if ui
            .button("Add Personal Folder…")
            .on_hover_text("Also list the skills and agents of a folder of yours, such as .claude in your home folder")
            .clicked()
        {
            acts.push(Act::AddFolder);
        }
        for folder in folders {
            let name = format!("Stop Reading {}", folder.display());
            if ui.button(name).clicked() {
                acts.push(Act::RemoveFolder(folder.clone()));
            }
        }
        if updating {
            ui.weak("Reading…");
        }
    });
}

fn guidance_filters(ui: &mut egui::Ui, state: &mut GuidanceModel, catalogue: &GuidanceCatalogue) {
    ui.horizontal_wrapped(|ui| {
        for (kind, label) in model::KINDS {
            let text = format!("{label} ({})", state.count(catalogue, kind));
            ui.selectable_value(&mut state.kind, kind, text);
        }
    });
    filter_field(ui, &mut state.filter, "Filter files");
    ui.checkbox(&mut state.only_problems, "Only files with problems");
}

fn filter_field(ui: &mut egui::Ui, text: &mut String, name: &str) {
    let field = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(name)
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, name));
}

fn guidance_details(
    ui: &mut egui::Ui,
    ide: &ide_core::Ide,
    catalogue: &GuidanceCatalogue,
    e: &GuidanceEntry,
    refused: Option<&str>,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    heading(ui, &e.name);
    if !e.description.is_empty() {
        ui.add(egui::Label::new(&e.description).wrap());
    }
    ui.add_space(style::spacing(ui.ctx()).s);
    let mut lines = model::details(e);
    lines.push(("File", e.path.display().to_string()));
    lines.push(("State", e.validity().label().to_owned()));
    facts(ui, "guidance-facts", &lines);
    for f in &e.findings {
        let color = match f.level {
            FindingLevel::Note => c.muted,
            FindingLevel::Warning => c.warning,
            FindingLevel::Error => c.error,
        };
        ui.add(egui::Label::new(egui::RichText::new(model::finding_line(f)).color(color)).wrap());
    }

    let preview = match ide.guidance_preview() {
        Some(Ok(p)) if p.id == e.id => Some(Ok(p)),
        Some(Err((id, why))) if *id == e.id => Some(Err(why)),
        _ => None,
    };
    section(ui, "In AI conversations");
    let choice = ide
        .guidance_choices()
        .into_iter()
        .find(|c| c.path == e.path);
    if let Some(choice) = &choice {
        let state = ide.guidance_choice_state(choice);
        ui.label(model::choice_line(state.as_ref()));
    } else if matches!(e.origin, GuidanceOrigin::Personal(_)) {
        ui.label("Files of personal folders are only shown. They are not sent to a model.");
    } else {
        ui.label(
            "Not used. Using it adds the text below to each message's preview, as information for the model. It gives no tools or access.",
        );
    }
    ui.horizontal_wrapped(|ui| {
        if choice.is_some() && ui.button("Stop Using").clicked() {
            acts.push(Act::StopUsing(e.path.clone()));
        }
        if ui.button("Edit File").clicked() {
            acts.push(Act::Edit(e.path.clone()));
        }
        // Last: they appear once the text is read, and move nothing.
        if let Some(Ok(p)) = &preview
            && matches!(e.origin, GuidanceOrigin::Project(_))
        {
            let current = choice.as_ref().is_some_and(|c| c.digest == p.digest);
            if !current && ui.button("Use in Conversations").clicked() {
                acts.push(Act::Use(e.id.clone(), p.digest.clone()));
            }
            if !current && ui.button("Attach to Next Message").clicked() {
                acts.push(Act::Attach(e.id.clone(), p.digest.clone()));
            }
        }
    });
    if let Some(why) = refused {
        ui.colored_label(c.error, format!("Not used: {why}."));
    }

    if !e.tools.is_empty() {
        section(ui, "Tools it names");
        for tool in &e.tools {
            let known = ide.declared_tool(tool).is_some();
            ui.label(model::tool_line(tool, known));
        }
    }
    if !e.skills.is_empty() {
        section(ui, "Skills it names");
        for (name, link) in &e.skills {
            ui.label(model::skill_line(name, link));
        }
    }
    if let Some(unused) = model::unused_fields(e) {
        ui.add_space(style::spacing(ui.ctx()).s);
        ui.add(egui::Label::new(unused).wrap());
    }
    if e.kind() == ide_core::guidance::GuidanceKind::Instructions {
        let chain = catalogue.instructions_for(&e.path);
        if chain.len() > 1 {
            section(ui, "Instructions here, from the widest to the nearest");
            for other in chain {
                ui.label(&other.relative);
            }
            ui.weak("Where they disagree, Sorite suggests the nearest. Other tools have their own rules.");
        }
    }

    section(ui, "Text");
    match preview {
        None => {
            ui.weak("Reading…");
        }
        Some(Err(why)) => {
            ui.colored_label(c.error, format!("The text cannot be shown: {why}."));
        }
        Some(Ok(p)) => {
            if p.from_editor {
                ui.weak("As it is in the editor, with unsaved changes.");
            }
            for f in &p.findings {
                ui.add(egui::Label::new(model::finding_line(f)).wrap());
            }
            text_lines(ui, "guidance-text", &p.text);
        }
    }
}

/// Read-only text in the monospace font. Only the lines in view are laid
/// out, whatever the size.
fn text_lines(ui: &mut egui::Ui, salt: &str, text: &str) {
    let starts: Vec<&str> = text.lines().collect();
    let height = ui.text_style_height(&egui::TextStyle::Monospace);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        egui::ScrollArea::both()
            .id_salt(salt)
            .max_height(style::sizes(ui.ctx()).list_max)
            .auto_shrink([false, true])
            .show_rows(ui, height, starts.len(), |ui, range| {
                for line in &starts[range] {
                    let shown = egui::RichText::new(*line).monospace();
                    ui.add(egui::Label::new(shown).extend());
                }
            });
    });
}

fn capability_filters(
    ui: &mut egui::Ui,
    state: &mut CapabilitiesModel,
    report: &CapabilityReport,
    shown: usize,
) {
    filter_field(ui, &mut state.filter, "Filter capabilities");
    let combo = |ui: &mut egui::Ui, name: &str, now: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
        let made = egui::ComboBox::from_id_salt(name)
            .selected_text(now)
            .width(ui.available_width() - ui.spacing().item_spacing.x)
            .show_ui(ui, |ui| add(ui));
        let spoken = format!("{name}: {now}");
        made.response
            .widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &spoken));
    };
    let now = state.consumer.label();
    combo(ui, "Given to", now, &mut |ui| {
        for c in Consumer::ALL {
            ui.selectable_value(&mut state.consumer, c, c.label());
        }
    });
    let now = state.access.unwrap_or("Any access");
    combo(ui, "Access", now, &mut |ui| {
        ui.selectable_value(&mut state.access, None, "Any access");
        for a in CapabilitiesModel::accesses(report) {
            ui.selectable_value(&mut state.access, Some(a), a);
        }
    });
    let now = state
        .origin
        .clone()
        .unwrap_or_else(|| "Any provider".into());
    combo(ui, "Provider", &now, &mut |ui| {
        ui.selectable_value(&mut state.origin, None, "Any provider");
        for o in CapabilitiesModel::origins(report) {
            let text = o.clone();
            ui.selectable_value(&mut state.origin, Some(o), text);
        }
    });
    ui.checkbox(&mut state.only_missing, "Only what cannot answer now");
    ui.weak(format!("{shown} of {}", report.rows.len()));
}

fn connection(ui: &mut egui::Ui, c: &Connection) {
    ui.strong(&c.title);
    let what = match c.direction {
        Direction::Outward => "An external agent that uses Sorite's tools",
        Direction::Inward => "A source of tools for Sorite",
    };
    ui.label(format!("{what}. {}.", c.state.label()));
    for (run, owns) in &c.runs {
        let folders: Vec<String> = owns.iter().map(|p| p.display().to_string()).collect();
        ui.label(format!(
            "Run {}, which may propose changes in {}. Stop it in the Agents window.",
            run.0,
            folders.join(", ")
        ));
    }
    let title = format!("{} tools", c.tools.len());
    egui::CollapsingHeader::new(title)
        .id_salt(("connection-tools", &c.id))
        .show(ui, |ui| {
            for tool in &c.tools {
                ui.label(tool);
            }
        });
}

fn mcp_file(ui: &mut egui::Ui, file: &McpFile, open: &mut Option<std::path::PathBuf>) {
    ui.add_space(style::spacing(ui.ctx()).s);
    let place = file.path.display().to_string();
    match &file.servers {
        None => {
            ui.label(format!("{place}: no such file"));
            return;
        }
        Some(Err(why)) => {
            let color = style::colors(ui.ctx()).warning;
            ui.colored_label(color, format!("{place}: {why}"));
        }
        Some(Ok(servers)) if servers.is_empty() => {
            ui.label(format!("{place}: names no server"));
        }
        Some(Ok(servers)) => {
            ui.label(&place);
            for s in servers {
                ui.label(format!(
                    "{}: {}. Hidden values: {}. Sorite does not know whether another client uses it.",
                    s.name,
                    s.transport.label(),
                    s.hidden_values
                ));
            }
        }
    }
    if ui.button("Open File").clicked() {
        *open = Some(file.path.clone());
    }
}
