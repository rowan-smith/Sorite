//! A folder in a WSL distribution (P4-039A, ADR 0117): an experiment, in
//! builds with the `remote-experiment` feature and started with `--remote`.
//! The window draws [`ide_workbench::remote::Remote`] and keeps nothing of it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui;
use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_remote::protocol::RelPath;
use ide_remote::wsl;
use ide_workbench::remote::{Choice, Folder, Happened, Place, Question, Remote, State};

use ide_workbench::model::icons::Icon;

use super::{Notice, SoriteApp};
use crate::components::{
    self, TreeKey, granting_button, paint_texts, row_height, safe_button, tree_row,
};
use crate::icons;
use crate::labels::Labels;
use crate::style;

/// How often an open question looks whether the other side still answers.
const LOOK: Duration = Duration::from_secs(1);
/// Lines of a task's output that are shown: the newest.
const LINES: usize = 200;

type Wake = Arc<dyn Fn() + Send + Sync>;
/// Starts the connection to a place; tests bring their own.
type Connect = Box<dyn Fn(Place, Wake) -> Result<Remote, String>>;

pub(crate) struct Elsewhere {
    connect: Connect,
    distributions: Vec<String>,
    looking: Option<Receiver<Result<Vec<String>, String>>>,
    chosen: usize,
    pub(super) folder: String,
    /// The place the person is asked to trust.
    asking: Option<Place>,
    error: Option<String>,
    pub(super) remote: Option<Remote>,
    open: Vec<RelPath>,
}

enum Act {
    Ask,
    Connect(bool),
    Back,
    Reconnect,
    Disconnect,
    Toggle(RelPath),
    Open(RelPath),
    Choose(DocumentId, Choice),
    Tasks,
    Run(usize),
    Stop,
}

impl Elsewhere {
    /// With the distributions of this computer, asked for on a thread.
    pub(crate) fn new(ctx: &egui::Context) -> Self {
        let (tell, looking) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tell.send(wsl::distributions());
            ctx.request_repaint();
        });
        let connect = |place: Place, wake: Wake| {
            let program = wsl::program(&place.name)?;
            Ok(Remote::connect(place, program, wake))
        };
        let mut new = Self::with(Vec::new(), Box::new(connect));
        new.looking = Some(looking);
        new
    }

    pub(crate) fn with(distributions: Vec<String>, connect: Connect) -> Self {
        Self {
            connect,
            distributions,
            looking: None,
            chosen: 0,
            folder: String::new(),
            asking: None,
            error: None,
            remote: None,
            open: Vec::new(),
        }
    }

    /// Whether a save of `id` goes there; the answer comes as a notice.
    fn save(&mut self, id: DocumentId) -> Option<Result<(), String>> {
        let remote = self.remote.as_mut().filter(|r| r.holds(id))?;
        Some(remote.save(id))
    }

    fn poll(&mut self, ide: &mut Ide, ctx: &egui::Context) -> Vec<Happened> {
        if let Some(found) = self.looking.as_ref().and_then(|l| l.try_recv().ok()) {
            self.looking = None;
            match found {
                Ok(names) => self.distributions = names,
                Err(why) => self.error = Some(why),
            }
        }
        let Some(remote) = &mut self.remote else {
            return Vec::new();
        };
        let happened = remote.poll(ide, Instant::now());
        if remote.waits() {
            // Silence brings no frame of its own.
            ctx.request_repaint_after(LOOK);
        }
        happened
    }

    fn act(&mut self, act: Act, ctx: &egui::Context) {
        let done = match (act, &mut self.remote) {
            (Act::Ask, _) => {
                self.error = None;
                self.asking = self.distributions.get(self.chosen).map(|name| Place {
                    name: name.clone(),
                    folder: self.folder.trim().to_owned(),
                    trusted: false,
                });
                Ok(())
            }
            (Act::Back, _) => {
                self.asking = None;
                Ok(())
            }
            (Act::Connect(trusted), _) => {
                let Some(place) = self.asking.take() else {
                    return;
                };
                let ctx = ctx.clone();
                let wake: Wake = Arc::new(move || ctx.request_repaint());
                self.open = vec![root()];
                (self.connect)(Place { trusted, ..place }, wake).map(|r| self.remote = Some(r))
            }
            (Act::Disconnect, _) => {
                // The open texts stay, as documents without a file.
                self.remote = None;
                Ok(())
            }
            (_, None) => Ok(()),
            (Act::Reconnect, Some(remote)) => {
                remote.reconnect();
                Ok(())
            }
            (Act::Toggle(path), _) => {
                match self.open.iter().position(|p| *p == path) {
                    Some(at) => drop(self.open.remove(at)),
                    None => self.open.push(path),
                }
                Ok(())
            }
            (Act::Open(path), Some(remote)) => remote.open(&path),
            (Act::Choose(id, choice), Some(remote)) => remote.choose(id, choice),
            (Act::Tasks, Some(remote)) => remote.find_tasks(),
            (Act::Run(at), Some(remote)) => match remote.tasks().and_then(|t| t.get(at)).cloned() {
                Some(task) => remote.start_task(&task),
                None => Ok(()),
            },
            (Act::Stop, Some(remote)) => remote.stop_task(),
        };
        self.error = done.err();
    }
}

impl SoriteApp {
    /// A save that belongs to the other place; `false` for every other.
    pub(super) fn save_elsewhere(&mut self, id: DocumentId) -> bool {
        match self.elsewhere.as_mut().and_then(|e| e.save(id)) {
            None => false,
            Some(Ok(())) => true,
            Some(Err(why)) => {
                self.notify(Notice::Warning(format!("Not saved: {why}")));
                true
            }
        }
    }

    pub(super) fn elsewhere_frame(&mut self, ctx: &egui::Context) {
        let Some(mut elsewhere) = self.elsewhere.take() else {
            return;
        };
        for happened in elsewhere.poll(&mut self.ide, ctx) {
            match happened {
                Happened::Opened(id) => self.show_document(id),
                Happened::NotSaved(id, why) => {
                    let name = self.ide.document(id).map(|d| d.path.display().to_string());
                    let name = name.unwrap_or_default();
                    self.notify(Notice::Warning(format!("{name} was not saved: {why}")));
                }
                Happened::Asked(id, _) => self.show_document(id),
                Happened::Notice(text) => self.notify(Notice::Warning(text)),
                Happened::Lost(why) => self.notify(Notice::Warning(format!(
                    "The connection was lost: {why}. Your text is kept here."
                ))),
                Happened::Saved(_) => {}
            }
        }
        let active = self.active();
        let mut acts = Vec::new();
        egui::Window::new("WSL Folder (experiment)")
            .id(egui::Id::unique("elsewhere"))
            .default_width(style::sizes(ctx).dialog)
            .default_pos(egui::pos2(
                ctx.content_rect().right() - style::sizes(ctx).dialog - style::spacing(ctx).l,
                ctx.content_rect().top() + style::spacing(ctx).l * 4.0,
            ))
            .show(ctx, |ui| {
                draw(ui, &mut self.labels, &mut elsewhere, active, &mut acts)
            });
        for act in acts {
            elsewhere.act(act, ctx);
        }
        self.elsewhere = Some(elsewhere);
    }
}

fn root() -> RelPath {
    RelPath::parse("").expect("the empty path is the folder itself")
}

fn below(path: &RelPath, name: &str) -> Option<RelPath> {
    let path = match path.as_str() {
        "" => name.to_owned(),
        path => format!("{path}/{name}"),
    };
    RelPath::parse(&path).ok()
}

fn draw(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    e: &mut Elsewhere,
    active: Option<DocumentId>,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    if let Some(why) = &e.error {
        ui.colored_label(c.error, why);
    }
    if let Some(place) = &e.asking {
        trust(ui, place, acts);
    } else if e.remote.is_some() {
        connected(ui, labels, e, active, acts);
    } else {
        form(ui, e, acts);
    }
}

fn form(ui: &mut egui::Ui, e: &mut Elsewhere, acts: &mut Vec<Act>) {
    ui.label(
        "Files stay in the distribution, and its language servers and tasks run there. \
         This is an experiment: do not use it for work you cannot lose.",
    );
    if e.looking.is_some() {
        ui.label("Looking for distributions…");
        return;
    }
    if e.distributions.is_empty() {
        ui.label("No WSL distribution was found on this computer.");
        return;
    }
    let names: Vec<&str> = e.distributions.iter().map(String::as_str).collect();
    components::setting_select(ui, "Distribution", &mut e.chosen, &names);
    components::setting_text(ui, "Folder there", &mut e.folder);
    let ready = !e.folder.trim().is_empty();
    if ui
        .add_enabled(ready, egui::Button::new("Connect…"))
        .clicked()
    {
        acts.push(Act::Ask);
    }
}

/// Trust is asked for this folder in this place, whatever is trusted here.
fn trust(ui: &mut egui::Ui, place: &Place, acts: &mut Vec<Act>) {
    ui.label(format!(
        "Do you trust the authors of {} in {}?",
        place.folder, place.name
    ));
    ui.label(
        "In a trusted folder its build files and language servers can run programs in the \
         distribution as you. Restricted, files can only be read and edited.",
    );
    ui.horizontal_wrapped(|ui| {
        if safe_button(ui, "Open Restricted").clicked() {
            acts.push(Act::Connect(false));
        }
        if granting_button(ui, "Trust and Open", true).1 {
            acts.push(Act::Connect(true));
        }
        if ui.button("Back").clicked() {
            acts.push(Act::Back);
        }
    });
}

fn connected(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    e: &mut Elsewhere,
    active: Option<DocumentId>,
    acts: &mut Vec<Act>,
) {
    let Some(remote) = &mut e.remote else {
        return;
    };
    let c = style::colors(ui.ctx());
    let place = remote.place().clone();
    let ready = match remote.state() {
        State::Connecting => {
            ui.label(format!("Connecting to {}…", place.name));
            false
        }
        State::Ready { folder, system } => {
            let trust = if place.trusted {
                "trusted"
            } else {
                "restricted"
            };
            ui.label(format!("{folder} in {} ({system}, {trust})", place.name));
            true
        }
        State::Lost { why } => {
            ui.colored_label(c.error, format!("Not connected: {why}"));
            ui.label("Open files can still be edited here. Nothing is saved until you reconnect.");
            false
        }
    };
    ui.horizontal_wrapped(|ui| {
        if matches!(remote.state(), State::Lost { .. }) && ui.button("Reconnect").clicked() {
            acts.push(Act::Reconnect);
        }
        if ui
            .button("Disconnect")
            .on_hover_text("Open files stay here as text without a file")
            .clicked()
        {
            acts.push(Act::Disconnect);
        }
    });
    if let Some((path, server, question)) = active.and_then(|id| remote.about(id)) {
        ui.separator();
        ui.label(format!("{path}: {server}"));
        if let (Some(question), Some(id)) = (question, active) {
            conflict(ui, id, question, acts);
        }
    }
    if !ready {
        return;
    }
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("elsewhere files")
        .max_height(row_height(ui) * 12.0) // not a size: rows
        .auto_shrink([false, true])
        .show(ui, |ui| {
            files(ui, labels, remote, &e.open, &root(), 0, acts)
        });
    ui.separator();
    tasks(ui, labels, remote, place.trusted, acts);
}

fn conflict(ui: &mut egui::Ui, id: DocumentId, question: Question, acts: &mut Vec<Act>) {
    let (text, mine) = match question {
        Question::Gone => {
            ui.label("The file is no longer there. Use Save As to keep this text here.");
            return;
        }
        Question::Changed { .. } => (
            "The file changed there since it was read. It was not saved.",
            "Overwrite with Mine",
        ),
        Question::Moved => (
            "The file changed there, and you changed it here.",
            "Keep Mine",
        ),
    };
    ui.label(text);
    ui.horizontal_wrapped(|ui| {
        if ui.button(mine).clicked() {
            acts.push(Act::Choose(id, Choice::Mine));
        }
        if ui
            .button("Take Theirs")
            .on_hover_text("Undo brings your text back")
            .clicked()
        {
            acts.push(Act::Choose(id, Choice::Theirs));
        }
    });
}

fn files(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    remote: &mut Remote,
    open: &[RelPath],
    path: &RelPath,
    level: usize,
    acts: &mut Vec<Act>,
) {
    let indent = style::spacing(ui.ctx()).m * level as f32;
    let c = style::colors(ui.ctx());
    let folder = remote.folder(path).cloned();
    let entries = match folder {
        None | Some(Folder::Reading) => {
            ui.label("Reading…");
            return;
        }
        Some(Folder::Failed(why)) => {
            ui.label(why);
            return;
        }
        Some(Folder::Read { entries, more }) => {
            if more > 0 {
                ui.label(format!("{more} more are not shown"));
            }
            entries
        }
    };
    for entry in entries {
        let Some(child) = below(path, &entry.name) else {
            continue;
        };
        let expanded = entry.folder && open.contains(&child);
        let height = row_height(ui);
        let id = ui.scope_id().with(("elsewhere", child.as_str()));
        let expands = entry.folder.then_some(expanded);
        let row = tree_row(ui, id, height, &entry.name, level + 1, expands, false, true);
        let icon = style::sizes(ui.ctx()).icon;
        if entry.folder {
            let at = egui::Rect::from_center_size(
                egui::pos2(row.rect.left() + indent + icon / 2.0, row.rect.center().y),
                egui::vec2(icon, icon),
            );
            let mark = if expanded { Icon::Down } else { Icon::Chevron };
            icons::paint(ui.painter(), at, mark, c.muted);
        }
        // Any script: the names are of another computer.
        paint_texts(
            ui,
            labels,
            row.rect,
            indent + icon,
            &[(&entry.name, c.text)],
        );
        if row.response.clicked() || row.key == Some(TreeKey::Enter) {
            acts.push(match entry.folder {
                true => Act::Toggle(child.clone()),
                false => Act::Open(child.clone()),
            });
        }
        if expanded {
            files(ui, labels, remote, open, &child, level + 1, acts);
        }
    }
}

fn tasks(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    remote: &Remote,
    trusted: bool,
    acts: &mut Vec<Act>,
) {
    if !trusted {
        ui.label("Tasks and language servers are off: the folder is restricted.");
        return;
    }
    let running = remote.run().is_some_and(|r| r.ended.is_none());
    ui.horizontal_wrapped(|ui| {
        if ui.button("Find Tasks").clicked() {
            acts.push(Act::Tasks);
        }
        if running && ui.button("Stop").clicked() {
            acts.push(Act::Stop);
        }
        for (at, task) in remote.tasks().unwrap_or_default().iter().enumerate() {
            let button = egui::Button::new(&task.label);
            if ui.add_enabled(!running, button).clicked() {
                acts.push(Act::Run(at));
            }
        }
    });
    let Some(run) = remote.run() else {
        return;
    };
    let c = style::colors(ui.ctx());
    let state = match &run.ended {
        None => "running there".to_owned(),
        Some((_, how)) => how.clone(),
    };
    ui.label(format!("{}: {state}", run.task));
    egui::ScrollArea::vertical()
        .id_salt("elsewhere output")
        .max_height(row_height(ui) * 8.0) // not a size: rows
        .stick_to_bottom(true)
        .show(ui, |ui| {
            // The newest lines: they are laid out in every frame.
            let lines: Vec<&str> = run.output.lines().rev().take(LINES).collect();
            let height = row_height(ui);
            for line in lines.into_iter().rev() {
                let size = egui::vec2(ui.available_width(), height);
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, line));
                paint_texts(ui, labels, rect, 0.0, &[(line, c.text)]);
            }
        });
}
