//! What is different between two values, whatever the order of their
//! members and the format they were written in.

use std::collections::{HashMap, HashSet};

use crate::value::{Node, Step, Value, same};

/// How the items of two lists belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Lists {
    /// The longest run that both have; what was put in between is new.
    #[default]
    InOrder,
    /// The order means nothing.
    AsSets,
    /// The first with the first, and so on.
    ByPlace,
}

impl Lists {
    pub const ALL: [Self; 3] = [Self::InOrder, Self::AsSets, Self::ByPlace];

    pub fn called(self) -> &'static str {
        match self {
            Self::InOrder => "find added and removed items",
            Self::AsSets => "ignore the order",
            Self::ByPlace => "compare by number",
        }
    }
}

/// One difference. The places are those in each text, where there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct Change<'a> {
    pub at: Vec<Step>,
    pub old: Option<&'a Node>,
    pub new: Option<&'a Node>,
}

/// The differences, in the order of the texts, and whether there are more.
#[derive(Debug, Clone, PartialEq)]
pub struct Changes<'a> {
    pub changes: Vec<Change<'a>>,
    pub more: bool,
}

/// Items of both lists that are compared with one another.
const MAX_PAIRS: usize = 1_000_000;
/// Names that tell which item an object of a list is.
const IDENTITIES: [&str; 4] = ["id", "key", "name", "uuid"];

pub fn compare<'a>(old: &'a Node, new: &'a Node, lists: Lists, most: usize) -> Changes<'a> {
    let mut c = Comparison {
        lists,
        most,
        out: Vec::new(),
        more: false,
    };
    c.nodes(old, new, &mut Vec::new());
    Changes {
        changes: c.out,
        more: c.more,
    }
}

struct Comparison<'a> {
    lists: Lists,
    most: usize,
    out: Vec<Change<'a>>,
    more: bool,
}

impl<'a> Comparison<'a> {
    fn put(&mut self, at: &[Step], old: Option<&'a Node>, new: Option<&'a Node>) {
        if self.out.len() == self.most {
            self.more = true;
            return;
        }
        self.out.push(Change {
            at: at.to_vec(),
            old,
            new,
        });
    }

    fn nodes(&mut self, old: &'a Node, new: &'a Node, at: &mut Vec<Step>) {
        if self.more {
            return;
        }
        match (&old.value, &new.value) {
            (Value::Map(a), Value::Map(b)) => {
                let named: HashMap<&str, &'a Node> = b.iter().map(|(k, n)| (&**k, n)).collect();
                let had: HashSet<&str> = a.iter().map(|(k, _)| &**k).collect();
                for (key, one) in a {
                    at.push(Step::Key(key.clone()));
                    match named.get(&**key) {
                        Some(two) => self.nodes(one, two, at),
                        None => self.put(at, Some(one), None),
                    }
                    at.pop();
                }
                for (key, two) in b.iter().filter(|(k, _)| !had.contains(&**k)) {
                    at.push(Step::Key(key.clone()));
                    self.put(at, None, Some(two));
                    at.pop();
                }
            }
            (Value::List(a), Value::List(b)) => self.items(a, b, at),
            (a, b) if same(a, b) => {}
            _ => self.put(at, Some(old), Some(new)),
        }
    }

    fn items(&mut self, a: &'a [Node], b: &'a [Node], at: &mut Vec<Step>) {
        // What is the same at both ends needs no search.
        let pairs = match self.lists {
            Lists::ByPlace => (0..a.len().min(b.len())).map(|i| (i, i)).collect(),
            Lists::AsSets => alike(a, b),
            Lists::InOrder => in_order(a, b),
        };
        let of_old: HashMap<usize, usize> = pairs.iter().copied().collect();
        let of_new: HashMap<usize, usize> = pairs.iter().map(|(a, b)| (*b, *a)).collect();
        // Items that took the place of others are one change, not two.
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            let gone = i < a.len() && !of_old.contains_key(&i);
            let came = j < b.len() && !of_new.contains_key(&j);
            let step = |n: usize| Step::Index(n);
            if gone && came {
                if identity(&a[i].value, &b[j].value) == Some(false) {
                    at.push(step(i));
                    self.put(at, Some(&a[i]), None);
                    at.pop();
                    at.push(step(j));
                    self.put(at, None, Some(&b[j]));
                } else {
                    at.push(step(j));
                    self.nodes(&a[i], &b[j], at);
                }
                at.pop();
                (i, j) = (i + 1, j + 1);
            } else if gone {
                at.push(step(i));
                self.put(at, Some(&a[i]), None);
                at.pop();
                i += 1;
            } else if came {
                at.push(step(j));
                self.put(at, None, Some(&b[j]));
                at.pop();
                j += 1;
            } else {
                if let Some(other) = of_old.get(&i) {
                    at.push(step(*other));
                    self.nodes(&a[i], &b[*other], at);
                    at.pop();
                }
                (i, j) = (i + 1, j + 1);
            }
        }
    }
}

/// Whether two objects have the same `id`, `key`, `name` or `uuid`; `None`
/// when they do not both have one of them.
fn identity(a: &Value, b: &Value) -> Option<bool> {
    IDENTITIES
        .iter()
        .find_map(|key| Some(same(&a.get(key)?.value, &b.get(key)?.value)))
}

/// Whether two items are the same one, if perhaps changed.
fn related(a: &Value, b: &Value) -> bool {
    identity(a, b).unwrap_or_else(|| same(a, b))
}

fn alike(a: &[Node], b: &[Node]) -> Vec<(usize, usize)> {
    if a.len().saturating_mul(b.len()) > MAX_PAIRS {
        return (0..a.len().min(b.len())).map(|i| (i, i)).collect();
    }
    let mut free: Vec<usize> = (0..b.len()).collect();
    let mut out = Vec::new();
    for (i, one) in a.iter().enumerate() {
        if let Some(at) = free.iter().position(|j| related(&one.value, &b[*j].value)) {
            out.push((i, free.remove(at)));
        }
    }
    out
}

/// The longest common run of related items.
fn in_order(a: &[Node], b: &[Node]) -> Vec<(usize, usize)> {
    let is = |i: usize, j: usize| related(&a[i].value, &b[j].value);
    let least = a.len().min(b.len());
    let start = (0..least).take_while(|i| is(*i, *i)).count();
    let end = (0..least - start)
        .take_while(|n| is(a.len() - 1 - n, b.len() - 1 - n))
        .count();
    let (m, n) = (a.len() - start - end, b.len() - start - end);
    let mut out: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    if m.saturating_mul(n) <= MAX_PAIRS {
        let mut longest = vec![0_u32; (m + 1) * (n + 1)];
        let at = |i: usize, j: usize| i * (n + 1) + j;
        let mut equal = vec![false; m * n];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                let e = is(start + i, start + j);
                equal[i * n + j] = e;
                longest[at(i, j)] = if e {
                    longest[at(i + 1, j + 1)] + 1
                } else {
                    longest[at(i + 1, j)].max(longest[at(i, j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if equal[i * n + j] {
                out.push((start + i, start + j));
                (i, j) = (i + 1, j + 1);
            } else if longest[at(i + 1, j)] >= longest[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    out.extend((0..end).rev().map(|k| (a.len() - 1 - k, b.len() - 1 - k)));
    out
}
