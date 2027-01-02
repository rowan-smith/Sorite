//! Which types lie differently in two builds.

use std::collections::BTreeMap;

use super::{Layouts, Type};

/// A type that two builds do not have alike, by its place in each list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub old: Option<usize>,
    pub new: Option<usize>,
}

/// The types of `new` that differ from those of `old`, by name. A type
/// that is the same in both is not listed.
pub fn compare(old: &Layouts, new: &Layouts) -> Vec<Change> {
    type Both = (Vec<usize>, Vec<usize>);
    let mut all: BTreeMap<(&str, &str), Both> = BTreeMap::new();
    let key = |t: &'_ Type| (t.size, t.align, t.kind, t.shape);
    for (i, t) in old.types.iter().enumerate() {
        all.entry((&t.name, t.language)).or_default().0.push(i);
    }
    for (i, t) in new.types.iter().enumerate() {
        all.entry((&t.name, t.language)).or_default().1.push(i);
    }
    let mut out = Vec::new();
    for (mut before, mut after) in all.into_values() {
        // Several types can have one name, such as in two C files.
        before.retain(|a| {
            let same = |b: &usize| key(&old.types[*a]) == key(&new.types[*b]);
            match after.iter().position(same) {
                Some(at) => {
                    after.remove(at);
                    false
                }
                None => true,
            }
        });
        for i in 0..before.len().max(after.len()) {
            out.push(Change {
                old: before.get(i).copied(),
                new: after.get(i).copied(),
            });
        }
    }
    out
}
