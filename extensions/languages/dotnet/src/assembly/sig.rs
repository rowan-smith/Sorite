//! Signature blobs (ECMA-335 II.23.2) rendered as IL type names.

use super::metadata::table;
use super::model::{Assembly, Context, MAX_DEPTH, coded_token};
use super::reader::{Reader, Result, bad};

/// A decoded method signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodSig {
    pub has_this: bool,
    pub generic: u32,
    pub ret: String,
    pub params: Vec<String>,
}

/// Most parameters, locals or generic arguments read from one signature.
const MAX_ITEMS: u32 = 4096;

fn count(r: &mut Reader<'_>) -> Result<u32> {
    let n = r.compressed()?;
    if n > MAX_ITEMS {
        return bad("a signature lists too many items");
    }
    Ok(n)
}

fn generic_name(asm: &Assembly<'_>, owner: Option<(usize, u32)>, n: u32, method: bool) -> String {
    owner
        .and_then(|(t, r)| asm.generic_names(t, r))
        .and_then(|names| names.get(n as usize))
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("{}{n}", if method { "!!" } else { "!" }))
}

fn type_def_or_ref(asm: &Assembly<'_>, r: &mut Reader<'_>, depth: usize) -> Result<String> {
    let encoded = r.compressed()?;
    let token = match encoded & 3 {
        0 => (table::TYPE_DEF as u32) << 24,
        1 => (table::TYPE_REF as u32) << 24,
        2 => (table::TYPE_SPEC as u32) << 24,
        _ => return bad("a type in a signature is invalid"),
    } | (encoded >> 2);
    asm.type_token_name(token, depth + 1)
}

/// One type from a signature.
pub fn type_name(
    asm: &Assembly<'_>,
    r: &mut Reader<'_>,
    ctx: &Context,
    depth: usize,
) -> Result<String> {
    if depth > MAX_DEPTH {
        return bad("a signature is nested too deeply");
    }
    let next = |r: &mut Reader<'_>| type_name(asm, r, ctx, depth + 1);
    Ok(match r.u8()? {
        0x01 => "void".into(),
        0x02 => "bool".into(),
        0x03 => "char".into(),
        0x04 => "int8".into(),
        0x05 => "uint8".into(),
        0x06 => "int16".into(),
        0x07 => "uint16".into(),
        0x08 => "int32".into(),
        0x09 => "uint32".into(),
        0x0A => "int64".into(),
        0x0B => "uint64".into(),
        0x0C => "float32".into(),
        0x0D => "float64".into(),
        0x0E => "string".into(),
        0x0F => format!("{}*", next(r)?),
        0x10 => format!("{}&", next(r)?),
        0x11 => format!("valuetype {}", type_def_or_ref(asm, r, depth)?),
        0x12 => format!("class {}", type_def_or_ref(asm, r, depth)?),
        0x13 => generic_name(
            asm,
            ctx.type_def.map(|t| (table::TYPE_DEF, t)),
            r.compressed()?,
            false,
        ),
        0x14 => {
            let element = next(r)?;
            let rank = r.compressed()?;
            if rank > 32 {
                return bad("an array has too many dimensions");
            }
            for _ in 0..count(r)? {
                r.compressed()?;
            }
            for _ in 0..count(r)? {
                r.compressed_signed()?;
            }
            format!("{element}[{}]", ",".repeat(rank.saturating_sub(1) as usize))
        }
        0x15 => {
            let kind = r.u8()?;
            let base = type_def_or_ref(asm, r, depth)?;
            let args = (0..count(r)?)
                .map(|_| next(r))
                .collect::<Result<Vec<_>>>()?;
            format!(
                "{}{base}<{}>",
                if kind == 0x11 { "valuetype " } else { "class " },
                args.join(", ")
            )
        }
        0x16 => "typedref".into(),
        0x18 => "native int".into(),
        0x19 => "native uint".into(),
        0x1B => {
            let sig = method_sig_from(asm, r, ctx, depth + 1)?;
            format!("method {} *({})", sig.ret, sig.params.join(", "))
        }
        0x1C => "object".into(),
        0x1D => format!("{}[]", next(r)?),
        0x1E => generic_name(
            asm,
            ctx.method.map(|m| (table::METHOD_DEF, m)),
            r.compressed()?,
            true,
        ),
        0x1F | 0x20 => {
            let modifier = type_def_or_ref(asm, r, depth)?;
            let inner = next(r)?;
            format!("{inner} modreq({modifier})")
        }
        0x41 => "...".into(),
        0x45 => format!("{} pinned", next(r)?),
        other => return bad(format!("unknown element type {other:#x} in a signature")),
    })
}

fn method_sig_from(
    asm: &Assembly<'_>,
    r: &mut Reader<'_>,
    ctx: &Context,
    depth: usize,
) -> Result<MethodSig> {
    let conv = r.u8()?;
    let generic = if conv & 0x10 != 0 { count(r)? } else { 0 };
    let params = count(r)?;
    let ret = type_name(asm, r, ctx, depth)?;
    let params = (0..params)
        .map(|_| type_name(asm, r, ctx, depth))
        .collect::<Result<Vec<_>>>()?;
    Ok(MethodSig {
        has_this: conv & 0x20 != 0,
        generic,
        ret,
        params,
    })
}

pub fn method_sig(asm: &Assembly<'_>, blob: &[u8], ctx: &Context) -> Result<MethodSig> {
    method_sig_from(asm, &mut Reader::new(blob), ctx, 0)
}

pub fn field_type(asm: &Assembly<'_>, blob: &[u8], ctx: &Context) -> Result<String> {
    let mut r = Reader::new(blob);
    if r.u8()? != 0x06 {
        return bad("not a field signature");
    }
    type_name(asm, &mut r, ctx, 0)
}

/// A property's type.
pub fn property_type(asm: &Assembly<'_>, blob: &[u8], ctx: &Context) -> Result<String> {
    let mut r = Reader::new(blob);
    if r.u8()? & 0x0F != 0x08 {
        return bad("not a property signature");
    }
    let params = count(&mut r)?;
    let ty = type_name(asm, &mut r, ctx, 0)?;
    if params == 0 {
        return Ok(ty);
    }
    let index = (0..params)
        .map(|_| type_name(asm, &mut r, ctx, 0))
        .collect::<Result<Vec<_>>>()?;
    Ok(format!("{ty} [{}]", index.join(", ")))
}

/// Local variable types (`LocalVarSig`).
pub fn locals(asm: &Assembly<'_>, blob: &[u8], ctx: &Context) -> Result<Vec<String>> {
    let mut r = Reader::new(blob);
    if r.u8()? != 0x07 {
        return bad("not a local variable signature");
    }
    (0..count(&mut r)?)
        .map(|_| type_name(asm, &mut r, ctx, 0))
        .collect()
}

/// Generic arguments of a method instantiation.
pub fn instantiation(asm: &Assembly<'_>, blob: &[u8]) -> Result<Vec<String>> {
    let mut r = Reader::new(blob);
    if r.u8()? != 0x0A {
        return bad("not a method instantiation");
    }
    (0..count(&mut r)?)
        .map(|_| type_name(asm, &mut r, &Context::default(), 0))
        .collect()
}

/// The base type's name, or nothing.
pub fn base_name(asm: &Assembly<'_>, extends: u32) -> Option<String> {
    if extends == 0 {
        return None;
    }
    coded_token(extends)
        .ok()
        .and_then(|t| asm.type_token_name(t, 0).ok())
}
