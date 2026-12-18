//! Native inspection (019, P2): read-only memory and disassembly, as the
//! adapter offers them. Both are tied to one stop and bounded; nothing
//! here writes to the debuggee (`writeMemory` is never sent).

use std::path::PathBuf;

/// Bytes read per `readMemory` request, at most.
pub const MAX_MEMORY_READ: u64 = 64 * 1024;
/// Instructions per `disassemble` request, at most.
pub const MAX_INSTRUCTIONS: u64 = 400;

/// One read of the debuggee's memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryView {
    /// The adapter's memory reference (from a variable or a frame).
    pub reference: String,
    pub offset: i64,
    pub count: u64,
    pub state: MemoryState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryState {
    Loading,
    Loaded {
        /// The address of the first byte, as the adapter writes it.
        address: String,
        bytes: Vec<u8>,
        /// Bytes after `bytes` the adapter could not read.
        unreadable: u64,
    },
    Failed(String),
}

/// One disassembly of the debuggee's code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisassemblyView {
    pub reference: String,
    pub offset: i64,
    pub count: u64,
    pub state: DisassemblyState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisassemblyState {
    Loading,
    Loaded(Vec<Instruction>),
    Failed(String),
}

/// One instruction. `path` and `line` give the source it came from, so a
/// view can interleave source lines (a mixed view); an adapter writes the
/// source only when it changes, and it is carried forward here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub address: String,
    /// Raw bytes, hexadecimal, as the adapter gives them.
    pub bytes: Option<String>,
    pub text: String,
    pub symbol: Option<String>,
    pub path: Option<PathBuf>,
    pub line: Option<u32>,
}

/// How far an instruction step goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstructionStep {
    Over,
    Into,
}

/// Decode standard base64 (with or without padding), as `readMemory`
/// answers. `None` for anything else.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let trimmed = text.trim_end_matches('=');
    if text.len() - trimmed.len() > 2 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= value(c)? << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::decode_base64;

    #[test]
    fn base64_decodes_with_and_without_padding_and_refuses_the_rest() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("TQ==").unwrap(), b"M");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TWE").unwrap(), b"Ma");
        assert_eq!(decode_base64("AAEC/w==").unwrap(), [0, 1, 2, 255]);
        assert_eq!(decode_base64("+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        assert!(decode_base64("T").is_none());
        assert!(decode_base64("TW!u").is_none());
        assert!(decode_base64("TQ===").is_none());
    }
}
