//! TOML through `toml_edit`'s span-preserving document. Values keep their
//! TOML types (integer, float, boolean, date-time); duplicate and
//! conflicting keys are reported by the parser as errors.

use toml_edit::{Document, Item, Key, Table, Value};

use super::{Analysis, Builder, CharOffsets, Kind, Limits, Node, Severity};

pub(super) fn parse(text: &str, limits: Limits) -> Analysis {
    let offsets = CharOffsets::new(text);
    let mut out = Builder::new(limits);
    match Document::parse(text) {
        Err(err) => {
            let range = err.span().map_or(0..0, |s| offsets.range(s));
            let range = if range.is_empty() {
                range.start..range.start + 1
            } else {
                range
            };
            let message = err.message().trim().to_owned();
            out.problem(range, Severity::Error, capitalise(&message), "syntax");
        }
        Ok(doc) => {
            let mut walker = Walker {
                out: &mut out,
                offsets: &offsets,
                text,
            };
            let root = walker
                .out
                .push(Node::new(Kind::Object, 0..offsets.char(text.len())), None);
            walker.table(doc.as_table(), root, 1);
        }
    }
    out.analysis
}

struct Walker<'a, 'b> {
    out: &'b mut Builder,
    offsets: &'a CharOffsets<'a>,
    text: &'a str,
}

impl Walker<'_, '_> {
    fn key(&self, key: &Key) -> super::Key {
        super::Key {
            name: key.get().to_owned(),
            range: key.span().map_or(0..0, |s| self.offsets.range(s)),
        }
    }

    fn too_deep(&mut self, depth: usize, at: std::ops::Range<usize>) -> bool {
        if depth < self.out.limits.max_depth {
            return false;
        }
        if !self.out.analysis.truncated {
            self.out.analysis.truncated = true;
            let max = self.out.limits.max_depth;
            self.out.problem(
                at,
                Severity::Warning,
                format!("Nested more than {max} levels deep: checks stop here"),
                "too-deep",
            );
        }
        true
    }

    fn table(&mut self, table: &Table, id: Option<usize>, depth: usize) {
        let Some(id) = id else { return };
        for (name, item) in table.iter() {
            let Some((key, _)) = table.get_key_value(name) else {
                continue;
            };
            let key = self.key(key);
            self.item(item, key, id, depth);
        }
        self.close(id);
    }

    fn item(&mut self, item: &Item, key: super::Key, parent: usize, depth: usize) {
        match item {
            Item::None => {}
            Item::Value(value) => {
                self.value(value, Some(key), parent, depth);
            }
            Item::Table(table) => {
                if self.too_deep(depth, key.range.clone()) {
                    return;
                }
                let range = table
                    .span()
                    .map_or(key.range.clone(), |s| self.offsets.range(s));
                let mut node = Node::new(Kind::Object, range);
                node.key = Some(key);
                let id = self.out.push(node, Some(parent));
                self.table(table, id, depth + 1);
            }
            Item::ArrayOfTables(array) => {
                if self.too_deep(depth, key.range.clone()) {
                    return;
                }
                let range = array
                    .span()
                    .map_or(key.range.clone(), |s| self.offsets.range(s));
                let mut node = Node::new(Kind::Array, range);
                node.key = Some(key);
                let Some(id) = self.out.push(node, Some(parent)) else {
                    return;
                };
                for table in array.iter() {
                    let range = table.span().map_or(0..0, |s| self.offsets.range(s));
                    let child = self.out.push(Node::new(Kind::Object, range), Some(id));
                    self.table(table, child, depth + 2);
                }
                self.close(id);
            }
        }
    }

    fn value(&mut self, value: &Value, key: Option<super::Key>, parent: usize, depth: usize) {
        let range = value.span().map_or(0..0, |s| self.offsets.range(s));
        let source = || {
            value
                .span()
                .and_then(|s| self.text.get(s))
                .unwrap_or("")
                .to_owned()
        };
        let (kind, text) = match value {
            Value::String(s) => (Kind::String, s.value().clone()),
            Value::Integer(_) => (Kind::Integer, source()),
            Value::Float(_) => (Kind::Float, source()),
            Value::Boolean(b) => (Kind::Bool, b.value().to_string()),
            Value::Datetime(_) => (Kind::DateTime, source()),
            Value::Array(array) => {
                if self.too_deep(depth, range.clone()) {
                    return;
                }
                let mut node = Node::new(Kind::Array, range);
                node.key = key;
                let Some(id) = self.out.push(node, Some(parent)) else {
                    return;
                };
                for v in array.iter() {
                    self.value(v, None, id, depth + 1);
                }
                return;
            }
            Value::InlineTable(table) => {
                if self.too_deep(depth, range.clone()) {
                    return;
                }
                let mut node = Node::new(Kind::Object, range);
                node.key = key;
                let Some(id) = self.out.push(node, Some(parent)) else {
                    return;
                };
                for (name, _) in table.iter() {
                    if let Some((k, item)) = table.get_key_value(name) {
                        let k = self.key(k);
                        self.item(item, k, id, depth + 1);
                    }
                }
                return;
            }
        };
        let mut node = Node::new(kind, range);
        node.key = key;
        node.value = Some(text);
        self.out.push(node, Some(parent));
    }

    /// A table's range runs to its last entry.
    fn close(&mut self, id: usize) {
        let end = self.out.analysis.nodes[id]
            .children
            .iter()
            .map(|&c| self.out.analysis.nodes[c].range.end)
            .max();
        if let Some(end) = end {
            let node = &mut self.out.analysis.nodes[id];
            node.range.end = node.range.end.max(end);
            if node.range.start > end {
                node.range.start = end;
            }
        }
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
