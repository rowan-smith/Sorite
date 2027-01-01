//! Reading numbers and texts from untrusted bytes.

use std::io::Read;

use crate::{MAX_EXPANDED, MAX_TEXT};

pub fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub fn le24(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at.checked_add(3)?)?;
    Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
}

pub fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// A value as one line of text: no control or direction characters, cut
/// where it is long.
pub fn plain(bytes: &[u8]) -> String {
    // A letter has at most four bytes: more is never shown.
    let cut = &bytes[..bytes.len().min(MAX_TEXT * 4 + 4)];
    let text = String::from_utf8_lossy(cut);
    let mut out = String::new();
    let text = text.trim_matches(['\0', ' ', '\n', '\r', '\t']);
    for (letters, c) in text.chars().enumerate() {
        if letters == MAX_TEXT {
            out.push('…');
            break;
        }
        let hidden = c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
        out.push(if hidden { ' ' } else { c });
    }
    out
}

/// `12.3 KiB (12,595 bytes)`.
pub fn size(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    if bytes < 1024 {
        format!("{grouped} bytes")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB ({grouped} bytes)", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB ({grouped} bytes)", bytes as f64 / 1_048_576.0)
    }
}

/// Expand zlib data, at most [`MAX_EXPANDED`].
pub fn expand(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(bytes)
        .take(MAX_EXPANDED as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| "cannot be expanded".to_owned())?;
    if out.len() > MAX_EXPANDED {
        return Err(format!(
            "expands to more than {}",
            size(MAX_EXPANDED as u64)
        ));
    }
    Ok(out)
}

/// What a colour profile calls itself, and for which colours it is.
pub fn profile(icc: &[u8]) -> String {
    let mut parts = Vec::new();
    if let Some(name) = profile_name(icc).filter(|n| !n.is_empty()) {
        parts.push(name);
    }
    if icc.get(36..40) == Some(b"acsp") {
        parts.push(plain(&icc[16..20]));
    } else {
        parts.push("damaged".into());
    }
    parts.push(size(icc.len() as u64));
    parts.join(", ")
}

/// The `desc` tag: a text (version 2) or the first of several (version 4).
fn profile_name(icc: &[u8]) -> Option<String> {
    let tags = be32(icc, 128)?.min(100) as usize;
    let at = (0..tags)
        .map(|i| 132 + i * 12)
        .find(|at| icc.get(*at..at + 4) == Some(b"desc"))?;
    let data = icc.get(be32(icc, at + 4)? as usize..)?;
    match data.get(..4)? {
        b"desc" => {
            let length = be32(data, 8)? as usize;
            Some(plain(data.get(12..12usize.checked_add(length)?)?))
        }
        b"mluc" => {
            let length = be32(data, 20)?.min(2048) as usize;
            let from = be32(data, 24)? as usize;
            let wide: Vec<u16> = data
                .get(from..from.checked_add(length)?)?
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            Some(plain(String::from_utf16_lossy(&wide).as_bytes()))
        }
        _ => None,
    }
}
