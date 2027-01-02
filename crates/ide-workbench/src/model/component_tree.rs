//! The Components window (P4E-031): what the core read
//! ([`ide_core::components::Known`]) as rows, for every framework: who
//! shows whom from where the application begins, each component with what it
//! can be given and what it uses, and the contexts. Made again only when
//! what was read, the filter or the choice changed.

use std::collections::BTreeSet;
use std::sync::Arc;

use ide_core::components::contract::{Prop, When};
use ide_core::components::{By, Item, Known, Shown, Used, Wanted, What};
use ide_core::frameworks::Place;

pub use ide_core::components::VIEW as COMPONENTS_VIEW;

/// What the window lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    /// Who shows whom.
    #[default]
    Tree,
    All,
    Contexts,
}

pub const LISTS: [(List, &str); 3] = [
    (List::Tree, "Tree"),
    (List::All, "All"),
    (List::Contexts, "Contexts"),
];

/// Most rows that are made. A tree can name one component many times.
const MAX_ROWS: usize = 20_000;
/// Roots up to this many are open at first.
const FEW: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is known by. It stays the same when the project is read
    /// again.
    pub key: String,
    /// 1 for the outermost.
    pub level: usize,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    pub expanded: Option<bool>,
    pub go: Option<Place>,
    /// The component that it is about: index into the items.
    pub item: Option<usize>,
}

impl Row {
    /// All of it, for a screen reader.
    pub fn said(&self) -> String {
        match self.more.is_empty() {
            true => self.text.clone(),
            false => format!("{}, {}", self.text, self.more),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    list: List,
    filter: String,
    unused: bool,
    turns: usize,
}

#[derive(Debug, Default)]
pub struct ComponentsModel {
    pub list: List,
    pub filter: String,
    /// Only those that nobody was found to use.
    pub unused: bool,
    /// The project that was chosen, when it is not that of the report.
    pub project: Option<String>,
    /// Only what was asked about in the editor.
    about: Option<Wanted>,
    closed: BTreeSet<String>,
    opened: BTreeSet<String>,
    chosen: Option<String>,
    turns: usize,
    rows: Vec<Row>,
    rows_of: Option<(Arc<Known>, Asked)>,
}

fn counted(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// What was read, in one line.
pub fn summary(known: &Known) -> String {
    let all = &known.all;
    let own = all.items.iter().filter(|i| !i.trial).count();
    format!(
        "{}, {} in {}. Read from the source; nothing was run.",
        counted(own, "component", "components"),
        counted(all.contexts.len(), "context", "contexts"),
        counted(all.files.len(), "file", "files"),
    )
}

/// How a use is meant, in words.
fn how(used: &Used) -> Vec<String> {
    let when = match used.when {
        When::Plain => None,
        When::Conditional => Some("on a condition"),
        When::Repeated => Some("for each of several"),
        When::Handed => Some("handed on"),
    };
    let through = used.through.iter().map(|t| format!("through {t}"));
    when.map(str::to_owned).into_iter().chain(through).collect()
}

fn described(prop: &Prop) -> (String, String) {
    let text = match &prop.ty {
        Some(ty) => format!("{}: {ty}", prop.name),
        None => prop.name.clone(),
    };
    let more = match (prop.optional, &prop.default) {
        (_, Some(value)) => format!("optional, otherwise {value}"),
        (Some(true), None) => "optional".into(),
        (Some(false), None) => "needed".into(),
        (None, None) => String::new(),
    };
    (text, more)
}

/// Rows while they are made.
struct Rows<'a> {
    known: &'a Known,
    model: &'a ComponentsModel,
    out: Vec<Row>,
}

impl Rows<'_> {
    fn full(&self) -> bool {
        self.out.len() >= MAX_ROWS
    }

    fn file(&self, file: usize) -> &str {
        &self.known.all.files[file]
    }

    /// Add a row that can hold others. Says whether it is open.
    fn open(&mut self, row: Row, inner: bool, otherwise: bool) -> bool {
        let open = self.model.is_open(&row.key, otherwise);
        self.out.push(Row {
            expanded: inner.then_some(open),
            ..row
        });
        inner && open && !self.full()
    }

    /// Add what is used somewhere, and in a tree what that uses.
    fn used(&mut self, used: &Used, under: &str, level: usize, path: Option<&mut Vec<usize>>) {
        let all = &self.known.all;
        let place = self.known.place(used.file, used.at, &used.written);
        let mut more = how(used);
        let item = match &used.what {
            What::Item(i) => Some(*i),
            _ => None,
        };
        let text = match &used.what {
            What::Item(i) => {
                let name = &all.items[*i].name;
                if used.written != *name {
                    more.insert(0, format!("as {}", used.written));
                }
                name.clone()
            }
            What::Context(c) => format!("gives {}", all.contexts[*c].name),
            What::Package { package, .. } => {
                more.insert(0, format!("of {package}"));
                used.written.clone()
            }
            What::Unknown(why) => {
                more.insert(0, why.clone());
                used.written.clone()
            }
        };
        let again = match (item, &path) {
            (Some(i), Some(path)) => path.contains(&i),
            _ => false,
        };
        if again {
            more.push("again, in a circle".into());
        }
        let key = format!("{under} > {text}");
        let key = match self.out.iter().rev().take(400).any(|r| r.key == key) {
            true => format!("{key} {}:{}", used.at.line, used.at.character),
            false => key,
        };
        let row = Row {
            key: key.clone(),
            level,
            text,
            more: more.join(", "),
            expanded: None,
            go: Some(place),
            item,
        };
        match (item, path) {
            (Some(i), Some(path)) if !again => {
                let uses = &all.items[i].uses;
                if self.open(row, !uses.is_empty(), false) {
                    path.push(i);
                    for n in uses {
                        if !self.full() {
                            self.used(&all.uses[*n], &key, level + 1, Some(path));
                        }
                    }
                    path.pop();
                }
            }
            _ => self.out.push(row),
        }
    }

    /// Who shows whom, from where it begins.
    fn tree(&mut self, roots: &[usize]) {
        let all = &self.known.all;
        for root in roots {
            if self.full() {
                return;
            }
            let item = &all.items[*root];
            let from = item.used_by.iter().filter_map(|u| match all.uses[*u].by {
                By::File(f) if !all.is_trial(&all.uses[*u]) => Some(self.file(f).to_owned()),
                _ => None,
            });
            let paths = item.routes.iter().map(|r| r.name.clone());
            let mut more: Vec<String> = from.chain(paths).collect();
            more.dedup();
            if more.is_empty() {
                more.push("nobody was found who uses it".into());
            }
            let key = format!("{}#{}", self.file(item.file), item.name);
            let row = Row {
                key: key.clone(),
                level: 1,
                text: item.name.clone(),
                more: more.join(", "),
                expanded: None,
                go: Some(self.known.place_of(*root)),
                item: Some(*root),
            };
            if self.open(row, !item.uses.is_empty(), roots.len() <= FEW) {
                let mut path = vec![*root];
                for n in &item.uses {
                    self.used(&all.uses[*n], &key, 2, Some(&mut path));
                }
            }
        }
    }

    fn group(&mut self, under: &str, title: &str, count: usize) -> Option<String> {
        if count == 0 {
            return None;
        }
        let key = format!("{under} {title}");
        let row = Row {
            key: key.clone(),
            level: 2,
            text: title.to_owned(),
            more: count.to_string(),
            expanded: None,
            go: None,
            item: None,
        };
        self.open(row, true, true).then_some(key)
    }

    fn leaf(&mut self, under: &str, text: String, more: String, go: Option<Place>) {
        self.out.push(Row {
            key: format!("{under} {text}"),
            level: 3,
            text,
            more,
            expanded: None,
            go,
            item: None,
        });
    }

    /// Everything that is known of a component.
    fn item(&mut self, n: usize, open: bool) {
        let all = &self.known.all;
        let item: &Item = &all.items[n];
        let file = self.file(item.file).to_owned();
        let key = format!("{file}#{} all", item.name);
        let row = Row {
            key: key.clone(),
            level: 1,
            text: item.name.clone(),
            more: format!("{}, {file}", item.form),
            expanded: None,
            go: Some(self.known.place_of(n)),
            item: Some(n),
        };
        if !self.open(row, true, open) {
            return;
        }
        self.out.push(Row {
            key: format!("{key} open"),
            level: 2,
            text: "Open it".into(),
            more: format!("{file}:{}", item.at.line + 1),
            expanded: None,
            go: Some(self.known.place_of(n)),
            item: Some(n),
        });
        let can = item.props.len() + item.unread.len();
        if let Some(under) = self.group(&key, "Can Be Given", can) {
            for (p, file) in item.props.iter().zip(&item.props_in) {
                let (text, more) = described(p);
                let place = self.known.place(*file, p.at, &p.name);
                self.leaf(&under, text, more, Some(place));
            }
            for more in &item.unread {
                self.leaf(&under, format!("More: {more}"), "not read".into(), None);
            }
        }
        if let Some(under) = self.group(&key, all.hooks_title, item.hooks.len()) {
            for h in &item.hooks {
                let about = match &h.about {
                    Some(What::Context(c)) => Some(all.contexts[*c].name.clone()),
                    Some(What::Package { package, name }) => Some(format!("{name} of {package}")),
                    _ => None,
                };
                let of = h.package.as_ref().map(|p| format!("of {p}"));
                let more: Vec<String> = about.into_iter().chain(of).collect();
                let place = self.known.place(item.file, h.at, &h.name);
                self.leaf(&under, h.name.clone(), more.join(", "), Some(place));
            }
        }
        if let Some(under) = self.group(&key, "Uses", item.uses.len()) {
            for u in &item.uses {
                self.used(&all.uses[*u], &under, 3, None);
            }
        }
        if let Some(under) = self.group(&key, "Used By", item.used_by.len()) {
            for u in &item.used_by {
                let used = &all.uses[*u];
                let text = match used.by {
                    By::Item(i) => all.items[i].name.clone(),
                    By::File(f) => self.file(f).to_owned(),
                };
                let mut more = how(used);
                if !used.given.is_empty() || used.spreads {
                    let rest = used.spreads.then_some("…");
                    let given: Vec<&str> =
                        used.given.iter().map(String::as_str).chain(rest).collect();
                    more.push(format!("with {}", given.join(", ")));
                }
                if all.is_trial(used) {
                    more.push("to try it out".into());
                }
                let place = self.known.place(used.file, used.at, &used.written);
                self.leaf(&under, text, more.join(", "), Some(place));
            }
        }
        let shown: [(&str, &[Shown]); 2] = [("Routes", &item.routes), ("Stories", &item.stories)];
        for (title, all) in shown {
            if let Some(under) = self.group(&key, title, all.len()) {
                for s in all {
                    let more = self.file(s.file).to_owned();
                    let place = self.known.place(s.file, s.at, &s.name);
                    self.leaf(&under, s.name.clone(), more, Some(place));
                }
            }
        }
    }

    fn context(&mut self, n: usize) {
        let all = &self.known.all;
        let context = &all.contexts[n];
        let file = self.file(context.file).to_owned();
        let key = format!("{file}#{} context", context.name);
        let row = Row {
            key: key.clone(),
            level: 1,
            text: context.name.clone(),
            more: file,
            expanded: None,
            go: Some(self.known.place(context.file, context.at, &context.name)),
            item: None,
        };
        let inner = context.given.len() + context.read_by.len();
        if !self.open(row, inner > 0, true) {
            return;
        }
        if let Some(under) = self.group(&key, "Given By", context.given.len()) {
            for u in &context.given {
                let used = &all.uses[*u];
                let text = match used.by {
                    By::Item(i) => all.items[i].name.clone(),
                    By::File(f) => self.file(f).to_owned(),
                };
                let place = self.known.place(used.file, used.at, &used.written);
                self.leaf(&under, text, how(used).join(", "), Some(place));
            }
        }
        if let Some(under) = self.group(&key, "Read By", context.read_by.len()) {
            for i in &context.read_by {
                let item = &all.items[*i];
                let hook = (item.hooks.iter()).find(|h| h.about == Some(What::Context(n)));
                let at = hook.map_or(item.at, |h| h.at);
                let more = self.file(item.file).to_owned();
                let place = self.known.place(item.file, at, &item.name);
                self.leaf(&under, item.name.clone(), more, Some(place));
            }
        }
    }
}

impl ComponentsModel {
    /// Bring the rows up to what is known.
    pub fn view(&mut self, known: &Arc<Known>) {
        let asked = Asked {
            list: self.list,
            filter: self.filter.clone(),
            unused: self.unused,
            turns: self.turns,
        };
        let before = self.rows_of.as_ref();
        if before.is_some_and(|(k, a)| Arc::ptr_eq(k, known) && *a == asked) {
            return;
        }
        // What was asked about belongs to what was read then.
        if before.is_some_and(|(k, _)| !Arc::ptr_eq(k, known))
            && let Some(about) = &mut self.about
        {
            let all = known.all.items.iter().enumerate();
            let same = all.filter(|(_, i)| i.name == about.name);
            about.items = same.map(|(n, _)| n).collect();
            if about.items.is_empty() {
                self.about = None;
            }
        }
        self.rows = self.rows_for(known);
        self.rows_of = Some((Arc::clone(known), asked));
    }

    fn rows_for(&self, known: &Known) -> Vec<Row> {
        let all = &known.all;
        let words = self.filter.trim().to_lowercase();
        let fits = |name: &str| words.is_empty() || name.to_lowercase().contains(&words);
        let mut rows = Rows {
            known,
            model: self,
            out: Vec::new(),
        };
        if let Some(about) = &self.about {
            for n in &about.items {
                rows.item(*n, true);
            }
            return rows.out;
        }
        let mut own: Vec<usize> = (0..all.items.len())
            .filter(|n| !all.items[*n].trial && fits(&all.items[*n].name))
            .collect();
        own.sort_by_key(|n| (all.items[*n].name.to_lowercase(), *n));
        match self.list {
            // With a filter it begins with what fits.
            List::Tree if words.is_empty() => {
                let mut first = all.first();
                // Where files begin comes before what nobody uses.
                first.sort_by_key(|n| {
                    let item = &all.items[*n];
                    (
                        !all.has_user(*n),
                        item.routes.is_empty(),
                        item.name.to_lowercase(),
                    )
                });
                rows.tree(&first);
            }
            List::Tree => rows.tree(&own),
            List::All => {
                let unused = |n: usize| all.items[n].routes.is_empty() && !all.has_user(n);
                own.retain(|n| !self.unused || unused(*n));
                for n in own {
                    if !rows.full() {
                        rows.item(n, false);
                    }
                }
            }
            List::Contexts => {
                for n in (0..all.contexts.len()).filter(|n| fits(&all.contexts[*n].name)) {
                    if !rows.full() {
                        rows.context(n);
                    }
                }
            }
        }
        rows.out
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The name that only is shown.
    pub fn about(&self) -> Option<&str> {
        self.about.as_ref().map(|a| a.name.as_str())
    }

    /// Show only what was asked about, or all again.
    pub fn show(&mut self, about: Option<Wanted>) {
        if about.is_some() {
            self.filter.clear();
            self.unused = false;
            self.project = None;
            // What was read for the question is new to the rows too.
            self.rows_of = None;
        }
        self.about = about;
        self.turns += 1;
    }

    fn is_open(&self, key: &str, otherwise: bool) -> bool {
        self.opened.contains(key) || otherwise && !self.closed.contains(key)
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
}
