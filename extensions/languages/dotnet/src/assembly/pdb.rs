//! Portable PDB sequence points (Portable PDB v1.0): which source line
//! each IL offset came from. Read from a `.pdb` file beside the assembly
//! or from the assembly's embedded PDB; matched to the assembly by id.

use std::collections::HashMap;
use std::io::Read;

use super::metadata::{Image, Metadata, table};
use super::reader::{Reader, Result, bad};

/// One sequence point. `line` 0 marks a hidden point (compiler code with
/// no source).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequencePoint {
    pub offset: u32,
    pub document: u32,
    pub line: u32,
}

/// Sequence points of every method that has them.
#[derive(Debug, Default)]
pub struct Symbols {
    /// Document row to its path as recorded at build time.
    pub documents: HashMap<u32, String>,
    /// Method row to its points, by IL offset.
    pub methods: HashMap<u32, Vec<SequencePoint>>,
}

/// Most sequence points read from one method.
const MAX_POINTS: usize = 65_536;

/// The CodeView id of the PDB the assembly was built with (GUID + stamp).
pub fn expected_id(image: &Image<'_>) -> Option<[u8; 20]> {
    let (_, rva, size) = image
        .debug
        .iter()
        .find(|(kind, _, _)| *kind == 2)
        .copied()?;
    let data = image.slice(rva, size).ok()?;
    let mut r = Reader::new(data);
    if r.take(4).ok()? != b"RSDS" {
        return None;
    }
    let guid = r.take(16).ok()?;
    let mut id = [0u8; 20];
    id[..16].copy_from_slice(guid);
    // The stamp is the PE timestamp, which the CodeView entry does not
    // carry; only the GUID is compared.
    Some(id)
}

/// The embedded portable PDB, decompressed within `limit` bytes.
pub fn embedded(image: &Image<'_>, limit: u64) -> Result<Option<Vec<u8>>> {
    let Some((_, rva, size)) = image.debug.iter().find(|(kind, _, _)| *kind == 17).copied() else {
        return Ok(None);
    };
    let data = image.slice(rva, size)?;
    let mut r = Reader::new(data);
    if r.take(4)? != b"MPDB" {
        return bad("the embedded PDB has no signature");
    }
    let expanded = u64::from(r.u32()?);
    if expanded > limit {
        return bad("the embedded PDB is larger than allowed");
    }
    let compressed = r.take(r.remaining())?;
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(compressed)
        .take(limit)
        .read_to_end(&mut out)
        .or_else(|_| bad("the embedded PDB cannot be decompressed"))?;
    Ok(Some(out))
}

/// Read a portable PDB. `expected`: the id the assembly names, when known;
/// a PDB with another id is refused (it belongs to another build).
pub fn read(bytes: &[u8], expected: Option<[u8; 20]>) -> Result<Symbols> {
    let md = Metadata::parse(bytes, None)?;
    let Some(id) = md.pdb_id else {
        return bad("not a portable PDB (no #Pdb stream)");
    };
    if let Some(expected) = expected
        && expected[..16] != id[..16]
    {
        return bad("the PDB belongs to another build of this assembly");
    }
    let mut symbols = Symbols::default();
    for rid in 1..=md.rows[table::DOCUMENT] {
        symbols
            .documents
            .insert(rid, document_name(&md, md.get(table::DOCUMENT, rid, 0)?)?);
    }
    for rid in 1..=md.rows[table::METHOD_DEBUG_INFORMATION] {
        let document = md.get(table::METHOD_DEBUG_INFORMATION, rid, 0)?;
        let blob = md.blob(md.get(table::METHOD_DEBUG_INFORMATION, rid, 1)?)?;
        if blob.is_empty() {
            continue;
        }
        let points = sequence_points(blob, document)?;
        if !points.is_empty() {
            symbols.methods.insert(rid, points);
        }
    }
    Ok(symbols)
}

fn document_name(md: &Metadata<'_>, blob: u32) -> Result<String> {
    let mut r = Reader::new(md.blob(blob)?);
    let separator = r.u8()?;
    let mut parts = Vec::new();
    while !r.is_empty() {
        if parts.len() > 256 {
            return bad("a document name has too many parts");
        }
        let part = md.blob(r.compressed()?)?;
        parts.push(String::from_utf8_lossy(part).into_owned());
    }
    Ok(if separator == 0 {
        parts.concat()
    } else {
        parts.join(&char::from(separator).to_string())
    })
}

/// Decode a sequence points blob (Portable PDB spec, "SequencePoints
/// Blob").
fn sequence_points(blob: &[u8], document: u32) -> Result<Vec<SequencePoint>> {
    let mut r = Reader::new(blob);
    r.compressed()?; // local signature
    let mut document = if document == 0 {
        r.compressed()?
    } else {
        document
    };
    let mut out = Vec::new();
    let mut offset: u32 = 0;
    let mut start_line: Option<i64> = None;
    let mut start_column: i64 = 0;
    let mut first = true;
    while !r.is_empty() {
        if out.len() >= MAX_POINTS {
            return bad("a method has too many sequence points");
        }
        let delta = r.compressed()?;
        if delta == 0 && !first {
            document = r.compressed()?;
            continue;
        }
        offset = if first {
            delta
        } else {
            offset
                .checked_add(delta)
                .ok_or_else(|| super::reader::Malformed("an IL offset overflows".into()))?
        };
        first = false;
        let lines = r.compressed()?;
        let columns = if lines == 0 {
            i64::from(r.compressed()?)
        } else {
            i64::from(r.compressed_signed()?)
        };
        if lines == 0 && columns == 0 {
            out.push(SequencePoint {
                offset,
                document,
                line: 0,
            });
            continue;
        }
        let line = match start_line {
            None => {
                let line = i64::from(r.compressed()?);
                start_column = i64::from(r.compressed()?);
                line
            }
            Some(previous) => {
                let line = previous + i64::from(r.compressed_signed()?);
                start_column += i64::from(r.compressed_signed()?);
                line
            }
        };
        if !(1..=i64::from(u32::MAX >> 1)).contains(&line) || start_column < 0 {
            return bad("a sequence point is out of range");
        }
        start_line = Some(line);
        out.push(SequencePoint {
            offset,
            document,
            line: line as u32,
        });
    }
    Ok(out)
}
