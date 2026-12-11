//! Source lines of machine code from DWARF line tables (`addr2line` on
//! `gimli`), read from the sections in place.

use gimli::{EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection};

type Reader<'d> = EndianSlice<'d, RunTimeEndian>;

pub struct Lines<'d> {
    context: addr2line::Context<Reader<'d>>,
}

impl std::fmt::Debug for Lines<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lines")
    }
}

impl<'d> Lines<'d> {
    /// The line tables of `file`, or `None` without debug information.
    pub fn load(file: &object::File<'d>) -> Result<Option<Self>, String> {
        let has_lines = file
            .section_by_name(".debug_line")
            .is_some_and(|s| s.size() > 0);
        if !has_lines {
            return Ok(None);
        }
        let endian = if file.is_little_endian() {
            RunTimeEndian::Little
        } else {
            RunTimeEndian::Big
        };
        let mut compressed = false;
        let load = |id: gimli::SectionId| -> Result<Reader<'d>, gimli::Error> {
            let data = match file.section_by_name(id.name()) {
                Some(section) => {
                    if section
                        .compressed_file_range()
                        .is_ok_and(|r| r.format != object::CompressionFormat::None)
                    {
                        compressed = true;
                    }
                    section.data().unwrap_or(&[])
                }
                None => &[],
            };
            Ok(EndianSlice::new(data, endian))
        };
        let dwarf = gimli::Dwarf::load(load).map_err(|e| e.to_string())?;
        if compressed {
            return Err("compressed debug sections are not read".into());
        }
        let context = addr2line::Context::from_dwarf(dwarf).map_err(|e| e.to_string())?;
        Ok(Some(Self { context }))
    }

    /// File and line of the instruction at `address`.
    pub fn at(&self, address: u64) -> Option<(String, u32)> {
        let location = self.context.find_location(address).ok()??;
        Some((location.file?.to_owned(), location.line?))
    }
}
