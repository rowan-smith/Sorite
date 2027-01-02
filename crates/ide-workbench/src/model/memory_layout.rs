//! What the Memory Layout window shows (P4E-056): the types of a program,
//! the bytes of one as a map, and the same as a list of fields.

use std::collections::BTreeSet;
use std::sync::Arc;

use ide_core::memory_layout::tools::{Detail, Field, Kind, Type};
use ide_core::memory_layout::{Compared, Pick, Read, Shown};

/// Types that are listed. What is left out is one line with their number.
pub const MAX_ROWS: usize = 2_000;
/// Fields of a union that the map shows, each in a line of its own.
const MAX_LINES: usize = 16;
/// Lines of a map; the list of fields has the rest.
pub const MAX_MAP: usize = 48;

/// What comes first in the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Unused,
    Size,
    Name,
}

impl Order {
    pub const ALL: [Order; 3] = [Order::Unused, Order::Size, Order::Name];

    pub fn label(self) -> &'static str {
        match self {
            Order::Unused => "Most Unused First",
            Order::Size => "Largest First",
            Order::Name => "By Name",
        }
    }
}

/// A type of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub pick: Pick,
    pub name: String,
    pub size: String,
    pub more: String,
    /// It grew, or it shrank.
    pub grew: Option<bool>,
}

impl Row {
    /// The whole row in words.
    pub fn said(&self) -> String {
        format!("{}, {}, {}", self.name, self.size, self.more)
    }
}

/// A line of the list of fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub key: String,
    pub level: usize,
    /// Where it begins.
    pub at: String,
    pub size: String,
    pub name: String,
    pub type_name: String,
    /// Nothing uses these bytes.
    pub unused: bool,
    /// Open or closed, when there is more in it.
    pub expanded: Option<bool>,
    /// The variant it stands for.
    pub variant: Option<usize>,
}

impl Line {
    pub fn said(&self) -> String {
        let parts = [&self.name, &self.at, &self.size, &self.type_name];
        let parts: Vec<&str> = (parts.into_iter().map(String::as_str))
            .filter(|p| !p.is_empty())
            .collect();
        parts.join(", ")
    }
}

/// What a part of the map stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Bits from the beginning of the type.
    pub at: u64,
    /// Bits.
    pub len: u64,
    pub name: String,
    /// Which field, for its colour. `None`: nothing uses it.
    pub field: Option<usize>,
    /// It goes on from the line above, or into the line below.
    pub from_above: bool,
    pub goes_on: bool,
}

/// A line of the map: so many bits from `at` on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapLine {
    /// The field that the line is about, in a union.
    pub title: String,
    pub at: u64,
    pub runs: Vec<Run>,
}

/// The bytes of a type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Map {
    /// Bytes in a line.
    pub wide: u64,
    pub lines: Vec<MapLine>,
    /// There is more than is drawn.
    pub cut: bool,
    /// The same in words.
    pub said: String,
}

/// What is drawn together: a title, its fields, and what nothing uses.
type Band<'a> = (String, Vec<&'a Field>, Vec<(u64, u64)>);

type Of = (usize, usize, String, Order);

/// State of the window.
#[derive(Debug, Default)]
pub struct MemoryLayoutModel {
    pub filter: String,
    pub order: Order,
    /// A name to show once the program is read.
    pub ask: Option<String>,
    opened: BTreeSet<String>,
    /// The variant that the map shows.
    pub variant: usize,
    rows: Vec<Row>,
    /// Types that fit and are not listed.
    pub left: usize,
    rows_of: Option<Of>,
}

impl MemoryLayoutModel {
    /// Bring the list up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, read: &Read, compared: Option<&Compared>) {
        let of = (
            Arc::as_ptr(&read.layouts) as usize,
            compared.map_or(0, |c| Arc::as_ptr(&c.changes) as usize),
            self.filter.clone(),
            self.order,
        );
        if self.rows_of.as_ref() == Some(&of) {
            return;
        }
        let words = self.filter.trim().to_lowercase();
        let fits = |t: &Type| words.is_empty() || t.name.to_lowercase().contains(&words);
        let new = &read.layouts.types;
        let mut picks: Vec<(Pick, &Type)> = match compared {
            None => (new.iter().enumerate())
                .map(|(n, t)| {
                    let pick = Pick {
                        new: Some(n),
                        old: None,
                    };
                    (pick, t)
                })
                .collect(),
            Some(compared) => (compared.changes.iter())
                .filter_map(|c| {
                    let old = || compared.with.layouts.types.get(c.old?);
                    let of = c.new.and_then(|n| new.get(n)).or_else(old)?;
                    let (new, old) = (c.new, c.old);
                    Some((Pick { new, old }, of))
                })
                .collect(),
        };
        picks.retain(|(_, t)| fits(t));
        // They are by name already, and the order among equals stays.
        match self.order {
            Order::Name => {}
            Order::Size => picks.sort_by_key(|(_, t)| std::cmp::Reverse(t.size)),
            Order::Unused => picks.sort_by_key(|(_, t)| std::cmp::Reverse(t.unused.unwrap_or(0))),
        }
        self.left = picks.len().saturating_sub(MAX_ROWS);
        let old = |p: &Pick| compared?.with.layouts.types.get(p.old?);
        self.rows = (picks.iter().take(MAX_ROWS))
            .map(|(pick, t)| match compared {
                None => plain(*pick, t),
                Some(_) => changed(*pick, t, old(pick)),
            })
            .collect();
        self.rows_of = Some(of);
    }

    /// Let everything go: the program is closed.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.filter.is_empty() && self.ask.is_none()
    }

    /// Another type is looked at.
    pub fn forget_lines(&mut self) {
        self.opened.clear();
        self.variant = 0;
    }

    /// Open a line or close it.
    pub fn toggle(&mut self, line: &Line) {
        if let Some(n) = line.variant {
            self.variant = n;
        }
        if line.expanded.is_some() && !self.opened.remove(&line.key) {
            self.opened.insert(line.key.clone());
        }
    }

    /// The fields of a type, one under the other, with what nothing uses.
    pub fn lines(&self, detail: &Detail) -> Vec<Line> {
        let mut out = Vec::new();
        if let Some(tag) = &detail.tag {
            let mut line = of_field(tag, "tag", 1);
            if tag.name.is_empty() {
                (line.name, line.type_name) = ("(tag)".into(), tag.type_name.clone());
            }
            out.push(line);
        }
        let all = detail.gaps.as_deref().unwrap_or(&[]);
        // What is unused in a variant is said there.
        let gaps = if detail.variants.is_empty() { all } else { &[] };
        self.fields(&detail.fields, gaps, "", 1, &mut out);
        for (n, v) in detail.variants.iter().enumerate() {
            let key = format!("variant {n}");
            let can = !v.fields.is_empty() || !v.gaps.is_empty();
            let expanded = self.opened.contains(&key);
            out.push(Line {
                key: key.clone(),
                level: 1,
                at: match v.number {
                    Some(number) => format!("tag {number}"),
                    None => "any other tag".into(),
                },
                size: match v.gaps.iter().map(|(_, len)| len).sum::<u64>() {
                    0 => String::new(),
                    unused => format!("{} unused", bits_text(unused)),
                },
                name: v.name.clone(),
                type_name: String::new(),
                unused: false,
                expanded: can.then_some(expanded),
                variant: Some(n),
            });
            if expanded {
                self.fields(&v.fields, &v.gaps, &key, 2, &mut out);
            }
        }
        for (n, (name, value)) in detail.numbers.iter().enumerate() {
            out.push(Line {
                key: format!("number {n}"),
                level: 1,
                at: format!("= {value}"),
                size: String::new(),
                name: name.clone(),
                type_name: String::new(),
                unused: false,
                expanded: None,
                variant: None,
            });
        }
        out
    }

    fn fields(
        &self,
        fields: &[Field],
        gaps: &[(u64, u64)],
        under: &str,
        level: usize,
        out: &mut Vec<Line>,
    ) {
        let mut gaps = gaps.iter().peekable();
        let unused = |(at, len): &(u64, u64)| Line {
            key: format!("{under}/gap {at}"),
            level,
            at: at_text(Some(*at)),
            size: bits_text(*len),
            name: "(unused)".into(),
            type_name: String::new(),
            unused: true,
            expanded: None,
            variant: None,
        };
        for (n, field) in fields.iter().enumerate() {
            while let Some(gap) = gaps.next_if(|g| field.at.is_some_and(|at| g.0 < at)) {
                out.push(unused(gap));
            }
            let key = format!("{under}/{n}");
            let expanded = self.opened.contains(&key);
            let mut line = of_field(field, &key, level);
            line.expanded = (!field.inside.is_empty()).then_some(expanded);
            out.push(line);
            if expanded {
                self.fields(&field.inside, &field.gaps, &key, level + 1, out);
            }
        }
        out.extend(gaps.map(unused));
    }

    /// The bytes of a type, line by line.
    pub fn map(&self, detail: &Detail) -> Map {
        let wide = if detail.size > 64 { 16 } else { 8 };
        let mut out = Map {
            wide,
            ..Map::default()
        };
        let end = detail.size.saturating_mul(8);
        let whole = Vec::new;
        // Fields at one place are drawn in lines of their own.
        let bands: Vec<Band<'_>> = match detail.kind {
            Kind::Enum => return out,
            Kind::Union => (detail.fields.iter().take(MAX_LINES))
                .map(|f| {
                    let after = f.size.unwrap_or(0);
                    let gap = (after < end).then(|| (after, end - after));
                    (field_name(f), vec![f], gap.into_iter().collect())
                })
                .collect(),
            Kind::Variants => {
                let chosen = detail.variants.get(self.variant);
                let Some(v) = chosen.or(detail.variants.first()) else {
                    return out;
                };
                let all = detail.fields.iter().chain(&detail.tag).chain(&v.fields);
                vec![(v.name.clone(), all.collect(), v.gaps.clone())]
            }
            Kind::Struct | Kind::Class => {
                let gaps = detail.gaps.clone().unwrap_or_else(whole);
                vec![(String::new(), detail.fields.iter().collect(), gaps)]
            }
        };
        out.cut = detail.kind == Kind::Union && detail.fields.len() > MAX_LINES;
        let mut said = Vec::new();
        let many = bands.len() > 1;
        for (n, (title, fields, gaps)) in bands.into_iter().enumerate() {
            let mut runs: Vec<Run> = Vec::new();
            let mut add = |at, len, name: String, field| {
                if len > 0 {
                    runs.push(Run {
                        at,
                        len,
                        name,
                        field,
                        from_above: false,
                        goes_on: false,
                    });
                }
            };
            for (i, f) in fields.iter().enumerate() {
                if let (Some(at), Some(len)) = (f.at, f.size) {
                    let name = match &detail.tag {
                        Some(tag) if std::ptr::eq(tag, *f) => "(tag)".to_owned(),
                        _ => field_name(f),
                    };
                    add(at, len, name, Some(if many { n } else { i }));
                }
                inner_gaps(f, &mut |at, len| add(at, len, String::new(), None));
            }
            for (at, len) in gaps {
                add(at, len, String::new(), None);
            }
            // A gap inside a field is drawn over it.
            runs.sort_by_key(|r| (r.at, r.field.is_none()));
            said.extend(runs.iter().map(|r| match r.field {
                Some(_) => format!("{} {}, {}", r.name, at_text(Some(r.at)), bits_text(r.len)),
                None => format!("unused {}, {}", at_text(Some(r.at)), bits_text(r.len)),
            }));
            let step = wide * 8;
            let mut at = 0;
            while at < end {
                if out.lines.len() >= MAX_MAP {
                    out.cut = true;
                    break;
                }
                let to = at + step;
                let here = (runs.iter())
                    .filter(|r| r.at < to && r.at + r.len > at)
                    .map(|r| {
                        let from = r.at.max(at);
                        let until = (r.at + r.len).min(to);
                        Run {
                            at: from,
                            len: until - from,
                            name: r.name.clone(),
                            field: r.field,
                            from_above: r.at < at,
                            goes_on: r.at + r.len > to,
                        }
                    })
                    .collect();
                out.lines.push(MapLine {
                    title: if at == 0 {
                        title.clone()
                    } else {
                        String::new()
                    },
                    at,
                    runs: here,
                });
                at = to;
            }
        }
        said.truncate(MAX_MAP);
        out.said = format!("Map of {} bytes: {}", detail.size, said.join("; "));
        out
    }
}

fn inner_gaps(f: &Field, add: &mut dyn FnMut(u64, u64)) {
    for (at, len) in &f.gaps {
        add(*at, *len);
    }
    for inner in &f.inside {
        inner_gaps(inner, add);
    }
}

fn field_name(f: &Field) -> String {
    match (f.name.is_empty(), f.base) {
        (false, _) => f.name.clone(),
        (true, true) => format!("base {}", f.type_name),
        (true, false) => f.type_name.clone(),
    }
}

fn of_field(f: &Field, key: &str, level: usize) -> Line {
    let mut type_name = match f.name.is_empty() {
        true => String::new(),
        false => f.type_name.clone(),
    };
    if f.size.is_none() {
        type_name.push_str(", size not recorded");
    }
    Line {
        key: key.to_owned(),
        level,
        at: at_text(f.at),
        size: f.size.map(bits_text).unwrap_or_default(),
        name: field_name(f),
        type_name,
        unused: false,
        expanded: None,
        variant: None,
    }
}

/// Where something begins, from a number of bits.
fn at_text(at: Option<u64>) -> String {
    match at {
        None => "found at run time".into(),
        Some(at) if at % 8 == 0 => format!("at {}", at / 8),
        Some(at) => format!("at {} bit {}", at / 8, at % 8),
    }
}

/// A number of bits, as bytes when they are whole ones.
pub fn bits_text(bits: u64) -> String {
    let (n, unit) = match bits % 8 {
        0 => (bits / 8, "byte"),
        _ => (bits, "bit"),
    };
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{s}")
}

fn unused_text(t: &Type) -> String {
    match t.unused {
        None => "unused bytes not known".into(),
        Some(0) => "nothing unused".into(),
        Some(bits) => format!("{} unused", bits_text(bits)),
    }
}

fn plain(pick: Pick, t: &Type) -> Row {
    Row {
        pick,
        name: t.name.clone(),
        size: bits_text(t.size.saturating_mul(8)),
        more: unused_text(t),
        grew: None,
    }
}

fn changed(pick: Pick, t: &Type, old: Option<&Type>) -> Row {
    let mut row = plain(pick, t);
    let Some(old) = old else {
        row.more = format!("new, {}", row.more);
        return row;
    };
    if pick.new.is_none() {
        row.more = "no longer there".into();
        return row;
    }
    let mut parts = Vec::new();
    if old.size != t.size {
        row.grew = Some(t.size > old.size);
        parts.push(format!("was {}", bits_text(old.size.saturating_mul(8))));
    }
    if old.align != t.align {
        let of = |t: &Type| t.align.map_or("not recorded".into(), |a| a.to_string());
        parts.push(format!("alignment {}, was {}", of(t), of(old)));
    }
    if old.kind != t.kind {
        parts.push(format!("{}, was {}", t.kind.label(), old.kind.label()));
    }
    if parts.is_empty() {
        parts.push("same size, its parts changed".into());
    }
    if old.unused != t.unused {
        parts.push(format!("{}, was {}", unused_text(t), unused_text(old)));
    }
    row.more = parts.join(", ");
    row
}

/// The name in `line` that the column is in, or just behind.
pub fn name_at(line: &str, column: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let part = |c: &char| c.is_alphanumeric() || *c == '_';
    let column = column.min(chars.len());
    let before = chars[..column].iter().rev().take_while(|c| part(c)).count();
    let after = chars[column..].iter().take_while(|c| part(c)).count();
    let name: String = chars[column - before..column + after].iter().collect();
    let first = name.chars().next()?;
    (!first.is_numeric()).then_some(name)
}

/// What was read, in a line.
pub fn summary(read: &Read) -> String {
    let all = &read.layouts;
    let n = all.types.len();
    let s = if n == 1 { "" } else { "s" };
    let pointer = u32::from(all.pointer) * 8;
    format!(
        "{n} type{s}, {} for {}, {pointer}-bit",
        all.format, all.architecture
    )
}

/// Who says so, and what is missing.
pub fn method(read: &Read) -> Vec<String> {
    let all = &read.layouts;
    let mut out = Vec::new();
    if !all.compilers.is_empty() {
        out.push(format!("As recorded by {}.", all.compilers.join(", ")));
    }
    if read.from != read.path {
        out.push("Read from the .dSYM beside it, of the same build.".into());
    }
    if all.elsewhere > 0 {
        out.push(format!(
            "The types of {} source files are in .dwo files beside them, which are not read.",
            all.elsewhere
        ));
    }
    if all.damaged > 0 {
        out.push(format!(
            "{} parts of its debug information are damaged, and their types are missing.",
            all.damaged
        ));
    }
    if all.cut {
        out.push("There are more types than can be listed.".into());
    }
    out
}

/// What is compared, in a line.
pub fn compared_text(compared: &Compared) -> String {
    let n = compared.changes.len();
    let with = match compared.before {
        true => "the build before".to_owned(),
        false => {
            let path = &compared.with.path;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!("{name} ({})", compared.with.layouts.architecture)
        }
    };
    match n {
        0 => format!("Every type lies as in {with}"),
        1 => format!("1 type differs from {with}"),
        n => format!("{n} types differ from {with}"),
    }
}

/// A type in a line: its kind, size, alignment and what nothing uses.
pub fn detail_text(d: &Detail) -> String {
    let align = match d.align {
        Some(align) => format!("alignment {align}"),
        None => "alignment not recorded".into(),
    };
    let unused = match (&d.gaps, d.kind) {
        (None, _) if d.fields.is_empty() => "the compiler recorded none of its fields".to_owned(),
        (None, _) => "unused bytes not known".to_owned(),
        (Some(gaps), kind) => match (gaps.iter().map(|(_, len)| len).sum::<u64>(), kind) {
            (0, Kind::Variants) => "every byte used by a variant".into(),
            (0, _) => "nothing unused".into(),
            (bits, Kind::Variants) => format!("{} that no variant uses", bits_text(bits)),
            (bits, _) => format!("{} unused", bits_text(bits)),
        },
    };
    let size = bits_text(d.size.saturating_mul(8));
    format!("{}, {size}, {align}, {unused}", d.kind.label())
}

/// What is not known of the type that is looked at. Nothing else is missing.
pub fn note(shown: &Shown, compared: Option<&Compared>, reading: bool) -> Option<String> {
    let compared = compared?;
    (shown.pick.old.is_some() && shown.old.is_none() && compared.before && !reading).then(|| {
        "How its parts lay before is not known: only types that were looked at are kept.".to_owned()
    })
}
