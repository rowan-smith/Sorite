//! How the types of a program lie in memory (Memory Layout Explorer,
//! P4E-056): sizes, alignments, the offsets of fields and the bytes that
//! none of them uses. All of it is what the compiler wrote into the debug
//! information (DWARF) of the program. Nothing is worked out from source,
//! and nothing of the file is run.
//!
//! [`index`] lists the types; [`details`] reads single ones again. Both
//! read only the sections that they need.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Seek};
use std::rc::Rc;

use gimli::constants as dw;
use gimli::{AttributeValue, EndianSlice, Reader as _, RunTimeEndian, Section as _, UnitOffset};
use object::read::ReadCache;
use object::{BinaryFormat, CompressionFormat, Object, ObjectKind, ObjectSection};

use crate::size::{Blocks, Failure, MAX_FILE, architecture_name, format_name};

mod compare;
mod detail;

pub use compare::{Change, compare};
pub use detail::{Detail, Field, Variant};

/// Types that are listed; the rest is left out, and the result says so.
pub const MAX_TYPES: usize = 400_000;
const MAX_NAME: usize = 1_024;
/// Bytes of all names together.
const MAX_NAMES: usize = 128 * 1024 * 1024;
/// How deep entries are followed: types of types, and folders of names.
const MAX_DEPTH: usize = 64;
/// Fields of one type.
const MAX_FIELDS: usize = 4_096;

type Slice<'d> = EndianSlice<'d, RunTimeEndian>;
type Unit<'d> = gimli::Unit<Slice<'d>>;
type Entry<'d> = gimli::DebuggingInformationEntry<Slice<'d>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Struct,
    Class,
    Union,
    /// One whose values hold more than their number, as in Rust.
    Variants,
    /// Numbers with names.
    Enum,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Struct => "struct",
            Kind::Class => "class",
            Kind::Union => "union",
            Kind::Variants | Kind::Enum => "enum",
        }
    }
}

/// Where a type is in the debug information.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Place {
    unit: usize,
    entry: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    /// With the namespaces, modules or types that it is in.
    pub name: String,
    pub kind: Kind,
    pub language: &'static str,
    /// Bytes.
    pub size: u64,
    /// Bits that no field uses, in no variant. `None` when the debug
    /// information does not say how large each field is.
    pub unused: Option<u64>,
    /// As it is recorded: compilers of C and C++ do so only when the
    /// source asks for one.
    pub align: Option<u64>,
    /// How many fields, or variants.
    pub parts: usize,
    pub place: Place,
    /// Of the names, places and sizes of its parts.
    shape: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layouts {
    pub format: String,
    pub architecture: String,
    /// Bytes of an address.
    pub pointer: u8,
    /// The compilers, each once.
    pub compilers: Vec<String>,
    /// By name.
    pub types: Vec<Type>,
    /// A limit was reached: some types are not listed.
    pub cut: bool,
    /// So many source files have their debug information in other files.
    pub elsewhere: usize,
    /// So many parts of the debug information are damaged.
    pub damaged: usize,
}

/// A field as it is recorded, before it is described.
#[derive(Debug, Clone, Copy)]
struct Raw {
    entry: usize,
    of: Option<Place>,
    /// Bits from the beginning of the type. `None`: found at run time.
    at: Option<u64>,
    /// Bits.
    size: Option<u64>,
    bitfield: bool,
    base: bool,
}

#[derive(Debug, Default)]
struct Parts {
    fields: Vec<Raw>,
    /// What tells the variants apart.
    tag: Option<Raw>,
    /// The number of each variant, and the field that is its content.
    variants: Vec<(Option<u64>, Option<Raw>)>,
    enumerators: usize,
}

/// The debug information of a file.
struct Info<'a, 'd> {
    dwarf: &'a gimli::Dwarf<Slice<'d>>,
    /// Where each unit begins.
    starts: Vec<(usize, gimli::UnitHeader<Slice<'d>>)>,
    /// Those that were read, by their number. Few are kept.
    units: HashMap<usize, Rc<Unit<'d>>>,
    sizes: HashMap<Place, Option<u64>>,
    stop: &'a dyn Fn() -> bool,
}

fn cannot(why: impl Into<String>) -> Failure {
    Failure::Cannot(why.into())
}

fn with_info<R, T>(
    file: R,
    stop: &dyn Fn() -> bool,
    work: impl FnOnce(&mut Info<'_, '_>, Layouts) -> Result<T, Failure>,
) -> Result<T, Failure>
where
    R: Read + Seek,
{
    let mut inner = Blocks::new(file);
    let len = (inner.seek(std::io::SeekFrom::End(0))).map_err(|e| cannot(e.to_string()))?;
    if len > MAX_FILE {
        return Err(cannot("The file is larger than 8 GiB."));
    }
    let cache = ReadCache::new(inner);
    let file = object::File::parse(&cache)
        .map_err(|_| cannot("This is no program or library that Sorite knows."))?;
    let format = file.format();
    if file.kind() == ObjectKind::Relocatable {
        return Err(cannot(
            "This is an object file, and its parts are not put together yet. Choose the program \
             or library that is made of it.",
        ));
    }
    let mut compressed = false;
    let mut has = false;
    let endian = match file.is_little_endian() {
        true => RunTimeEndian::Little,
        false => RunTimeEndian::Big,
    };
    let wanted = [
        // Where the code of a unit begins, without which Clang's are not read.
        gimli::SectionId::DebugAddr,
        gimli::SectionId::DebugAbbrev,
        gimli::SectionId::DebugInfo,
        gimli::SectionId::DebugLine,
        gimli::SectionId::DebugLineStr,
        gimli::SectionId::DebugStr,
        gimli::SectionId::DebugStrOffsets,
    ];
    let load = |id: gimli::SectionId| -> Result<Slice<'_>, gimli::Error> {
        let section = wanted
            .contains(&id)
            .then(|| file.section_by_name(id.name()))
            .flatten();
        let data = match section {
            Some(section) if !stop() => {
                let range = section.compressed_file_range();
                compressed |= range.is_ok_and(|r| r.format != CompressionFormat::None);
                section.data().unwrap_or(&[])
            }
            _ => &[],
        };
        has |= id == gimli::SectionId::DebugInfo && !data.is_empty();
        Ok(EndianSlice::new(data, endian))
    };
    let dwarf = gimli::Dwarf::load(load).map_err(|e| cannot(e.to_string()))?;
    if stop() {
        return Err(Failure::Cancelled);
    }
    if compressed {
        return Err(cannot(
            "Its debug information is compressed, which is not read yet. Build without \
             compressing it.",
        ));
    }
    if !has {
        return Err(cannot(match format {
            BinaryFormat::Pe | BinaryFormat::Coff => {
                "It has no debug information that is read. Visual C++ and Rust keep it in a .pdb \
                 file on Windows, which is not read yet."
            }
            BinaryFormat::MachO => {
                "It has no debug information. On macOS it is beside the program, in \
                 NAME.dSYM/Contents/Resources/DWARF. Make that with dsymutil, and choose the \
                 file in it."
            }
            _ => {
                "It has no debug information. Compile C and C++ with -g, or set debug = true in the \
                 profile of Cargo."
            }
        }));
    }
    let mut info = Info {
        dwarf: &dwarf,
        starts: Vec::new(),
        units: HashMap::new(),
        sizes: HashMap::new(),
        stop,
    };
    let mut units = dwarf.units();
    while let Ok(Some(header)) = units.next() {
        if let Some(at) = header.debug_info_offset() {
            info.starts.push((at.0, header));
        }
    }
    let about = Layouts {
        format: format_name(format),
        architecture: architecture_name(file.architecture()),
        pointer: info.starts.first().map_or(0, |(_, h)| h.address_size()),
        ..Layouts::default()
    };
    work(&mut info, about)
}

/// Whether two files of macOS are of one build: a program, and the file with
/// its debug information.
///
/// # Errors
///
/// Why one of them cannot be read.
pub fn same_build<R: Read + Seek>(program: R, other: R) -> Result<bool, Failure> {
    let id = |file: R| {
        let cache = ReadCache::new(Blocks::new(file));
        let file = object::File::parse(&cache)
            .map_err(|_| cannot("This is no program or library that Sorite knows."))?;
        file.mach_uuid().map_err(|e| cannot(e.to_string()))
    };
    let (program, other) = (id(program)?, id(other)?);
    Ok(program.is_some() && program == other)
}

/// All types of `file` that have a size.
///
/// # Errors
///
/// Why it cannot be read, or that it was stopped.
pub fn index<R: Read + Seek>(file: R, stop: &dyn Fn() -> bool) -> Result<Layouts, Failure> {
    with_info(file, stop, |info, mut out| {
        let mut seen = HashSet::new();
        let mut written = 0;
        for unit in 0..info.starts.len() {
            if stop() {
                return Err(Failure::Cancelled);
            }
            info.units.clear();
            info.sizes.clear();
            if info.list(unit, &mut out, &mut seen, &mut written).is_none() {
                out.damaged += 1;
            }
            if out.types.len() >= MAX_TYPES || written >= MAX_NAMES {
                out.cut = true;
                break;
            }
        }
        if stop() {
            return Err(Failure::Cancelled);
        }
        (out.types).sort_by(|a, b| (&a.name, a.size, a.shape).cmp(&(&b.name, b.size, b.shape)));
        Ok(out)
    })
}

/// What is known of the types at `places`, in their order.
///
/// # Errors
///
/// Why it cannot be read, or that it was stopped.
pub fn details<R: Read + Seek>(
    file: R,
    places: &[Place],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Detail>, Failure> {
    with_info(file, stop, |info, _| {
        let each = places.iter().map(|place| info.detail(*place));
        each.map(|d| d.ok_or_else(|| cannot("Its debug information is damaged.")))
            .collect()
    })
}

fn number(value: &AttributeValue<Slice<'_>>) -> Option<u64> {
    value.udata_value().or_else(|| {
        let signed = value.sdata_value()?;
        Some(signed as u64)
    })
}

fn flag(entry: &Entry<'_>, name: gimli::DwAt) -> bool {
    matches!(entry.attr_value(name), Some(AttributeValue::Flag(true)))
}

fn language(value: Option<AttributeValue<Slice<'_>>>) -> &'static str {
    let Some(AttributeValue::Language(l)) = value else {
        return "other";
    };
    match l {
        dw::DW_LANG_Rust => "Rust",
        dw::DW_LANG_C | dw::DW_LANG_C89 | dw::DW_LANG_C99 | dw::DW_LANG_C11 | dw::DW_LANG_C17 => {
            "C"
        }
        dw::DW_LANG_C_plus_plus
        | dw::DW_LANG_C_plus_plus_03
        | dw::DW_LANG_C_plus_plus_11
        | dw::DW_LANG_C_plus_plus_14
        | dw::DW_LANG_C_plus_plus_17
        | dw::DW_LANG_C_plus_plus_20 => "C++",
        dw::DW_LANG_Go => "Go",
        dw::DW_LANG_Swift => "Swift",
        dw::DW_LANG_Zig => "Zig",
        _ => "other",
    }
}

/// The bits from 0 to `end` that none of `used` covers, as place and length.
fn gaps(mut used: Vec<(u64, u64)>, end: u64) -> Vec<(u64, u64)> {
    used.sort_unstable();
    let (mut at, mut out) = (0, Vec::new());
    for (from, to) in used {
        let from = from.min(end);
        if from > at {
            out.push((at, from - at));
        }
        at = at.max(to.min(end));
    }
    if end > at {
        out.push((at, end - at));
    }
    out
}

/// List `item`, unless another source file has the same.
fn keep(item: Type, out: &mut Layouts, seen: &mut HashSet<u64>, written: &mut usize) {
    let mut hash = DefaultHasher::new();
    let (of, size, align) = ((item.kind, item.language), item.size, item.align);
    (&item.name, of, size, align, item.shape).hash(&mut hash);
    if seen.insert(hash.finish()) {
        *written += item.name.len();
        out.types.push(item);
    }
}

impl<'d> Info<'_, 'd> {
    fn unit(&mut self, n: usize) -> Option<Rc<Unit<'d>>> {
        if let Some(unit) = self.units.get(&n) {
            return Some(Rc::clone(unit));
        }
        let header = self.starts.get(n)?.1;
        let unit = Rc::new(self.dwarf.unit(header).ok()?);
        if self.units.len() >= 32 {
            self.units.clear();
        }
        self.units.insert(n, Rc::clone(&unit));
        Some(unit)
    }

    fn entry(&mut self, place: Place) -> Option<(Rc<Unit<'d>>, Entry<'d>)> {
        let unit = self.unit(place.unit)?;
        let entry = unit.entry(UnitOffset(place.entry)).ok()?;
        Some((unit, entry))
    }

    /// The entry that an attribute names, in the same unit or another one.
    fn target(&self, unit: usize, value: Option<AttributeValue<Slice<'d>>>) -> Option<Place> {
        match value? {
            AttributeValue::UnitRef(at) => Some(Place { unit, entry: at.0 }),
            AttributeValue::DebugInfoRef(at) => {
                let n = self.starts.partition_point(|(start, _)| *start <= at.0);
                let unit = n.checked_sub(1)?;
                let entry = at.0 - self.starts[unit].0;
                Some(Place { unit, entry })
            }
            _ => None,
        }
    }

    fn type_of(&self, unit: usize, entry: &Entry<'d>) -> Option<Place> {
        self.target(unit, entry.attr_value(dw::DW_AT_type))
    }

    fn text(&self, unit: &Unit<'d>, value: Option<AttributeValue<Slice<'d>>>) -> Option<String> {
        let text = self.dwarf.attr_string(unit, value?).ok()?;
        let mut text = text.to_string_lossy().into_owned();
        if text.len() > MAX_NAME {
            text.truncate(text.floor_char_boundary(MAX_NAME));
            text.push('\u{2026}');
        }
        (!text.is_empty()).then_some(text)
    }

    fn name(&self, unit: &Unit<'d>, entry: &Entry<'d>) -> Option<String> {
        self.text(unit, entry.attr_value(dw::DW_AT_name))
    }

    /// Bytes of a value of the type at `place`.
    fn size(&mut self, place: Place, depth: usize) -> Option<u64> {
        if let Some(size) = self.sizes.get(&place) {
            return *size;
        }
        if depth > MAX_DEPTH {
            return None;
        }
        let size = self.size_uncached(place, depth);
        self.sizes.insert(place, size);
        size
    }

    fn size_uncached(&mut self, place: Place, depth: usize) -> Option<u64> {
        let (unit, entry) = self.entry(place)?;
        let recorded = entry.attr_value(dw::DW_AT_byte_size);
        if let Some(size) = recorded.as_ref().and_then(number) {
            return Some(size);
        }
        match entry.tag() {
            dw::DW_TAG_typedef
            | dw::DW_TAG_const_type
            | dw::DW_TAG_volatile_type
            | dw::DW_TAG_restrict_type
            | dw::DW_TAG_atomic_type
            | dw::DW_TAG_enumeration_type => {
                let of = self.type_of(place.unit, &entry)?;
                self.size(of, depth + 1)
            }
            dw::DW_TAG_pointer_type
            | dw::DW_TAG_reference_type
            | dw::DW_TAG_rvalue_reference_type => Some(unit.encoding().address_size.into()),
            dw::DW_TAG_array_type => {
                let of = self.type_of(place.unit, &entry)?;
                let stride = entry.attr_value(dw::DW_AT_byte_stride);
                let each = match stride.as_ref().and_then(number) {
                    Some(stride) => stride,
                    None => self.size(of, depth + 1)?,
                };
                (self.counts(place)?.into_iter()).try_fold(each, |all, n| all.checked_mul(n))
            }
            _ => None,
        }
    }

    /// How many elements each dimension of an array has: 0 for one that
    /// does not say so, such as the last field `char data[]` in C.
    fn counts(&mut self, place: Place) -> Option<Vec<u64>> {
        let unit = self.unit(place.unit)?;
        let mut out = Vec::new();
        let mut cursor = unit.entries_at_offset(UnitOffset(place.entry)).ok()?;
        let top = cursor.next_dfs().ok()??.depth();
        while let Some(entry) = cursor.next_dfs().ok()? {
            if entry.depth() <= top || out.len() > MAX_DEPTH {
                break;
            }
            if entry.tag() != dw::DW_TAG_subrange_type {
                continue;
            }
            let of = |name| entry.attr_value(name).as_ref().and_then(number);
            let low = of(dw::DW_AT_lower_bound).unwrap_or(0);
            let high = of(dw::DW_AT_upper_bound).map(|n| n.wrapping_add(1).saturating_sub(low));
            out.push(of(dw::DW_AT_count).or(high).unwrap_or(0));
        }
        Some(out)
    }

    /// The fields and variants of the type at `place`.
    fn parts(&mut self, place: Place) -> Option<Parts> {
        let unit = self.unit(place.unit)?;
        let mut out = Parts::default();
        let mut tag = None;
        let mut cursor = unit.entries_at_offset(UnitOffset(place.entry)).ok()?;
        let top = cursor.next_dfs().ok()??.depth();
        while let Some(entry) = cursor.next_dfs().ok()? {
            let level = entry.depth() - top;
            if level <= 0 {
                break;
            }
            if out.fields.len() + out.variants.len() > MAX_FIELDS {
                break;
            }
            match (level, entry.tag()) {
                (1, dw::DW_TAG_member | dw::DW_TAG_inheritance) => {
                    let is_static = flag(entry, dw::DW_AT_external)
                        || flag(entry, dw::DW_AT_declaration)
                        || entry.has_attr(dw::DW_AT_const_value);
                    if !is_static {
                        out.fields.push(self.field(place.unit, &unit, entry));
                    }
                }
                (1, dw::DW_TAG_variant_part) => {
                    tag = self.target(place.unit, entry.attr_value(dw::DW_AT_discr));
                }
                (1, dw::DW_TAG_enumerator) => out.enumerators += 1,
                (2, dw::DW_TAG_member) => {
                    if tag.is_some_and(|t| t.entry == entry.offset().0) {
                        out.tag = Some(self.field(place.unit, &unit, entry));
                    }
                }
                (2, dw::DW_TAG_variant) => {
                    let n = entry.attr_value(dw::DW_AT_discr_value);
                    out.variants.push((n.as_ref().and_then(number), None));
                }
                (3, dw::DW_TAG_member) => {
                    let field = self.field(place.unit, &unit, entry);
                    if let Some((_, content @ None)) = out.variants.last_mut() {
                        *content = Some(field);
                    }
                }
                _ => {}
            }
        }
        Some(out)
    }

    fn field(&mut self, unit_n: usize, unit: &Unit<'d>, entry: &Entry<'d>) -> Raw {
        let of = self.type_of(unit_n, entry);
        let attr = |name| entry.attr_value(name).as_ref().and_then(number);
        let whole = of.and_then(|of| self.size(of, 0));
        let bits = attr(dw::DW_AT_bit_size);
        let bytes = match entry.attr_value(dw::DW_AT_data_member_location) {
            None => Some(0),
            Some(AttributeValue::Exprloc(_)) => None,
            Some(value) => number(&value),
        };
        let start = bytes.and_then(|b| b.checked_mul(8));
        let little = unit.encoding().address_size > 0 && self.little();
        let at = match (attr(dw::DW_AT_data_bit_offset), attr(dw::DW_AT_bit_offset)) {
            (Some(at), _) => Some(at),
            // Before DWARF 4 counted from the other end of its storage.
            (None, Some(from_high)) if little => {
                let storage = attr(dw::DW_AT_byte_size).or(whole);
                let high = from_high.saturating_add(bits.unwrap_or(0));
                (start.zip(storage))
                    .and_then(|(s, b)| s.checked_add(b.checked_mul(8)?)?.checked_sub(high))
            }
            (None, Some(from_high)) => start.and_then(|s| s.checked_add(from_high)),
            (None, None) => start,
        };
        Raw {
            entry: entry.offset().0,
            of,
            at,
            size: bits.or_else(|| whole?.checked_mul(8)),
            bitfield: bits.is_some(),
            base: entry.tag() == dw::DW_TAG_inheritance,
        }
    }

    fn little(&self) -> bool {
        self.dwarf.debug_info.reader().endian() == RunTimeEndian::Little
    }

    /// The bits that a field uses. Nothing for a base class that has no
    /// fields: others may lie at its place.
    fn used(&mut self, field: &Raw) -> Option<(u64, u64)> {
        let (at, size) = (field.at?, field.size?);
        if field.base && size <= 8 {
            let empty = field.of.and_then(|of| self.parts(of));
            if empty.is_some_and(|p| p.fields.is_empty()) {
                return Some((at, at));
            }
        }
        Some((at, at.saturating_add(size)))
    }

    /// What all variants together use, and the fields of each.
    fn all_used(&mut self, parts: &Parts) -> Option<Vec<(u64, u64)>> {
        let mut used = Vec::new();
        for field in parts.fields.iter().chain(&parts.tag) {
            used.push(self.used(field)?);
        }
        for (_, content) in &parts.variants {
            let Some(content) = content else { continue };
            let inside = self.parts(content.of?)?;
            for field in &inside.fields {
                let (from, to) = self.used(field)?;
                let add = |n: u64| content.at.map(|at| at.saturating_add(n));
                used.push((add(from)?, add(to)?));
            }
        }
        Some(used)
    }

    /// The gaps of a whole type. `None` when they cannot be known.
    fn unused(&mut self, parts: &Parts, size: u64) -> Option<Vec<(u64, u64)>> {
        let nothing = parts.fields.is_empty() && parts.variants.is_empty();
        if parts.enumerators > 0 || (nothing && size <= 1) {
            return Some(Vec::new());
        }
        if nothing {
            return None;
        }
        Some(gaps(self.all_used(parts)?, size.checked_mul(8)?))
    }

    /// Put the types of a unit into `out`. `None` when it is damaged.
    fn list(
        &mut self,
        n: usize,
        out: &mut Layouts,
        seen: &mut HashSet<u64>,
        written: &mut usize,
    ) -> Option<()> {
        let unit = self.unit(n)?;
        let mut cursor = unit.entries();
        let root = cursor.next_dfs().ok()??;
        if root.has_attr(dw::DW_AT_dwo_name) || root.has_attr(dw::DW_AT_GNU_dwo_name) {
            out.elsewhere += 1;
        }
        let language = language(root.attr_value(dw::DW_AT_language));
        if let Some(by) = self.text(&unit, root.attr_value(dw::DW_AT_producer)) {
            // Options of the compiler follow its version.
            let by = by.split(" -").next().unwrap_or(&by).trim().to_owned();
            if !out.compilers.contains(&by) && out.compilers.len() < 16 {
                out.compilers.push(by);
            }
        }
        // The names around the entry, and how deep each is.
        let mut around: Vec<(isize, String)> = Vec::new();
        // The content of a variant is no type that somebody wrote.
        let mut contents = HashSet::new();
        // Types without a name, and the names that `typedef` gives, which
        // can come before or after them.
        let mut unnamed: Vec<(usize, Type)> = Vec::new();
        let mut given: HashMap<usize, String> = HashMap::new();
        let mut steps = 0_u32;
        while let Some(entry) = cursor.next_dfs().ok()? {
            steps = steps.wrapping_add(1);
            if steps.is_multiple_of(4_096) && (self.stop)() {
                return Some(());
            }
            while around.last().is_some_and(|(d, _)| *d >= entry.depth()) {
                around.pop();
            }
            let kind = match entry.tag() {
                dw::DW_TAG_namespace | dw::DW_TAG_subprogram | dw::DW_TAG_module => {
                    let name = self.name(&unit, entry);
                    let hidden = entry.tag() == dw::DW_TAG_namespace && name.is_none();
                    let name = name.or_else(|| hidden.then(|| "(anonymous)".to_owned()));
                    if let Some(name) = name.filter(|_| around.len() < MAX_DEPTH) {
                        around.push((entry.depth(), name));
                    }
                    continue;
                }
                dw::DW_TAG_typedef => {
                    let of = self.type_of(n, entry).filter(|of| of.unit == n);
                    if let Some(of) = of
                        && let Some(name) = self.name(&unit, entry)
                    {
                        given.entry(of.entry).or_insert(name);
                    }
                    continue;
                }
                dw::DW_TAG_structure_type => Kind::Struct,
                dw::DW_TAG_class_type => Kind::Class,
                dw::DW_TAG_union_type => Kind::Union,
                dw::DW_TAG_enumeration_type => Kind::Enum,
                _ => continue,
            };
            let own = self.name(&unit, entry);
            let place = Place {
                unit: n,
                entry: entry.offset().0,
            };
            let name = {
                let names = around.iter().map(|(_, n)| n.as_str());
                let own = own.as_deref().unwrap_or("");
                names.chain([own]).collect::<Vec<_>>().join("::")
            };
            let depth = entry.depth();
            let size = entry.attr_value(dw::DW_AT_byte_size);
            let size = size.as_ref().and_then(number);
            let align = entry.attr_value(dw::DW_AT_alignment);
            let align = align.as_ref().and_then(number);
            let declared = flag(entry, dw::DW_AT_declaration);
            if let Some(own) = &own
                && around.len() < MAX_DEPTH
            {
                around.push((depth, own.clone()));
            }
            let Some(size) = size.filter(|_| !declared && !contents.contains(&place.entry)) else {
                continue;
            };
            // What the compiler of Rust describes as a type, and nobody wrote:
            // tables of functions, and pointers of two words.
            let made = |n: &String| n.contains("{vtable") || n.starts_with(['&', '*']);
            if (own.as_ref()).is_some_and(|n| made(n) || n.starts_with("dyn ")) {
                continue;
            }
            let parts = self.parts(place)?;
            contents.extend(
                (parts.variants.iter())
                    .filter_map(|(_, c)| c.as_ref()?.of)
                    .filter(|of| of.unit == n)
                    .map(|of| of.entry),
            );
            let kind = match parts.variants.is_empty() {
                true => kind,
                false => Kind::Variants,
            };
            let unused = self.unused(&parts, size);
            let shape = self.shape(&unit, &parts);
            let item = Type {
                name,
                kind,
                language,
                size,
                unused: unused.map(|all| all.iter().map(|(_, len)| len).sum()),
                align,
                parts: match kind {
                    Kind::Enum => parts.enumerators,
                    Kind::Variants => parts.variants.len(),
                    _ => parts.fields.len(),
                },
                place,
                shape,
            };
            match own {
                Some(_) => keep(item, out, seen, written),
                None => unnamed.push((place.entry, item)),
            }
            if out.types.len() >= MAX_TYPES || *written >= MAX_NAMES {
                break;
            }
        }
        for (entry, mut item) in unnamed {
            // One that is only a part of another type stays there.
            let Some(name) = given.remove(&entry) else {
                continue;
            };
            item.name = name;
            keep(item, out, seen, written);
        }
        Some(())
    }

    fn shape(&mut self, unit: &Unit<'d>, parts: &Parts) -> u64 {
        let mut hash = DefaultHasher::new();
        let mut add = |info: &Self, unit: &Unit<'d>, field: &Raw| {
            let entry = unit.entry(UnitOffset(field.entry)).ok();
            let name = entry.and_then(|e| info.name(unit, &e));
            (name, field.at, field.size).hash(&mut hash);
        };
        for field in parts.fields.iter().chain(&parts.tag) {
            add(self, unit, field);
        }
        for (_, content) in &parts.variants {
            let Some(content) = content else { continue };
            add(self, unit, content);
            let Some(of) = content.of else { continue };
            let (Some(inside), Some(unit)) = (self.parts(of), self.unit(of.unit)) else {
                continue;
            };
            for field in &inside.fields {
                add(self, &unit, field);
            }
        }
        hash.finish()
    }
}
