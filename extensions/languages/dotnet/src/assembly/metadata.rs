//! PE/COFF image, CLI header and ECMA-335 metadata (streams and tables),
//! for assemblies and portable PDBs. Read only, from bytes; nothing is
//! loaded or run.

use super::reader::{Reader, Result, bad};

/// Table ids (ECMA-335 II.22, Portable PDB).
pub mod table {
    pub const MODULE: usize = 0x00;
    pub const TYPE_REF: usize = 0x01;
    pub const TYPE_DEF: usize = 0x02;
    pub const FIELD: usize = 0x04;
    pub const METHOD_DEF: usize = 0x06;
    pub const PARAM: usize = 0x08;
    pub const INTERFACE_IMPL: usize = 0x09;
    pub const MEMBER_REF: usize = 0x0A;
    pub const STAND_ALONE_SIG: usize = 0x11;
    pub const PROPERTY_MAP: usize = 0x15;
    pub const PROPERTY: usize = 0x17;
    pub const MODULE_REF: usize = 0x1A;
    pub const TYPE_SPEC: usize = 0x1B;
    pub const ASSEMBLY: usize = 0x20;
    pub const ASSEMBLY_REF: usize = 0x23;
    pub const NESTED_CLASS: usize = 0x29;
    pub const GENERIC_PARAM: usize = 0x2A;
    pub const METHOD_SPEC: usize = 0x2B;
    pub const DOCUMENT: usize = 0x30;
    pub const METHOD_DEBUG_INFORMATION: usize = 0x31;
}

/// Coded index kinds (II.24.2.6).
#[derive(Debug, Clone, Copy)]
enum Coded {
    TypeDefOrRef,
    HasConstant,
    HasCustomAttribute,
    HasFieldMarshal,
    HasDeclSecurity,
    MemberRefParent,
    HasSemantics,
    MethodDefOrRef,
    MemberForwarded,
    Implementation,
    CustomAttributeType,
    ResolutionScope,
    TypeOrMethodDef,
    HasCustomDebugInformation,
}

const NONE: usize = usize::MAX;

impl Coded {
    fn tables(self) -> (u32, &'static [usize]) {
        match self {
            Coded::TypeDefOrRef => (2, &[0x02, 0x01, 0x1B]),
            Coded::HasConstant => (2, &[0x04, 0x08, 0x17]),
            Coded::HasCustomAttribute => (
                5,
                &[
                    0x06, 0x04, 0x01, 0x02, 0x08, 0x09, 0x0A, 0x00, 0x0E, 0x17, 0x14, 0x11, 0x1A,
                    0x1B, 0x20, 0x23, 0x26, 0x27, 0x28, 0x2A, 0x2C, 0x2B,
                ],
            ),
            Coded::HasFieldMarshal => (1, &[0x04, 0x08]),
            Coded::HasDeclSecurity => (2, &[0x02, 0x06, 0x20]),
            Coded::MemberRefParent => (3, &[0x02, 0x01, 0x1A, 0x06, 0x1B]),
            Coded::HasSemantics => (1, &[0x14, 0x17]),
            Coded::MethodDefOrRef => (1, &[0x06, 0x0A]),
            Coded::MemberForwarded => (1, &[0x04, 0x06]),
            Coded::Implementation => (2, &[0x26, 0x23, 0x27]),
            Coded::CustomAttributeType => (3, &[NONE, NONE, 0x06, 0x0A, NONE]),
            Coded::ResolutionScope => (2, &[0x00, 0x1A, 0x23, 0x01]),
            Coded::TypeOrMethodDef => (1, &[0x02, 0x06]),
            Coded::HasCustomDebugInformation => (
                5,
                &[
                    0x06, 0x04, 0x01, 0x02, 0x08, 0x09, 0x0A, 0x00, 0x0E, 0x17, 0x14, 0x11, 0x1A,
                    0x1B, 0x20, 0x23, 0x26, 0x27, 0x28, 0x2A, 0x2C, 0x2B, 0x30, 0x32, 0x33, 0x34,
                    0x35,
                ],
            ),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Col {
    U16,
    U32,
    Str,
    Guid,
    Blob,
    Table(usize),
    Coded(Coded),
}

use Coded as C;
use Col::{Blob, Guid, Str, Table, U16, U32};

/// Column layout of every table id (`None`: not a known table).
fn schema(id: usize) -> Option<&'static [Col]> {
    Some(match id {
        0x00 => &[U16, Str, Guid, Guid, Guid],
        0x01 => &[Col::Coded(C::ResolutionScope), Str, Str],
        0x02 => &[
            U32,
            Str,
            Str,
            Col::Coded(C::TypeDefOrRef),
            Table(0x04),
            Table(0x06),
        ],
        0x03 => &[Table(0x04)],
        0x04 => &[U16, Str, Blob],
        0x05 => &[Table(0x06)],
        0x06 => &[U32, U16, U16, Str, Blob, Table(0x08)],
        0x07 => &[Table(0x08)],
        0x08 => &[U16, U16, Str],
        0x09 => &[Table(0x02), Col::Coded(C::TypeDefOrRef)],
        0x0A => &[Col::Coded(C::MemberRefParent), Str, Blob],
        0x0B => &[U16, Col::Coded(C::HasConstant), Blob],
        0x0C => &[
            Col::Coded(C::HasCustomAttribute),
            Col::Coded(C::CustomAttributeType),
            Blob,
        ],
        0x0D => &[Col::Coded(C::HasFieldMarshal), Blob],
        0x0E => &[U16, Col::Coded(C::HasDeclSecurity), Blob],
        0x0F => &[U16, U32, Table(0x02)],
        0x10 => &[U32, Table(0x04)],
        0x11 => &[Blob],
        0x12 => &[Table(0x02), Table(0x14)],
        0x13 => &[Table(0x14)],
        0x14 => &[U16, Str, Col::Coded(C::TypeDefOrRef)],
        0x15 => &[Table(0x02), Table(0x17)],
        0x16 => &[Table(0x17)],
        0x17 => &[U16, Str, Blob],
        0x18 => &[U16, Table(0x06), Col::Coded(C::HasSemantics)],
        0x19 => &[
            Table(0x02),
            Col::Coded(C::MethodDefOrRef),
            Col::Coded(C::MethodDefOrRef),
        ],
        0x1A => &[Str],
        0x1B => &[Blob],
        0x1C => &[U16, Col::Coded(C::MemberForwarded), Str, Table(0x1A)],
        0x1D => &[U32, Table(0x04)],
        0x1E => &[U32, U32],
        0x1F => &[U32],
        0x20 => &[U32, U16, U16, U16, U16, U32, Blob, Str, Str],
        0x21 => &[U32],
        0x22 => &[U32, U32, U32],
        0x23 => &[U16, U16, U16, U16, U32, Blob, Str, Str, Blob],
        0x24 => &[U32, Table(0x23)],
        0x25 => &[U32, U32, U32, Table(0x23)],
        0x26 => &[U32, Str, Blob],
        0x27 => &[U32, U32, Str, Str, Col::Coded(C::Implementation)],
        0x28 => &[U32, U32, Str, Col::Coded(C::Implementation)],
        0x29 => &[Table(0x02), Table(0x02)],
        0x2A => &[U16, U16, Col::Coded(C::TypeOrMethodDef), Str],
        0x2B => &[Col::Coded(C::MethodDefOrRef), Blob],
        0x2C => &[Table(0x2A), Col::Coded(C::TypeDefOrRef)],
        0x30 => &[Blob, Guid, Blob, Guid],
        0x31 => &[Table(0x30), Blob],
        0x32 => &[Table(0x06), Table(0x35), Table(0x33), Table(0x34), U32, U32],
        0x33 => &[U16, U16, Str],
        0x34 => &[Str, Blob],
        0x35 => &[Table(0x35), Blob],
        0x36 => &[Table(0x06), Table(0x06)],
        0x37 => &[Col::Coded(C::HasCustomDebugInformation), Guid, Blob],
        _ => return None,
    })
}

/// Most rows read from one table (bounds hostile row counts).
pub const MAX_ROWS: u32 = 1 << 24;

#[derive(Debug, Clone, Copy)]
struct Section {
    va: u32,
    vsize: u32,
    raw: u32,
    raw_size: u32,
}

/// A PE image with a CLI header.
#[derive(Debug)]
pub struct Image<'a> {
    bytes: &'a [u8],
    sections: Vec<Section>,
    pub metadata_rva: u32,
    pub metadata_size: u32,
    pub entry_point: u32,
    pub cli_flags: u32,
    /// Debug directory entries: (type, data RVA, size).
    pub debug: Vec<(u32, u32, u32)>,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        if r.take(2)? != b"MZ" {
            return bad("not a Windows executable or library (no MZ header)");
        }
        let pe = Reader::at(bytes, 0x3C)?.u32()? as usize;
        let mut r = Reader::at(bytes, pe)?;
        if r.take(4)? != b"PE\0\0" {
            return bad("no PE signature");
        }
        r.skip(2)?; // machine
        let sections = usize::from(r.u16()?);
        if sections > 96 {
            return bad("too many sections");
        }
        r.skip(12)?;
        let optional_size = usize::from(r.u16()?);
        r.skip(2)?;
        let optional = r.pos();
        let magic = r.u16()?;
        let directories = match magic {
            0x10B => optional + 96,
            0x20B => optional + 112,
            _ => return bad("unknown optional header"),
        };
        let mut d = Reader::at(bytes, directories - 4)?;
        let count = d.u32()? as usize;
        let dir = |index: usize| -> Result<(u32, u32)> {
            if index >= count.min(16) {
                return Ok((0, 0));
            }
            let mut r = Reader::at(bytes, directories + index * 8)?;
            Ok((r.u32()?, r.u32()?))
        };
        let (cli_rva, _) = dir(14)?;
        let (debug_rva, debug_size) = dir(6)?;
        let mut table = Reader::at(bytes, optional + optional_size)?;
        let mut list = Vec::with_capacity(sections);
        for _ in 0..sections {
            table.skip(8)?;
            let vsize = table.u32()?;
            let va = table.u32()?;
            let raw_size = table.u32()?;
            let raw = table.u32()?;
            table.skip(16)?;
            list.push(Section {
                va,
                vsize,
                raw,
                raw_size,
            });
        }
        let mut image = Image {
            bytes,
            sections: list,
            metadata_rva: 0,
            metadata_size: 0,
            entry_point: 0,
            cli_flags: 0,
            debug: Vec::new(),
        };
        if cli_rva == 0 {
            return bad("not a .NET assembly (no CLI header)");
        }
        let mut cli = image.reader(cli_rva)?;
        cli.skip(8)?; // cb, runtime version
        image.metadata_rva = cli.u32()?;
        image.metadata_size = cli.u32()?;
        image.cli_flags = cli.u32()?;
        image.entry_point = cli.u32()?;
        if debug_rva != 0 && debug_size > 0 {
            let mut r = image.reader(debug_rva)?;
            for _ in 0..(debug_size / 28).min(16) {
                r.skip(12)?;
                let kind = r.u32()?;
                let size = r.u32()?;
                let rva = r.u32()?;
                r.skip(4)?;
                image.debug.push((kind, rva, size));
            }
        }
        Ok(image)
    }

    /// The file offset of `rva`.
    pub fn offset(&self, rva: u32) -> Result<usize> {
        self.sections
            .iter()
            .find(|s| rva >= s.va && rva - s.va < s.vsize.max(s.raw_size))
            .and_then(|s| {
                let delta = rva - s.va;
                (delta < s.raw_size).then(|| s.raw as usize + delta as usize)
            })
            .filter(|o| *o <= self.bytes.len())
            .ok_or_else(|| super::reader::Malformed(format!("RVA {rva:#x} is outside the file")))
    }

    /// A reader at `rva`, bounded by its section's data.
    pub fn reader(&self, rva: u32) -> Result<Reader<'a>> {
        let start = self.offset(rva)?;
        let section = self
            .sections
            .iter()
            .find(|s| rva >= s.va && rva - s.va < s.raw_size)
            .ok_or_else(|| super::reader::Malformed("RVA outside the sections".into()))?;
        let end = (section.raw as usize + section.raw_size as usize).min(self.bytes.len());
        Reader::at(&self.bytes[..end], start)
    }

    pub fn slice(&self, rva: u32, len: u32) -> Result<&'a [u8]> {
        self.reader(rva)?.take(len as usize)
    }

    pub fn metadata(&self) -> Result<Metadata<'a>> {
        Metadata::parse(self.slice(self.metadata_rva, self.metadata_size)?, None)
    }
}

/// The streams and tables of one metadata root.
#[derive(Debug)]
pub struct Metadata<'a> {
    pub version: String,
    strings: &'a [u8],
    blob: &'a [u8],
    guid: &'a [u8],
    us: &'a [u8],
    /// Rows of each table present here.
    pub rows: [u32; 64],
    offsets: [usize; 64],
    row_size: [usize; 64],
    widths: Vec<Vec<usize>>,
    data: &'a [u8],
    /// Portable PDB only: the `#Pdb` stream's entry point and the row
    /// counts of the assembly's tables.
    pub pdb_entry_point: Option<u32>,
    /// Portable PDB only: its id (GUID and stamp), matched against the
    /// assembly's CodeView entry.
    pub pdb_id: Option<[u8; 20]>,
}

impl<'a> Metadata<'a> {
    /// `external`: row counts of tables kept in another file (a portable
    /// PDB refers to its assembly's tables).
    pub fn parse(bytes: &'a [u8], external: Option<&[u32; 64]>) -> Result<Self> {
        let mut r = Reader::new(bytes);
        if r.u32()? != 0x424A_5342 {
            return bad("no metadata signature (BSJB)");
        }
        r.skip(8)?;
        let length = r.u32()? as usize;
        if length > 256 {
            return bad("the metadata version string is too long");
        }
        let version_bytes = r.take(length)?;
        let version = String::from_utf8_lossy(version_bytes)
            .trim_end_matches('\0')
            .to_owned();
        r.skip(2)?;
        let streams = r.u16()?;
        if streams > 16 {
            return bad("too many metadata streams");
        }
        let mut tables_stream = None;
        let mut md = Metadata {
            version,
            strings: &[],
            blob: &[],
            guid: &[],
            us: &[],
            rows: [0; 64],
            offsets: [0; 64],
            row_size: [0; 64],
            widths: vec![Vec::new(); 64],
            data: &[],
            pdb_entry_point: None,
            pdb_id: None,
        };
        let mut external_rows = external.copied();
        for _ in 0..streams {
            let offset = r.u32()? as usize;
            let size = r.u32()? as usize;
            let name = r.padded_name(32)?;
            let data = Reader::at(bytes, offset)?.take(size)?;
            match name.as_str() {
                "#Strings" => md.strings = data,
                "#Blob" => md.blob = data,
                "#GUID" => md.guid = data,
                "#US" => md.us = data,
                "#~" => tables_stream = Some(data),
                "#-" => {
                    return bad("uncompressed metadata (edit and continue) is not read");
                }
                "#Pdb" => {
                    let mut p = Reader::new(data);
                    let mut id = [0u8; 20];
                    id.copy_from_slice(p.take(20)?);
                    md.pdb_id = Some(id);
                    md.pdb_entry_point = Some(p.u32()?);
                    let referenced = p.u64()?;
                    let mut counts = [0u32; 64];
                    for (id, count) in counts.iter_mut().enumerate() {
                        if referenced & (1 << id) != 0 {
                            *count = p.u32()?;
                        }
                    }
                    external_rows = Some(counts);
                }
                _ => {}
            }
        }
        let tables = tables_stream
            .ok_or_else(|| super::reader::Malformed("the metadata has no table stream".into()))?;
        md.read_tables(tables, external_rows.as_ref())?;
        Ok(md)
    }

    fn read_tables(&mut self, bytes: &'a [u8], external: Option<&[u32; 64]>) -> Result<()> {
        let mut r = Reader::new(bytes);
        r.skip(6)?;
        let heaps = r.u8()?;
        r.skip(1)?;
        let valid = r.u64()?;
        r.skip(8)?; // sorted
        for id in 0..64 {
            if valid & (1 << id) != 0 {
                if schema(id).is_none() {
                    return bad(format!("unknown metadata table {id:#x}"));
                }
                let rows = r.u32()?;
                if rows > MAX_ROWS {
                    return bad("a metadata table is too large");
                }
                self.rows[id] = rows;
            }
        }
        if heaps & 0x40 != 0 {
            r.skip(4)?;
        }
        // Index sizes count rows here and in the file referred to.
        let mut sizing = self.rows;
        if let Some(external) = external {
            for (id, count) in external.iter().enumerate() {
                sizing[id] = sizing[id].max(*count);
            }
        }
        let width = |col: Col| -> usize {
            match col {
                U16 => 2,
                U32 => 4,
                Str => {
                    if heaps & 1 != 0 {
                        4
                    } else {
                        2
                    }
                }
                Guid => {
                    if heaps & 2 != 0 {
                        4
                    } else {
                        2
                    }
                }
                Blob => {
                    if heaps & 4 != 0 {
                        4
                    } else {
                        2
                    }
                }
                Table(t) => {
                    if sizing[t] > 0xFFFF {
                        4
                    } else {
                        2
                    }
                }
                Col::Coded(kind) => {
                    let (bits, tables) = kind.tables();
                    let max = tables
                        .iter()
                        .filter(|t| **t != NONE)
                        .map(|t| sizing[*t])
                        .max()
                        .unwrap_or(0);
                    if max >= 1 << (16 - bits) { 4 } else { 2 }
                }
            }
        };
        let mut offset = r.pos();
        for id in 0..64 {
            if self.rows[id] == 0 {
                continue;
            }
            let widths: Vec<usize> = schema(id)
                .expect("checked")
                .iter()
                .map(|c| width(*c))
                .collect();
            let size: usize = widths.iter().sum();
            self.widths[id] = widths;
            self.row_size[id] = size;
            self.offsets[id] = offset;
            offset = size
                .checked_mul(self.rows[id] as usize)
                .and_then(|n| n.checked_add(offset))
                .ok_or_else(|| super::reader::Malformed("tables overflow".into()))?;
        }
        if offset > bytes.len() {
            return bad("the metadata tables end early");
        }
        self.data = bytes;
        Ok(())
    }

    /// Column `col` of row `rid` (1-based) of `table`.
    pub fn get(&self, table: usize, rid: u32, col: usize) -> Result<u32> {
        if rid == 0 || rid > self.rows[table] {
            return bad(format!("row {rid} of table {table:#x} does not exist"));
        }
        let widths = &self.widths[table];
        let width = *widths
            .get(col)
            .ok_or_else(|| super::reader::Malformed("no such column".into()))?;
        let start = self.offsets[table]
            + (rid as usize - 1) * self.row_size[table]
            + widths[..col].iter().sum::<usize>();
        Reader::at(self.data, start)?.index(width == 4)
    }

    pub fn string(&self, index: u32) -> Result<&'a str> {
        let start = index as usize;
        if start >= self.strings.len() {
            return if start == 0 {
                Ok("")
            } else {
                bad("a string index is out of range")
            };
        }
        let rest = &self.strings[start..];
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        std::str::from_utf8(&rest[..end]).or_else(|_| bad("a name is not UTF-8"))
    }

    pub fn blob(&self, index: u32) -> Result<&'a [u8]> {
        if index == 0 {
            return Ok(&[]);
        }
        let mut r = Reader::at(self.blob, index as usize)?;
        let len = r.compressed()? as usize;
        r.take(len)
    }

    pub fn guid(&self, index: u32) -> Result<[u8; 16]> {
        if index == 0 {
            return Ok([0; 16]);
        }
        let bytes = Reader::at(self.guid, (index as usize - 1) * 16)?.take(16)?;
        let mut out = [0; 16];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    /// A user string (`ldstr`), from `#US`.
    pub fn user_string(&self, index: u32) -> Result<String> {
        let mut r = Reader::at(self.us, index as usize)?;
        let len = r.compressed()? as usize;
        let bytes = r.take(len)?;
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }

    /// Decode a coded index value into (table, row).
    pub fn decode(kind: CodedKind, value: u32) -> Option<(usize, u32)> {
        let (bits, tables) = kind.0.tables();
        let tag = (value & ((1 << bits) - 1)) as usize;
        let table = *tables.get(tag)?;
        (table != NONE).then_some((table, value >> bits))
    }
}

/// A coded index kind, for [`Metadata::decode`].
#[derive(Debug, Clone, Copy)]
pub struct CodedKind(Coded);

impl CodedKind {
    pub const TYPE_DEF_OR_REF: CodedKind = CodedKind(Coded::TypeDefOrRef);
    pub const MEMBER_REF_PARENT: CodedKind = CodedKind(Coded::MemberRefParent);
    pub const RESOLUTION_SCOPE: CodedKind = CodedKind(Coded::ResolutionScope);
    pub const METHOD_DEF_OR_REF: CodedKind = CodedKind(Coded::MethodDefOrRef);
}
