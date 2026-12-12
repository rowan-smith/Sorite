//! JVM instructions (JVMS chapter 6): names, operand shapes and decoding
//! of one method's code into instructions with resolved operands.

use super::class::{ClassFile, Reader, Result, bad};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operands {
    None,
    /// Signed byte (`bipush`).
    Byte,
    /// Signed short (`sipush`).
    Short,
    /// Local variable index (one byte; two after `wide`).
    Local,
    /// Constant pool index, one byte (`ldc`).
    Pool1,
    /// Constant pool index, two bytes.
    Pool2,
    /// Branch offset, two bytes.
    Branch2,
    /// Branch offset, four bytes.
    Branch4,
    Iinc,
    InvokeInterface,
    InvokeDynamic,
    NewArray,
    MultiNewArray,
    TableSwitch,
    LookupSwitch,
    Wide,
}

fn opcode(op: u8) -> Option<(&'static str, Operands)> {
    use Operands::*;
    const SIMPLE: [&str; 0x2a + 1] = [
        "nop",
        "aconst_null",
        "iconst_m1",
        "iconst_0",
        "iconst_1",
        "iconst_2",
        "iconst_3",
        "iconst_4",
        "iconst_5",
        "lconst_0",
        "lconst_1",
        "fconst_0",
        "fconst_1",
        "fconst_2",
        "dconst_0",
        "dconst_1",
        "bipush",
        "sipush",
        "ldc",
        "ldc_w",
        "ldc2_w",
        "iload",
        "lload",
        "fload",
        "dload",
        "aload",
        "iload_0",
        "iload_1",
        "iload_2",
        "iload_3",
        "lload_0",
        "lload_1",
        "lload_2",
        "lload_3",
        "fload_0",
        "fload_1",
        "fload_2",
        "fload_3",
        "dload_0",
        "dload_1",
        "dload_2",
        "dload_3",
        "aload_0",
    ];
    let name: &'static str = match op {
        0x00..=0x2a => SIMPLE[op as usize],
        0x2b => "aload_1",
        0x2c => "aload_2",
        0x2d => "aload_3",
        0x2e => "iaload",
        0x2f => "laload",
        0x30 => "faload",
        0x31 => "daload",
        0x32 => "aaload",
        0x33 => "baload",
        0x34 => "caload",
        0x35 => "saload",
        0x36 => "istore",
        0x37 => "lstore",
        0x38 => "fstore",
        0x39 => "dstore",
        0x3a => "astore",
        0x3b..=0x4e => {
            const STORES: [&str; 20] = [
                "istore_0", "istore_1", "istore_2", "istore_3", "lstore_0", "lstore_1", "lstore_2",
                "lstore_3", "fstore_0", "fstore_1", "fstore_2", "fstore_3", "dstore_0", "dstore_1",
                "dstore_2", "dstore_3", "astore_0", "astore_1", "astore_2", "astore_3",
            ];
            STORES[(op - 0x3b) as usize]
        }
        0x4f => "iastore",
        0x50 => "lastore",
        0x51 => "fastore",
        0x52 => "dastore",
        0x53 => "aastore",
        0x54 => "bastore",
        0x55 => "castore",
        0x56 => "sastore",
        0x57 => "pop",
        0x58 => "pop2",
        0x59 => "dup",
        0x5a => "dup_x1",
        0x5b => "dup_x2",
        0x5c => "dup2",
        0x5d => "dup2_x1",
        0x5e => "dup2_x2",
        0x5f => "swap",
        0x60..=0x83 => {
            const MATH: [&str; 36] = [
                "iadd", "ladd", "fadd", "dadd", "isub", "lsub", "fsub", "dsub", "imul", "lmul",
                "fmul", "dmul", "idiv", "ldiv", "fdiv", "ddiv", "irem", "lrem", "frem", "drem",
                "ineg", "lneg", "fneg", "dneg", "ishl", "lshl", "ishr", "lshr", "iushr", "lushr",
                "iand", "land", "ior", "lor", "ixor", "lxor",
            ];
            MATH[(op - 0x60) as usize]
        }
        0x84 => "iinc",
        0x85..=0x93 => {
            const CONV: [&str; 15] = [
                "i2l", "i2f", "i2d", "l2i", "l2f", "l2d", "f2i", "f2l", "f2d", "d2i", "d2l", "d2f",
                "i2b", "i2c", "i2s",
            ];
            CONV[(op - 0x85) as usize]
        }
        0x94 => "lcmp",
        0x95 => "fcmpl",
        0x96 => "fcmpg",
        0x97 => "dcmpl",
        0x98 => "dcmpg",
        0x99..=0xa8 => {
            const BRANCH: [&str; 16] = [
                "ifeq",
                "ifne",
                "iflt",
                "ifge",
                "ifgt",
                "ifle",
                "if_icmpeq",
                "if_icmpne",
                "if_icmplt",
                "if_icmpge",
                "if_icmpgt",
                "if_icmple",
                "if_acmpeq",
                "if_acmpne",
                "goto",
                "jsr",
            ];
            BRANCH[(op - 0x99) as usize]
        }
        0xa9 => "ret",
        0xaa => "tableswitch",
        0xab => "lookupswitch",
        0xac => "ireturn",
        0xad => "lreturn",
        0xae => "freturn",
        0xaf => "dreturn",
        0xb0 => "areturn",
        0xb1 => "return",
        0xb2 => "getstatic",
        0xb3 => "putstatic",
        0xb4 => "getfield",
        0xb5 => "putfield",
        0xb6 => "invokevirtual",
        0xb7 => "invokespecial",
        0xb8 => "invokestatic",
        0xb9 => "invokeinterface",
        0xba => "invokedynamic",
        0xbb => "new",
        0xbc => "newarray",
        0xbd => "anewarray",
        0xbe => "arraylength",
        0xbf => "athrow",
        0xc0 => "checkcast",
        0xc1 => "instanceof",
        0xc2 => "monitorenter",
        0xc3 => "monitorexit",
        0xc4 => "wide",
        0xc5 => "multianewarray",
        0xc6 => "ifnull",
        0xc7 => "ifnonnull",
        0xc8 => "goto_w",
        0xc9 => "jsr_w",
        _ => return Option::None,
    };
    let operands = match op {
        0x10 => Byte,
        0x11 => Short,
        0x12 => Pool1,
        0x13 | 0x14 => Pool2,
        0x15..=0x19 | 0x36..=0x3a | 0xa9 => Local,
        0x84 => Iinc,
        0x99..=0xa8 | 0xc6 | 0xc7 => Branch2,
        0xc8 | 0xc9 => Branch4,
        0xaa => TableSwitch,
        0xab => LookupSwitch,
        0xb2..=0xb8 | 0xbb | 0xbd | 0xc0 | 0xc1 => Pool2,
        0xb9 => InvokeInterface,
        0xba => InvokeDynamic,
        0xbc => NewArray,
        0xc4 => Wide,
        0xc5 => MultiNewArray,
        _ => None,
    };
    Some((name, operands))
}

/// One decoded instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub offset: u32,
    pub name: &'static str,
    /// Operands as text (resolved constants, branch targets).
    pub operands: String,
}

/// Decode `code`, checking every bound, resolving constants through the
/// pool and branch targets to offsets. `check` is asked now and then
/// whether to go on.
pub fn decode(
    class: &ClassFile,
    code: &[u8],
    check: &dyn Fn() -> bool,
) -> Result<Vec<Instruction>> {
    let mut r = Reader::new(code);
    let mut out = Vec::new();
    while r.left() > 0 {
        if out.len() % 1024 == 1023 && !check() {
            return bad("cancelled");
        }
        let offset = r.pos() as u32;
        let op = r.u1()?;
        let Some((name, shape)) = opcode(op) else {
            return bad(format!("unknown opcode 0x{op:02x} at offset {offset}"));
        };
        let target = |delta: i64| -> Result<String> {
            let to = offset as i64 + delta;
            if to < 0 || to >= code.len() as i64 {
                return bad(format!("a branch at {offset} leaves the method"));
            }
            Ok(format!("L{to}"))
        };
        let operands = match shape {
            Operands::None => String::new(),
            Operands::Byte => (r.u1()? as i8).to_string(),
            Operands::Short => (r.u2()? as i16).to_string(),
            Operands::Local => r.u1()?.to_string(),
            Operands::Pool1 => class.constant_text(r.u1()? as u16)?,
            Operands::Pool2 => class.constant_text(r.u2()?)?,
            Operands::Branch2 => target((r.u2()? as i16) as i64)?,
            Operands::Branch4 => target(r.i4()? as i64)?,
            Operands::Iinc => {
                let index = r.u1()?;
                let by = r.u1()? as i8;
                format!("{index}, {by}")
            }
            Operands::InvokeInterface => {
                let text = class.constant_text(r.u2()?)?;
                let count = r.u1()?;
                r.u1()?;
                format!("{text}, {count}")
            }
            Operands::InvokeDynamic => {
                let text = class.constant_text(r.u2()?)?;
                r.u2()?;
                text
            }
            Operands::NewArray => match r.u1()? {
                4 => "boolean".into(),
                5 => "char".into(),
                6 => "float".into(),
                7 => "double".into(),
                8 => "byte".into(),
                9 => "short".into(),
                10 => "int".into(),
                11 => "long".into(),
                other => return bad(format!("newarray of unknown type {other}")),
            },
            Operands::MultiNewArray => {
                let text = class.constant_text(r.u2()?)?;
                let dims = r.u1()?;
                format!("{text}, {dims}")
            }
            Operands::TableSwitch => {
                r.skip_to_alignment(4)?;
                let default = r.i4()?;
                let low = r.i4()?;
                let high = r.i4()?;
                if high < low || (high as i64 - low as i64) >= code.len() as i64 {
                    return bad(format!("a tableswitch at {offset} is damaged"));
                }
                let mut parts = Vec::new();
                for key in low..=high {
                    parts.push(format!("{key}: {}", target(r.i4()? as i64)?));
                }
                parts.push(format!("default: {}", target(default as i64)?));
                format!("{{ {} }}", parts.join(", "))
            }
            Operands::LookupSwitch => {
                r.skip_to_alignment(4)?;
                let default = r.i4()?;
                let pairs = r.i4()?;
                if pairs < 0 || pairs as i64 * 8 > r.left() as i64 {
                    return bad(format!("a lookupswitch at {offset} is damaged"));
                }
                let mut parts = Vec::new();
                for _ in 0..pairs {
                    let key = r.i4()?;
                    parts.push(format!("{key}: {}", target(r.i4()? as i64)?));
                }
                parts.push(format!("default: {}", target(default as i64)?));
                format!("{{ {} }}", parts.join(", "))
            }
            Operands::Wide => {
                let inner = r.u1()?;
                let Some((inner_name, _)) = opcode(inner) else {
                    return bad(format!("wide of unknown opcode at {offset}"));
                };
                let index = r.u2()?;
                if inner == 0x84 {
                    let by = r.u2()? as i16;
                    format!("{inner_name} {index}, {by}")
                } else if matches!(inner, 0x15..=0x19 | 0x36..=0x3a | 0xa9) {
                    format!("{inner_name} {index}")
                } else {
                    return bad(format!("wide {inner_name} at {offset}"));
                }
            }
        };
        out.push(Instruction {
            offset,
            name,
            operands,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_defined_opcode_has_a_name() {
        let defined = (0u8..=0xc9).filter(|op| opcode(*op).is_some()).count();
        assert_eq!(defined, 0xca);
        assert!(opcode(0xca).is_none());
        assert_eq!(opcode(0x2a).unwrap().0, "aload_0");
        assert_eq!(opcode(0x60).unwrap().0, "iadd");
        assert_eq!(opcode(0x83).unwrap().0, "lxor");
        assert_eq!(opcode(0x93).unwrap().0, "i2s");
        assert_eq!(opcode(0xa8).unwrap().0, "jsr");
        assert_eq!(opcode(0x4e).unwrap().0, "astore_3");
    }
}
