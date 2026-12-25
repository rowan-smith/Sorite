//! What crosses the boundary, as owned data, and the work the prototype
//! extensions do. The same work runs as a component, as a process and
//! (written again) in JavaScript, so that only the boundary differs.

use std::io::BufRead;

use serde::{Deserialize, Serialize};

/// Version of the prototype contract. A different major is refused.
pub const CONTRACT: (u16, u16) = (0, 1);
/// Longest message in either direction.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// Most decorations or symbols in one answer.
pub const MAX_ITEMS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub line: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum Call {
    Contract,
    Symbols { path: String },
    Organise { text: String },
    Decorate { first_line: u32, text: String },
    Echo { data: String },
    Misbehave { how: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Contract {
        major: u16,
        minor: u16,
    },
    Symbols {
        symbols: Vec<Symbol>,
    },
    /// A proposal: the text as it could be.
    Text {
        text: String,
    },
    Spans {
        spans: Vec<Span>,
    },
}

/// To the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToExtension {
    Request {
        id: u64,
        /// For a host that can stop the work by itself.
        deadline_ms: u64,
        #[serde(flatten)]
        call: Call,
    },
    /// The answer to a host call.
    Host {
        id: u64,
        result: Result<String, String>,
    },
}

/// From the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromExtension {
    Reply {
        id: u64,
        result: Result<Answer, String>,
    },
    /// The only thing an extension can ask for.
    ReadText { id: u64, path: String },
}

/// A message as it is sent. The extension's half of the framing; the host
/// uses the product's own reader, which trusts nothing.
pub fn encode(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// The next message from the host, or `None` when it is gone.
pub fn read(input: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim_end() {
            "" => break,
            l => length = l.strip_prefix("Content-Length: ")?.parse().ok(),
        }
    }
    let mut body = vec![0; length?];
    input.read_exact(&mut body).ok()?;
    Some(body)
}

/// Functions, by a rule simple enough to write twice.
pub fn symbols(text: &str) -> Vec<Symbol> {
    text.lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let rest = line.trim_start().strip_prefix("fn ")?;
            let name = rest.split(['(', '<']).next()?.trim();
            (!name.is_empty()).then(|| Symbol {
                name: name.to_owned(),
                line: i as u32,
            })
        })
        .take(MAX_ITEMS)
        .collect()
}

/// Lines in order, without repetition.
pub fn organise(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    lines.dedup();
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Every `TODO`.
pub fn decorate(first_line: u32, text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        for (at, word) in line.match_indices("TODO") {
            if out.len() == MAX_ITEMS {
                return out;
            }
            out.push(Span {
                line: first_line + i as u32,
                start: at as u32,
                end: (at + word.len()) as u32,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_is_what_it_says() {
        assert_eq!(symbols("x\n  fn a(b)\nfn c<T>()").len(), 2);
        assert_eq!(organise("b\na\nb"), "a\nb\n");
        assert_eq!(
            decorate(7, "x\n TODO")[0],
            Span {
                line: 8,
                start: 1,
                end: 5
            }
        );
    }

    #[test]
    fn a_request_reads_back() {
        let r = ToExtension::Request {
            id: 1,
            deadline_ms: 5,
            call: Call::Echo { data: "x".into() },
        };
        let text = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<ToExtension>(&text).unwrap(), r);
    }
}
