//! The Documentation tool window (Phase 3 034): draws
//! `ide_workbench::model::documentation_view` and opens its pages in tabs
//! shown by the shared Markdown preview (see `markdown_preview_ui`). The
//! core renders every page to inert HTML and decides where links lead;
//! a web page is fetched only when the person asks.

use std::time::Instant;

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::documentation::{DocFetchId, DocFetchState};
use ide_workbench::model::documentation_view::{self as model, DocumentationView, Follow, Opened};
use ide_workbench::model::markdown_preview::Action;
use ide_workbench::model::shell::TabKey;

use super::{Notice, SoriteApp};
use crate::labels::Labels;
use crate::style;

enum Act {
    Open(std::path::PathBuf, String),
    Symbol,
    Fetch(String),
    Cancel(DocFetchId),
    OpenFetch(DocFetchId, String),
    Address(String),
    Filter(String),
    DismissOffer,
}

impl SoriteApp {
    pub(super) fn follow_documentation(&mut self, ctx: &egui::Context) {
        let shown = self.shell_view_shown("documentation");
        self.documentation.follow(&mut self.ide, shown);
        if shown && self.documentation.listing {
            // The file list arrives on a worker: look again shortly.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.documentation.symbol_wait.is_some() {
            self.documentation.poll_symbol(&self.ide, Instant::now());
            if self.documentation.symbol_wait.is_some() {
                // The answer arrives with the language server's reply,
                // which repaints; the wait's end needs one more look.
                ctx.request_repaint_after(model::SYMBOL_WAIT);
            }
        }
        for key in std::mem::take(&mut self.documentation.fresh) {
            self.show_documentation_tab(key);
        }
        // With the window hidden, an error (a fetch that failed) is told
        // as a notification instead.
        if !shown && let Some(e) = self.documentation.error.take() {
            self.notify(Notice::Warning(e));
        }
    }

    /// Show page tab `key` in the active group.
    fn show_documentation_tab(&mut self, key: u64) {
        let tab = TabKey::Documentation(key);
        let groups = &mut self.shell.groups;
        if let Some(group) = groups.groups.iter().position(|g| g.tabs.contains(&tab)) {
            groups.focus_group(group);
        }
        self.shell.open(tab);
        self.previews
            .tabs
            .entry(tab)
            .or_insert_with(super::markdown_preview_ui::Tab::new);
    }

    pub(super) fn close_documentation_tab(&mut self, group: usize, key: u64) {
        let still_open = self
            .shell
            .close_tab(group, TabKey::Documentation(key), None);
        if !still_open {
            if let Some(mut tab) = self.previews.tabs.remove(&TabKey::Documentation(key)) {
                tab.end();
            }
            self.documentation.close(key);
        }
    }

    /// A message from a documentation page's host.
    pub(super) fn documentation_action(&mut self, ctx: &egui::Context, key: u64, action: Action) {
        match action {
            Action::OpenLink(dest) | Action::WebLink(dest) => {
                match self.documentation.follow_link(&self.ide, key, &dest) {
                    Follow::Page(path) => {
                        let title = path
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        self.documentation.open(Opened::File(path), title);
                    }
                    Follow::Source(path) => self.open_at(&path, None),
                    Follow::Web(url) => {
                        // Never fetched or opened from the page: offered
                        // in the window, where the person decides.
                        self.documentation.offered = Some(url);
                        self.show_view("documentation");
                    }
                    Follow::Refused(why) if !why.is_empty() => self.notify(Notice::Warning(why)),
                    Follow::Refused(_) => {}
                }
            }
            Action::Note(text) => self.notify(Notice::Info(text)),
            Action::MoveCaret(_) => {}
            Action::ReturnFocus => {}
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// The frontend's documentation commands.
    pub(super) fn run_documentation_command(&mut self, id: &str, ctx: &egui::Context) -> bool {
        use ide_core::commands::ids;
        match id {
            ids::DOCUMENTATION_SYMBOL => self.documentation_for_symbol(),
            ids::DOCUMENTATION_FETCH => {
                self.show_view("documentation");
                self.documentation_focus_address = true;
            }
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    fn documentation_for_symbol(&mut self) {
        let Some((doc, offset)) = self
            .active()
            .and_then(|doc| Some((doc, self.ide.document(doc)?.selection.head)))
        else {
            self.notify(Notice::Info(
                "Put the caret on a symbol in an editor".into(),
            ));
            return;
        };
        self.documentation
            .ask_symbol(&mut self.ide, doc, offset, Instant::now());
        if let Some(e) = self.documentation.error.take() {
            self.notify(Notice::Warning(e));
        }
    }

    pub(super) fn documentation_view(&mut self, ui: &mut egui::Ui) {
        let mut acts = Vec::new();
        let focus = std::mem::take(&mut self.documentation_focus_address);
        let roots: Vec<std::path::PathBuf> = self
            .ide
            .roots()
            .iter()
            .map(|w| w.root().to_path_buf())
            .collect();
        show(
            ui,
            &self.documentation,
            &roots,
            focus,
            &mut self.labels,
            &mut acts,
        );
        for act in acts {
            let d = &mut self.documentation;
            match act {
                Act::Open(path, title) => {
                    d.open(Opened::File(path), title);
                }
                Act::Symbol => self.documentation_for_symbol(),
                Act::Fetch(url) => d.fetch(&mut self.ide, &url),
                Act::Cancel(id) => d.cancel(&mut self.ide, id),
                Act::OpenFetch(id, url) => {
                    d.open(Opened::Fetch(id), url);
                }
                Act::Address(a) => d.address = a,
                Act::Filter(f) => d.filter = f,
                Act::DismissOffer => d.offered = None,
            }
        }
        for key in std::mem::take(&mut self.documentation.fresh) {
            self.show_documentation_tab(key);
        }
    }
}

fn show(
    ui: &mut egui::Ui,
    m: &DocumentationView,
    roots: &[std::path::PathBuf],
    focus_address: bool,
    labels: &mut Labels,
    acts: &mut Vec<Act>,
) {
    let c = style::colors(ui.ctx());
    ui.horizontal(|ui| {
        let waiting = m.symbol_wait.is_some();
        if ui
            .add_enabled(!waiting, egui::Button::new("Show for Symbol"))
            .on_hover_text("The documentation of the symbol at the caret, from its language server")
            .clicked()
        {
            acts.push(Act::Symbol);
        }
        if waiting {
            ui.add(egui::Spinner::new());
        }
    });
    if let Some(e) = &m.error {
        let r = ui.colored_label(c.error, e);
        r.widget_info(|| WidgetInfo::labeled(Role::Alert, true, e));
    }
    if let Some(url) = &m.offered {
        ui.group(|ui| {
            ui.label("A page links to a web page. It is fetched only if you ask:");
            labels.show(ui, url, c.text);
            ui.horizontal(|ui| {
                if ui
                    .button("Fetch")
                    .on_hover_text("Fetch it over HTTPS and show it as text")
                    .clicked()
                {
                    acts.push(Act::Fetch(url.clone()));
                }
                if ui.button("Dismiss").clicked() {
                    acts.push(Act::DismissOffer);
                }
            });
        });
    }
    // A web page by address.
    ui.horizontal(|ui| {
        let mut address = m.address.clone();
        let field = ui.add(
            egui::TextEdit::singleline(&mut address)
                .hint_text("https://… (fetched only when you press Fetch)")
                .desired_width(ui.available_width() - style::sizes(ui.ctx()).field_narrow / 2.0),
        );
        field.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Web page address"));
        if focus_address {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if address != m.address {
            acts.push(Act::Address(address.clone()));
        }
        if ui.button("Fetch").clicked() || enter {
            acts.push(Act::Fetch(address));
        }
    });
    if !m.fetches.is_empty() {
        egui::CollapsingHeader::new(format!("Fetched pages ({})", m.fetches.len()))
            .id_salt("documentation-fetches")
            .default_open(true)
            .show(ui, |ui| {
                for f in &m.fetches {
                    ui.horizontal(|ui| {
                        if f.state == DocFetchState::Fetching {
                            ui.add(egui::Spinner::new());
                            if ui.button("Cancel").clicked() {
                                acts.push(Act::Cancel(f.id));
                            }
                        } else if matches!(f.state, DocFetchState::Ready(_))
                            && ui.button("Open").clicked()
                        {
                            acts.push(Act::OpenFetch(f.id, f.url.clone()));
                        }
                        labels.show(ui, &model::fetch_text(f), c.text);
                    });
                }
            });
    }
    ui.separator();
    // The open folders' Markdown pages.
    let mut filter = m.filter.clone();
    let f = ui.add(
        egui::TextEdit::singleline(&mut filter)
            .hint_text("Filter pages")
            .desired_width(f32::INFINITY),
    );
    f.widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, "Filter pages"));
    if filter != m.filter {
        acts.push(Act::Filter(filter));
    }
    let (pages, total) = m.listed();
    if m.listing {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new());
            ui.weak("Reading the open folders…");
        });
    } else if m.pages.is_empty() {
        ui.weak("No Markdown pages in the open folders.");
    } else if pages.len() < total {
        ui.weak(format!(
            "{} of {total} pages; filter to find the rest.",
            pages.len()
        ));
    }
    egui::ScrollArea::vertical()
        .id_salt("documentation-pages")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for p in pages {
                let place = model::page_place(&p.path, roots);
                let r = labels
                    .show(ui, &p.title, c.text)
                    .interact(egui::Sense::click());
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &p.title));
                let r = r.on_hover_text(&place);
                if r.clicked() {
                    acts.push(Act::Open(p.path.clone(), p.title.clone()));
                }
                labels.small(ui.ctx()).show(ui, &place, c.muted);
            }
        });
}
