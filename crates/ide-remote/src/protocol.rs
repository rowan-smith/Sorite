//! What crosses the connection. It knows nothing of how the other side was
//! started, so WSL, SSH and a container can use it unchanged.
//!
//! JSON, one message per `Content-Length` frame ([`ide_process::framing`]),
//! over the input and output of a started program. The enums are closed:
//! what is not listed here cannot be asked for, and unknown fields end the
//! connection. Settings, trust, credentials and AI keys have no message.
//!
//! The person's side asks, the workspace host answers every question once,
//! in any order, and tells of its own accord what changed.

use std::io::{self, BufRead, Write};

/// A path below the folder, as it crosses.
pub use ide_contracts::wire::RelPath;
use ide_process::framing::{FrameError, FrameLimits, encode_frame, read_frame, write_frame};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The version both sides must speak. The two are built from one source and
/// any other version is refused: there is nothing older to support yet.
pub const VERSION: u32 = 1;

/// Longest message. Text is escaped at most twofold for source code.
pub const MAX_MESSAGE: usize = 12 * 1024 * 1024;
/// Largest document that can be opened there, in bytes.
pub const MAX_TEXT: usize = 4 * 1024 * 1024;
/// Most changes in one [`Call::Edit`].
pub const MAX_CHANGES: usize = 1024;
/// Most files and folders told of one folder.
pub const MAX_ENTRIES: usize = 5_000;
/// Most problems told of one document.
pub const MAX_PROBLEMS: usize = 1_000;
/// Most tasks told of one folder.
pub const MAX_TASKS: usize = 500;
/// Longest name, message or reason, in bytes.
pub const MAX_LINE: usize = 4 * 1024;
/// Longest piece of a task's output in one message, in bytes.
pub const MAX_OUTPUT: usize = 32 * 1024;
/// Documents open there at once.
pub const MAX_DOCUMENTS: usize = 64;
/// Questions without an answer at once.
pub const MAX_ASKED: usize = 64;

/// From the person's side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub enum ToHost {
    /// First.
    Hello {
        version: u32,
    },
    Ask {
        id: u64,
        call: Call,
    },
    /// The answer to `id` is no longer wanted. It still gets one:
    /// [`Refusal::Cancelled`], unless it was ready.
    Cancel {
        id: u64,
    },
}

/// Replace `from..to` (UTF-16 units) with `insert`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Call {
    /// Open a folder; once for each connection. `trusted` is what the person
    /// decided for this place: without it no program of the folder runs.
    Open {
        folder: String,
        trusted: bool,
    },
    /// What is in a folder.
    List {
        path: RelPath,
    },
    /// Open a document.
    Read {
        path: RelPath,
    },
    /// The text of an open document, as it is there.
    Text {
        doc: u64,
    },
    /// Change the text that is there at `base`, one change after the other.
    /// Nothing is written.
    Edit {
        doc: u64,
        base: u64,
        changes: Vec<Change>,
    },
    /// Write the text of `revision` to the file. If the file is not the one
    /// that was read, [`Refusal::Changed`] says which it is; `over` names
    /// that one to replace it.
    Save {
        doc: u64,
        revision: u64,
        over: Option<u64>,
    },
    /// Forget the text that is there and read the file again.
    Reload {
        doc: u64,
    },
    Close {
        doc: u64,
    },
    /// The tasks the tools of the folder offer.
    Tasks,
    /// Run one of them. One runs at a time.
    Run {
        task: String,
    },
    /// End the running task.
    Stop,
}

/// From the workspace host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub enum FromHost {
    /// First, before anything is asked.
    Hello {
        version: u32,
        /// The host's build and its system, for the person.
        build: String,
        system: String,
    },
    Answer {
        id: u64,
        answer: Answer,
    },
    Refused {
        id: u64,
        why: Refusal,
    },
    /// The text there changed, but not because it was asked to.
    Moved {
        doc: u64,
        revision: u64,
    },
    /// What the language server says of `revision`; replaces what it said.
    Problems {
        doc: u64,
        revision: u64,
        items: Vec<Problem>,
        more: usize,
    },
    /// The state of the language server of a document.
    Server {
        doc: u64,
        text: String,
    },
    Output {
        text: String,
    },
    /// The task ended.
    Ended {
        success: bool,
        how: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    /// The folder's real path there, for the person.
    Opened {
        folder: String,
    },
    Listed {
        entries: Vec<Entry>,
        more: usize,
    },
    Document {
        doc: u64,
        revision: u64,
        text: String,
    },
    Edited {
        revision: u64,
    },
    /// Written. Another revision than the one asked for means that rules of
    /// the folder changed the text on the way.
    Saved {
        revision: u64,
    },
    Tasks {
        tasks: Vec<Task>,
        /// Still looking; ask again.
        looking: bool,
    },
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Error,
    Warning,
    Information,
    Hint,
}

/// A problem in UTF-16 units of the revision it was told for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub from: usize,
    pub to: usize,
    pub level: Level,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
    pub faded: bool,
}

/// Why something was not done. Nothing was done here instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case", deny_unknown_fields)]
pub enum Refusal {
    NotFound,
    /// The person did not trust this folder in this place.
    NotTrusted,
    /// The file is not the one that was read. `over` names it.
    Changed {
        over: Option<u64>,
    },
    /// The text there is at `revision`, not at the one named.
    Stale {
        revision: u64,
    },
    TooLarge,
    Busy,
    Cancelled,
    Failed {
        text: String,
    },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::NotFound => "it is not there",
            Refusal::NotTrusted => "the folder is not trusted there",
            Refusal::Changed { .. } => "the file changed there",
            Refusal::Stale { .. } => "the text there changed",
            Refusal::TooLarge => "it is too large",
            Refusal::Busy => "too much is waiting",
            Refusal::Cancelled => "cancelled",
            Refusal::Failed { text } => text,
        })
    }
}

/// `text`, cut to `limit` bytes at a character.
pub fn cut(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn short(text: &str) -> Result<(), &'static str> {
    (text.len() <= MAX_LINE)
        .then_some(())
        .ok_or("a line is too long")
}

fn shown(text: &str) -> Result<(), &'static str> {
    short(text)?;
    // A name or a reason is drawn as it is: no line breaks or escape codes.
    match text.chars().any(|c| c.is_control() && c != '\t') {
        true => Err("a control character in a line"),
        false => Ok(()),
    }
}

/// Bounds the shape of a message cannot express.
pub trait Checked {
    fn check(&self) -> Result<(), &'static str>;
}

impl Checked for ToHost {
    fn check(&self) -> Result<(), &'static str> {
        let ToHost::Ask { call, .. } = self else {
            return Ok(());
        };
        match call {
            Call::Open { folder, .. } => short(folder),
            Call::Run { task } => short(task),
            Call::Edit { changes, .. } => {
                if changes.len() > MAX_CHANGES {
                    return Err("too many changes");
                }
                if changes.iter().any(|c| c.from > c.to) {
                    return Err("a change ends before it starts");
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

impl Checked for FromHost {
    fn check(&self) -> Result<(), &'static str> {
        match self {
            FromHost::Hello { build, system, .. } => shown(build).and(shown(system)),
            FromHost::Server { text, .. } | FromHost::Ended { how: text, .. } => shown(text),
            FromHost::Output { text } => (text.len() <= MAX_OUTPUT)
                .then_some(())
                .ok_or("too much output in one message"),
            FromHost::Moved { .. } => Ok(()),
            FromHost::Refused { why, .. } => match why {
                Refusal::Failed { text } => shown(text),
                _ => Ok(()),
            },
            FromHost::Problems { items, .. } => {
                if items.len() > MAX_PROBLEMS {
                    return Err("too many problems");
                }
                for item in items {
                    if item.from > item.to {
                        return Err("a problem ends before it starts");
                    }
                    // A message may have lines of its own.
                    short(&item.message)?;
                    for text in [&item.source, &item.code].into_iter().flatten() {
                        shown(text)?;
                    }
                }
                Ok(())
            }
            FromHost::Answer { answer, .. } => match answer {
                Answer::Opened { folder } => shown(folder),
                Answer::Document { text, .. } => (text.len() <= MAX_TEXT)
                    .then_some(())
                    .ok_or("a text is too long"),
                Answer::Listed { entries, .. } => {
                    if entries.len() > MAX_ENTRIES {
                        return Err("too many entries");
                    }
                    for entry in entries {
                        shown(&entry.name)?;
                        // One name, not a way to somewhere else.
                        let part = RelPath::parse(&entry.name).map_err(|_| "not a file name")?;
                        if part.parts().count() != 1 {
                            return Err("not a file name");
                        }
                    }
                    Ok(())
                }
                Answer::Tasks { tasks, .. } => {
                    if tasks.len() > MAX_TASKS {
                        return Err("too many tasks");
                    }
                    tasks
                        .iter()
                        .try_for_each(|t| shown(&t.id).and(shown(&t.label)))
                }
                Answer::Edited { .. } | Answer::Saved { .. } | Answer::Done => Ok(()),
            },
        }
    }
}

/// Write one message and hand it over.
pub fn send(out: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(io::Error::other)?;
    if body.len() > MAX_MESSAGE {
        return Err(io::Error::other("a message is too long"));
    }
    write_frame(out, &encode_frame(&body))
}

/// The next message, `None` at a clean end. An error means that nothing
/// more can be understood.
pub fn receive<T: DeserializeOwned + Checked>(
    input: &mut impl BufRead,
) -> Result<Option<T>, String> {
    let limits = FrameLimits {
        max_body_bytes: MAX_MESSAGE,
        ..FrameLimits::default()
    };
    let body = match read_frame(input, &limits) {
        Ok(Some(body)) => body,
        Ok(None) => return Ok(None),
        Err(FrameError::Io(e)) => return Err(e.to_string()),
        Err(e) => return Err(format!("not a message: {e}")),
    };
    // `serde_json` refuses more than 128 levels.
    let message: T =
        serde_json::from_slice(&body).map_err(|_| "a message that is not known".to_owned())?;
    message.check()?;
    Ok(Some(message))
}
