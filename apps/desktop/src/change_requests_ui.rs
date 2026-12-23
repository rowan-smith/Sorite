//! Pull and merge requests (Phase 3 037) as a section of the Version
//! Control tool window (unified UI U10). The model is
//! `ide_workbench::model::change_requests`; the core reads the services
//! and sends a comment, a review or a thread resolution only after the
//! person confirmed the exact request (method, address and body) in the
//! shared dialog. Reviews and thread resolution are bound to the head
//! shown: the core reads it again before sending. Nothing is read until
//! the person asks, and nothing else on the service is changed.
//!
//! Every text that comes from a service (titles, descriptions, comments,
//! patches) is laid out by the label cache as plain text, never as markup.

use eframe::egui::{self, Role, WidgetInfo};
use ide_core::Notice;
use ide_core::hosting::{HostingActionPreview, HostingDetection};

use ide_workbench::model::change_requests::{
    self as cr, Action, ChangeRequestsView, ChangedFile, LineKind, PatchState, ReviewVerdict, Slot,
    StateFilter,
};
use ide_workbench::model::icons::Icon;

use super::{Dialog, SoriteApp};
use crate::components;
use crate::icons;
use crate::labels::Labels;
use crate::style;
use crate::workflows::named;

/// The longest description shown in the section; the rest is on the
/// service's page.
const SHOWN_TEXT: usize = 4096;

/// What a click in the section asks for.
pub(super) enum CrAsk {
    Find,
    Choose(usize),
    Filter(StateFilter),
    Refresh,
    More(Slot),
    Select(u64),
    SignIn,
    SignOut,
    /// Write a comment: on the request, or on a line of a file.
    Compose(Option<(String, u32)>),
    /// Write a review with this verdict.
    Review(ReviewVerdict),
    /// Resolve (true) or reopen (false) a thread.
    Resolve(String, bool),
    Compare(Box<ChangedFile>),
    CopyLink(String),
}

/// A plain text from a service, laid out (bidi-safe) and named.
fn text(ui: &mut egui::Ui, labels: &mut Labels, text: &str, color: egui::Color32) {
    let room = ui.available_width().max(0.0); // not a size: a bound or no rounding
    let laid = labels.lay(ui.ctx(), text, color, room);
    let size = Labels::size(ui.ctx(), &laid);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    labels.paint(ui.painter(), rect.min, &laid);
    let name = text.to_owned();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
}

/// Cut to `max` bytes on a character boundary, saying so.
fn shown(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

fn status(ui: &mut egui::Ui, words: &str, color: egui::Color32) {
    let r = ui.label(egui::RichText::new(words).color(color));
    r.widget_info(|| WidgetInfo::labeled(Role::Status, true, words));
}

/// Loading, failure (with Try Again) and More for one list.
fn list_state<T>(
    ui: &mut egui::Ui,
    listing: &cr::Listing<T>,
    what: &str,
    retry: CrAsk,
    more: Option<Slot>,
    asks: &mut Vec<CrAsk>,
) {
    let c = style::colors(ui.ctx());
    if listing.loading {
        status(ui, &format!("Reading {what}…"), c.muted);
    }
    if let Some(e) = &listing.failed {
        status(ui, &format!("Could not read {what}: {e}"), c.error);
        if ui.button(format!("Read {what} Again")).clicked() {
            asks.push(retry);
        }
    }
    for note in &listing.incomplete {
        status(ui, &format!("Incomplete: {note}."), c.muted);
    }
    if let Some(slot) = more
        && listing.more
        && ui.button(format!("More {what}")).clicked()
    {
        asks.push(CrAsk::More(slot));
    }
}

/// The section: draws `view` and collects what the person asks.
pub(super) fn section(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &ChangeRequestsView,
    open: &mut bool,
    asks: &mut Vec<CrAsk>,
) {
    let header = egui::CollapsingHeader::new(&view.title)
        .id_salt("vcs-change-requests")
        .open(Some(*open))
        .show(ui, |ui| body(ui, labels, view, asks));
    if header.header_response.clicked() {
        *open = !*open;
    }
}

fn body(ui: &mut egui::Ui, labels: &mut Labels, view: &ChangeRequestsView, asks: &mut Vec<CrAsk>) {
    let c = style::colors(ui.ctx());
    if let Some(note) = &view.note {
        status(ui, note, c.muted);
        return;
    }
    match view.detection {
        HostingDetection::NotAsked => {
            ui.weak("Looks at the remotes of this folder's repositories. Nothing is sent to a service until you open a list.");
            if ui.button("Find Hosted Repositories").clicked() {
                asks.push(CrAsk::Find);
            }
            return;
        }
        HostingDetection::Detecting => {
            status(ui, "Looking at the remotes…", c.muted);
            return;
        }
        HostingDetection::Done if view.repositories.is_empty() => {
            status(
                ui,
                "No remote of this folder is on GitHub, GitLab or a configured instance.",
                c.muted,
            );
            if ui.button("Find Again").clicked() {
                asks.push(CrAsk::Find);
            }
            return;
        }
        HostingDetection::Done => {}
    }
    let Some(repo) = view.repositories.get(view.chosen) else {
        return;
    };
    // The repository, and whether this service knows who you are.
    ui.horizontal_wrapped(|ui| {
        let name = |r: &ide_core::hosting::HostedRepositoryView| {
            format!("{}: {} ({})", r.provider_label, r.hosted.path, r.remote)
        };
        if view.repositories.len() > 1 {
            let label = ui.label("Hosted repository:");
            egui::ComboBox::from_id_salt("vcs-hosted-repository")
                .selected_text(name(repo))
                .show_ui(ui, |ui| {
                    for (i, r) in view.repositories.iter().enumerate() {
                        if ui.selectable_label(i == view.chosen, name(r)).clicked() {
                            asks.push(CrAsk::Choose(i));
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        } else {
            text(ui, labels, &name(repo), c.text);
        }
    });
    ui.horizontal_wrapped(|ui| {
        let host = repo.hosted.instance.host();
        if repo.signed_in {
            status(ui, &format!("Signed in to {host}"), c.muted);
            if ui.button("Sign Out").clicked() {
                asks.push(CrAsk::SignOut);
            }
        } else {
            status(
                ui,
                &format!("Not signed in to {host} (public repositories only)"),
                c.muted,
            );
            if ui.button("Sign In…").clicked() {
                asks.push(CrAsk::SignIn);
            }
        }
    });
    // Which requests, and reading them.
    ui.horizontal(|ui| {
        let label = ui.label("Show:");
        egui::ComboBox::from_id_salt("vcs-change-request-filter")
            .selected_text(cr::filter_label(view.filter))
            .show_ui(ui, |ui| {
                for f in StateFilter::ALL {
                    if ui
                        .selectable_label(f == view.filter, cr::filter_label(f))
                        .clicked()
                    {
                        asks.push(CrAsk::Filter(f));
                    }
                }
            })
            .response
            .labelled_by(label.id);
        if icons::button(
            ui,
            Icon::Restart,
            &format!("Read the {} again", view.noun_plural()),
        )
        .clicked()
        {
            asks.push(CrAsk::Refresh);
        }
    });
    let read_any = view.list.loading || view.list.failed.is_some() || !view.list.items.is_empty();
    if !read_any && ui.button(format!("Show {}", view.title)).clicked() {
        asks.push(CrAsk::Refresh);
    }
    let h = style::tokens(ui.ctx()).sizes.row;
    for (i, item) in view.list.items.iter().enumerate() {
        let name = format!("{}, {}", cr::row_text(item), cr::row_detail(item));
        let selected = view.selected == Some(item.number);
        let r = components::tree_row(
            ui,
            egui::Id::unique(("sorite-", "change-request", item.number)),
            h,
            &name,
            1,
            None,
            selected,
            i == 0,
        );
        let t = style::tokens(ui.ctx());
        let room = (r.rect.width() - 2.0 * t.spacing.s).max(0.0); // not a size: a bound or no rounding
        let laid = labels.lay(ui.ctx(), &cr::row_text(item), c.text, room);
        let size = Labels::size(ui.ctx(), &laid);
        labels.paint(
            ui.painter(),
            egui::pos2(
                r.rect.left() + t.spacing.s,
                r.rect.center().y - size.y / 2.0,
            ),
            &laid,
        );
        let open = r.response.clicked() || r.key == Some(components::TreeKey::Enter);
        if open {
            asks.push(CrAsk::Select(item.number));
        }
        r.response.on_hover_text(cr::row_detail(item));
    }
    list_state(
        ui,
        &view.list,
        &view.noun_plural(),
        CrAsk::Refresh,
        Some(Slot::List),
        asks,
    );
    if view.selected.is_some() {
        ui.separator();
        details(ui, labels, view, asks);
    }
    for (what, state) in view.sent.iter().rev().take(3) {
        status(ui, &format!("{what}: {state}"), c.muted);
    }
}

fn details(
    ui: &mut egui::Ui,
    labels: &mut Labels,
    view: &ChangeRequestsView,
    asks: &mut Vec<CrAsk>,
) {
    let c = style::colors(ui.ctx());
    let Some(number) = view.selected else { return };
    let Some(request) = &view.request else {
        match &view.request_failed {
            Some(e) => {
                status(
                    ui,
                    &format!("Could not read {} {number}: {e}", view.noun),
                    c.error,
                );
                if ui.button("Read Again").clicked() {
                    asks.push(CrAsk::Select(number));
                }
            }
            None => status(ui, &format!("Reading {} {number}…", view.noun), c.muted),
        }
        return;
    };
    text(ui, labels, &cr::row_text(request), c.text);
    text(ui, labels, &cr::row_detail(request), c.muted);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Comment…").clicked() {
            asks.push(CrAsk::Compose(None));
        }
        for (verdict, offered) in &view.reviews {
            let why = match (offered, &request.head) {
                (Err(why), _) => Some(why.clone()),
                (Ok(()), None) => Some(format!(
                    "The {} does not say which commit is its head",
                    view.noun
                )),
                (Ok(()), Some(_)) => None,
            };
            let r = ui.add_enabled(
                why.is_none(),
                egui::Button::new(format!("{}…", verdict.label())),
            );
            let r = match &why {
                Some(why) => r.on_disabled_hover_text(why),
                None => r.on_hover_text("Bound to the head shown: nothing is sent if it moves"),
            };
            if r.clicked() {
                asks.push(CrAsk::Review(*verdict));
            }
        }
        if ui
            .button("Copy Link")
            .on_hover_text("Copy the address of its page on the service")
            .clicked()
        {
            asks.push(CrAsk::CopyLink(request.web_url.clone()));
        }
    });
    if !request.labels.is_empty() {
        text(
            ui,
            labels,
            &format!("Labels: {}", request.labels.join(", ")),
            c.muted,
        );
    }
    if !request.body.trim().is_empty() {
        text(ui, labels, &shown(&request.body, SHOWN_TEXT), c.text);
    }
    // Checks of the head commit.
    egui::CollapsingHeader::new(format!("Checks ({})", view.checks.items.len()))
        .id_salt(("change-request-checks", number))
        .default_open(true)
        .show(ui, |ui| {
            for check in &view.checks.items {
                let color = match check.state {
                    cr::CheckState::Failure => c.error,
                    _ => c.text,
                };
                text(ui, labels, &cr::check_line(check), color);
            }
            if !view.checks.loading && view.checks.failed.is_none() && view.checks.items.is_empty()
            {
                ui.weak("No checks or statuses.");
            }
            list_state(
                ui,
                &view.checks,
                "checks",
                CrAsk::Select(number),
                None,
                asks,
            );
        });
    // Changed files, with their patches.
    egui::CollapsingHeader::new(format!("Changed files ({})", view.files.items.len()))
        .id_salt(("change-request-files", number))
        .default_open(true)
        .show(ui, |ui| {
            for file in &view.files.items {
                let title = format!(
                    "{} {}  +{} −{}",
                    cr::file_status(file.status),
                    file.path,
                    file.additions,
                    file.deletions
                );
                let header = egui::CollapsingHeader::new(&title)
                    .id_salt(("change-request-file", number, &file.path))
                    .default_open(false)
                    .show(ui, |ui| patch(ui, labels, file, asks));
                header.header_response.context_menu(|ui| {
                    if ui.button("Compare Locally").clicked() {
                        asks.push(CrAsk::Compare(Box::new(file.clone())));
                        ui.close();
                    }
                });
            }
            list_state(
                ui,
                &view.files,
                "changed files",
                CrAsk::Select(number),
                Some(Slot::Files),
                asks,
            );
        });
    // Comments.
    egui::CollapsingHeader::new(format!("Comments ({})", view.comments.items.len()))
        .id_salt(("change-request-comments", number))
        .default_open(true)
        .show(ui, |ui| {
            let mut threads_shown: Vec<&str> = Vec::new();
            for comment in &view.comments.items {
                let place = match (&comment.path, comment.line) {
                    (Some(p), Some(l)) => format!(" on {p}:{l}"),
                    (Some(p), None) => format!(" on {p}"),
                    _ => String::new(),
                };
                let outdated = if comment.outdated { " (outdated)" } else { "" };
                let resolved = match comment.resolved {
                    Some(true) => " (resolved)",
                    _ => "",
                };
                text(
                    ui,
                    labels,
                    &format!(
                        "{}{place}{outdated}{resolved} · {}",
                        comment.author, comment.created
                    ),
                    c.muted,
                );
                text(ui, labels, &shown(&comment.body, SHOWN_TEXT), c.text);
                // One control per thread, under its last comment.
                if let (Some(thread), Some(resolved)) = (&comment.thread, comment.resolved) {
                    let last = !view
                        .comments
                        .items
                        .iter()
                        .skip_while(|o| !std::ptr::eq(*o, comment))
                        .skip(1)
                        .any(|o| o.thread.as_ref() == Some(thread));
                    if last && !threads_shown.contains(&thread.as_str()) {
                        threads_shown.push(thread);
                        let label = if resolved {
                            "Reopen Thread…"
                        } else {
                            "Resolve Thread…"
                        };
                        let why = match (&view.resolve, &request.head) {
                            (Err(why), _) => Some(why.clone()),
                            (Ok(()), None) => Some(format!(
                                "The {} does not say which commit is its head",
                                view.noun
                            )),
                            (Ok(()), Some(_)) => None,
                        };
                        let r = ui.add_enabled(why.is_none(), egui::Button::new(label));
                        let r = match &why {
                            Some(why) => r.on_disabled_hover_text(why),
                            None => r,
                        };
                        if r.clicked() {
                            asks.push(CrAsk::Resolve(thread.clone(), !resolved));
                        }
                    }
                }
                ui.add_space(style::spacing(ui.ctx()).s);
            }
            list_state(
                ui,
                &view.comments,
                "comments",
                CrAsk::Select(number),
                Some(Slot::Comments),
                asks,
            );
        });
}

/// A file's patch as text: old and new line numbers, the sign, the line.
/// A line of the new version offers a comment on it.
fn patch(ui: &mut egui::Ui, labels: &mut Labels, file: &ChangedFile, asks: &mut Vec<CrAsk>) {
    let c = style::colors(ui.ctx());
    if ui.small_button("Compare Locally").clicked() {
        asks.push(CrAsk::Compare(Box::new(file.clone())));
    }
    match file.patch {
        PatchState::Missing => {
            ui.weak("The service sent no patch (a binary file, or too large).");
            return;
        }
        PatchState::Cut => {
            ui.weak("The patch is long: only its first lines are shown.");
        }
        PatchState::Whole => {}
    }
    let number = |n: Option<u32>| n.map_or_else(|| "    ".to_owned(), |n| format!("{n:>4}"));
    for hunk in &file.hunks {
        let head = format!(
            "@@ -{},{} +{},{} @@ {}",
            hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines, hunk.section
        );
        text(ui, labels, &head, c.muted);
        for line in &hunk.lines {
            let (sign, color) = match line.kind {
                LineKind::Added => ('+', c.success),
                LineKind::Removed => ('-', c.error),
                LineKind::Context => (' ', c.text),
            };
            let shown = format!(
                "{} {} {sign} {}",
                number(line.old),
                number(line.new),
                line.text
            );
            let room = ui.available_width().max(0.0); // not a size: a bound or no rounding
            let laid = labels.lay(ui.ctx(), &shown, color, room);
            let size = Labels::size(ui.ctx(), &laid);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            labels.paint(ui.painter(), rect.min, &laid);
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &shown));
            if let Some(new) = line.new {
                response.context_menu(|ui| {
                    if ui.button(format!("Comment on Line {new}…")).clicked() {
                        asks.push(CrAsk::Compose(Some((file.path.clone(), new))));
                        ui.close();
                    }
                });
            }
        }
    }
}

impl SoriteApp {
    /// The section under the Version Control tool window's changes.
    pub(super) fn change_requests_section(&mut self, ui: &mut egui::Ui) {
        let view = self.change_requests.view(&mut self.ide);
        let mut asks = Vec::new();
        let mut open = self.change_requests.open;
        section(ui, &mut self.labels, &view, &mut open, &mut asks);
        self.change_requests.open = open;
        for ask in asks {
            self.change_request_ask(ask, ui.ctx());
        }
    }

    fn change_request_ask(&mut self, ask: CrAsk, ctx: &egui::Context) {
        let model = &mut self.change_requests;
        match ask {
            CrAsk::Find => {
                if let Err(e) = model.find(&mut self.ide) {
                    self.notify(Notice::Warning(e));
                }
            }
            CrAsk::Choose(i) => model.choose(&mut self.ide, i),
            CrAsk::Filter(f) => model.set_filter(&mut self.ide, f),
            CrAsk::Refresh => model.refresh(&mut self.ide),
            CrAsk::More(slot) => model.more(&mut self.ide, slot),
            CrAsk::Select(n) => {
                if model.selected == Some(n) {
                    // Read it again.
                    model.selected = None;
                }
                model.select(&mut self.ide, n);
            }
            CrAsk::SignIn => self.sign_in_to_host(),
            CrAsk::SignOut => self.sign_out_of_host(),
            CrAsk::Compose(line) => self.compose_comment(line),
            CrAsk::Review(verdict) => {
                if self.change_requests.read(&self.ide).request.is_some() {
                    self.dialog = Some(Dialog::HostReview { verdict });
                }
            }
            CrAsk::Resolve(thread, resolve) => self.resolve_thread(&thread, resolve),
            CrAsk::Compare(file) => self.compare_change_request_file(&file),
            CrAsk::CopyLink(url) => {
                ctx.copy_text(url);
                self.notify(Notice::Info("Copied the link".into()));
            }
        }
    }

    fn sign_in_to_host(&mut self) {
        match self.change_requests.repository(&self.ide) {
            Some(repo) => {
                self.change_requests.token.clear();
                self.dialog = Some(Dialog::HostSignIn {
                    web: repo.hosted.instance.web.clone(),
                    label: repo.provider_label.clone(),
                });
            }
            None => self.notify(Notice::Info("Find hosted repositories first".into())),
        }
    }

    fn sign_out_of_host(&mut self) {
        let Some(repo) = self.change_requests.repository(&self.ide) else {
            self.notify(Notice::Info("Find hosted repositories first".into()));
            return;
        };
        match self.ide.set_hosting_token(&repo.hosted.instance.web, None) {
            Ok(()) => {
                self.change_requests.reread(&mut self.ide);
                self.notify(Notice::Info(format!(
                    "Signed out of {}",
                    repo.hosted.instance.host()
                )));
            }
            Err(e) => self.notify(Notice::Warning(e)),
        }
    }

    fn compose_comment(&mut self, line: Option<(String, u32)>) {
        let view = self.change_requests.view(&mut self.ide);
        if view.request.is_none() {
            self.notify(Notice::Info(format!("Open a {} first", view.noun)));
            return;
        }
        self.dialog = Some(Dialog::HostComment { line });
    }

    /// Describe resolving or reopening `thread`; the send dialog shows it.
    fn resolve_thread(&mut self, thread: &str, resolve: bool) {
        let view = self.change_requests.read(&self.ide);
        let (Some(request), Some(repo)) = (&view.request, view.repositories.get(view.chosen))
        else {
            return;
        };
        let Some(action) = self.change_requests.resolve(request, thread, resolve) else {
            self.notify(Notice::Info(format!(
                "The {} does not say which commit is its head",
                view.noun
            )));
            return;
        };
        match self.ide.hosting_prepare_action(&repo.hosted, action) {
            Ok(preview) => self.dialog = Some(Dialog::HostSend(Box::new(preview))),
            Err(e) => self.notify(Notice::Warning(e)),
        }
    }

    fn compare_change_request_file(&mut self, file: &ChangedFile) {
        let view = self.change_requests.view(&mut self.ide);
        let (Some(request), Some(repo)) = (&view.request, view.repositories.get(view.chosen))
        else {
            return;
        };
        let (Some(base), Some(head)) = (&request.base, &request.head) else {
            self.notify(Notice::Info(format!(
                "The {} does not say which commits it compares",
                view.noun
            )));
            return;
        };
        if let Err(e) = self
            .ide
            .hosting_compare_locally(&repo.repository, base, head, file)
        {
            self.notify(Notice::Warning(e));
        }
    }

    /// The frontend's hosting commands (Phase 3 037).
    pub(super) fn run_hosting_command(&mut self, id: &str) -> bool {
        use ide_core::commands::ids;
        match id {
            ids::HOSTING_SHOW => {
                self.show_view("vcs");
                self.change_requests.open = true;
            }
            ids::HOSTING_DETECT => {
                self.show_view("vcs");
                if let Err(e) = self.change_requests.find(&mut self.ide) {
                    self.notify(Notice::Warning(e));
                }
            }
            ids::HOSTING_SIGN_IN => self.sign_in_to_host(),
            ids::HOSTING_SIGN_OUT => self.sign_out_of_host(),
            ids::HOSTING_COMMENT => self.compose_comment(None),
            _ => return false,
        }
        true
    }

    /// Sign in: a token, typed and never shown, saved in the credential
    /// store for this instance only.
    pub(super) fn host_sign_in_dialog(
        &mut self,
        ctx: &egui::Context,
        web: String,
        label: String,
        escape: bool,
    ) -> Option<Dialog> {
        let (mut ok, mut entered, mut cancel) = (false, false, escape);
        let token = &mut self.change_requests.token;
        let shown = components::dialog(
            ctx,
            egui::Id::unique("host-sign-in"),
            &format!("Sign In to {label}"),
            |ui| {
                ui.weak(format!(
                    "A personal access token for {web}. It is kept in the system's credential store and sent only to this instance."
                ));
                let r = named(
                    ui.add(
                        egui::TextEdit::singleline(token)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    ),
                    "Access token",
                );
                if !r.has_focus() && token.is_empty() {
                    r.request_focus();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    entered = true;
                }
            },
            |ui| {
                if ui.button("Sign In").clicked() {
                    ok = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            },
        );
        cancel |= shown.escape;
        ok |= entered;
        if ok && !self.change_requests.token.trim().is_empty() {
            let token = std::mem::take(&mut self.change_requests.token);
            match self.ide.set_hosting_token(&web, Some(token)) {
                Ok(()) => self.change_requests.reread(&mut self.ide),
                Err(e) => self.notify(Notice::Warning(e)),
            }
            return None;
        }
        if cancel {
            self.change_requests.token.clear();
            return None;
        }
        Some(Dialog::HostSignIn { web, label })
    }

    /// Write a comment; Review shows exactly what would be sent.
    pub(super) fn host_comment_dialog(
        &mut self,
        ctx: &egui::Context,
        line: Option<(String, u32)>,
        escape: bool,
    ) -> Option<Dialog> {
        let view = self.change_requests.view(&mut self.ide);
        // While the request is read again (after signing in, or when the
        // service changes), the dialog and its draft stay; only a request
        // that is no longer selected, or could not be read, closes it.
        let number = view.request.as_ref().map(|r| r.number).or(view.selected)?;
        if view.request.is_none() && view.request_failed.is_some() {
            return None;
        }
        let request = view.request.clone();
        let title = match &line {
            Some((path, n)) => format!("Comment on Line {n} of {path}"),
            None => format!("Comment on {} {number}", view.noun),
        };
        let (mut review, mut cancel) = (false, escape);
        let draft = &mut self.change_requests.draft;
        let ready = !draft.trim().is_empty() && request.is_some();
        let shown = components::dialog(
            ctx,
            egui::Id::unique("host-comment"),
            &title,
            |ui| {
                let r = named(
                    ui.add(
                        egui::TextEdit::multiline(draft)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY),
                    ),
                    "Comment",
                );
                if draft.is_empty() && !r.has_focus() {
                    r.request_focus();
                }
            },
            |ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Review…"))
                    .on_disabled_hover_text(if request.is_some() {
                        "Write the comment first"
                    } else {
                        "Reading the request again"
                    })
                    .clicked()
                {
                    review = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            },
        );
        if review && let Some(request) = request {
            let repo = view.repositories.get(view.chosen)?;
            let action = self
                .change_requests
                .comment(&request, line.as_ref().map(|(p, n)| (p.as_str(), *n)));
            return match self.ide.hosting_prepare_action(&repo.hosted, action) {
                Ok(preview) => Some(Dialog::HostSend(Box::new(preview))),
                Err(e) => {
                    self.notify(Notice::Warning(e));
                    Some(Dialog::HostComment { line })
                }
            };
        }
        if cancel || shown.escape {
            return None;
        }
        Some(Dialog::HostComment { line })
    }

    /// Write a review with `verdict`; Review shows exactly what would be
    /// sent. An approval may be sent without words.
    pub(super) fn host_review_dialog(
        &mut self,
        ctx: &egui::Context,
        verdict: ReviewVerdict,
        escape: bool,
    ) -> Option<Dialog> {
        let view = self.change_requests.view(&mut self.ide);
        let request = view.request.clone()?;
        let short: String = request
            .head
            .as_deref()
            .unwrap_or("")
            .chars()
            .take(7)
            .collect();
        let title = format!("{} {} {}", verdict.label(), view.noun, request.number);
        let (mut review, mut cancel) = (false, escape);
        let draft = &mut self.change_requests.draft;
        let ready = verdict == ReviewVerdict::Approve || !draft.trim().is_empty();
        let shown = components::dialog(
            ctx,
            egui::Id::unique("host-review"),
            &title,
            |ui| {
                ui.weak(format!(
                    "For the head {short}: if the {} moves before you send, nothing is sent.",
                    view.noun
                ));
                let r = named(
                    ui.add(
                        egui::TextEdit::multiline(draft)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY),
                    ),
                    "Review comment",
                );
                if draft.is_empty() && !r.has_focus() {
                    r.request_focus();
                }
            },
            |ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("Review…"))
                    .on_disabled_hover_text("Write the review comment first")
                    .clicked()
                {
                    review = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            },
        );
        if review {
            let repo = view.repositories.get(view.chosen)?;
            let Some(action) = self.change_requests.review(&request, verdict) else {
                self.notify(Notice::Info(format!(
                    "The {} does not say which commit is its head",
                    view.noun
                )));
                return None;
            };
            return match self.ide.hosting_prepare_action(&repo.hosted, action) {
                Ok(preview) => Some(Dialog::HostSend(Box::new(preview))),
                Err(e) => {
                    self.notify(Notice::Warning(e));
                    Some(Dialog::HostReview { verdict })
                }
            };
        }
        if cancel || shown.escape {
            return None;
        }
        Some(Dialog::HostReview { verdict })
    }

    /// The change exactly as it would be sent; Send sends it once.
    pub(super) fn host_send_dialog(
        &mut self,
        ctx: &egui::Context,
        preview: Box<HostingActionPreview>,
        escape: bool,
    ) -> Option<Dialog> {
        let (mut send, mut cancel) = (false, escape);
        let fresh = !ctx.memory(|m| {
            m.data
                .get_temp::<u64>(egui::Id::unique("host-send"))
                .is_some_and(|k| k == preview.id)
        });
        let (title, button) = match &preview.action {
            Action::Comment { .. } | Action::LineComment { .. } => ("Send Comment", "Send Comment"),
            Action::Review { .. } => ("Send Review", "Send Review"),
            Action::ResolveThread { resolve: true, .. } => ("Resolve Thread", "Resolve Thread"),
            Action::ResolveThread { resolve: false, .. } => ("Reopen Thread", "Reopen Thread"),
        };
        let bound = preview.action.bound_head().is_some();
        let shown = components::dialog(
            ctx,
            egui::Id::unique("host-send-dialog"),
            title,
            |ui| {
                ui.set_width(style::sizes(ui.ctx()).dialog_wide);
                let labels = &mut self.labels;
                let c = style::colors(ui.ctx());
                text(ui, labels, &preview.description, c.text);
                text(
                    ui,
                    labels,
                    &format!("{} {}", preview.method, preview.url),
                    c.muted,
                );
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(style::sizes(ui.ctx()).list_short)
                    .show(ui, |ui| text(ui, labels, &preview.body, c.text));
                ui.weak("This is sent once, as you, to the address above. Nothing else on the service changes.");
                if bound {
                    ui.weak("The head is read again first; if it moved, or you signed in as someone else, nothing is sent.");
                }
            },
            |ui| {
                if ui.button(button).clicked() {
                    send = true;
                }
                let r = ui.button("Cancel");
                if fresh {
                    r.request_focus();
                }
                if r.clicked() {
                    cancel = true;
                }
            },
        );
        ctx.memory_mut(|m| {
            m.data
                .insert_temp(egui::Id::unique("host-send"), preview.id)
        });
        if send {
            match self.ide.hosting_run_action(&preview) {
                Ok(_) => self.change_requests.draft.clear(),
                Err(e) => self.notify(Notice::Warning(e)),
            }
            return None;
        }
        if cancel || shown.escape {
            return None;
        }
        Some(Dialog::HostSend(preview))
    }
}
