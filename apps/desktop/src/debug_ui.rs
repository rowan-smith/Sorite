//! The Debugger in the bottom dock (NF-017). The model is
//! `ide_workbench::model::debug`: one debugger state that the editor's
//! gutter and the toolbar read too. This draws it and forwards intents.
//!
//! Rows (call stack, variables, watches, breakpoints, threads) are laid
//! out by the editor view's text layout; the console is drawn by the
//! editor view. Variables are fetched only when a node is opened, watches
//! only when evaluated. Hiding the dock never ends a session.

use crate::components::{paint_texts, row_height};
use eframe::egui::{self, Key, Role, WidgetInfo};
use ide_core::Ide;
use ide_core::debug::{DataAccess, InstructionStep};
use ide_editor_view::View;
use ide_workbench::model::debug::{
    self as model, BreakpointKind, DebugTarget, DebugView, Debugger, Intent, Tab, TextPanel,
    VarKind,
};
use ide_workbench::model::debug_threads::TaskSection;
use ide_workbench::model::debug_value::Shape;
use ide_workbench::model::icons::Icon;

use crate::components::{self, ToolItem, TreeKey};
use crate::editor_host::Host;
use crate::icons;
use crate::labels::Labels;
use crate::present::DEBUG_CONSOLE_SLOT;
use crate::style;
use crate::text_view;
use crate::workflows::named;

#[derive(Default)]
pub struct DebugPanel {
    pub model: Debugger,
    /// The console, drawn by the editor view.
    console: Option<View>,
    follow: bool,
}

impl std::fmt::Debug for DebugPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DebugPanel")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// The execution controls, in the shared toolbar's order.
fn controls(view: &DebugView) -> [(ToolItem<'static>, Option<Intent>); 9] {
    let c = view.controls;
    let item = |icon, name, shortcut, priority, enabled| ToolItem {
        icon,
        name,
        shortcut,
        priority,
        enabled,
    };
    [
        (
            item(
                Icon::Bug,
                "Start Debugging",
                Some("F5"),
                6,
                !c.live && c.can_start,
            ),
            None,
        ),
        (
            item(Icon::Play, "Continue", Some("F5"), 6, c.paused),
            Some(Intent::Continue),
        ),
        (
            item(Icon::Pause, "Pause", Some("F6"), 5, c.running),
            Some(Intent::Pause),
        ),
        (
            item(Icon::StepOver, "Step Over", Some("F10"), 5, c.paused),
            Some(Intent::StepOver),
        ),
        (
            item(Icon::StepInto, "Step Into", Some("F11"), 4, c.paused),
            Some(Intent::StepIn),
        ),
        (
            item(Icon::StepOut, "Step Out", Some("Shift+F11"), 4, c.paused),
            Some(Intent::StepOut),
        ),
        (
            item(Icon::Restart, "Restart Debugging", None, 3, c.can_restart),
            Some(Intent::Restart),
        ),
        (
            item(Icon::Stop, "Stop Debugging", Some("Shift+F5"), 6, c.live),
            Some(Intent::Stop),
        ),
        (
            item(Icon::Table, "Show CPU and Memory", None, 1, c.live),
            Some(Intent::ShowResources),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    ide: &Ide,
    panel: &mut DebugPanel,
    labels: &mut Labels,
    host: &mut Host,
    font_size: f32,
    targets: Vec<DebugTarget>,
) -> Vec<Intent> {
    let mut intents = Vec::new();
    let view = panel.model.view(ide, targets);
    let c = style::colors(ui.ctx());
    intents.extend(panel.model.wanted(ide, &view));

    // Target, execution controls, session.
    ui.horizontal(|ui| {
        let label = ui.label("Target:");
        let chosen = panel
            .model
            .target
            .as_ref()
            .map_or_else(|| "Nothing to debug".to_owned(), DebugTarget::label);
        egui::ComboBox::from_id_salt("debug-target")
            .selected_text(chosen)
            .show_ui(ui, |ui| {
                for target in &view.targets {
                    ui.selectable_value(
                        &mut panel.model.target,
                        Some(target.clone()),
                        target.label(),
                    );
                }
            })
            .response
            .labelled_by(label.id);
        let items = controls(&view);
        let tools: Vec<ToolItem<'_>> = items
            .iter()
            .map(|(i, _)| ToolItem {
                icon: i.icon,
                name: i.name,
                shortcut: i.shortcut,
                priority: i.priority,
                enabled: i.enabled,
            })
            .collect();
        if let Some(i) = components::toolbar(ui, "debug", &tools) {
            match &items[i].1 {
                Some(intent) => intents.push(intent.clone()),
                None => intents.extend(panel.model.target.clone().map(Intent::Start)),
            }
        }
        if view.sessions.len() > 1 {
            let label = ui.label("Session:");
            let current = view
                .sessions
                .iter()
                .find(|s| s.focused)
                .map_or_else(String::new, |s| s.text.clone());
            egui::ComboBox::from_id_salt("debug-session")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for s in &view.sessions {
                        let text = format!("{}{}", "  ".repeat(s.level), s.text);
                        if ui.selectable_label(s.focused, text).clicked() {
                            intents.push(Intent::Focus(s.id));
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        }
        prediction_switches(ui, &view, &mut intents);
    });
    if view.targets.is_empty() && !view.controls.live {
        ui.weak(
            "Nothing to debug yet. Build a Rust or .NET project (its executables appear here), \
             or open a Python file of a discovered project.",
        );
    }
    if let Some(status) = &view.status {
        let r = ui.label(status);
        r.widget_info(|| WidgetInfo::labeled(Role::Status, true, status));
    }
    for warning in view.exception.iter().chain(&view.source_warning) {
        ui.colored_label(c.warning, warning);
    }
    prediction(ui, &view, &mut intents);

    // Tabs; on two lines where the dock is narrow, never past its edge.
    ui.horizontal_wrapped(|ui| {
        for tab in Tab::ALL {
            let title = match tab {
                Tab::Watches if !view.watches.is_empty() => {
                    format!("{} ({})", tab.title(), view.watches.len())
                }
                Tab::Breakpoints
                    if !view.breakpoints.is_empty()
                        || !view.data_breakpoints.is_empty()
                        || !view.agent_breakpoints.is_empty() =>
                {
                    format!(
                        "{} ({})",
                        tab.title(),
                        view.breakpoints.len()
                            + view.data_breakpoints.len()
                            + view.agent_breakpoints.len()
                    )
                }
                _ => tab.title().to_owned(),
            };
            ui.selectable_value(&mut panel.model.tab, tab, title);
        }
    });
    ui.separator();
    match panel.model.tab {
        Tab::Variables => variables_tab(ui, panel, labels, &view, &mut intents),
        Tab::Value => value_tab(ui, panel, &view, &mut intents),
        Tab::Watches => watches_tab(ui, panel, labels, &view, &mut intents),
        Tab::Console => console_tab(ui, ide, panel, host, font_size, &view, &mut intents),
        Tab::Breakpoints => breakpoints_tab(ui, panel, labels, &view, &mut intents),
        Tab::Threads => threads_tab(ui, labels, &view, &mut intents),
        Tab::Sources => sources_tab(ui, labels, &view, &mut intents),
        Tab::Disassembly => disassembly_tab(ui, &view, &mut intents),
        Tab::Memory => memory_tab(ui, panel, &view, &mut intents),
    }
    intents
}

/// The prediction switches, at the right end of the header row.
fn prediction_switches(ui: &mut egui::Ui, view: &DebugView, intents: &mut Vec<Intent>) {
    let p = &view.prediction;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        // Right to left: the language's switch first.
        if let Some(language) = &p.language {
            let mut for_language = language.on;
            if ui
                .checkbox(&mut for_language, format!("for {}", language.name))
                .changed()
            {
                let value = (for_language != p.enabled).then_some(for_language);
                intents.push(Intent::SetPredictionFor(language.id.clone(), value));
            }
        }
        let mut on = p.enabled;
        if ui
            .checkbox(&mut on, "Predict next steps")
            .on_hover_text(
                "While paused, show what the next statements will do, worked out from the \
                 source and the values shown, without running anything.",
            )
            .changed()
        {
            intents.push(Intent::SetPrediction(on));
        }
    });
}

fn prediction(ui: &mut egui::Ui, view: &DebugView, intents: &mut Vec<Intent>) {
    let p = &view.prediction;
    if let Some(status) = &p.status {
        let r = ui.label(status);
        if let Some(explanation) = &p.explanation {
            r.on_hover_text(explanation);
        }
    }
    let Some(parts) = &p.parts else {
        return;
    };
    egui::CollapsingHeader::new("Prediction details")
        .id_salt("debug-prediction")
        .show(ui, |ui| {
            let groups = [
                ("Observed (read from the paused program)", &parts.observed),
                ("From the source", &parts.from_source),
                ("Predicted (nothing was run)", &parts.predicted),
                ("Assumed", &parts.assumptions),
            ];
            for (title, lines) in groups {
                if lines.is_empty() {
                    continue;
                }
                ui.strong(title);
                for line in lines {
                    ui.label(format!("• {line}"));
                }
            }
            if parts.truncated {
                ui.weak("Some annotations were left out (limit reached).");
            }
            let Some(insight) = &p.insight else {
                return;
            };
            let groups = [
                ("Reported by the language's analysers", &insight.hazards),
                ("Inputs of each prediction", &insight.inputs),
                ("Predicted state", &insight.state),
            ];
            for (title, lines) in groups {
                if lines.is_empty() {
                    continue;
                }
                ui.strong(title);
                for line in lines {
                    ui.label(format!("• {line}"));
                }
            }
            if let Some(suggestion) = &insight.suggestion {
                ui.strong("Suggested breakpoint");
                ui.horizontal(|ui| {
                    ui.label(suggestion);
                    if insight.suggestion_set {
                        ui.weak("(set)");
                    } else if ui
                        .button("Set Suggested Breakpoint")
                        .on_hover_text(
                            "Prediction cannot tell what happens here. Stop here to see it.",
                        )
                        .clicked()
                    {
                        intents.push(Intent::SetSuggestedBreakpoint);
                    }
                });
            }
        });
}

fn variables_tab(
    ui: &mut egui::Ui,
    panel: &mut DebugPanel,
    labels: &mut Labels,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let t = style::tokens(ui.ctx());
    let c = style::colors(ui.ctx());
    let h = row_height(ui);
    ui.columns(2, |columns| {
        let ui = &mut columns[0];
        ui.strong("Call stack");
        egui::ScrollArea::vertical()
            .id_salt("debug-frames")
            .auto_shrink(false)
            .show(ui, |ui| {
                if !view.controls.paused {
                    ui.weak("Shown while paused.");
                }
                let tab = view.frames.iter().position(|f| f.selected).unwrap_or(0);
                for (i, frame) in view.frames.iter().enumerate() {
                    let r = components::tree_row(
                        ui,
                        egui::Id::unique(("sorite-", "debug-frame", frame.id)),
                        h,
                        &frame.text,
                        1,
                        None,
                        frame.selected,
                        i == tab,
                    );
                    paint_texts(ui, labels, r.rect, 0.0, &[(&frame.text, c.text)]);
                    let next = match r.key {
                        Some(TreeKey::Down) => view.frames.get(i + 1),
                        Some(TreeKey::Up) => i.checked_sub(1).and_then(|j| view.frames.get(j)),
                        _ => None,
                    };
                    if r.response.clicked() {
                        intents.push(Intent::SelectFrame(frame.id));
                    } else if let Some(next) = next {
                        intents.push(Intent::SelectFrame(next.id));
                    }
                }
                if view.more_frames && ui.button("Load More Frames").clicked() {
                    intents.push(Intent::MoreFrames);
                }
            });

        let ui = &mut columns[1];
        ui.scope(|ui| {
            // As tall as the heading alone, so the dock keeps its height.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.strong("Variables");
                let chosen = view
                    .variables
                    .get(panel.model.selected_row)
                    .and_then(|row| row.variable.clone());
                let button = ui
                    .add_enabled(chosen.is_some(), egui::Button::new("View Value").small())
                    .on_hover_text("Show the selected value as a table or as laid-out text");
                if let Some((container, name)) = chosen.filter(|_| button.clicked()) {
                    intents.push(Intent::ViewValue { container, name });
                }
            });
        });
        egui::ScrollArea::vertical()
            .id_salt("debug-variables")
            .auto_shrink(false)
            .show(ui, |ui| {
                let selected = panel.model.selected_row;
                let mut key = None;
                for (i, row) in view.variables.iter().enumerate() {
                    let expanded = match row.kind {
                        VarKind::Node { expanded, .. } => Some(expanded),
                        _ => None,
                    };
                    let r = components::tree_row(
                        ui,
                        egui::Id::unique(("sorite-", "debug-var", i)),
                        h,
                        &row.text,
                        row.level + 1,
                        expanded,
                        i == selected,
                        i == selected,
                    );
                    let indent = row.level as f32 * t.sizes.indent;
                    let icon = t.sizes.icon;
                    if let Some(open) = expanded {
                        let at = egui::Rect::from_min_size(
                            egui::pos2(
                                r.rect.left() + t.spacing.s + indent,
                                r.rect.center().y - icon / 2.0,
                            ),
                            egui::vec2(icon, icon),
                        );
                        icons::paint(
                            ui.painter(),
                            at,
                            if open { Icon::Down } else { Icon::Chevron },
                            c.muted,
                        );
                    }
                    let color = match row.kind {
                        VarKind::Failed | VarKind::Loading | VarKind::More => c.muted,
                        _ => c.text,
                    };
                    paint_texts(
                        ui,
                        labels,
                        r.rect,
                        indent + icon + t.spacing.s,
                        &[(&row.text, color)],
                    );
                    variable_menu(&r.response, row, view, intents);
                    if r.response.clicked() {
                        panel.model.selected_row = i;
                        key = Some(model::TreeKey::Toggle);
                    } else if let Some(k) = r.key {
                        key = Some(match k {
                            TreeKey::Up => model::TreeKey::Up,
                            TreeKey::Down => model::TreeKey::Down,
                            TreeKey::Left => model::TreeKey::Left,
                            TreeKey::Right => model::TreeKey::Right,
                            TreeKey::Enter => model::TreeKey::Toggle,
                        });
                    }
                }
                if let Some(k) = key {
                    let before = panel.model.selected_row;
                    intents.extend(panel.model.variables_key(&view.variables, k));
                    if panel.model.selected_row != before {
                        ui.memory_mut(|m| {
                            m.request_focus(egui::Id::unique((
                                "sorite-",
                                "debug-var",
                                panel.model.selected_row,
                            )));
                        });
                    }
                }
            });
    });
}

fn watches_tab(
    ui: &mut egui::Ui,
    panel: &mut DebugPanel,
    labels: &mut Labels,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let c = style::colors(ui.ctx());
    ui.weak("Evaluating runs code in the program and can change its state.");
    ui.horizontal(|ui| {
        let input = named(
            ui.add(
                egui::TextEdit::singleline(&mut panel.model.watch_input)
                    .desired_width(style::sizes(ui.ctx()).field_narrow)
                    .hint_text("expression"),
            ),
            "Watch expression",
        );
        let submit = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (ui.button("Add Watch").clicked() || submit)
            && !panel.model.watch_input.trim().is_empty()
        {
            intents.push(Intent::AddWatch(std::mem::take(
                &mut panel.model.watch_input,
            )));
        }
    });
    let h = row_height(ui);
    for watch in &view.watches {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(view.controls.paused, egui::Button::new("Evaluate").small())
                .clicked()
            {
                intents.push(Intent::EvaluateWatch(watch.id));
            }
            if icons::button(
                ui,
                Icon::Close,
                &format!("Remove watch {}", watch.expression),
            )
            .clicked()
            {
                intents.push(Intent::RemoveWatch(watch.id));
            }
            let text = format!("{} = {}", watch.expression, watch.value);
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
            paint_texts(ui, labels, rect, 0.0, &[(&text, c.text)]);
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn console_tab(
    ui: &mut egui::Ui,
    ide: &Ide,
    panel: &mut DebugPanel,
    host: &mut Host,
    font_size: f32,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal(|ui| {
        let input = named(
            ui.add_enabled(
                view.controls.paused,
                egui::TextEdit::singleline(&mut panel.model.console_input)
                    .desired_width(style::sizes(ui.ctx()).field_narrow)
                    .hint_text("evaluate while paused"),
            ),
            "Evaluate in the debug console",
        );
        if input.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && !panel.model.console_input.trim().is_empty()
        {
            intents.push(Intent::Evaluate(std::mem::take(
                &mut panel.model.console_input,
            )));
            panel.follow = true;
            input.request_focus();
        }
        if view.console_dropped > 0 {
            ui.weak(format!("({} earlier lines dropped)", view.console_dropped));
        }
    });
    panel.model.sync_console(ide);
    let console = &panel.model.console;
    if console.is_empty() {
        ui.weak("No output.");
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let theme = ide_workbench::model::tokens::editor_theme(ide.theme());
    host.prepare(ppp, font_size, &theme);
    let tokens = style::tokens(ui.ctx());
    let src = model::ConsoleSource {
        console,
        muted: tokens.palette.text_muted.0,
        warning: tokens.palette.warning.0,
    };
    let text_view = panel.console.get_or_insert_with(text_view::new_view);
    let line_text = |i: usize| console.line(i).to_owned();
    // Links in the console are not followed: it is the program's output.
    let _ = text_view::show(
        ui,
        host,
        text_view,
        &src,
        &line_text,
        "Debug console",
        DEBUG_CONSOLE_SLOT,
        &mut panel.follow,
    );
}

fn breakpoints_tab(
    ui: &mut egui::Ui,
    panel: &mut DebugPanel,
    labels: &mut Labels,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let c = style::colors(ui.ctx());
    for problem in &view.breakpoint_problems {
        ui.colored_label(c.warning, problem);
    }
    if !view.exception_filters.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Break on exceptions:");
            for f in &view.exception_filters {
                let mut on = f.on;
                if named(
                    ui.checkbox(&mut on, &f.label),
                    &format!("Break on {}", f.label),
                )
                .changed()
                {
                    intents.push(Intent::SetExceptionFilter(f.filter.clone(), on));
                }
            }
        });
    }
    ui.horizontal(|ui| {
        let input = named(
            ui.add(
                egui::TextEdit::singleline(&mut panel.model.function_input)
                    .desired_width(style::sizes(ui.ctx()).field_narrow)
                    .hint_text("function name"),
            ),
            "Function to break in",
        );
        let submit = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (ui.button("Add Function Breakpoint").clicked() || submit)
            && !panel.model.function_input.trim().is_empty()
        {
            intents.push(Intent::AddFunctionBreakpoint(std::mem::take(
                &mut panel.model.function_input,
            )));
        }
        if view.controls.live && !view.features.function_breakpoints {
            ui.weak("This debugger has no function breakpoints.");
        }
        if !view.breakpoints.is_empty() && ui.button("Remove All Breakpoints").clicked() {
            intents.push(Intent::RemoveAllBreakpoints);
        }
    });
    if view.breakpoints.is_empty()
        && view.data_breakpoints.is_empty()
        && view.agent_breakpoints.is_empty()
    {
        ui.weak(
            "No breakpoints. Press F9 on a line, or click its gutter. While paused, a \
             variable's menu adds a data breakpoint.",
        );
        return;
    }
    let h = row_height(ui);
    egui::ScrollArea::vertical()
        .id_salt("debug-breakpoints")
        .auto_shrink(false)
        .show(ui, |ui| {
            for b in &view.breakpoints {
                ui.horizontal(|ui| {
                    let kind = match (b.function, b.kind) {
                        (Some(_), _) => "Function breakpoint",
                        (None, BreakpointKind::Line) => "Breakpoint",
                        (None, BreakpointKind::Conditional) => "Conditional breakpoint",
                        (None, BreakpointKind::Log) => "Logpoint",
                    };
                    if let Some((path, line)) = &b.place {
                        let mut on = b.enabled;
                        if named(ui.checkbox(&mut on, ""), &format!("{kind} {} on", b.text))
                            .changed()
                        {
                            intents.push(Intent::SetEnabled(path.clone(), *line, on));
                        }
                        if icons::button(ui, Icon::Close, &format!("Remove {kind} {}", b.text))
                            .clicked()
                        {
                            intents.push(Intent::RemoveBreakpoint(path.clone(), *line));
                        }
                    }
                    if let Some(index) = b.function
                        && icons::button(ui, Icon::Close, &format!("Remove {kind} {}", b.text))
                            .clicked()
                    {
                        intents.push(Intent::RemoveFunctionBreakpoint(index));
                    }
                    let status = b.status.as_deref().unwrap_or("");
                    let name = format!("{kind} {} {status}", b.text);
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), h),
                        egui::Sense::hover(),
                    );
                    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, name.trim()));
                    let color = if b.enabled { c.text } else { c.muted };
                    paint_texts(
                        ui,
                        labels,
                        rect,
                        0.0,
                        &[(kind, c.muted), (&b.text, color), (status, c.muted)],
                    );
                });
                // A tracepoint's latest messages, under its row.
                for text in &b.trace {
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), h),
                        egui::Sense::hover(),
                    );
                    let name = format!("{} logged {text}", b.text);
                    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
                    paint_texts(
                        ui,
                        labels,
                        rect,
                        style::sizes(ui.ctx()).indent * 2.0,
                        &[(text, c.muted)],
                    );
                }
            }
            for (index, d) in view.data_breakpoints.iter().enumerate() {
                ui.horizontal(|ui| {
                    let kind = "Data breakpoint";
                    if icons::button(ui, Icon::Close, &format!("Remove {kind} {}", d.text))
                        .clicked()
                    {
                        intents.push(Intent::RemoveDataBreakpoint(index));
                    }
                    let name = format!("{kind} {} {}", d.text, d.status);
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), h),
                        egui::Sense::hover(),
                    );
                    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
                    let color = if d.verified { c.text } else { c.muted };
                    paint_texts(
                        ui,
                        labels,
                        rect,
                        0.0,
                        &[(kind, c.muted), (&d.text, color), (&d.status, c.muted)],
                    );
                });
            }
            if !view.data_breakpoints.is_empty() {
                ui.weak("Data breakpoints last for this debugging session only.");
            }
            agent_breakpoint_rows(ui, labels, view, h, intents);
        });
}

/// A variable's menu: data breakpoints and its memory.
fn variable_menu(
    response: &egui::Response,
    row: &model::VarRow,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let Some((container, name)) = &row.variable else {
        return;
    };
    response.context_menu(|ui| {
        if ui.button("View Value").clicked() {
            intents.push(Intent::ViewValue {
                container: *container,
                name: name.clone(),
            });
            ui.close();
        }
        ui.separator();
        let data = view.features.data_breakpoints && view.controls.paused;
        for (label, access) in [
            ("Break When Value Changes", DataAccess::Write),
            ("Break When Value Is Read", DataAccess::Read),
            ("Break When Value Is Accessed", DataAccess::ReadWrite),
        ] {
            if ui.add_enabled(data, egui::Button::new(label)).clicked() {
                intents.push(Intent::AddDataBreakpoint {
                    container: *container,
                    name: name.clone(),
                    access,
                });
                ui.close();
            }
        }
        if !view.features.data_breakpoints {
            ui.weak("This debugger has no data breakpoints.");
        }
        if let Some(reference) = &row.memory
            && ui
                .add_enabled(view.features.read_memory, egui::Button::new("View Memory"))
                .clicked()
        {
            intents.push(Intent::ReadMemory {
                reference: reference.clone(),
                offset: 0,
            });
            intents.push(Intent::ShowTab(Tab::Memory));
            ui.close();
        }
    });
}

/// One value laid out: a table, or text by lines.
fn value_tab(
    ui: &mut egui::Ui,
    panel: &mut DebugPanel,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let Some(value) = &view.value else {
        ui.weak(if view.controls.paused {
            "Select a variable in Variables and choose View Value."
        } else {
            "Shown while paused."
        });
        return;
    };
    ui.horizontal(|ui| {
        ui.strong(&value.title);
        ui.add(egui::Label::new(&value.value).truncate());
    });
    if value.ask {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                "This debugger may run your program's code to show the fields of each element.",
            );
            if ui
                .button(format!("Read {} Rows", value.unread.len()))
                .clicked()
            {
                intents.push(Intent::ReadRows(value.unread.clone()));
            }
        });
    }
    for note in &value.notes {
        ui.weak(note);
    }
    match &value.shape {
        Shape::Loading => {
            ui.weak("Loading…");
        }
        Shape::Failed(why) => {
            ui.weak(format!("Not available: {why}"));
        }
        Shape::Single => {}
        Shape::Text { format, lines } => text_panel(
            ui,
            "debug-value-text",
            &TextPanel {
                title: (*format).to_owned(),
                lines: lines.clone(),
                ..TextPanel::default()
            },
        ),
        Shape::Table { columns, rows } => {
            let widths = column_widths(ui, columns, rows);
            let columns: Vec<(&str, f32)> =
                columns.iter().map(String::as_str).zip(widths).collect();
            components::grid(
                ui,
                "Value",
                &columns,
                rows.len(),
                &mut panel.model.value_cell,
                |r, c| rows[r][c].clone(),
            );
        }
    }
}

/// Wide enough for a column's heading and its longest value, within limits.
fn column_widths(ui: &egui::Ui, columns: &[String], rows: &[Vec<String>]) -> Vec<f32> {
    let t = style::tokens(ui.ctx());
    let letter = ui.text_style_height(&egui::TextStyle::Body) / 2.0;
    (0..columns.len())
        .map(|c| {
            let longest = rows
                .iter()
                .map(|r| r[c].chars().count())
                .chain([columns[c].chars().count()])
                .max()
                .unwrap_or(0);
            (longest as f32 * letter + t.spacing.l * 2.0)
                .clamp(t.sizes.row * 2.0, t.sizes.row * 16.0) // not a size: rows
        })
        .collect()
}

fn sources_tab(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let c = style::colors(ui.ctx());
    if !view.controls.live {
        ui.weak("Shown while a program is being debugged.");
        return;
    }
    if !view.features.loaded_sources {
        ui.weak("This debugger does not list the sources it loaded.");
        return;
    }
    ui.horizontal(|ui| {
        if ui.button("Refresh").clicked() {
            intents.push(Intent::RefreshSources);
        }
        let mut count = format!("{} sources", view.sources.len());
        if view.sources_dropped > 0 {
            count.push_str(&format!(" ({} more not listed)", view.sources_dropped));
        }
        ui.weak(count);
    });
    let h = row_height(ui);
    let list = |ui: &mut egui::Ui, labels: &mut Labels, intents: &mut Vec<Intent>| {
        egui::ScrollArea::vertical()
            .id_salt("debug-sources")
            .auto_shrink(false)
            .show_rows(ui, h, view.sources.len(), |ui, range| {
                for i in range {
                    let s = &view.sources[i];
                    let place = match (&s.path, s.reference) {
                        (Some(p), _) => p.display().to_string(),
                        (None, Some(_)) => "served by the debugger".to_owned(),
                        (None, None) => "no source".to_owned(),
                    };
                    let r = components::tree_row(
                        ui,
                        egui::Id::unique(("sorite-", "debug-source", i)),
                        h,
                        &format!("{} {place}", s.name),
                        1,
                        None,
                        false,
                        i == 0,
                    );
                    paint_texts(
                        ui,
                        labels,
                        r.rect,
                        0.0,
                        &[(&s.name, c.text), (&place, c.muted)],
                    );
                    if r.response.clicked() || r.key == Some(TreeKey::Enter) {
                        match (&s.path, s.reference) {
                            (Some(p), _) => intents.push(Intent::OpenSource(p.clone())),
                            (None, Some(reference)) => intents.push(Intent::ShowSource {
                                reference,
                                name: s.name.clone(),
                            }),
                            (None, None) => {}
                        }
                    }
                }
            });
    };
    match &view.source {
        None => list(ui, labels, intents),
        Some(source) => {
            ui.columns(2, |columns| {
                list(&mut columns[0], labels, intents);
                text_panel(&mut columns[1], "debug-source-text", source);
            });
        }
    }
}

fn disassembly_tab(ui: &mut egui::Ui, view: &DebugView, intents: &mut Vec<Intent>) {
    if !view.controls.live {
        ui.weak("Shown while a program is being debugged.");
        return;
    }
    if !view.features.disassemble {
        ui.weak("This debugger cannot disassemble (it is not debugging native code).");
        return;
    }
    ui.horizontal(|ui| {
        let step = view.controls.paused && view.features.step_instruction;
        if ui
            .add_enabled(step, egui::Button::new("Step Instruction"))
            .clicked()
        {
            intents.push(Intent::StepInstruction(InstructionStep::Over));
        }
        if ui
            .add_enabled(step, egui::Button::new("Step Into Instruction"))
            .clicked()
        {
            intents.push(Intent::StepInstruction(InstructionStep::Into));
        }
        if ui
            .add_enabled(view.can_disassemble, egui::Button::new("Refresh"))
            .clicked()
        {
            intents.push(Intent::Disassemble);
        }
        if !view.features.step_instruction {
            ui.weak("This debugger cannot step by instruction.");
        }
    });
    match &view.disassembly {
        Some(panel) => text_panel(ui, "debug-disassembly", panel),
        None if !view.controls.paused => {
            ui.weak("Shown while paused.");
        }
        None => {
            ui.weak("The selected frame has no instruction to disassemble.");
        }
    }
}

fn memory_tab(
    ui: &mut egui::Ui,
    panel: &mut DebugPanel,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    if !view.controls.live {
        ui.weak("Shown while a program is being debugged.");
        return;
    }
    if !view.features.read_memory {
        ui.weak("This debugger cannot read memory (it is not debugging native code).");
        return;
    }
    ui.weak("Read only. A variable's menu shows the memory it lives in.");
    ui.horizontal(|ui| {
        let input = named(
            ui.add_enabled(
                view.controls.paused,
                egui::TextEdit::singleline(&mut panel.model.memory_input)
                    .desired_width(style::sizes(ui.ctx()).field_narrow)
                    .hint_text("address, such as 0x1000"),
            ),
            "Memory reference",
        );
        let submit = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (ui
            .add_enabled(view.controls.paused, egui::Button::new("Read Memory"))
            .clicked()
            || submit)
            && !panel.model.memory_input.trim().is_empty()
        {
            intents.push(Intent::ReadMemory {
                reference: panel.model.memory_input.trim().to_owned(),
                offset: 0,
            });
        }
    });
    match &view.memory {
        Some(memory) => text_panel(ui, "debug-memory", memory),
        None => {
            ui.weak("Nothing read yet.");
        }
    }
}

/// Lines kept above the marked line when it is brought into view.
const SCROLL_CONTEXT: usize = 3;

/// A read-only text in monospace rows: a served source, a disassembly or
/// a memory dump. The marked line (the paused instruction) is
/// highlighted and kept in view.
fn text_panel(ui: &mut egui::Ui, salt: &str, panel: &TextPanel) {
    let c = style::colors(ui.ctx());
    ui.strong(&panel.title);
    if let Some(note) = &panel.note {
        ui.weak(note);
    }
    let h = ui.text_style_height(&egui::TextStyle::Monospace);
    let step = h + ui.spacing().item_spacing.y;
    let mut area = egui::ScrollArea::both().id_salt(salt).auto_shrink(false);
    // Bring the marked line into view once per text shown.
    if let Some(current) = panel.current {
        let key = egui::Id::unique(("sorite-", salt, "shown"));
        let shown = (panel.title.clone(), current, panel.lines.len());
        let before: Option<(String, usize, usize)> = ui.data(|d| d.get_temp(key));
        if before.as_ref() != Some(&shown) {
            ui.data_mut(|d| d.insert_temp(key, shown));
            let above = current.saturating_sub(SCROLL_CONTEXT);
            area = area.vertical_scroll_offset(above as f32 * step);
        }
    }
    area.show_rows(ui, h, panel.lines.len(), |ui, range| {
        for i in range {
            let mut text = egui::RichText::new(&panel.lines[i]).monospace();
            if panel.current == Some(i) {
                text = text.color(c.accent).strong();
            }
            let r = ui.add(egui::Label::new(text).extend());
            if panel.current == Some(i) {
                r.widget_info(|| {
                    WidgetInfo::labeled(
                        Role::Label,
                        true,
                        format!("Paused at {}", panel.lines[i].trim()),
                    )
                });
            }
        }
    });
}

fn threads_tab(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let c = style::colors(ui.ctx());
    let h = row_height(ui);
    if view.sessions.len() > 1 {
        ui.strong("Sessions");
        for s in &view.sessions {
            ui.horizontal(|ui| {
                if s.live
                    && icons::button(ui, Icon::Stop, &format!("Stop session {}", s.text)).clicked()
                {
                    intents.push(Intent::StopSession(s.id));
                }
                if ui.selectable_label(s.focused, &s.text).clicked() {
                    intents.push(Intent::Focus(s.id));
                }
            });
        }
        ui.strong("Threads");
    }
    if view.threads.is_empty() {
        ui.weak("Shown while a program is being debugged.");
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("debug-threads")
        .auto_shrink(false)
        .show(ui, |ui| {
            let tab = view.threads.iter().position(|t| t.selected).unwrap_or(0);
            for (i, thread) in view.threads.iter().enumerate() {
                let waits = thread.waits.as_deref().unwrap_or_default();
                let r = components::tree_row(
                    ui,
                    egui::Id::unique(("sorite-", "debug-thread", thread.id)),
                    h,
                    format!("{} {} {waits}", thread.text, thread.at).trim_end(),
                    1,
                    None,
                    thread.selected,
                    i == tab,
                );
                let texts = [
                    (thread.text.as_str(), c.text),
                    (thread.at.as_str(), c.muted),
                    (waits, c.warning),
                ];
                paint_texts(ui, labels, r.rect, 0.0, &texts);
                if r.response.clicked() || r.key == Some(TreeKey::Enter) {
                    intents.push(Intent::SelectThread(thread.id));
                }
            }
            for note in &view.concurrency.notes {
                ui.weak(note);
            }
            tasks_section(ui, labels, view, intents);
        });
}

/// The program's own list of its tasks, read only when asked for.
fn tasks_section(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &DebugView,
    intents: &mut Vec<Intent>,
) {
    let c = style::colors(ui.ctx());
    if !view.controls.paused || view.concurrency.tasks == TaskSection::Unavailable {
        return;
    }
    ui.add_space(style::spacing(ui.ctx()).s);
    ui.horizontal_wrapped(|ui| {
        ui.strong("Tasks");
        match &view.concurrency.tasks {
            TaskSection::Ask(runs) => {
                if ui.button("Read Tasks").clicked() {
                    intents.push(Intent::ReadTasks);
                }
                ui.weak(runs);
            }
            TaskSection::Reading => {
                ui.weak("Reading…");
            }
            TaskSection::Failed(why) => {
                if ui.button("Read Tasks").clicked() {
                    intents.push(Intent::ReadTasks);
                }
                ui.weak(why);
            }
            TaskSection::Read(table) if table.rows.is_empty() => {
                ui.weak("No unfinished tasks.");
            }
            TaskSection::Read(_) | TaskSection::Unavailable => {}
        }
    });
    let TaskSection::Read(table) = &view.concurrency.tasks else {
        return;
    };
    for note in &table.notes {
        ui.colored_label(c.warning, note);
    }
    let h = row_height(ui);
    for (i, task) in table.rows.iter().enumerate() {
        let r = components::tree_row(
            ui,
            egui::Id::unique(("sorite-", "debug-task", i)),
            h,
            &format!("{} {} {}", task.name, task.at, task.waits),
            1,
            None,
            false,
            i == 0,
        );
        let texts = [
            (task.name.as_str(), c.text),
            (task.at.as_str(), c.muted),
            (task.waits.as_str(), c.muted),
        ];
        paint_texts(ui, labels, r.rect, 0.0, &texts);
        let opened = r.response.clicked() || r.key == Some(TreeKey::Enter);
        if let Some((path, line)) = task.open.clone().filter(|_| opened) {
            intents.push(Intent::OpenTask(path, line));
        }
        if task.chain.len() > 1 {
            r.response.on_hover_text(task.chain.join("\n"));
        }
    }
}

/// Agent sessions' breakpoints, grouped after the person's (AG-010): a
/// diamond in the gutter, and here a name that says which session set it.
/// The person can turn one off, remove it, or keep one from a session they
/// took over as their own.
fn agent_breakpoint_rows(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &DebugView,
    h: f32,
    intents: &mut Vec<Intent>,
) {
    if view.agent_breakpoints.is_empty() {
        return;
    }
    let c = style::colors(ui.ctx());
    ui.add_space(style::spacing(ui.ctx()).s);
    ui.strong("Agent session breakpoints");
    for b in &view.agent_breakpoints {
        ui.horizontal(|ui| {
            let kind = if b.kept {
                format!("Kept agent breakpoint, agent session {}", b.session.0)
            } else {
                format!("Agent breakpoint, agent session {}", b.session.0)
            };
            if !b.kept {
                let mut on = b.enabled;
                if named(ui.checkbox(&mut on, ""), &format!("{kind} {} on", b.text)).changed() {
                    intents.push(Intent::SetAgentBreakpointEnabled(b.session, b.id, on));
                }
            }
            if icons::button(ui, Icon::Close, &format!("Remove {kind} {}", b.text)).clicked() {
                intents.push(Intent::RemoveAgentBreakpoint {
                    session: b.session,
                    id: b.id,
                    kept: b.kept,
                });
            }
            if b.kept && ui.small_button("Keep as Mine").clicked() {
                intents.push(Intent::KeepAgentBreakpoint(b.session, b.id));
            }
            let name = format!("{kind} {}", b.text);
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
            let color = if b.enabled { c.text } else { c.muted };
            let session = format!("agent session {}", b.session.0);
            paint_texts(
                ui,
                labels,
                rect,
                0.0,
                &[("Agent", c.muted), (&b.text, color), (&session, c.muted)],
            );
        });
    }
}
