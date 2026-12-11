//! AI in the desktop app: the chat panel, contextual commands, inline edit
//! proposals and inline (ghost text) suggestions.
//!
//! The orchestration lives in the core (`ide_core::ai_session`), shared
//! with the WebView workbench: requests are prepared and previewed exactly,
//! sent only after the user's approval (or under the user's scoped inline
//! opt-in), and answers are text. Edit answers are parsed strictly and
//! become a normal review (the common transaction flow); nothing is applied
//! or saved without the user. Paths and URLs in answers are never trusted:
//! only workspace files that exist, are inside the folder and are not
//! ignored become links. This module draws that state.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, RichText};
use ide_ai::commands::AiCommand;
use ide_ai::context::ignored_reason;
use ide_ai::registry::Purpose;
use ide_core::Notice;
use ide_core::ai_session::{AiOutput, AttachKind, Chat, InlineRefused, Role, Setup};
use ide_core::keybindings::KeyChord;

use super::{AxiomApp, Dialog, to_shortcut};
use crate::editor::GhostText;
use crate::workflows;

/// Largest code block highlighted in a chat answer.
const HIGHLIGHT_LIMIT: usize = 64 * 1024;
/// Most links offered for one answer.
const MAX_LINKS: usize = 20;

/// The chat panel's own state (the conversation is the core's).
pub(super) struct ChatPanel {
    pub open: bool,
    /// Chat (answers in words) or Edit (answers as a reviewable proposal).
    pub purpose: Purpose,
    pub input: String,
    pub file_input: String,
}

impl Default for ChatPanel {
    fn default() -> Self {
        Self {
            open: false,
            purpose: Purpose::Chat,
            input: String::new(),
            file_input: String::new(),
        }
    }
}

pub(super) enum ChatAction {
    Send,
    Cancel,
    Retry,
    Clear,
    Close,
    Attach(AttachKind),
    AttachFile,
    Remove(usize),
    Open { path: PathBuf, line: Option<usize> },
    EnableAi,
}

// ---- panel widget ---------------------------------------------------------------

pub(super) fn chat_panel(
    ui: &mut egui::Ui,
    panel: &mut ChatPanel,
    chat: &Chat,
    setup: &Setup,
    root: Option<&Path>,
) -> Option<ChatAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.strong("AI Chat");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Close").clicked() {
                action = Some(ChatAction::Close);
            }
            if ui
                .small_button("Clear")
                .on_hover_text("Clear the conversation")
                .clicked()
            {
                action = Some(ChatAction::Clear);
            }
        });
    });
    match setup {
        Setup::Ready => {}
        Setup::NotConfigured(message) => {
            ui.label(RichText::new("AI is not set up").strong());
            ui.label(message);
            ui.label(
                RichText::new("The rest of the editor works without it.")
                    .small()
                    .weak(),
            );
            return action;
        }
        Setup::Disabled => {
            ui.label(RichText::new("AI is turned off").strong());
            if ui.button("Turn AI On").clicked() {
                action = Some(ChatAction::EnableAi);
            }
            return action;
        }
    }
    ui.horizontal(|ui| {
        ui.label("Mode:");
        ui.radio_value(&mut panel.purpose, Purpose::Chat, "Ask");
        ui.radio_value(&mut panel.purpose, Purpose::Edit, "Propose edits");
    });
    if !chat.sent_to.is_empty() {
        ui.label(RichText::new(&chat.sent_to).small().weak());
    }
    if let Some(note) = &chat.debugger_note {
        ui.colored_label(ui.visuals().warn_fg_color, note);
    }
    if !chat.status.is_empty() {
        workflows::named(ui.label(RichText::new(&chat.status).small()), "AI status");
    }
    if let Some(usage) = &chat.usage {
        ui.label(
            RichText::new(usage.summary(chat.pricing.as_ref()))
                .small()
                .weak(),
        );
    }
    ui.separator();
    let input_height = 150.0;
    egui::ScrollArea::vertical()
        .id_salt("ai-conversation")
        .stick_to_bottom(true)
        .max_height((ui.available_height() - input_height).max(80.0))
        .show(ui, |ui| {
            for turn in &chat.turns {
                let (who, weak) = match turn.role {
                    Role::User => ("You", false),
                    Role::Assistant => ("AI", false),
                    Role::Note => ("Note", true),
                };
                ui.label(RichText::new(who).small().strong());
                if turn.role == Role::Assistant {
                    if let Some(link) = answer_view(ui, &turn.text, root) {
                        action = Some(link);
                    }
                } else {
                    let text = RichText::new(&turn.text);
                    ui.add(
                        egui::Label::new(if weak { text.weak() } else { text })
                            .selectable(true)
                            .wrap(),
                    );
                }
                ui.add_space(6.0);
            }
        });
    ui.separator();
    if !chat.attachments.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (index, attachment) in chat.attachments.iter().enumerate() {
                let response = ui
                    .small_button(format!("× {}", attachment.label))
                    .on_hover_text("Remove this attachment");
                if workflows::named(response, &format!("Remove {}", attachment.label)).clicked() {
                    action = Some(ChatAction::Remove(index));
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Attach:").small());
        for (kind, label) in [
            (AttachKind::Selection, "Selection"),
            (AttachKind::Symbol, "Symbol"),
            (AttachKind::Diagnostics, "Diagnostics"),
            (AttachKind::Search, "Search results"),
        ] {
            if ui.small_button(label).clicked() {
                action = Some(ChatAction::Attach(kind));
            }
        }
    });
    ui.horizontal(|ui| {
        let file = ui.add(
            egui::TextEdit::singleline(&mut panel.file_input)
                .hint_text("path/in/folder")
                .desired_width(180.0),
        );
        workflows::named(file, "File to attach");
        if ui.small_button("Attach File").clicked() {
            action = Some(ChatAction::AttachFile);
        }
    });
    let input = ui.add(
        egui::TextEdit::multiline(&mut panel.input)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text("Ask about the attached code…"),
    );
    workflows::named(input, "Message to AI");
    ui.horizontal(|ui| {
        if chat.job.is_some() {
            if ui.button("Cancel").clicked() {
                action = Some(ChatAction::Cancel);
            }
        } else if ui.button("Preview and Send…").clicked() {
            action = Some(ChatAction::Send);
        }
        if chat.job.is_none() && chat.can_retry && ui.button("Retry").clicked() {
            action = Some(ChatAction::Retry);
        }
    });
    action
}

/// An answer: prose as selectable text, fenced code as highlighted blocks
/// with Copy, and links only for validated workspace files.
fn answer_view(ui: &mut egui::Ui, text: &str, root: Option<&Path>) -> Option<ChatAction> {
    let mut action = None;
    let mut code_blocks = 0;
    for block in split_blocks(text) {
        match block {
            Block::Prose(prose) => {
                ui.add(egui::Label::new(prose).selectable(true).wrap());
            }
            Block::Code { tag, code } => {
                code_blocks += 1;
                let index = code_blocks;
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if tag.is_empty() { "code" } else { tag })
                                .small()
                                .weak(),
                        );
                        let copy = ui.small_button("Copy");
                        if workflows::named(copy, &format!("Copy code block {index}")).clicked() {
                            ui.ctx().copy_text(code.to_owned());
                        }
                    });
                    let job = highlighted(ui, tag, code);
                    ui.add(egui::Label::new(job).selectable(true).wrap());
                });
            }
        }
    }
    if let Some(root) = root {
        let links = workspace_links(text, root);
        if !links.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Files:").small().weak());
                for (rel, line) in links {
                    let label = match line {
                        Some(line) => format!("{rel}:{line}"),
                        None => rel.clone(),
                    };
                    if ui.link(&label).clicked() {
                        action = Some(ChatAction::Open {
                            path: root.join(&rel),
                            line,
                        });
                    }
                }
            });
        }
    }
    action
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Block<'a> {
    Prose(&'a str),
    Code { tag: &'a str, code: &'a str },
}

/// Split Markdown-ish text into prose and fenced code blocks. An unclosed
/// fence (still streaming) is shown as code.
pub(super) fn split_blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let prose = rest[..start].trim_matches('\n');
        if !prose.is_empty() {
            blocks.push(Block::Prose(prose));
        }
        let after = &rest[start + 3..];
        let (tag, body) = after.split_once('\n').unwrap_or((after, ""));
        match body.find("```") {
            Some(end) => {
                blocks.push(Block::Code {
                    tag: tag.trim(),
                    code: body[..end].trim_end_matches('\n'),
                });
                rest = &body[end + 3..];
            }
            None => {
                blocks.push(Block::Code {
                    tag: tag.trim(),
                    code: body.trim_end_matches('\n'),
                });
                rest = "";
            }
        }
    }
    let prose = rest.trim_matches('\n');
    if !prose.is_empty() {
        blocks.push(Block::Prose(prose));
    }
    blocks
}

fn highlighted(ui: &egui::Ui, tag: &str, code: &str) -> egui::text::LayoutJob {
    use ide_core::languages::syntax::{grammar_for_fence, highlight_snippet};
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let plain = ui.visuals().text_color();
    let format = |color| egui::TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    let spans = grammar_for_fence(tag)
        .map(|g| highlight_snippet(g, code, HIGHLIGHT_LIMIT))
        .unwrap_or_default();
    let dark = ui.visuals().dark_mode;
    let mut cursor = 0;
    for span in spans {
        let (start, end) = (span.bytes.start.max(cursor), span.bytes.end.min(code.len()));
        if start >= end || !code.is_char_boundary(start) || !code.is_char_boundary(end) {
            continue;
        }
        if start > cursor {
            job.append(&code[cursor..start], 0.0, format(plain));
        }
        job.append(
            &code[start..end],
            0.0,
            format(class_color(span.class, dark, plain)),
        );
        cursor = end;
    }
    if cursor < code.len() {
        job.append(&code[cursor..], 0.0, format(plain));
    }
    job
}

fn class_color(
    class: ide_core::languages::HighlightClass,
    dark: bool,
    plain: egui::Color32,
) -> egui::Color32 {
    use ide_core::languages::HighlightClass as C;
    let pick = |d: (u8, u8, u8), l: (u8, u8, u8)| {
        let (r, g, b) = if dark { d } else { l };
        egui::Color32::from_rgb(r, g, b)
    };
    match class {
        C::Keyword => pick((197, 134, 192), (175, 0, 219)),
        C::String => pick((206, 145, 120), (163, 21, 21)),
        C::Comment => pick((106, 153, 85), (0, 128, 0)),
        C::Number => pick((181, 206, 168), (9, 134, 88)),
        C::Function => pick((220, 220, 170), (121, 94, 38)),
        C::Type => pick((78, 201, 176), (38, 127, 153)),
        _ => plain,
    }
}

/// Workspace files named in `text` (as `path` or `path:line`) that exist
/// inside `root` and are not ignored or secret. Anything else, including
/// URLs and absolute paths, stays plain text.
pub(super) fn workspace_links(text: &str, root: &Path) -> Vec<(String, Option<usize>)> {
    let Ok(canonical_root) = std::fs::canonicalize(root) else {
        return Vec::new();
    };
    let mut links: Vec<(String, Option<usize>)> = Vec::new();
    for raw in text.split(|c: char| c.is_whitespace() || "`'\"()[]<>,".contains(c)) {
        let token = raw.trim_end_matches(['.', ':', ';']);
        if token.contains("://") || token.is_empty() || links.len() >= MAX_LINKS {
            continue;
        }
        let (path, line) = match token.rsplit_once(':') {
            Some((p, l)) if l.chars().all(|c| c.is_ascii_digit()) && !l.is_empty() => {
                (p, l.parse::<usize>().ok().filter(|l| *l > 0))
            }
            _ => (token, None),
        };
        let has_extension = Path::new(path).extension().is_some();
        if !has_extension || ide_ai::edit::check_relative(path).is_err() {
            continue;
        }
        if ignored_reason(path).is_some() {
            continue;
        }
        let full = root.join(path);
        let Ok(canonical) = std::fs::canonicalize(&full) else {
            continue;
        };
        if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
            continue;
        }
        let rel = canonical
            .strip_prefix(&canonical_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if ignored_reason(&rel).is_some() {
            continue;
        }
        if !links.iter().any(|(p, l)| *p == rel && *l == line) {
            links.push((rel, line));
        }
    }
    links
}

// ---- app integration --------------------------------------------------------------

impl AxiomApp {
    pub(super) fn ensure_ai_service(&mut self) -> Result<(), String> {
        self.ide.with_ai(|ai, ide| ai.ensure_service(ide))
    }

    pub(super) fn ai_setup(&mut self) -> Setup {
        self.ide.with_ai(|ai, ide| ai.setup(ide))
    }

    /// The global AI switch: off cancels running requests and drops
    /// suggestions at once.
    pub(super) fn set_ai_enabled(&mut self, enabled: bool) {
        self.ide.with_ai(|ai, ide| ai.set_enabled(ide, enabled));
        if !enabled && matches!(self.dialog, Some(Dialog::AiPreview { .. })) {
            self.dialog = None;
        }
    }

    pub(super) fn toggle_chat(&mut self) {
        self.chat.open = !self.chat.open;
        if self.chat.open {
            self.ide.with_ai(|ai, ide| ai.load_history(ide));
        }
    }

    /// Show the preview the core prepared, or say why there is none.
    fn show_preview(&mut self, prepared: Result<u64, String>) {
        match prepared {
            Ok(id) => self.dialog = Some(Dialog::AiPreview { id }),
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    /// Run a contextual command: build its context and open the preview.
    pub(super) fn ai_command(&mut self, command: AiCommand) {
        let prepared = self
            .ide
            .with_ai(|ai, ide| ai.command(ide, self.active, command));
        self.show_preview(prepared);
    }

    /// Inline edit of the selection, from an instruction.
    pub(super) fn ai_edit_selection(&mut self, instruction: String) {
        let prepared = self
            .ide
            .with_ai(|ai, ide| ai.edit_selection(ide, self.active, instruction));
        self.show_preview(prepared);
    }

    /// The user approved the preview.
    pub(super) fn send_prepared(&mut self, id: u64) {
        match self.ide.with_ai(|ai, ide| ai.send(ide, id)) {
            Ok(()) => self.chat.open = true,
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    pub(super) fn ai_panel(&mut self, ui: &mut egui::Ui) {
        let setup = self.ai_setup();
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        self.ide.with_ai(|ai, ide| ai.refresh_debugger_note(ide));
        let Some(action) = chat_panel(
            ui,
            &mut self.chat,
            &self.ide.ai().chat,
            &setup,
            root.as_deref(),
        ) else {
            return;
        };
        self.chat_action(action);
    }

    fn chat_action(&mut self, action: ChatAction) {
        match action {
            ChatAction::Send => {
                let text = self.chat.input.clone();
                let prepared = self
                    .ide
                    .with_ai(|ai, ide| ai.ask(ide, self.active, self.chat.purpose, &text));
                self.show_preview(prepared);
            }
            ChatAction::Cancel => self.ide.ai_mut().cancel(),
            ChatAction::Retry => {
                if let Some(prepared) = self.ide.with_ai(|ai, ide| ai.retry(ide)).transpose() {
                    self.show_preview(prepared);
                }
            }
            ChatAction::Clear => {
                if let Err(message) = self.ide.with_ai(|ai, ide| ai.clear(ide)) {
                    self.notify(Notice::Warning(message));
                }
            }
            ChatAction::Close => {
                self.ide.ai_mut().cancel();
                self.chat.open = false;
            }
            ChatAction::Attach(kind) => {
                if let Err(message) = self
                    .ide
                    .with_ai(|ai, ide| ai.attach(ide, self.active, kind))
                {
                    self.notify(Notice::Info(message));
                }
            }
            ChatAction::AttachFile => {
                let input = self.chat.file_input.clone();
                match self.ide.with_ai(|ai, ide| ai.attach_file(ide, &input)) {
                    Ok(()) => {
                        if !input.trim().is_empty() {
                            self.chat.file_input.clear();
                        }
                    }
                    Err(message) => self.notify(Notice::Info(message)),
                }
            }
            ChatAction::Remove(index) => self.ide.ai_mut().remove_attachment(index),
            ChatAction::Open { path, line } => match self.ide.open_file(&path) {
                Ok(doc) => {
                    self.show_document(doc);
                    if let Some(line) = line {
                        self.ide.go_to_line(doc, line, None);
                    }
                    self.views.entry(doc).or_default().scroll_to_caret = true;
                }
                Err(err) => self.notify(Notice::Warning(err.to_string())),
            },
            ChatAction::EnableAi => self.set_ai_enabled(true),
        }
    }

    /// Deliver AI events to the chat panel, the inline suggestion and the
    /// agent.
    pub(super) fn process_ai_events(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for output in self.ide.take_ai_outputs() {
            match output {
                AiOutput::Notice(notice) => self.notify(notice),
                AiOutput::Review(proposal) => self.review(proposal),
            }
        }
        if let Some(deadline) = self.ide.ai().next_deadline(now) {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    // ---- inline suggestions ----------------------------------------------------

    pub(super) fn drop_ghost(&mut self) {
        self.ide.ai_mut().drop_ghost();
    }

    /// The ghost text to draw in the active editor, if it is current.
    pub(super) fn ghost_view(&mut self) -> Option<GhostText> {
        let (offset, text) = self
            .ide
            .with_ai(|ai, ide| ai.current_ghost(ide, self.active))?;
        let settings = ide_core::ai_session::AiSession::inline_settings(&self.ide);
        let accept = KeyChord::parse(&settings.accept_key)
            .ok()
            .and_then(|c| to_shortcut(&c))
            .unwrap_or(egui::KeyboardShortcut::new(
                egui::Modifiers::NONE,
                egui::Key::Tab,
            ));
        let dismiss = KeyChord::parse(&settings.dismiss_key)
            .ok()
            .and_then(|c| to_shortcut(&c))
            .unwrap_or(egui::KeyboardShortcut::new(
                egui::Modifiers::NONE,
                egui::Key::Escape,
            ));
        Some(GhostText {
            offset,
            text,
            accept,
            dismiss,
        })
    }

    /// After the editor ran: accept, dismiss, or schedule an automatic
    /// request after a typing pause. No polling: one repaint is scheduled
    /// for the end of the pause.
    pub(super) fn inline_after_editor(
        &mut self,
        output: &crate::editor::EditorOutput,
        ctx: &egui::Context,
    ) {
        if output.ghost_accept {
            self.accept_ghost();
            return;
        }
        if output.ghost_dismiss {
            self.drop_ghost();
            return;
        }
        let now = Instant::now();
        if let Some(at) = self
            .ide
            .with_ai(|ai, ide| ai.after_typing(ide, self.active, output.typed, now))
        {
            ctx.request_repaint_after(at.saturating_duration_since(now));
        }
    }

    /// Ask for a suggestion at the caret. `manual` is the user's explicit
    /// trigger; it still needs the folder's inline opt-in.
    pub(super) fn request_inline(&mut self, manual: bool) {
        match self
            .ide
            .with_ai(|ai, ide| ai.request_inline(ide, self.active, manual))
        {
            Ok(()) => {}
            Err(InlineRefused::NeedsOptIn) => self.offer_inline_opt_in(),
            Err(InlineRefused::Unavailable(message)) if manual => {
                if message.starts_with("No inline suggestion") {
                    self.notify(Notice::Info(message));
                }
            }
            Err(InlineRefused::Unavailable(message)) => {
                log::debug!("inline suggestion not requested: {message}");
            }
        }
    }

    /// Insert the suggestion as one undoable change through the common
    /// transaction flow, checked against the revision it was made for.
    /// Nothing is saved.
    fn accept_ghost(&mut self) {
        match self
            .ide
            .with_ai(|ai, ide| ai.accept_ghost(ide, self.active))
        {
            Ok(Some((doc, _))) => self.views.entry(doc).or_default().scroll_to_caret = true,
            Ok(None) => {}
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    pub(super) fn offer_inline_opt_in(&mut self) {
        match self.ide.with_ai(|ai, ide| ai.inline_offer(ide)) {
            Ok(offer) => {
                self.dialog = Some(Dialog::AllowInline {
                    destination: offer.destination,
                    remote: offer.remote,
                });
            }
            Err(message) => self.notify(Notice::Info(message)),
        }
    }

    /// Record the folder's inline opt-in (until the app closes, at most
    /// [`ide_core::ai_session::INLINE_GRANT`]).
    pub(super) fn allow_inline(&mut self) {
        match self.ide.with_ai(|ai, ide| ai.allow_inline(ide)) {
            Ok(message) => {
                if let Some(doc) = self.active {
                    // Back to typing where the user was.
                    self.views.entry(doc).or_default().request_focus = true;
                }
                self.notify(Notice::Info(message));
            }
            Err(message) => self.notify(Notice::Warning(message)),
        }
    }

    /// Stop inline suggestions: drop the opt-in and any suggestion.
    pub(super) fn stop_inline(&mut self) {
        self.ide.ai_mut().stop_inline();
        self.notify(Notice::Info(
            "Inline suggestions are off for this session".into(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_split_prose_and_code() {
        let text = "Intro\n```rust\nfn a() {}\n```\nAfter\n```py\nopen";
        assert_eq!(
            split_blocks(text),
            vec![
                Block::Prose("Intro"),
                Block::Code {
                    tag: "rust",
                    code: "fn a() {}"
                },
                Block::Prose("After"),
                Block::Code {
                    tag: "py",
                    code: "open"
                },
            ]
        );
    }

    #[test]
    fn only_existing_workspace_files_become_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("src/main.rs"), "").unwrap();
        std::fs::write(root.join(".env"), "").unwrap();
        std::fs::write(root.join("target/out.rs"), "").unwrap();
        std::fs::write(dir.path().join("secret.rs"), "").unwrap();
        let text = "See `src/main.rs:3` and src/main.rs, not ../secret.rs, /etc/passwd, \
                    .env, target/out.rs, src/missing.rs or https://evil.example/src/main.rs.";
        assert_eq!(
            workspace_links(text, &root),
            vec![
                ("src/main.rs".to_owned(), Some(3)),
                ("src/main.rs".to_owned(), None)
            ]
        );
    }
}
