//! What Sorite and an extension with code of its own say to each other
//! (EM-016B, ADR 0116), and the loop such an extension is written with
//! ([`author`]).
//!
//! Every message is a frame: a `Content-Length` header and that many bytes
//! of JSON. The one exception is the extension itself, which follows
//! [`Load`] as a frame of plain bytes. Nothing here says how an extension
//! is run, and an extension never learns it.
//!
//! Order of a connection:
//!
//! 1. Sorite sends [`Load`] and the bytes of the extension. The program
//!    that runs it answers [`Loaded`], and is a pipe from then on.
//! 2. Sorite sends [`ToExtension::Hello`]; the extension answers with the
//!    version it was built for. Another major version ends it here.
//! 3. Calls, one at a time. During a call the extension may ask for the
//!    things in [`Ask`], one at a time, and may note lines.

pub mod author;

use std::io::{self, BufRead, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A version of an interface: another major version is refused, and so is
/// an extension built for a newer minor one than Sorite has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

impl Version {
    /// Whether something built for `wanted` works with this version.
    pub fn serves(self, wanted: Version) -> bool {
        self.major == wanted.major && wanted.minor <= self.minor
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// The interface an extension is written for.
pub const INTERFACE: Version = Version { major: 1, minor: 0 };
/// Between Sorite and the program that runs extensions. Both are installed
/// together, so another version means a broken installation.
pub const HOST_INTERFACE: Version = Version { major: 1, minor: 1 };

/// Longest message in either direction.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// Largest extension.
pub const MAX_MODULE: usize = 16 * 1024 * 1024;
/// Most items in one answer; the rest is cut, and the answer says so.
pub const MAX_ITEMS: usize = 10_000;
/// Longest line of [`FromExtension::Log`] that is kept.
pub const MAX_LINE: usize = 4 * 1024;
/// Longest header of a frame.
const MAX_HEADER: u64 = 256;

/// The first message to the program that runs an extension. The bytes of
/// the extension follow as a frame of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Load {
    pub version: Version,
    /// Bytes of memory the extension may use.
    pub memory: u64,
}

/// The only message of the program itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "loaded", rename_all = "snake_case", deny_unknown_fields)]
pub enum Loaded {
    /// The extension runs; what follows is its own.
    Yes {
        version: Version,
        /// The system holds the program as well (EM-016C).
        confined: bool,
    },
    /// The program is of another version.
    Version { version: Version },
    /// It cannot run this extension.
    Refused { why: String },
}

/// How the program that runs an extension ends, as its exit code. Text can
/// come from the extension, so nothing is decided by text.
pub mod exit {
    /// The extension ended by itself.
    pub const ENDED: i32 = 20;
    /// It did something that cannot be continued.
    pub const FAULT: i32 = 21;
    /// It wanted more memory than it may have.
    pub const MEMORY: i32 = 22;
    /// Sorite and the program did not understand each other.
    pub const PROTOCOL: i32 = 23;
    /// The system does not hold the program, so it reads no extension.
    pub const NOT_CONFINED: i32 = 24;
}

/// To the extension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ToExtension {
    Hello {
        version: Version,
    },
    Call {
        id: u64,
        /// What is called, as the extension named it.
        name: String,
        input: Value,
        /// The extension is ended when it takes longer.
        deadline_ms: u64,
    },
    /// The answer to [`FromExtension::Ask`].
    Told {
        id: u64,
        result: Result<String, String>,
    },
}

/// From the extension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FromExtension {
    Hello {
        version: Version,
    },
    Answer {
        id: u64,
        result: Result<Answer, String>,
    },
    Ask {
        id: u64,
        ask: Ask,
    },
    /// A line for the record of this extension. Counts as something asked.
    Log {
        line: String,
    },
}

/// Everything an extension can ask Sorite for. What it gets is decided by
/// the permissions the person gave it, each time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    /// Lines of a file, as they are in the editor if it is open there.
    /// Counted from 1, the last included.
    Read {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_line: Option<u32>,
    },
    /// The projects of the workspace.
    Projects,
    /// Names of files.
    Files {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    /// What a file declares.
    Outline { path: String },
    /// Declarations by name.
    Symbols { query: String },
    /// Changes for the person to review; nothing changes by itself. The
    /// answer says that they wait, not what the person decided.
    Propose { plan: Value },
}

/// What a call gives back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Nothing,
    Text {
        text: String,
    },
    Items {
        items: Vec<Item>,
        /// Items were left out.
        #[serde(default)]
        cut: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub text: String,
    /// Where it is, in the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

impl Answer {
    /// With no more than [`MAX_ITEMS`] items.
    #[must_use]
    pub fn bounded(mut self) -> Self {
        if let Answer::Items { items, cut } = &mut self
            && items.len() > MAX_ITEMS
        {
            items.truncate(MAX_ITEMS);
            *cut = true;
        }
        self
    }
}

/// A message as it is sent.
pub fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// Send a message whole.
pub fn send(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a message of more than 1 MiB",
        ));
    }
    to.write_all(&frame(&body))?;
    to.flush()
}

/// The next frame, `None` when the other side is gone. Nothing is reserved
/// for a length that is only claimed.
pub fn receive(from: &mut impl BufRead, most: usize) -> io::Result<Option<Vec<u8>>> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    let mut header = Vec::new();
    let mut length: Option<usize> = None;
    let mut rest = from.by_ref().take(MAX_HEADER);
    loop {
        header.clear();
        if rest.read_until(b'\n', &mut header)? == 0 {
            return if length.is_none() && rest.limit() == MAX_HEADER {
                Ok(None)
            } else {
                Err(bad("a header that does not end"))
            };
        }
        match header.strip_suffix(b"\r\n") {
            None => return Err(bad("a header that does not end")),
            Some(b"") => break,
            Some(line) => {
                let given = std::str::from_utf8(line)
                    .ok()
                    .and_then(|l| l.strip_prefix("Content-Length: "))
                    .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|n| n.parse().ok());
                match (given, length) {
                    (Some(n), None) => length = Some(n),
                    _ => return Err(bad("a header that is not one length")),
                }
            }
        }
    }
    let length = length.ok_or_else(|| bad("a frame without a length"))?;
    if length > most {
        return Err(bad("a frame that is too long"));
    }
    let mut body = Vec::new();
    from.take(length as u64).read_to_end(&mut body)?;
    if body.len() < length {
        return Err(bad("a frame that ends early"));
    }
    Ok(Some(body))
}

#[cfg(test)]
mod tests;
