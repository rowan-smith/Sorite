//! Instruction decoding: x86 and x86-64 by `iced-x86` (Intel syntax),
//! AArch64 by `yaxpeax-arm`. Undecodable bytes are shown as data and the
//! decoder moves on.

use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
use object::Architecture;
use yaxpeax_arch::{Decoder as _, U8Reader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isa {
    X86,
    X86_64,
    Aarch64,
}

impl Isa {
    pub fn of(arch: Architecture, is_64: bool) -> Option<Self> {
        match arch {
            Architecture::X86_64 if is_64 => Some(Isa::X86_64),
            Architecture::X86_64 | Architecture::X86_64_X32 => Some(Isa::X86_64),
            Architecture::I386 => Some(Isa::X86),
            Architecture::Aarch64 => Some(Isa::Aarch64),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Isa::X86 => "x86",
            Isa::X86_64 => "x86-64",
            Isa::Aarch64 => "AArch64",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded<'a> {
    pub address: u64,
    pub bytes: &'a [u8],
    pub text: String,
}

/// Decode `code` placed at `address`.
pub fn decode(isa: Isa, code: &[u8], address: u64) -> Box<dyn Iterator<Item = Decoded<'_>> + '_> {
    match isa {
        Isa::X86 | Isa::X86_64 => {
            let bits = if isa == Isa::X86 { 32 } else { 64 };
            let mut decoder = Decoder::with_ip(bits, code, address, DecoderOptions::NONE);
            let mut formatter = IntelFormatter::new();
            let mut offset = 0usize;
            Box::new(std::iter::from_fn(move || {
                if !decoder.can_decode() {
                    return None;
                }
                let ins = decoder.decode();
                let len = ins.len().max(1);
                let bytes = &code[offset..(offset + len).min(code.len())];
                let mut text = String::new();
                if ins.is_invalid() {
                    text = format!("(bad) .byte 0x{:02x}", bytes.first().copied().unwrap_or(0));
                } else {
                    formatter.format(&ins, &mut text);
                }
                let out = Decoded {
                    address: address + offset as u64,
                    bytes,
                    text,
                };
                offset += len;
                Some(out)
            }))
        }
        Isa::Aarch64 => {
            let decoder = yaxpeax_arm::armv8::a64::InstDecoder::default();
            Box::new(code.chunks(4).enumerate().map(move |(i, word)| {
                let text = if word.len() < 4 {
                    format!(".byte {}", hex(word))
                } else {
                    let mut reader = U8Reader::new(word);
                    match decoder.decode(&mut reader) {
                        Ok(ins) => ins.to_string(),
                        Err(_) => format!(
                            ".inst 0x{:08x}",
                            u32::from_le_bytes([word[0], word[1], word[2], word[3]])
                        ),
                    }
                };
                Decoded {
                    address: address + (i * 4) as u64,
                    bytes: word,
                    text,
                }
            }))
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("0x{b:02x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x86_64_and_aarch64_decode() {
        // push rbp; mov rbp, rsp; ret
        let x86: Vec<String> = decode(Isa::X86_64, &[0x55, 0x48, 0x89, 0xe5, 0xc3], 0x1000)
            .map(|d| format!("{:x} {}", d.address, d.text))
            .collect();
        assert_eq!(x86, ["1000 push rbp", "1001 mov rbp,rsp", "1004 ret"]);
        // ret (0xd65f03c0) and a word that is not an instruction.
        let arm: Vec<String> = decode(Isa::Aarch64, &[0xc0, 0x03, 0x5f, 0xd6, 0, 0, 0, 0], 0)
            .map(|d| d.text)
            .collect();
        assert_eq!(arm[0], "ret");
        assert_eq!(arm.len(), 2);
    }

    #[test]
    fn garbage_never_stops_the_decoder() {
        let bytes: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        for isa in [Isa::X86, Isa::X86_64, Isa::Aarch64] {
            let n = decode(isa, &bytes, 0).count();
            assert!(n > 0);
        }
    }
}
