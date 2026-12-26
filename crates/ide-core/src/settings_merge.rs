//! Changes of one window put into a settings file that something else
//! changed meanwhile (P4-040): another window, or the person's own editor.
//!
//! A window keeps the settings it read at its start and writes the whole
//! file with every change. Written as they are, they would undo whatever
//! the file gained since. So a window writes only what it changed itself:
//! the difference between its settings now and at its last write, applied
//! to the file as it is.

use toml::{Table, Value};

/// `theirs` with every change from `base` to `mine`. Where both changed
/// one value, `mine` counts: the person just asked for it.
pub(crate) fn merge(base: &Table, mine: &Table, theirs: &Table) -> Table {
    let mut out = theirs.clone();
    for key in base.keys().filter(|k| !mine.contains_key(*k)) {
        out.remove(key);
    }
    for (key, value) in mine {
        let before = base.get(key);
        if before == Some(value) {
            continue;
        }
        let merged = match (before, value, theirs.get(key)) {
            (_, _, None) => value.clone(),
            (before, Value::Table(mine), Some(Value::Table(theirs))) => {
                let none = Table::new();
                let before = before.and_then(Value::as_table).unwrap_or(&none);
                Value::Table(merge(before, mine, theirs))
            }
            (before, Value::Array(mine), Some(Value::Array(theirs))) => {
                let before = before.and_then(Value::as_array).map_or(&[][..], |a| a);
                merge_lists(before, mine, theirs).map_or_else(|| value.clone(), Value::Array)
            }
            _ => value.clone(),
        };
        out.insert(key.clone(), merged);
    }
    out
}

/// What tells an entry of a list from the others: its `id`, or a plain
/// value itself. `None` for lists without such names.
fn names(list: &[Value]) -> Option<Vec<&Value>> {
    let mut names = Vec::with_capacity(list.len());
    for entry in list {
        let name = match entry {
            Value::Table(t) => t.get("id").filter(|id| id.is_str())?,
            Value::Array(_) => return None,
            plain => plain,
        };
        if names.contains(&name) {
            return None;
        }
        names.push(name);
    }
    Some(names)
}

fn merge_lists(base: &[Value], mine: &[Value], theirs: &[Value]) -> Option<Vec<Value>> {
    let (base_names, mine_names, theirs_names) = (names(base)?, names(mine)?, names(theirs)?);
    let find = |names: &[&Value], list: &[Value], name: &Value| {
        let at = names.iter().position(|n| *n == name)?;
        Some(list[at].clone())
    };
    let mut out = Vec::new();
    for (entry, name) in theirs.iter().zip(&theirs_names) {
        let before = find(&base_names, base, name);
        match (before, find(&mine_names, mine, name)) {
            // Removed here.
            (Some(_), None) => {}
            // Theirs alone.
            (None, None) => out.push(entry.clone()),
            (before, Some(now)) => out.push(match (&before, &now, entry) {
                (Some(b), n, _) if b == n => entry.clone(),
                (b, Value::Table(n), Value::Table(t)) => {
                    let none = Table::new();
                    let b = b.as_ref().and_then(Value::as_table).unwrap_or(&none);
                    Value::Table(merge(b, n, t))
                }
                _ => now,
            }),
        }
    }
    // Added here. An entry they removed and this window left alone stays
    // removed; one it changed comes back.
    for (entry, name) in mine.iter().zip(&mine_names) {
        if !theirs_names.contains(name) && find(&base_names, base, name).as_ref() != Some(entry) {
            out.push(entry.clone());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(base: &str, mine: &str, theirs: &str) -> Table {
        let read = |t: &str| t.parse::<Table>().unwrap();
        merge(&read(base), &read(mine), &read(theirs))
    }

    #[test]
    fn only_what_this_window_changed_is_written() {
        let out = merged(
            "a = 1\nb = 1\ngone = 1\n[t]\nx = 1\ny = 1\n",
            "a = 2\nb = 1\n[t]\nx = 1\ny = 2\n",
            "a = 1\nb = 9\ngone = 1\nnew = 1\n[t]\nx = 9\ny = 1\n[u]\nz = 1\n",
        );
        let want = "a = 2\nb = 9\nnew = 1\n[t]\nx = 9\ny = 2\n[u]\nz = 1\n";
        assert_eq!(out, want.parse::<Table>().unwrap());
        // Both changed it: the change made now counts.
        assert_eq!(merged("a = 1", "a = 2", "a = 3"), merged("", "a = 2", ""));
    }

    #[test]
    fn entries_of_lists_are_told_apart_by_id_or_value() {
        let out = merged(
            "l = ['a', 'b', 'c']\n[[p]]\nid = 'one'\nurl = 'x'\n[[p]]\nid = 'two'\n",
            "l = ['a', 'c', 'mine']\n[[p]]\nid = 'one'\nurl = 'mine'\n",
            "l = ['a', 'b', 'theirs']\n[[p]]\nid = 'one'\nurl = 'x'\nkey = 'theirs'\n[[p]]\nid = 'two'\n[[p]]\nid = 'three'\n",
        );
        let want = "l = ['a', 'theirs', 'mine']\n[[p]]\nid = 'one'\nurl = 'mine'\nkey = 'theirs'\n[[p]]\nid = 'three'\n";
        assert_eq!(out, want.parse::<Table>().unwrap());
        // A list without names is one value.
        assert_eq!(
            merged("l = [[1]]", "l = [[1], [2]]", "l = [[3]]"),
            merged("", "l = [[1], [2]]", "")
        );
    }
}
