//! The container of a font: its tables by name, from a TrueType or
//! OpenType file, one font of a collection, or a WOFF file.

use std::io::Read;

use ide_artifacts::{ArtifactError, Budget};

pub fn be16(b: &[u8], at: usize) -> Option<u16> {
    let two = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes(two.try_into().ok()?))
}

pub fn bi16(b: &[u8], at: usize) -> Option<i16> {
    be16(b, at).map(|v| v as i16)
}

pub fn be24(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at.checked_add(3)?)?;
    Some(u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]))
}

pub fn be32(b: &[u8], at: usize) -> Option<u32> {
    let four = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(four.try_into().ok()?))
}

/// A number with 16 bits behind the point.
pub fn fixed(b: &[u8], at: usize) -> Option<f32> {
    be32(b, at).map(|v| (f64::from(v as i32) / 65_536.0) as f32)
}

pub type Tag = [u8; 4];

/// A tag as text: what is no letter is shown as `?`.
pub fn tag_text(tag: Tag) -> String {
    let shown = |b: &u8| match b {
        b' '..=b'~' => char::from(*b),
        _ => '?',
    };
    tag.iter().map(shown).collect::<String>().trim().to_owned()
}

/// Most tables of one font.
const MAX_TABLES: usize = 256;
/// Most fonts of one collection that are read.
pub const MAX_FONTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Plain,
    Collection,
    Woff,
    Woff2,
}

impl Container {
    pub fn of(head: &[u8]) -> Option<Self> {
        match head.get(..4)? {
            [0, 1, 0, 0] | b"OTTO" | b"true" => Some(Self::Plain),
            b"ttcf" => Some(Self::Collection),
            b"wOFF" => Some(Self::Woff),
            b"wOF2" => Some(Self::Woff2),
            _ => None,
        }
    }
}

/// Where the fonts of a collection begin, and how many there are.
pub fn collection(data: &[u8]) -> Option<(Vec<usize>, usize)> {
    let count = be32(data, 8)? as usize;
    let starts = (0..count.min(MAX_FONTS)).map_while(|i| Some(be32(data, 12 + i * 4)? as usize));
    Some((starts.collect(), count))
}

/// The tables of one font, as they lie in the file.
#[derive(Debug, Clone)]
pub struct Tables<'a> {
    data: &'a [u8],
    /// Name, start and length; only those that lie within the file.
    list: Vec<(Tag, usize, usize)>,
    /// Tables whose place lies outside the file.
    pub missing: Vec<Tag>,
    pub flavour: Tag,
}

impl<'a> Tables<'a> {
    pub fn read(data: &'a [u8], start: usize) -> Option<Self> {
        let flavour: Tag = data.get(start..start.checked_add(4)?)?.try_into().ok()?;
        let count = usize::from(be16(data, start + 4)?);
        let mut out = Self {
            data,
            list: Vec::new(),
            missing: Vec::new(),
            flavour,
        };
        for i in 0..count.min(MAX_TABLES) {
            let at = start + 12 + i * 16;
            let Some(record) = data.get(at..at + 16) else {
                break;
            };
            let tag: Tag = record[..4].try_into().ok()?;
            let (from, len) = (be32(record, 8)? as usize, be32(record, 12)? as usize);
            if from.checked_add(len).is_some_and(|end| end <= data.len()) {
                out.list.push((tag, from, len));
            } else {
                out.missing.push(tag);
            }
        }
        Some(out)
    }

    pub fn get(&self, tag: &Tag) -> Option<&'a [u8]> {
        let (_, from, len) = self.list.iter().find(|(t, _, _)| t == tag)?;
        self.data.get(*from..from + len)
    }

    pub fn has(&self, tag: &Tag) -> bool {
        self.list.iter().any(|(t, _, _)| t == tag)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Tag, usize)> {
        self.list.iter().map(|(tag, _, len)| (*tag, *len))
    }
}

/// The list of tables of a new font: what comes before the first table.
fn header(flavour: &[u8], count: usize) -> Vec<u8> {
    let mut out = flavour.to_vec();
    // What a reader may use to search the list; no reader here does.
    let power = count.max(1).ilog2() as u16;
    let range = 16u16 << power;
    let rest = (count as u16 * 16).wrapping_sub(range);
    for value in [count as u16, range, power, rest] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    out
}

/// One font of a collection as a file of its own. Fonts of a collection
/// may share tables, so this is a copy.
pub fn alone(tables: &Tables<'_>, limit: u64) -> Result<Vec<u8>, ArtifactError> {
    let count = tables.list.len();
    let mut at = 12 + count * 16;
    let mut out = header(&tables.flavour, count);
    for (tag, _, len) in &tables.list {
        out.extend_from_slice(tag);
        // No reader here asks for the checksum.
        for value in [0, at as u32, *len as u32] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        at += len.next_multiple_of(4);
        // Tables may name the same bytes again and again.
        if at as u64 > limit {
            return Err(too_large(limit));
        }
    }
    for (_, from, len) in &tables.list {
        out.extend_from_slice(&tables.data[*from..from + len]);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Ok(out)
}

fn too_large(limit: u64) -> ArtifactError {
    let mib = limit / 1024 / 1024;
    ArtifactError::Limit(format!("the font is larger than {mib} MiB unpacked"))
}

fn damaged(why: &str) -> ArtifactError {
    ArtifactError::Malformed(why.to_owned())
}

/// The plain font that a WOFF file holds: each table is packed by itself.
/// At most `limit` bytes.
pub fn unpack_woff(data: &[u8], limit: u64, budget: &Budget) -> Result<Vec<u8>, ArtifactError> {
    let short = || damaged("the file ends within its list of tables");
    let flavour = data.get(4..8).ok_or_else(short)?;
    let count = usize::from(be16(data, 12).ok_or_else(short)?);
    if count == 0 || count > MAX_TABLES {
        return Err(damaged(&format!("it lists {count} tables")));
    }
    let mut out = header(flavour, count);
    let mut body: Vec<u8> = Vec::new();
    let start = 12 + count * 16;
    for i in 0..count {
        budget.check()?;
        let record = data.get(44 + i * 20..64 + i * 20).ok_or_else(short)?;
        let field = |n: usize| be32(record, n * 4).unwrap_or_default();
        let (from, packed, len) = (field(1) as usize, field(2) as usize, field(3) as usize);
        let name = tag_text(record[..4].try_into().unwrap_or_default());
        if (start + body.len() + len) as u64 > limit {
            return Err(too_large(limit));
        }
        let bytes = from
            .checked_add(packed)
            .and_then(|end| data.get(from..end))
            .ok_or_else(|| damaged(&format!("the table {name} lies outside the file")))?;
        let at = body.len();
        if packed < len {
            flate2::read::ZlibDecoder::new(bytes)
                .take(len as u64 + 1)
                .read_to_end(&mut body)
                .map_err(|_| damaged(&format!("the table {name} cannot be unpacked")))?;
        } else {
            body.extend_from_slice(bytes);
        }
        if body.len() - at != len {
            return Err(damaged(&format!("the table {name} has another length")));
        }
        out.extend_from_slice(&record[..4]);
        for value in [field(4), (start + at) as u32, len as u32] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        // Tables begin at a multiple of four.
        body.resize(body.len().next_multiple_of(4), 0);
    }
    out.extend_from_slice(&body);
    Ok(out)
}
