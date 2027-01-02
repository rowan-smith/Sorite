//! One type with all that is in it.

use gimli::constants as dw;
use gimli::{AttributeValue, UnitOffset};

use super::{
    Entry, Info, Kind, MAX_DEPTH, MAX_NAME, Parts, Place, Raw, Unit, flag, gaps, language, number,
};

/// How deep the fields of fields are shown.
const MAX_INSIDE: usize = 6;
/// Fields of a type with those inside them.
const MAX_ALL: usize = 4_000;

/// A field, or a base class.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    /// Empty for one without a name.
    pub name: String,
    pub type_name: String,
    /// Bits from the beginning of the whole type. `None` for a virtual base
    /// class, which is found at run time.
    pub at: Option<u64>,
    /// Bits.
    pub size: Option<u64>,
    /// It has a number of bits of its own.
    pub bitfield: bool,
    pub base: bool,
    pub align: Option<u64>,
    /// The fields of a field that is a struct, class or union.
    pub inside: Vec<Field>,
    /// Bits in it that none of those uses: place in the whole type, length.
    pub gaps: Vec<(u64, u64)>,
}

/// One case of an enum that holds more than a number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    /// What the tag holds for it. `None`: any other value.
    pub number: Option<u64>,
    pub fields: Vec<Field>,
    /// Bits that it does not use: place and length.
    pub gaps: Vec<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub kind: Kind,
    /// Bytes.
    pub size: u64,
    pub align: Option<u64>,
    /// The compiler, with its version.
    pub compiler: Option<String>,
    /// File and line, when the compiler recorded them.
    pub source: Option<(String, u32)>,
    pub fields: Vec<Field>,
    /// What tells the variants apart.
    pub tag: Option<Field>,
    pub variants: Vec<Variant>,
    /// The names of an enum's numbers.
    pub numbers: Vec<(String, i64)>,
    /// Bits that nothing uses, in no variant. `None` when it is not known.
    pub gaps: Option<Vec<(u64, u64)>>,
    /// There is more inside than is shown.
    pub cut: bool,
}

impl<'d> Info<'_, 'd> {
    pub(super) fn detail(&mut self, place: Place) -> Option<Detail> {
        let (unit, entry) = self.entry(place)?;
        let of = |name| entry.attr_value(name).as_ref().and_then(number);
        let size = of(dw::DW_AT_byte_size)?;
        let parts = self.parts(place)?;
        let kind = match entry.tag() {
            _ if !parts.variants.is_empty() => Kind::Variants,
            dw::DW_TAG_class_type => Kind::Class,
            dw::DW_TAG_union_type => Kind::Union,
            dw::DW_TAG_enumeration_type => Kind::Enum,
            _ => Kind::Struct,
        };
        let root = unit.entry(unit.header.root_offset()).ok()?;
        let mut left = MAX_ALL;
        let fields = self.fields(place, &parts, 0, 0, &mut left);
        let tag = (parts.tag.as_ref()).map(|raw| self.describe(place, raw, 0, 0, &mut left));
        let mut variants = Vec::new();
        for (number, content) in &parts.variants {
            let Some(raw) = content else { continue };
            let field = self.describe(place, raw, 0, 0, &mut left);
            let mut used: Vec<(u64, u64)> = Vec::new();
            let all = fields.iter().chain(&tag).chain(&field.inside);
            for one in all {
                if let (Some(at), Some(size)) = (one.at, one.size) {
                    used.push((at, at.saturating_add(size)));
                }
            }
            variants.push(Variant {
                name: field.name,
                number: *number,
                fields: field.inside,
                gaps: gaps(used, size.saturating_mul(8)),
            });
        }
        let source = self.source(&unit, &entry);
        Some(Detail {
            kind,
            size,
            align: of(dw::DW_AT_alignment),
            compiler: self.text(&unit, root.attr_value(dw::DW_AT_producer)),
            source,
            fields,
            tag,
            variants,
            numbers: self.numbers(place, &unit),
            gaps: self.unused(&parts, size),
            cut: left == 0,
        })
    }

    fn fields(
        &mut self,
        of: Place,
        parts: &Parts,
        from: u64,
        depth: usize,
        left: &mut usize,
    ) -> Vec<Field> {
        let mut out = Vec::new();
        for raw in &parts.fields {
            if *left == 0 {
                break;
            }
            out.push(self.describe(of, raw, from, depth, left));
        }
        // As they lie, which in Rust is not as they are written.
        out.sort_by_key(|f| f.at);
        out
    }

    /// A field of the type at `of`, which begins at the bit `from`.
    fn describe(
        &mut self,
        of: Place,
        raw: &Raw,
        from: u64,
        depth: usize,
        left: &mut usize,
    ) -> Field {
        *left = left.saturating_sub(1);
        let at = raw.at.and_then(|at| at.checked_add(from));
        let mut field = Field {
            at,
            size: raw.size,
            bitfield: raw.bitfield,
            base: raw.base,
            type_name: raw.of.map_or_else(String::new, |of| self.type_name(of, 0)),
            ..Field::default()
        };
        if let Some((unit, entry)) = self.entry(Place {
            unit: of.unit,
            entry: raw.entry,
        }) {
            field.name = self.name(&unit, &entry).unwrap_or_default();
            let align = entry.attr_value(dw::DW_AT_alignment);
            field.align = align.as_ref().and_then(number);
        }
        let (Some(at), Some(inner)) = (at, raw.of.and_then(|of| self.compound(of))) else {
            return field;
        };
        if depth < MAX_INSIDE
            && let Some(parts) = self.parts(inner)
            && parts.variants.is_empty()
        {
            field.inside = self.fields(inner, &parts, at, depth + 1, left);
            let bytes = raw.size.unwrap_or(0) / 8;
            let gaps = self.unused(&parts, bytes).unwrap_or_default();
            field.gaps = (gaps.into_iter())
                .map(|(a, len)| (at.saturating_add(a), len))
                .collect();
        }
        field
    }

    /// The struct, class or union that the type at `place` is, also by
    /// another name.
    fn compound(&mut self, mut place: Place) -> Option<Place> {
        for _ in 0..MAX_DEPTH {
            let (_, entry) = self.entry(place)?;
            match entry.tag() {
                dw::DW_TAG_structure_type | dw::DW_TAG_class_type | dw::DW_TAG_union_type => {
                    return Some(place);
                }
                dw::DW_TAG_typedef | dw::DW_TAG_const_type | dw::DW_TAG_volatile_type => {
                    place = self.type_of(place.unit, &entry)?;
                }
                _ => return None,
            }
        }
        None
    }

    /// The type as its language writes it, without what it is in.
    fn type_name(&mut self, place: Place, depth: usize) -> String {
        let Some((unit, entry)) = self.entry(place).filter(|_| depth < 16) else {
            return "?".into();
        };
        if let Some(name) = self.name(&unit, &entry) {
            return name;
        }
        let of = self.type_of(place.unit, &entry);
        // No type is `void`.
        let inner = match of {
            Some(of) => self.type_name(of, depth + 1),
            None => "void".into(),
        };
        let root = unit.entry(unit.header.root_offset()).ok();
        let rust = root.is_some_and(|r| language(r.attr_value(dw::DW_AT_language)) == "Rust");
        let mut name = match entry.tag() {
            dw::DW_TAG_pointer_type if rust => format!("*{inner}"),
            dw::DW_TAG_pointer_type if inner.contains("(*)") => inner,
            dw::DW_TAG_pointer_type => format!("{inner} *"),
            dw::DW_TAG_reference_type => format!("{inner} &"),
            dw::DW_TAG_rvalue_reference_type => format!("{inner} &&"),
            dw::DW_TAG_const_type => format!("const {inner}"),
            dw::DW_TAG_volatile_type => format!("volatile {inner}"),
            dw::DW_TAG_restrict_type => format!("{inner} restrict"),
            dw::DW_TAG_atomic_type => format!("_Atomic {inner}"),
            dw::DW_TAG_subroutine_type => format!("{inner} (*)(\u{2026})"),
            dw::DW_TAG_ptr_to_member_type => "pointer to member".into(),
            dw::DW_TAG_array_type => {
                let counts = self.counts(place).unwrap_or_default();
                if rust {
                    let of = |all: String, n: &u64| format!("[{all}; {n}]");
                    return counts.iter().rev().fold(inner, of);
                }
                let counts: Vec<String> = (counts.iter())
                    .map(|n| match n {
                        0 => "[]".to_owned(),
                        n => format!("[{n}]"),
                    })
                    .collect();
                format!("{inner}{}", counts.concat())
            }
            dw::DW_TAG_structure_type => "(unnamed struct)".into(),
            dw::DW_TAG_class_type => "(unnamed class)".into(),
            dw::DW_TAG_union_type => "(unnamed union)".into(),
            dw::DW_TAG_enumeration_type => "(unnamed enum)".into(),
            _ => "?".into(),
        };
        if name.len() > MAX_NAME {
            name.truncate(name.floor_char_boundary(MAX_NAME));
            name.push('\u{2026}');
        }
        name
    }

    fn numbers(&mut self, place: Place, unit: &Unit<'d>) -> Vec<(String, i64)> {
        let mut out = Vec::new();
        let Ok(mut cursor) = unit.entries_at_offset(UnitOffset(place.entry)) else {
            return out;
        };
        let Ok(Some(top)) = cursor.next_dfs().map(|e| e.map(|e| e.depth())) else {
            return out;
        };
        while let Ok(Some(entry)) = cursor.next_dfs() {
            if entry.depth() <= top || out.len() >= MAX_ALL {
                break;
            }
            let value = entry.attr_value(dw::DW_AT_const_value);
            let value = value.and_then(|v| {
                v.sdata_value()
                    .or_else(|| v.udata_value().map(|n| n as i64))
            });
            if entry.tag() == dw::DW_TAG_enumerator
                && !flag(entry, dw::DW_AT_declaration)
                && let Some(name) = self.name(unit, entry)
            {
                out.push((name, value.unwrap_or(0)));
            }
        }
        out
    }

    /// The file and line where the type is written.
    fn source(&self, unit: &Unit<'d>, entry: &Entry<'d>) -> Option<(String, u32)> {
        let line = entry.attr_value(dw::DW_AT_decl_line)?;
        let line = u32::try_from(number(&line)?).ok()?;
        let AttributeValue::FileIndex(file) = entry.attr_value(dw::DW_AT_decl_file)? else {
            return None;
        };
        let header = unit.line_program.as_ref()?.header();
        let file = header.file(file)?;
        let text = |value| {
            let text = self.dwarf.attr_string(unit, value).ok()?;
            Some(text.to_string_lossy().into_owned())
        };
        let mut path = text(file.path_name())?;
        let whole = |p: &str| p.starts_with('/') || p.get(1..2) == Some(":");
        // A relative folder is one of the folder that it was built in.
        let above = [
            file.directory(header).and_then(text),
            (unit.comp_dir).map(|d| d.to_string_lossy().into_owned()),
        ];
        for folder in above.into_iter().flatten() {
            if !whole(&path) {
                path = format!("{folder}/{path}");
            }
        }
        Some((path, line))
    }
}
