//! What makes one build larger or smaller than another.

use std::collections::HashMap;

use super::Sizes;

/// Differences named of each kind; the largest ones.
pub const MAX_CHANGES: usize = 20_000;

/// A section, crate or symbol that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    /// The crate or namespace of a symbol; empty for the others.
    pub group: String,
    /// Bytes in the file, when it is there.
    pub old: Option<u64>,
    pub new: Option<u64>,
}

impl Change {
    /// How many bytes it grew.
    pub fn by(&self) -> i64 {
        difference(self.old.unwrap_or(0), self.new.unwrap_or(0))
    }
}

/// What differs, each list with the largest differences first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Difference {
    /// How many bytes the file grew.
    pub file: i64,
    pub sections: Vec<Change>,
    pub groups: Vec<Change>,
    /// Symbols by name. Several with one name count together, because the
    /// name does not say which is which.
    pub items: Vec<Change>,
    /// Symbols that differ and are not in `items`.
    pub more: usize,
}

fn difference(old: u64, new: u64) -> i64 {
    let by = i128::from(new) - i128::from(old);
    i64::try_from(by).unwrap_or(if by < 0 { i64::MIN } else { i64::MAX })
}

/// Compare two builds of one program.
pub fn compare(old: &Sizes, new: &Sizes) -> Difference {
    let sections = |s: &Sizes| -> Vec<_> {
        let all = s.sections.iter();
        all.map(|s| (("", s.name.clone()), s.file)).collect()
    };
    let groups = |s: &Sizes| -> Vec<_> {
        let all = s.groups.iter();
        all.map(|g| (("", g.name.clone()), g.code + g.data))
            .collect()
    };
    let mut items = changes(items(old), items(new));
    let more = items.len().saturating_sub(MAX_CHANGES);
    items.truncate(MAX_CHANGES);
    Difference {
        file: difference(old.file, new.file),
        sections: changes(sections(old), sections(new)),
        groups: changes(groups(old), groups(new)),
        items,
        more,
    }
}

fn items(s: &Sizes) -> Vec<((&str, &str), u64)> {
    let of = |i: &super::Item| s.groups[i.group as usize].name.as_str();
    s.items
        .iter()
        .map(|i| ((of(i), i.name.as_str()), i.size))
        .collect()
}

fn changes<G, N>(old: Vec<((G, N), u64)>, new: Vec<((G, N), u64)>) -> Vec<Change>
where
    G: AsRef<str> + Eq + std::hash::Hash,
    N: AsRef<str> + Eq + std::hash::Hash,
{
    let mut all: HashMap<(G, N), (Option<u64>, Option<u64>)> = HashMap::new();
    for (key, size) in old {
        *all.entry(key).or_default().0.get_or_insert(0) += size;
    }
    for (key, size) in new {
        *all.entry(key).or_default().1.get_or_insert(0) += size;
    }
    let mut out: Vec<Change> = all
        .into_iter()
        .filter(|(_, (old, new))| old.unwrap_or(0) != new.unwrap_or(0))
        .map(|((group, name), (old, new))| Change {
            name: name.as_ref().to_owned(),
            group: group.as_ref().to_owned(),
            old,
            new,
        })
        .collect();
    out.sort_by(|a, b| {
        (b.by().unsigned_abs().cmp(&a.by().unsigned_abs()))
            .then_with(|| (&a.name, &a.group).cmp(&(&b.name, &b.group)))
    });
    out
}
