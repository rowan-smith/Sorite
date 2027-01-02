//! What the Binary Explorer window shows (P4E-012): the rows of what was
//! read of one file, largest first, and of what grew since another one.

use std::collections::BTreeSet;
use std::sync::Arc;

use ide_core::binary_explorer::tools::{Change, Names, Sizes, Use};
use ide_core::binary_explorer::{Compared, Read};

use super::diff::format_size;

/// Rows under one heading. What is left out is one row with its number.
pub const MAX_ROWS: usize = 200;

/// A row of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What it is, for whether it is open or chosen.
    pub key: String,
    pub level: usize,
    pub text: String,
    /// A size, a difference or a value.
    pub size: String,
    pub more: String,
    /// How much of the whole it is, for a bar: 0 to 1.
    pub share: Option<f32>,
    /// It grew, or it shrank.
    pub grew: Option<bool>,
    pub expanded: Option<bool>,
    /// The function or piece of data it is, in the sizes' list.
    pub item: Option<usize>,
    /// Where its bytes begin in the file, and how many there are.
    pub bytes: Option<(u64, u64)>,
}

impl Row {
    /// The whole row in words.
    pub fn said(&self) -> String {
        let parts = [&self.text, &self.size, &self.more];
        let parts: Vec<&str> = (parts.into_iter().map(String::as_str))
            .filter(|p| !p.is_empty())
            .collect();
        parts.join(", ")
    }
}

type Of = (usize, usize, String, u64);

/// State of the window.
#[derive(Debug, Default)]
pub struct BinaryExplorerModel {
    pub filter: String,
    chosen: Option<String>,
    opened: BTreeSet<String>,
    closed: BTreeSet<String>,
    turns: u64,
    rows: Vec<Row>,
    rows_of: Option<Of>,
}

impl BinaryExplorerModel {
    /// Bring the rows up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, read: &Read, compared: Option<&Compared>) {
        let of = (
            Arc::as_ptr(&read.sizes) as usize,
            compared.map_or(0, |c| Arc::as_ptr(&c.difference) as usize),
            self.filter.clone(),
            self.turns,
        );
        if self.rows_of.as_ref() == Some(&of) {
            return;
        }
        self.rows = self.rows_for(&read.sizes, compared);
        self.rows_of = Some(of);
    }

    /// Let the rows go: the file is closed.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.chosen.as_ref() == Some(&row.key)
    }

    pub fn choose(&mut self, row: &Row) {
        self.chosen = Some(row.key.clone());
    }

    /// Open a row or close it.
    pub fn toggle(&mut self, row: &Row) {
        let Some(expanded) = row.expanded else {
            return;
        };
        let (from, to) = match expanded {
            true => (&mut self.opened, &mut self.closed),
            false => (&mut self.closed, &mut self.opened),
        };
        from.remove(&row.key);
        to.insert(row.key.clone());
        self.turns += 1;
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.chosen = self.rows.get(to).map(|r| r.key.clone());
    }

    /// Choose the row that the chosen one is under.
    pub fn up(&mut self) {
        let Some(at) = self.rows.iter().position(|r| self.is_chosen(r)) else {
            return;
        };
        let level = self.rows[at].level;
        let over = self.rows[..at].iter().rev().find(|r| r.level < level);
        if let Some(over) = over {
            self.chosen = Some(over.key.clone());
        }
    }

    fn is_open(&self, key: &str, otherwise: bool) -> bool {
        self.opened.contains(key) || (otherwise && !self.closed.contains(key))
    }

    /// A heading; whether what is under it is shown.
    fn heading(&self, out: &mut Vec<Row>, text: &str, more: String, open: bool) -> bool {
        let expanded = self.is_open(text, open);
        out.push(Row {
            key: text.to_owned(),
            level: 1,
            text: text.to_owned(),
            size: String::new(),
            more,
            share: None,
            grew: None,
            expanded: Some(expanded),
            item: None,
            bytes: None,
        });
        expanded
    }

    fn rows_for(&self, all: &Sizes, compared: Option<&Compared>) -> Vec<Row> {
        let mut out = Vec::new();
        let words = self.filter.trim().to_lowercase();
        let fits = |name: &str| words.is_empty() || name.to_lowercase().contains(&words);
        if let Some(compared) = compared {
            self.changes(compared, &fits, &mut out);
        }
        self.groups(all, &words, &fits, &mut out);
        let fitting = || {
            let items = all.items.iter().enumerate();
            items.filter(|(_, i)| fits(&i.name))
        };
        let n = fitting().count();
        if n > 0 {
            let open = !words.is_empty();
            if self.heading(&mut out, LARGEST, counted(n), open) {
                let most = fitting().next().map_or(0, |(_, i)| i.size);
                for (at, (n, item)) in fitting().take(MAX_ROWS).enumerate() {
                    let group = &all.groups[item.group as usize].name;
                    let section = &all.sections[item.section as usize].name;
                    out.push(Row {
                        key: format!("{LARGEST} {at}"),
                        level: 2,
                        text: item.name.clone(),
                        size: format_size(item.size),
                        more: format!("{group}, {section}"),
                        share: share(item.size, most),
                        grew: None,
                        expanded: None,
                        item: Some(n),
                        bytes: all.place(item).map(|at| (at, item.size)),
                    });
                }
                rest(
                    &mut out,
                    LARGEST,
                    2,
                    n,
                    fitting().skip(MAX_ROWS).map(|(_, i)| i.size),
                );
            }
        }
        let fitting: Vec<_> = all.sections.iter().filter(|s| fits(&s.name)).collect();
        if !fitting.is_empty() && self.heading(&mut out, SECTIONS, counted(fitting.len()), true) {
            let mut fitting = fitting;
            fitting.sort_by_key(|s| std::cmp::Reverse((s.file, s.memory)));
            for (at, s) in fitting.iter().take(MAX_ROWS).enumerate() {
                let named = match s.holds {
                    Use::Code | Use::Data if s.file > 0 && s.named == 0 => ", no names".to_owned(),
                    Use::Code | Use::Data if s.file > 0 => {
                        format!(", {} named", percent(s.named, s.file))
                    }
                    Use::Zeroed => format!(", {} in memory", format_size(s.memory)),
                    _ => String::new(),
                };
                out.push(Row {
                    key: format!("{SECTIONS} {at}"),
                    level: 2,
                    text: s.name.clone(),
                    size: format_size(s.file),
                    more: format!("{}{named}", s.holds.label()),
                    share: share(s.file, all.file),
                    grew: None,
                    expanded: None,
                    item: None,
                    bytes: (s.file > 0).then_some((s.offset, s.file)),
                });
            }
            let left = fitting.iter().skip(MAX_ROWS).map(|s| s.file);
            rest(&mut out, SECTIONS, 2, fitting.len(), left);
            if words.is_empty() {
                out.push(Row {
                    key: format!("{SECTIONS} outside"),
                    level: 2,
                    text: "Outside of every section".into(),
                    size: format_size(all.outside()),
                    more: "headers, and gaps for alignment".into(),
                    share: share(all.outside(), all.file),
                    grew: None,
                    expanded: None,
                    item: None,
                    bytes: None,
                });
            }
        }
        if words.is_empty() && self.heading(&mut out, ABOUT, String::new(), false) {
            let own = [
                ("Format", all.format.clone()),
                ("Architecture", all.architecture.clone()),
                ("Kind", all.kind.to_owned()),
            ];
            for (at, (name, value)) in own.iter().chain(&all.facts).enumerate() {
                out.push(Row {
                    key: format!("{ABOUT} {at}"),
                    level: 2,
                    text: (*name).to_owned(),
                    size: String::new(),
                    more: value.clone(),
                    share: None,
                    grew: None,
                    expanded: None,
                    item: None,
                    bytes: None,
                });
            }
        }
        out
    }

    fn groups(&self, all: &Sizes, words: &str, fits: &dyn Fn(&str) -> bool, out: &mut Vec<Row>) {
        let fitting: Vec<usize> = (0..all.groups.len())
            .filter(|n| fits(&all.groups[*n].name))
            .collect();
        if fitting.is_empty() || !self.heading(out, GROUPS, counted(fitting.len()), true) {
            return;
        }
        let whole: u64 = all.groups.iter().map(|g| g.code + g.data).sum::<u64>() + all.unnamed();
        for n in fitting.iter().take(MAX_ROWS) {
            let group = &all.groups[*n];
            let size = group.code + group.data;
            let key = format!("{GROUPS} {}", group.name);
            let expanded = self.is_open(&key, false);
            let parts = match (group.code, group.data) {
                (_, 0) => "code".to_owned(),
                (0, _) => "data".to_owned(),
                (c, d) => format!("{} code, {} data", format_size(c), format_size(d)),
            };
            out.push(Row {
                key: key.clone(),
                level: 2,
                text: group.name.clone(),
                size: format_size(size),
                more: format!("{}, {parts}", percent(size, whole)),
                share: share(size, whole),
                grew: None,
                expanded: Some(expanded),
                item: None,
                bytes: None,
            });
            if !expanded {
                continue;
            }
            let of = || {
                let items = all.items.iter().enumerate();
                items.filter(|(_, i)| i.group as usize == *n)
            };
            for (at, (n, item)) in of().take(MAX_ROWS).enumerate() {
                out.push(Row {
                    key: format!("{key} {at}"),
                    level: 3,
                    text: item.name.clone(),
                    size: format_size(item.size),
                    more: all.sections[item.section as usize].name.clone(),
                    share: share(item.size, whole),
                    grew: None,
                    expanded: None,
                    item: Some(n),
                    bytes: all.place(item).map(|at| (at, item.size)),
                });
            }
            let left = of().skip(MAX_ROWS).map(|(_, i)| i.size);
            rest(out, &key, 3, group.items, left);
        }
        let left =
            (fitting.iter().skip(MAX_ROWS)).map(|n| all.groups[*n].code + all.groups[*n].data);
        rest(out, GROUPS, 2, fitting.len(), left);
        if words.is_empty() && all.unnamed() > 0 {
            out.push(Row {
                key: format!("{GROUPS} unnamed"),
                level: 2,
                text: "Without a name".into(),
                size: format_size(all.unnamed()),
                more: format!(
                    "{}, code and data that no symbol covers",
                    percent(all.unnamed(), whole)
                ),
                share: share(all.unnamed(), whole),
                grew: None,
                expanded: None,
                item: None,
                bytes: None,
            });
        }
    }

    fn changes(&self, compared: &Compared, fits: &dyn Fn(&str) -> bool, out: &mut Vec<Row>) {
        let of = &compared.difference;
        let all = [
            (GREW_GROUPS, &of.groups, true),
            (GREW_ITEMS, &of.items, false),
            (GREW_SECTIONS, &of.sections, false),
        ];
        for (title, changes, open) in all {
            let fitting: Vec<&Change> = changes.iter().filter(|c| fits(&c.name)).collect();
            if fitting.is_empty() {
                continue;
            }
            if !self.heading(out, title, counted(fitting.len()), open) {
                continue;
            }
            let most = fitting.iter().map(|c| c.by().unsigned_abs()).max();
            let change = |key: String, level, c: &Change, expanded| Row {
                key,
                level,
                text: c.name.clone(),
                size: by_text(c.by()),
                more: was(c),
                share: share(c.by().unsigned_abs(), most.unwrap_or(0)),
                grew: (c.by() != 0).then_some(c.by() > 0),
                expanded,
                item: None,
                bytes: None,
            };
            for (at, c) in fitting.iter().take(MAX_ROWS).enumerate() {
                let key = match title == GREW_GROUPS {
                    true => format!("{title} {}", c.name),
                    false => format!("{title} {at}"),
                };
                let inner = || of.items.iter().filter(|i| i.group == c.name);
                let can = title == GREW_GROUPS && inner().next().is_some();
                let expanded = self.is_open(&key, false);
                out.push(change(key.clone(), 2, c, can.then_some(expanded)));
                if can && expanded {
                    for (at, i) in inner().take(MAX_ROWS).enumerate() {
                        out.push(change(format!("{key} {at}"), 3, i, None));
                    }
                    more(out, &key, 3, inner().count());
                }
            }
            let hidden = if title == GREW_ITEMS { of.more } else { 0 };
            more(out, title, 2, fitting.len() + hidden);
        }
    }
}

const GREW_GROUPS: &str = "What changed, by crate or namespace";
const GREW_ITEMS: &str = "Functions and data that changed";
const GREW_SECTIONS: &str = "Sections that changed";
const GROUPS: &str = "By crate or namespace";
const LARGEST: &str = "Largest functions and data";
const SECTIONS: &str = "Sections";
const ABOUT: &str = "About this file";

fn counted(n: usize) -> String {
    n.to_string()
}

fn share(part: u64, whole: u64) -> Option<f32> {
    (whole > 0).then(|| (part as f64 / whole as f64).min(1.0) as f32)
}

fn percent(part: u64, whole: u64) -> String {
    let share = 100.0 * part as f64 / whole.max(1) as f64;
    match share {
        s if s > 0.0 && s < 0.1 => "under 0.1 %".into(),
        s => format!("{s:.1} %"),
    }
}

/// How much something grew, with its sign.
pub fn by_text(by: i64) -> String {
    match by {
        0 => "same size".into(),
        by if by > 0 => format!("+{}", format_size(by.unsigned_abs())),
        by => format!("\u{2212}{}", format_size(by.unsigned_abs())),
    }
}

fn was(c: &Change) -> String {
    match (c.old, c.new) {
        (None, Some(_)) => "new".into(),
        (Some(_), None) => "gone".into(),
        (Some(old), Some(new)) => format!("{} before, {} now", format_size(old), format_size(new)),
        (None, None) => String::new(),
    }
}

fn rest(out: &mut Vec<Row>, key: &str, level: usize, all: usize, left: impl Iterator<Item = u64>) {
    if all > MAX_ROWS {
        more(out, key, level, all);
        if let Some(row) = out.last_mut() {
            row.size = format_size(left.sum());
        }
    }
}

fn more(out: &mut Vec<Row>, key: &str, level: usize, all: usize) {
    if all > MAX_ROWS {
        out.push(Row {
            key: format!("{key} more"),
            level,
            text: format!("{} smaller ones", all - MAX_ROWS),
            size: String::new(),
            more: "filter to find them".into(),
            share: None,
            grew: None,
            expanded: None,
            item: None,
            bytes: None,
        });
    }
}

/// What the file is, in one line.
pub fn summary(read: &Read) -> String {
    let all = &read.sizes;
    format!(
        "{}, {} {} for {}",
        format_size(all.file),
        all.format,
        all.kind,
        all.architecture
    )
}

/// How the sizes were found, and what they leave out.
pub fn method(all: &Sizes) -> String {
    let mut said = match all.names {
        Names::Symbols if all.inferred => {
            "Sizes are estimates: this format records where a function begins, not where it ends."
        }
        Names::Symbols => "Sizes are from the symbol table.",
        Names::Exported if all.inferred => {
            "The file has no symbol table. Only exported names are shown, with estimated sizes."
        }
        Names::Exported => "The file has no symbol table. Only exported names are shown.",
        Names::None => {
            "The file has no names, so only its sections are shown. Build it without removing symbols to see more."
        }
    }
    .to_owned();
    if all.cut {
        said.push_str(" It has more symbols than Sorite reads, so some are missing here.");
    }
    said
}

/// What the file is compared with, and how much it grew.
pub fn compared_text(compared: &Compared) -> String {
    let by = compared.difference.file;
    let grew = match by {
        0 => "The file is as large as".to_owned(),
        by if by > 0 => format!("{} larger than", format_size(by.unsigned_abs())),
        by => format!("{} smaller than", format_size(by.unsigned_abs())),
    };
    let name = compared.with.file_name().unwrap_or_default();
    match compared.before {
        true => format!("{grew} the build before"),
        false => format!("{grew} {}", name.to_string_lossy()),
    }
}
