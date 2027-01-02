//! What a program or library spends its bytes on (Binary Explorer,
//! P4E-012): its sections, and the symbols in them by the crate or
//! namespace that their name begins with. Nothing of the file is run.
//!
//! Sizes are bytes in the file. They come from the symbol table alone: a
//! byte that no symbol covers is counted as such, never given to a
//! neighbour. Only headers and tables are read, so a file may be much
//! larger than what inspection takes.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use object::read::{ReadCache, ReadRef};
use object::{Object, ObjectKind, ObjectSection, ObjectSymbol, SectionKind, SymbolKind};

use crate::names;

mod compare;
mod facts;
mod group;

pub use compare::{Change, Difference, compare};
pub use group::NO_GROUP;

/// Symbols read; the rest count as covered by none, and the result says so.
pub const MAX_SYMBOLS: usize = 2_000_000;
/// Sections read.
pub const MAX_SECTIONS: usize = 4_096;
/// Largest file.
pub const MAX_FILE: u64 = 8 * 1024 * 1024 * 1024;
const MAX_NAME: usize = 1_024;
/// Bytes of all names together.
const MAX_NAMES: usize = 256 * 1024 * 1024;

/// What a section is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Use {
    Code,
    Data,
    /// Takes room in memory and none in the file.
    Zeroed,
    Debug,
    /// Symbols, relocations, notes.
    Other,
}

impl Use {
    pub fn label(self) -> &'static str {
        match self {
            Use::Code => "code",
            Use::Data => "data",
            Use::Zeroed => "zeroed memory",
            Use::Debug => "debug information",
            Use::Other => "tables and notes",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub holds: Use,
    /// Bytes in the file.
    pub file: u64,
    /// Where they begin in the file.
    pub offset: u64,
    /// Where they are in memory, or what symbols count from.
    pub address: u64,
    /// Bytes in memory; 0 for what is not loaded.
    pub memory: u64,
    /// Bytes in the file that symbols cover.
    pub named: u64,
    /// The file's own number of it.
    pub index: usize,
}

/// Where the names come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Names {
    /// The symbol table.
    Symbols,
    /// Only what other files may use: the file is stripped.
    Exported,
    None,
}

/// A crate or namespace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// Bytes of code in the file.
    pub code: u64,
    /// Bytes of data in the file.
    pub data: u64,
    /// How many functions and pieces of data.
    pub items: usize,
}

/// A function or a piece of data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Demangled.
    pub name: String,
    /// Index in [`Sizes::groups`].
    pub group: u32,
    /// Index in [`Sizes::sections`].
    pub section: u32,
    pub address: u64,
    /// Bytes in the file.
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sizes {
    pub format: String,
    pub architecture: String,
    pub kind: &'static str,
    pub file: u64,
    /// Name and value: libraries it needs, its build id, its protections.
    pub facts: Vec<(&'static str, String)>,
    pub sections: Vec<Section>,
    pub names: Names,
    /// The sizes of functions are where the next one begins: the format
    /// does not record them.
    pub inferred: bool,
    /// Crates and namespaces, largest first.
    pub groups: Vec<Group>,
    /// Largest first.
    pub items: Vec<Item>,
    /// A limit was reached: some symbols are not in `items`.
    pub cut: bool,
}

impl Sizes {
    /// Bytes of the file in no section: headers, and gaps for alignment.
    pub fn outside(&self) -> u64 {
        let all: u64 = self.sections.iter().map(|s| s.file).sum();
        self.file.saturating_sub(all)
    }

    /// Bytes of code and data in the file that no symbol covers.
    pub fn unnamed(&self) -> u64 {
        let loaded = self.sections.iter();
        let loaded = loaded.filter(|s| matches!(s.holds, Use::Code | Use::Data));
        loaded.map(|s| s.file.saturating_sub(s.named)).sum()
    }
}

impl Sizes {
    /// The disassembly of a function, as the inspector of files names it.
    /// `None` for data.
    pub fn disassembly(&self, item: &Item) -> Option<String> {
        let section = &self.sections[item.section as usize];
        let code = section.holds == Use::Code && self.names != Names::None;
        code.then(|| crate::disassembly_key(section.index, item.address))
    }

    /// Where the bytes of a function or a piece of data begin in the file.
    /// `None` for what is only in memory.
    pub fn place(&self, item: &Item) -> Option<u64> {
        let section = &self.sections[item.section as usize];
        let into = item.address.checked_sub(section.address)?;
        (item.size > 0 && into < section.file).then(|| section.offset.checked_add(into))?
    }
}

/// Why there is no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    /// A sentence.
    Cannot(String),
}

fn cannot(e: impl std::fmt::Display) -> Failure {
    Failure::Cannot(format!("The file cannot be read: {e}."))
}

/// Read `file`. `stop` is asked now and then, and ends the work.
pub fn sizes<R: Read + Seek>(mut file: R, stop: &dyn Fn() -> bool) -> Result<Sizes, Failure> {
    let len = file.seek(SeekFrom::End(0)).map_err(cannot)?;
    if len > MAX_FILE {
        return Err(Failure::Cannot("The file is larger than 8 GiB.".into()));
    }
    let cache = ReadCache::new(Blocks::new(file));
    let kind = object::FileKind::parse(&cache);
    match kind {
        Ok(object::FileKind::Archive) => {
            return Err(Failure::Cannot(
                "This is a static library. Choose the program or shared library that was linked with it.".into(),
            ));
        }
        Ok(object::FileKind::MachOFat32 | object::FileKind::MachOFat64) => {
            return Err(Failure::Cannot(
                "This file holds programs for several processors. Take one out first, for example with lipo.".into(),
            ));
        }
        Ok(_) => {}
        Err(_) => {
            return Err(Failure::Cannot(
                "This is no program or library that Sorite can read (ELF, Mach-O or PE).".into(),
            ));
        }
    }
    let parsed = object::File::parse(&cache).map_err(cannot)?;
    read(&parsed, len, stop)
}

pub(crate) fn format_name(format: object::BinaryFormat) -> String {
    use object::BinaryFormat as F;
    match format {
        F::Elf => "ELF".into(),
        F::Pe => "PE".into(),
        F::Coff => "COFF".into(),
        F::MachO => "Mach-O".into(),
        other => format!("{other:?}"),
    }
}

pub(crate) fn architecture_name(architecture: object::Architecture) -> String {
    use object::Architecture as A;
    match architecture {
        A::X86_64 => "x86-64".into(),
        A::I386 => "x86".into(),
        A::Aarch64 => "ARM64".into(),
        A::Arm => "ARM".into(),
        A::Riscv64 => "RISC-V 64".into(),
        other => format!("{other:?}"),
    }
}

/// A symbol before its bytes are settled.
struct Found {
    section: u32,
    address: u64,
    size: u64,
    global: bool,
    name: String,
}

fn read<'d, R: ReadRef<'d>>(
    file: &object::File<'d, R>,
    len: u64,
    stop: &dyn Fn() -> bool,
) -> Result<Sizes, Failure> {
    let mut out = Sizes {
        format: format_name(file.format()),
        architecture: architecture_name(file.architecture()),
        kind: match file.kind() {
            ObjectKind::Relocatable => "object file",
            ObjectKind::Executable => "program",
            ObjectKind::Dynamic if facts::is_program(file) => "program",
            ObjectKind::Dynamic => "shared library",
            ObjectKind::Core => "core dump",
            _ => "file",
        },
        file: len,
        facts: facts::of(file),
        sections: Vec::new(),
        names: Names::Symbols,
        inferred: false,
        groups: Vec::new(),
        items: Vec::new(),
        cut: false,
    };
    // Where each section is in `sections`, and its addresses.
    let mut places: HashMap<usize, (u32, u64, u64)> = HashMap::new();
    for section in file.sections() {
        if out.sections.len() == MAX_SECTIONS {
            out.cut = true;
            break;
        }
        let name = String::from_utf8_lossy(section.name_bytes().unwrap_or(b"?")).into_owned();
        let holds = if name.starts_with(".debug_") || name.starts_with("__debug_") {
            Use::Debug
        } else {
            holds(section.kind())
        };
        let (offset, stored) = section.file_range().unwrap_or((0, 0));
        let stored = stored.min(len);
        let loaded = matches!(holds, Use::Code | Use::Data | Use::Zeroed);
        let at = out.sections.len() as u32;
        let end = section.address().saturating_add(section.size());
        places.insert(section.index().0, (at, section.address(), end));
        out.sections.push(Section {
            name,
            holds,
            file: if holds == Use::Zeroed { 0 } else { stored },
            offset,
            address: section.address(),
            memory: if loaded { section.size() } else { 0 },
            named: 0,
            index: section.index().0,
        });
    }

    let mut found = collect(file, file.symbols(), &places, &mut out.cut, stop)?;
    if found.is_empty() {
        found = collect(file, file.dynamic_symbols(), &places, &mut out.cut, stop)?;
        out.names = if found.is_empty() {
            Names::None
        } else {
            Names::Exported
        };
    }
    // By place; of several names for one place the longest and then the
    // one that other files see.
    found.sort_by(|a, b| {
        (a.section, a.address)
            .cmp(&(b.section, b.address))
            .then(b.size.cmp(&a.size))
            .then(b.global.cmp(&a.global))
            .then_with(|| a.name.cmp(&b.name))
    });
    found.dedup_by_key(|f| (f.section, f.address));
    let ends: HashMap<u32, u64> = places.values().map(|(at, _, end)| (*at, *end)).collect();
    // Mach-O and COFF do not record sizes: a symbol ends where the next
    // begins. ELF does, and there a symbol without a size has none.
    let records = file.format() == object::BinaryFormat::Elf;
    if !records && !found.is_empty() {
        out.inferred = true;
        for i in 0..found.len() {
            let next = found.get(i + 1).filter(|n| n.section == found[i].section);
            let end = next.map_or(ends[&found[i].section], |n| n.address);
            found[i].size = end.saturating_sub(found[i].address);
        }
    }

    let mut groups: HashMap<String, u32> = HashMap::new();
    let mut written = 0;
    let (mut section, mut covered) = (u32::MAX, 0);
    for (n, f) in found.into_iter().enumerate() {
        if n % 4_096 == 0 && stop() {
            return Err(Failure::Cancelled);
        }
        if f.section != section {
            (section, covered) = (f.section, 0);
        }
        // No byte is counted twice, and none past the section.
        let end = f.address.saturating_add(f.size).min(ends[&section]);
        let size = end.saturating_sub(f.address.max(covered));
        covered = covered.max(end);
        let of = &mut out.sections[section as usize];
        if size == 0 || of.holds == Use::Zeroed {
            continue;
        }
        let left = of.file.saturating_sub(of.named);
        let size = size.min(left);
        of.named += size;
        let (mut name, group) = match group::is_constant(&f.name) {
            true => (group::CONSTANT.to_owned(), group::CONSTANTS.to_owned()),
            false => {
                let name = names::demangle(&f.name);
                let group = group::of(&f.name, &name);
                (name, group)
            }
        };
        let next = groups.len() as u32;
        let group = *groups.entry(group).or_insert(next);
        if name.len() > MAX_NAME {
            let end = (0..=MAX_NAME).rev().find(|i| name.is_char_boundary(*i));
            name.truncate(end.unwrap_or(0));
            name.push('\u{2026}');
        }
        written += name.len();
        if written > MAX_NAMES {
            out.cut = true;
            break;
        }
        out.items.push(Item {
            name,
            group,
            section,
            address: f.address,
            size,
        });
    }
    let mut all = vec![Group::default(); groups.len()];
    for (name, at) in groups {
        all[at as usize].name = name;
    }
    for item in &out.items {
        let of = &mut all[item.group as usize];
        of.items += 1;
        match out.sections[item.section as usize].holds {
            Use::Code => of.code += item.size,
            _ => of.data += item.size,
        }
    }
    // Largest first, and the items follow to the new places.
    let mut order: Vec<u32> = (0..all.len() as u32).collect();
    order.sort_by(|a, b| {
        let (a, b) = (&all[*a as usize], &all[*b as usize]);
        (b.code + b.data)
            .cmp(&(a.code + a.data))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut place = vec![0; all.len()];
    for (new, old) in order.iter().enumerate() {
        place[*old as usize] = new as u32;
    }
    for item in &mut out.items {
        item.group = place[item.group as usize];
    }
    out.groups = (order.iter())
        .map(|old| std::mem::take(&mut all[*old as usize]))
        .collect();
    out.items
        .sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

fn holds(kind: SectionKind) -> Use {
    match kind {
        SectionKind::Text => Use::Code,
        SectionKind::Data
        | SectionKind::ReadOnlyData
        | SectionKind::ReadOnlyDataWithRel
        | SectionKind::ReadOnlyString
        | SectionKind::Tls
        | SectionKind::TlsVariables => Use::Data,
        SectionKind::UninitializedData | SectionKind::UninitializedTls => Use::Zeroed,
        SectionKind::Debug | SectionKind::DebugString => Use::Debug,
        _ => Use::Other,
    }
}

fn collect<'d, 'f, R, S>(
    file: &object::File<'d, R>,
    symbols: impl Iterator<Item = S>,
    places: &HashMap<usize, (u32, u64, u64)>,
    cut: &mut bool,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Found>, Failure>
where
    'd: 'f,
    R: ReadRef<'d>,
    S: ObjectSymbol<'d>,
{
    let macho = file.format() == object::BinaryFormat::MachO;
    let elf = file.format() == object::BinaryFormat::Elf;
    let mut out = Vec::new();
    for (n, symbol) in symbols.enumerate() {
        if n % 4_096 == 0 && stop() {
            return Err(Failure::Cancelled);
        }
        let kind = symbol.kind();
        let counts = matches!(
            kind,
            SymbolKind::Text | SymbolKind::Data | SymbolKind::Tls | SymbolKind::Unknown
        );
        if !counts || symbol.is_undefined() || (elf && symbol.size() == 0) {
            continue;
        }
        let Some((section, start, end)) = symbol.section_index().and_then(|i| places.get(&i.0))
        else {
            continue;
        };
        // A thread's variable counts from the start of its section.
        let mut address = symbol.address();
        if elf && kind == SymbolKind::Tls && address < *start {
            address = address.saturating_add(*start);
        }
        if address < *start || address >= *end {
            continue;
        }
        let Ok(name) = symbol.name_bytes() else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        if out.len() == MAX_SYMBOLS {
            *cut = true;
            break;
        }
        let name = String::from_utf8_lossy(name);
        // Mach-O writes one underscore before every name.
        let name = match name.strip_prefix('_') {
            Some(rest) if macho && !rest.is_empty() => rest.to_owned(),
            _ => name.into_owned(),
        };
        out.push(Found {
            section: *section,
            address,
            size: symbol.size(),
            global: symbol.is_global(),
            name,
        });
    }
    Ok(out)
}

/// Reads through a few large blocks: the names of symbols are read one by
/// one, and would otherwise cost a call to the system each.
#[derive(Debug)]
pub(crate) struct Blocks<R> {
    inner: R,
    at: u64,
    /// Newest last.
    held: Vec<(u64, Vec<u8>)>,
}

const BLOCK: u64 = 256 * 1024;
const HELD: usize = 32;

impl<R: Read + Seek> Blocks<R> {
    pub(crate) fn new(inner: R) -> Self {
        Self {
            inner,
            at: 0,
            held: Vec::new(),
        }
    }
}

impl<R: Read + Seek> Read for Blocks<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.len() as u64 >= BLOCK {
            self.inner.seek(SeekFrom::Start(self.at))?;
            let n = self.inner.read(buf)?;
            self.at += n as u64;
            return Ok(n);
        }
        let start = self.at / BLOCK * BLOCK;
        match self.held.iter().rposition(|(s, _)| *s == start) {
            Some(i) if i + 1 == self.held.len() => {}
            Some(i) => {
                let block = self.held.remove(i);
                self.held.push(block);
            }
            None => {
                self.inner.seek(SeekFrom::Start(start))?;
                let mut block = Vec::new();
                (&mut self.inner).take(BLOCK).read_to_end(&mut block)?;
                if self.held.len() == HELD {
                    self.held.remove(0);
                }
                self.held.push((start, block));
            }
        }
        let Some((_, block)) = self.held.last() else {
            return Ok(0);
        };
        let from = ((self.at - start) as usize).min(block.len());
        let n = buf.len().min(block.len() - from);
        buf[..n].copy_from_slice(&block[from..from + n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for Blocks<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => at,
            other => {
                if let SeekFrom::Current(_) = other {
                    self.inner.seek(SeekFrom::Start(self.at))?;
                }
                self.inner.seek(other)?
            }
        };
        Ok(self.at)
    }
}
