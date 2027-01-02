//! Snapshot files (`sorite.snapshot-testing`, P4E-065). Each tool has its
//! own way to keep an expected value and to say what a test made instead;
//! here they become one list. What cannot be worked out for certain is
//! said, never guessed: a new value is offered only when the tool wrote it
//! to a file, or when the difference that it printed fits the expected
//! value line by line.

pub mod insta;
pub mod jest;
pub mod names;
pub mod printed;
pub mod syrupy;

/// The tool that a snapshot belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tool {
    /// Rust, `.snap` and `.snap.new`.
    Insta,
    /// .NET, `.verified.*` and `.received.*`.
    Verify,
    Jest,
    Vitest,
    /// `jest-image-snapshot`, pictures in `__image_snapshots__`.
    JestImages,
    /// Python, `.ambr`.
    Syrupy,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Insta => "insta",
            Tool::Verify => "Verify",
            Tool::Jest => "Jest",
            Tool::Vitest => "Vitest",
            Tool::JestImages => "jest-image-snapshot",
            Tool::Syrupy => "syrupy",
        }
    }
}

/// The two texts hold the same JSON value and are only written differently:
/// other spaces, or the keys of an object in another order.
pub fn same_data(old: &str, new: &str) -> bool {
    let value = |text: &str| {
        let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
        (value.is_object() || value.is_array()).then_some(value)
    };
    // Numbers can be too long to be told apart once they are read.
    let written = |text: &str| {
        let mut all: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        all.retain(|b| *b != b',');
        all.sort_unstable();
        all
    };
    old != new && value(old).is_some_and(|v| Some(v) == value(new)) && written(old) == written(new)
}

/// `text` with the line ends of `like`.
pub fn ends_like(text: &str, like: &str) -> String {
    if like.contains("\r\n") && !text.contains('\r') {
        text.replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}
