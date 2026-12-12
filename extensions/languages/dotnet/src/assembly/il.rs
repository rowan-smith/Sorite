//! CIL method bodies (ECMA-335 II.25.4) and instructions (III), decoded
//! from bytes into text. Nothing is run.

use super::metadata::table;
use super::model::{Assembly, Context};
use super::reader::{Result, bad};

/// Largest method body read.
pub const MAX_CODE: u32 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operand {
    None,
    I8,
    I32,
    I64,
    F32,
    F64,
    Token,
    String,
    Branch8,
    Branch32,
    Switch,
    Var8,
    Var16,
}

use Operand as O;

fn one_byte(code: u8) -> Option<(&'static str, Operand)> {
    Some(match code {
        0x00 => ("nop", O::None),
        0x01 => ("break", O::None),
        0x02 => ("ldarg.0", O::None),
        0x03 => ("ldarg.1", O::None),
        0x04 => ("ldarg.2", O::None),
        0x05 => ("ldarg.3", O::None),
        0x06 => ("ldloc.0", O::None),
        0x07 => ("ldloc.1", O::None),
        0x08 => ("ldloc.2", O::None),
        0x09 => ("ldloc.3", O::None),
        0x0A => ("stloc.0", O::None),
        0x0B => ("stloc.1", O::None),
        0x0C => ("stloc.2", O::None),
        0x0D => ("stloc.3", O::None),
        0x0E => ("ldarg.s", O::Var8),
        0x0F => ("ldarga.s", O::Var8),
        0x10 => ("starg.s", O::Var8),
        0x11 => ("ldloc.s", O::Var8),
        0x12 => ("ldloca.s", O::Var8),
        0x13 => ("stloc.s", O::Var8),
        0x14 => ("ldnull", O::None),
        0x15 => ("ldc.i4.m1", O::None),
        0x16 => ("ldc.i4.0", O::None),
        0x17 => ("ldc.i4.1", O::None),
        0x18 => ("ldc.i4.2", O::None),
        0x19 => ("ldc.i4.3", O::None),
        0x1A => ("ldc.i4.4", O::None),
        0x1B => ("ldc.i4.5", O::None),
        0x1C => ("ldc.i4.6", O::None),
        0x1D => ("ldc.i4.7", O::None),
        0x1E => ("ldc.i4.8", O::None),
        0x1F => ("ldc.i4.s", O::I8),
        0x20 => ("ldc.i4", O::I32),
        0x21 => ("ldc.i8", O::I64),
        0x22 => ("ldc.r4", O::F32),
        0x23 => ("ldc.r8", O::F64),
        0x25 => ("dup", O::None),
        0x26 => ("pop", O::None),
        0x27 => ("jmp", O::Token),
        0x28 => ("call", O::Token),
        0x29 => ("calli", O::Token),
        0x2A => ("ret", O::None),
        0x2B => ("br.s", O::Branch8),
        0x2C => ("brfalse.s", O::Branch8),
        0x2D => ("brtrue.s", O::Branch8),
        0x2E => ("beq.s", O::Branch8),
        0x2F => ("bge.s", O::Branch8),
        0x30 => ("bgt.s", O::Branch8),
        0x31 => ("ble.s", O::Branch8),
        0x32 => ("blt.s", O::Branch8),
        0x33 => ("bne.un.s", O::Branch8),
        0x34 => ("bge.un.s", O::Branch8),
        0x35 => ("bgt.un.s", O::Branch8),
        0x36 => ("ble.un.s", O::Branch8),
        0x37 => ("blt.un.s", O::Branch8),
        0x38 => ("br", O::Branch32),
        0x39 => ("brfalse", O::Branch32),
        0x3A => ("brtrue", O::Branch32),
        0x3B => ("beq", O::Branch32),
        0x3C => ("bge", O::Branch32),
        0x3D => ("bgt", O::Branch32),
        0x3E => ("ble", O::Branch32),
        0x3F => ("blt", O::Branch32),
        0x40 => ("bne.un", O::Branch32),
        0x41 => ("bge.un", O::Branch32),
        0x42 => ("bgt.un", O::Branch32),
        0x43 => ("ble.un", O::Branch32),
        0x44 => ("blt.un", O::Branch32),
        0x45 => ("switch", O::Switch),
        0x46 => ("ldind.i1", O::None),
        0x47 => ("ldind.u1", O::None),
        0x48 => ("ldind.i2", O::None),
        0x49 => ("ldind.u2", O::None),
        0x4A => ("ldind.i4", O::None),
        0x4B => ("ldind.u4", O::None),
        0x4C => ("ldind.i8", O::None),
        0x4D => ("ldind.i", O::None),
        0x4E => ("ldind.r4", O::None),
        0x4F => ("ldind.r8", O::None),
        0x50 => ("ldind.ref", O::None),
        0x51 => ("stind.ref", O::None),
        0x52 => ("stind.i1", O::None),
        0x53 => ("stind.i2", O::None),
        0x54 => ("stind.i4", O::None),
        0x55 => ("stind.i8", O::None),
        0x56 => ("stind.r4", O::None),
        0x57 => ("stind.r8", O::None),
        0x58 => ("add", O::None),
        0x59 => ("sub", O::None),
        0x5A => ("mul", O::None),
        0x5B => ("div", O::None),
        0x5C => ("div.un", O::None),
        0x5D => ("rem", O::None),
        0x5E => ("rem.un", O::None),
        0x5F => ("and", O::None),
        0x60 => ("or", O::None),
        0x61 => ("xor", O::None),
        0x62 => ("shl", O::None),
        0x63 => ("shr", O::None),
        0x64 => ("shr.un", O::None),
        0x65 => ("neg", O::None),
        0x66 => ("not", O::None),
        0x67 => ("conv.i1", O::None),
        0x68 => ("conv.i2", O::None),
        0x69 => ("conv.i4", O::None),
        0x6A => ("conv.i8", O::None),
        0x6B => ("conv.r4", O::None),
        0x6C => ("conv.r8", O::None),
        0x6D => ("conv.u4", O::None),
        0x6E => ("conv.u8", O::None),
        0x6F => ("callvirt", O::Token),
        0x70 => ("cpobj", O::Token),
        0x71 => ("ldobj", O::Token),
        0x72 => ("ldstr", O::String),
        0x73 => ("newobj", O::Token),
        0x74 => ("castclass", O::Token),
        0x75 => ("isinst", O::Token),
        0x76 => ("conv.r.un", O::None),
        0x79 => ("unbox", O::Token),
        0x7A => ("throw", O::None),
        0x7B => ("ldfld", O::Token),
        0x7C => ("ldflda", O::Token),
        0x7D => ("stfld", O::Token),
        0x7E => ("ldsfld", O::Token),
        0x7F => ("ldsflda", O::Token),
        0x80 => ("stsfld", O::Token),
        0x81 => ("stobj", O::Token),
        0x82 => ("conv.ovf.i1.un", O::None),
        0x83 => ("conv.ovf.i2.un", O::None),
        0x84 => ("conv.ovf.i4.un", O::None),
        0x85 => ("conv.ovf.i8.un", O::None),
        0x86 => ("conv.ovf.u1.un", O::None),
        0x87 => ("conv.ovf.u2.un", O::None),
        0x88 => ("conv.ovf.u4.un", O::None),
        0x89 => ("conv.ovf.u8.un", O::None),
        0x8A => ("conv.ovf.i.un", O::None),
        0x8B => ("conv.ovf.u.un", O::None),
        0x8C => ("box", O::Token),
        0x8D => ("newarr", O::Token),
        0x8E => ("ldlen", O::None),
        0x8F => ("ldelema", O::Token),
        0x90 => ("ldelem.i1", O::None),
        0x91 => ("ldelem.u1", O::None),
        0x92 => ("ldelem.i2", O::None),
        0x93 => ("ldelem.u2", O::None),
        0x94 => ("ldelem.i4", O::None),
        0x95 => ("ldelem.u4", O::None),
        0x96 => ("ldelem.i8", O::None),
        0x97 => ("ldelem.i", O::None),
        0x98 => ("ldelem.r4", O::None),
        0x99 => ("ldelem.r8", O::None),
        0x9A => ("ldelem.ref", O::None),
        0x9B => ("stelem.i", O::None),
        0x9C => ("stelem.i1", O::None),
        0x9D => ("stelem.i2", O::None),
        0x9E => ("stelem.i4", O::None),
        0x9F => ("stelem.i8", O::None),
        0xA0 => ("stelem.r4", O::None),
        0xA1 => ("stelem.r8", O::None),
        0xA2 => ("stelem.ref", O::None),
        0xA3 => ("ldelem", O::Token),
        0xA4 => ("stelem", O::Token),
        0xA5 => ("unbox.any", O::Token),
        0xB3 => ("conv.ovf.i1", O::None),
        0xB4 => ("conv.ovf.u1", O::None),
        0xB5 => ("conv.ovf.i2", O::None),
        0xB6 => ("conv.ovf.u2", O::None),
        0xB7 => ("conv.ovf.i4", O::None),
        0xB8 => ("conv.ovf.u4", O::None),
        0xB9 => ("conv.ovf.i8", O::None),
        0xBA => ("conv.ovf.u8", O::None),
        0xC2 => ("refanyval", O::Token),
        0xC3 => ("ckfinite", O::None),
        0xC6 => ("mkrefany", O::Token),
        0xD0 => ("ldtoken", O::Token),
        0xD1 => ("conv.u2", O::None),
        0xD2 => ("conv.u1", O::None),
        0xD3 => ("conv.i", O::None),
        0xD4 => ("conv.ovf.i", O::None),
        0xD5 => ("conv.ovf.u", O::None),
        0xD6 => ("add.ovf", O::None),
        0xD7 => ("add.ovf.un", O::None),
        0xD8 => ("mul.ovf", O::None),
        0xD9 => ("mul.ovf.un", O::None),
        0xDA => ("sub.ovf", O::None),
        0xDB => ("sub.ovf.un", O::None),
        0xDC => ("endfinally", O::None),
        0xDD => ("leave", O::Branch32),
        0xDE => ("leave.s", O::Branch8),
        0xDF => ("stind.i", O::None),
        0xE0 => ("conv.u", O::None),
        _ => return None,
    })
}

fn two_byte(code: u8) -> Option<(&'static str, Operand)> {
    Some(match code {
        0x00 => ("arglist", O::None),
        0x01 => ("ceq", O::None),
        0x02 => ("cgt", O::None),
        0x03 => ("cgt.un", O::None),
        0x04 => ("clt", O::None),
        0x05 => ("clt.un", O::None),
        0x06 => ("ldftn", O::Token),
        0x07 => ("ldvirtftn", O::Token),
        0x09 => ("ldarg", O::Var16),
        0x0A => ("ldarga", O::Var16),
        0x0B => ("starg", O::Var16),
        0x0C => ("ldloc", O::Var16),
        0x0D => ("ldloca", O::Var16),
        0x0E => ("stloc", O::Var16),
        0x0F => ("localloc", O::None),
        0x11 => ("endfilter", O::None),
        0x12 => ("unaligned.", O::Var8),
        0x13 => ("volatile.", O::None),
        0x14 => ("tail.", O::None),
        0x15 => ("initobj", O::Token),
        0x16 => ("constrained.", O::Token),
        0x17 => ("cpblk", O::None),
        0x18 => ("initblk", O::None),
        0x19 => ("no.", O::Var8),
        0x1A => ("rethrow", O::None),
        0x1C => ("sizeof", O::Token),
        0x1D => ("refanytype", O::None),
        0x1E => ("readonly.", O::None),
        _ => return None,
    })
}

/// One decoded instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub offset: u32,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClauseKind {
    Catch,
    Filter,
    Finally,
    Fault,
}

/// One exception region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    pub kind: ClauseKind,
    pub try_start: u32,
    pub try_end: u32,
    pub handler_start: u32,
    pub handler_end: u32,
    /// Caught type (catch) or filter start (filter).
    pub extra: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub max_stack: u16,
    pub code_size: u32,
    pub locals_token: u32,
    pub init_locals: bool,
    pub instructions: Vec<Instruction>,
    pub clauses: Vec<Clause>,
}

fn label(offset: i64) -> String {
    format!("IL_{:04x}", offset.max(0))
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars().take(1024) {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Read and decode the body at `rva`. `check` is called now and then and
/// stops the work when it fails (cancellation, deadline).
pub fn read_body(
    asm: &Assembly<'_>,
    rva: u32,
    ctx: &Context,
    check: &dyn Fn() -> bool,
) -> Result<Body> {
    let mut r = asm.image.reader(rva)?;
    let first = r.u8()?;
    let (max_stack, code_size, locals_token, init_locals, more) = match first & 3 {
        2 => (8, u32::from(first >> 2), 0, false, false),
        3 => {
            let flags = u16::from(first) | (u16::from(r.u8()?) << 8);
            if flags >> 12 != 3 {
                return bad("a method header has an unexpected size");
            }
            (
                r.u16()?,
                r.u32()?,
                r.u32()?,
                flags & 0x10 != 0,
                flags & 0x08 != 0,
            )
        }
        _ => return bad("a method body has an unknown header"),
    };
    if code_size > MAX_CODE {
        return bad("a method body is too large");
    }
    let code = r.take(code_size as usize)?;
    let instructions = disassemble(asm, code, ctx, check)?;
    let mut clauses = Vec::new();
    if more {
        // Sections start at the next 4-byte boundary after the code.
        let pad = (4 - (r.pos() % 4)) % 4;
        r.skip(pad)?;
        for _ in 0..8 {
            let kind = r.u8()?;
            let fat = kind & 0x40 != 0;
            let size = if fat {
                let b = r.take(3)?;
                u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16)
            } else {
                let size = u32::from(r.u8()?);
                r.skip(2)?;
                size
            };
            let (clause_size, header) = if fat { (24, 4) } else { (12, 4) };
            let n = size.saturating_sub(header) / clause_size;
            if kind & 0x01 != 0 {
                for _ in 0..n.min(4096) {
                    let (flags, ts, tl, hs, hl) = if fat {
                        (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?)
                    } else {
                        (
                            u32::from(r.u16()?),
                            u32::from(r.u16()?),
                            u32::from(r.u8()?),
                            u32::from(r.u16()?),
                            u32::from(r.u8()?),
                        )
                    };
                    let extra = r.u32()?;
                    clauses.push(Clause {
                        kind: match flags & 7 {
                            0 => ClauseKind::Catch,
                            1 => ClauseKind::Filter,
                            2 => ClauseKind::Finally,
                            4 => ClauseKind::Fault,
                            _ => return bad("an exception clause has an unknown kind"),
                        },
                        try_start: ts,
                        try_end: ts.saturating_add(tl),
                        handler_start: hs,
                        handler_end: hs.saturating_add(hl),
                        extra,
                    });
                }
            } else {
                r.skip((size.saturating_sub(header)) as usize)?;
            }
            if kind & 0x80 == 0 {
                break;
            }
        }
    }
    Ok(Body {
        max_stack,
        code_size,
        locals_token,
        init_locals,
        instructions,
        clauses,
    })
}

fn token_text(asm: &Assembly<'_>, token: u32) -> String {
    let rendered = match (token >> 24) as usize {
        table::STAND_ALONE_SIG => Ok(format!("signature {token:#010x}")),
        _ => asm.member_name(token),
    };
    rendered.unwrap_or_else(|_| format!("/* invalid token {token:#010x} */"))
}

fn disassemble(
    asm: &Assembly<'_>,
    code: &[u8],
    ctx: &Context,
    check: &dyn Fn() -> bool,
) -> Result<Vec<Instruction>> {
    let _ = ctx;
    let mut r = super::reader::Reader::new(code);
    let mut out = Vec::new();
    while !r.is_empty() {
        if out.len() % 1024 == 0 && !check() {
            return bad("stopped");
        }
        let offset = r.pos() as u32;
        let first = r.u8()?;
        let (name, operand) = if first == 0xFE {
            let second = r.u8()?;
            two_byte(second).ok_or_else(|| {
                super::reader::Malformed(format!("unknown instruction 0xfe {second:#04x}"))
            })?
        } else {
            one_byte(first).ok_or_else(|| {
                super::reader::Malformed(format!("unknown instruction {first:#04x}"))
            })?
        };
        let text = match operand {
            O::None => name.to_owned(),
            O::I8 => format!("{name} {}", r.i8()?),
            O::Var8 => format!("{name} {}", r.u8()?),
            O::Var16 => format!("{name} {}", r.u16()?),
            O::I32 => format!("{name} {}", r.i32()?),
            O::I64 => format!("{name} {}", r.i64()?),
            O::F32 => format!("{name} {}", f32::from_bits(r.u32()?)),
            O::F64 => format!("{name} {}", f64::from_bits(r.u64()?)),
            O::Token => format!("{name} {}", token_text(asm, r.u32()?)),
            O::String => {
                let token = r.u32()?;
                let text = asm
                    .md
                    .user_string(token & 0x00FF_FFFF)
                    .map(|s| quoted(&s))
                    .unwrap_or_else(|_| format!("/* invalid string {token:#010x} */"));
                format!("{name} {text}")
            }
            O::Branch8 => {
                let delta = i64::from(r.i8()?);
                format!("{name} {}", label(r.pos() as i64 + delta))
            }
            O::Branch32 => {
                let delta = i64::from(r.i32()?);
                format!("{name} {}", label(r.pos() as i64 + delta))
            }
            O::Switch => {
                let n = r.u32()?;
                if n as usize > r.remaining() / 4 {
                    return bad("a switch has more targets than code");
                }
                let deltas = (0..n).map(|_| r.i32()).collect::<Result<Vec<_>>>()?;
                let base = r.pos() as i64;
                let targets: Vec<String> =
                    deltas.iter().map(|d| label(base + i64::from(*d))).collect();
                format!("{name} ({})", targets.join(", "))
            }
        };
        out.push(Instruction { offset, text });
    }
    Ok(out)
}
