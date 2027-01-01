//! Clipboard History (`sorite.clipboard-history`, P4E-043): what the person
//! copied or cut in an editor of Sorite, to paste it again.
//!
//! It is in memory only, and only while the extension is on. Nothing watches
//! the system's clipboard: an editor says what it copied. Texts that look
//! like secrets, and those from files that hold some, are not kept. No text
//! is written down, logged or shared with a model, and a `Debug` of this
//! shows none.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use super::{DocumentId, Ide};
use crate::commands::{CommandContext, CommandDescriptor, CommandSource, MenuLocation};
use crate::extensions::settings::SettingData;

pub const EXTENSION: &str = "sorite.clipboard-history";
pub const PASTE: &str = "sorite.clipboard-history.paste";
pub const CLEAR: &str = "sorite.clipboard-history.clear";
const COMMAND_OWNER: &str = "sorite.clipboard-history";

/// Texts that are kept, and how many of them may be pinned.
pub const MAX_KEPT: usize = 50;
pub const MAX_PINNED: usize = 20;
/// Bytes of one text, and of all.
pub const MAX_TEXT: usize = 256 * 1024;
pub const MAX_ALL: usize = 4 * 1024 * 1024;

pub type ClipId = u64;

/// A text that was copied.
#[derive(Clone, PartialEq, Eq)]
pub struct Clip {
    pub id: ClipId,
    pub text: Arc<str>,
    /// The name of the file it was copied from.
    pub from: String,
    pub pinned: bool,
}

impl fmt::Debug for Clip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.text.len();
        write!(f, "Clip({}, {bytes} bytes)", self.id)
    }
}

/// Why the last copy is not in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    LooksSecret,
    /// The file holds secrets, or the person left it out.
    File,
    TooLong,
}

impl LeftOut {
    pub fn says(self) -> &'static str {
        match self {
            LeftOut::LooksSecret => "The last copy is not listed: it looks like a secret.",
            LeftOut::File => "The last copy is not listed: its file is left out.",
            LeftOut::TooLong => "The last copy is not listed: it is longer than 256 KiB.",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ClipboardHistory {
    on: bool,
    /// Newest first.
    clips: VecDeque<Clip>,
    next: ClipId,
    left_out: Option<LeftOut>,
}

fn commands() -> [CommandDescriptor; 2] {
    let command = |id: &str, title: &str, when: &[CommandContext]| {
        CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Edit", when)
    };
    let mut paste = command(PASTE, "Paste from History…", &[CommandContext::Editor])
        .with_default_shortcut("Ctrl+Alt+V");
    paste.meta.menus.push(MenuLocation::EditorContext);
    [paste, command(CLEAR, "Clear Clipboard History", &[])]
}

impl ClipboardHistory {
    fn keep(&mut self, text: &str, from: String) {
        // The same text again: it moves to the front and stays pinned.
        let known = self.clips.iter().position(|c| &*c.text == text);
        let mut clip = match known.and_then(|at| self.clips.remove(at)) {
            Some(clip) => clip,
            None => {
                self.next += 1;
                Clip {
                    id: self.next,
                    text: text.into(),
                    from: String::new(),
                    pinned: false,
                }
            }
        };
        clip.from = from;
        self.clips.push_front(clip);
        let all = |clips: &VecDeque<Clip>| clips.iter().map(|c| c.text.len()).sum::<usize>();
        while self.clips.len() > MAX_KEPT || all(&self.clips) > MAX_ALL {
            // The oldest that is not pinned; never the new one.
            let Some(at) = self
                .clips
                .iter()
                .rposition(|c| !c.pinned)
                .filter(|at| *at > 0)
            else {
                // Only pinned ones are left beside it.
                self.clips.pop_front();
                self.left_out = Some(LeftOut::TooLong);
                return;
            };
            self.clips.remove(at);
        }
    }
}

impl Ide {
    /// Register the commands while the extension is on, and forget every
    /// text when it goes.
    pub(crate) fn clipboard_history_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.clipboard_history.on {
            return;
        }
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "Clipboard History command: {err}");
            }
        } else {
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
        }
        self.clipboard_history = ClipboardHistory {
            on: want,
            // An id is never used for another text.
            next: self.clipboard_history.next,
            ..ClipboardHistory::default()
        };
    }

    /// The person copied or cut `text` in the editor of a document.
    pub fn copied(&mut self, doc: DocumentId, text: &str) {
        if !self.clipboard_history.on || text.trim().is_empty() {
            return;
        }
        let Some(d) = self.documents.get(&doc) else {
            return;
        };
        let from = d.file_name();
        self.clipboard_history.left_out = self.left_out(doc, text);
        if self.clipboard_history.left_out.is_none() {
            self.clipboard_history.keep(text, from);
        }
    }

    fn left_out(&self, doc: DocumentId, text: &str) -> Option<LeftOut> {
        let d = self.documents.get(&doc)?;
        if text.len() > MAX_TEXT {
            return Some(LeftOut::TooLong);
        }
        let set = self.extension_setting(EXTENSION, "leave_out", None);
        let patterns = match set.map(|set| set.value) {
            Some(SettingData::List(all)) => all,
            _ => Vec::new(),
        };
        let name = d.file_name();
        let relative = self.relative_in_root(&d.path).unwrap_or(name.clone());
        if ide_ai::context::holds_secrets(&name)
            || ide_ai::context::excluded_by(&patterns, &relative).is_some()
        {
            return Some(LeftOut::File);
        }
        let profile = ide_process::redaction::Profile::UserInterface;
        let (_, secrets) = ide_process::redaction::redact(text, profile);
        (secrets > 0).then_some(LeftOut::LooksSecret)
    }

    /// The texts that were copied, newest first.
    pub fn clips(&self) -> impl ExactSizeIterator<Item = &Clip> {
        self.clipboard_history.clips.iter()
    }

    /// Why the last copy is not among [`Ide::clips`].
    pub fn clip_left_out(&self) -> Option<LeftOut> {
        self.clipboard_history.left_out
    }

    /// Whether the list shows the texts only when asked to.
    pub fn clips_are_hidden(&self) -> bool {
        let set = self.extension_setting(EXTENSION, "hide", None);
        matches!(set.map(|set| set.value), Some(SettingData::Bool(true)))
    }

    /// Keep a text until it is removed, or no longer.
    ///
    /// # Errors
    ///
    /// Past [`MAX_PINNED`].
    pub fn pin_clip(&mut self, id: ClipId, pinned: bool) -> Result<(), String> {
        let clips = &mut self.clipboard_history.clips;
        if pinned && clips.iter().filter(|c| c.pinned).count() >= MAX_PINNED {
            return Err(format!("At most {MAX_PINNED} texts are pinned."));
        }
        if let Some(clip) = clips.iter_mut().find(|c| c.id == id) {
            clip.pinned = pinned;
        }
        Ok(())
    }

    /// Forget a text.
    pub fn remove_clip(&mut self, id: ClipId) {
        self.clipboard_history.clips.retain(|c| c.id != id);
    }

    /// Forget every text, also the pinned ones. The system's clipboard
    /// stays as it is.
    pub fn clear_clips(&mut self) {
        self.clipboard_history.clips = VecDeque::new();
        self.clipboard_history.left_out = None;
    }
}
