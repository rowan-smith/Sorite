//! The Dependency Injection window (P4E-061): what the core read
//! ([`ide_core::injection::Wired`]) as rows: the problems, what is
//! registered by how long it lives, and who else asks. Made again only
//! when what was read, the filter or the choice changed.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use ide_core::frameworks::Place;
use ide_core::injection::contract::Lifetime;
use ide_core::injection::tools::{Answer, Item, Registration};
use ide_core::injection::{Shown, Wired};

pub use ide_core::injection::VIEW as INJECTION_VIEW;

/// Where a row leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Go {
    /// To where an item is declared.
    Item(usize),
    Registration(usize),
    /// To where a question is asked.
    Asked(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is known by. It stays the same when the project is read
    /// again.
    pub key: String,
    /// 1 for a group.
    pub level: usize,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    /// What is wrong.
    pub warning: Option<String>,
    pub expanded: Option<bool>,
    pub go: Option<Go>,
    /// The item that it is about.
    pub item: Option<usize>,
}

impl Row {
    /// All of it, for a screen reader.
    pub fn said(&self) -> String {
        let parts = [Some(self.text.as_str()), Some(self.more.as_str())];
        let parts = parts.into_iter().flatten().filter(|p| !p.is_empty());
        let all: Vec<&str> = parts.chain(self.warning.as_deref()).collect();
        all.join(", ")
    }
}

pub const PROBLEMS: &str = "Problems";
const UNKNOWN: &str = "Lifetime not known";
const THEMSELVES: &str = "Used without a registration";
const OTHERS: &str = "Ask and are not registered";

#[derive(Debug, Default)]
pub struct InjectionModel {
    pub filter: String,
    /// Only what has a problem.
    pub problems_only: bool,
    /// The project that was chosen, when it is not that of the report.
    pub project: Option<String>,
    /// Only what was asked about in the editor.
    about: Option<Shown>,
    closed: BTreeSet<String>,
    opened: BTreeSet<String>,
    chosen: Option<String>,
    turns: usize,
    rows: Vec<Row>,
    rows_of: Option<(Arc<Wired>, String, bool, usize)>,
}

fn short(place: &Place, root: Option<&Path>) -> String {
    let path = root
        .and_then(|r| place.path.strip_prefix(r).ok())
        .unwrap_or(&place.path);
    format!("{}:{}", path.display(), place.line + 1)
}

fn simple(name: &str) -> &str {
    name.split('<').next().unwrap_or(name)
}

/// What a registration says besides its type.
fn terms(r: &Registration) -> Vec<String> {
    let p = &r.provided;
    let key = p.key.as_ref().map(|k| format!("key {k}"));
    let first = p.primary.then(|| "primary".to_owned());
    key.into_iter()
        .chain(first)
        .chain(p.condition.clone())
        .collect()
}

impl InjectionModel {
    /// Bring the rows up to what is known.
    pub fn view(&mut self, wired: &Arc<Wired>, root: Option<&Path>) {
        let same = self
            .rows_of
            .as_ref()
            .is_some_and(|(w, filter, only, turns)| {
                Arc::ptr_eq(w, wired)
                    && *filter == self.filter
                    && *only == self.problems_only
                    && *turns == self.turns
            });
        if same {
            return;
        }
        // What was asked about belongs to what was read then.
        if self
            .rows_of
            .as_ref()
            .is_some_and(|(w, ..)| !Arc::ptr_eq(w, wired))
        {
            let names: Option<(String, Vec<usize>)> = self.about.take().map(|a| {
                let of = wired.all.of_service(&a.name);
                let mut items: Vec<usize> = of.map(|r| wired.all.registrations[r].item).collect();
                items.extend(wired.all.named(&a.name));
                items.sort_unstable();
                items.dedup();
                (a.name, items)
            });
            self.about = (names.filter(|(_, items)| !items.is_empty()))
                .map(|(name, items)| Shown { name, items });
        }
        self.rows = self.rows_for(wired, root);
        self.rows_of = Some((
            Arc::clone(wired),
            self.filter.clone(),
            self.problems_only,
            self.turns,
        ));
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The name that only is shown.
    pub fn about(&self) -> Option<&str> {
        self.about.as_ref().map(|a| a.name.as_str())
    }

    /// Show only what was asked about, or all again.
    pub fn show(&mut self, about: Option<Shown>) {
        if about.is_some() {
            self.filter.clear();
            self.problems_only = false;
            self.project = None;
            // What was read for the question is new to the rows too.
            self.rows_of = None;
        }
        self.about = about;
        self.turns += 1;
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
        if self.opened.contains(key) {
            return true;
        }
        otherwise && !self.closed.contains(key)
    }

    fn rows_for(&self, wired: &Wired, root: Option<&Path>) -> Vec<Row> {
        let all = &wired.all;
        let words = self.filter.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&words);
        let mut problem_of: Vec<Vec<&str>> = vec![Vec::new(); all.items.len()];
        for p in &all.problems {
            let mut items: Vec<usize> = p.asks.iter().map(|a| all.asks[*a].item).collect();
            items.sort_unstable();
            items.dedup();
            for i in items {
                problem_of[i].push(&p.message);
            }
        }
        let only = self.about.as_ref().map(|a| &a.items);
        let fits = |n: usize, item: &Item| {
            only.is_none_or(|o| o.contains(&n))
                && (!self.problems_only || !problem_of[n].is_empty())
                && (words.is_empty()
                    || has(&item.name)
                    || (item.registered.iter()).any(|r| {
                        let p = &all.registrations[*r].provided;
                        p.services.iter().any(|s| has(s)) || p.key.as_deref().is_some_and(has)
                    }))
        };
        // Groups in the order of how long they live.
        let mut groups: Vec<((u8, String), Vec<usize>)> = Vec::new();
        for (n, item) in all.items.iter().enumerate() {
            if !fits(n, item) {
                continue;
            }
            let group = match item.registered.first() {
                Some(r) => {
                    let p = &all.registrations[*r].provided;
                    let rank = match p.lifetime {
                        Some(Lifetime::Application) => 0,
                        Some(Lifetime::Scope) => 1,
                        Some(Lifetime::Each) => 2,
                        None => 3,
                    };
                    let name = match p.lifetime_name.as_str() {
                        "" => UNKNOWN,
                        name => name,
                    };
                    (rank, name.to_owned())
                }
                None if !item.asked_by.is_empty() => (4, THEMSELVES.to_owned()),
                None => (5, OTHERS.to_owned()),
            };
            match groups.iter_mut().find(|(g, _)| *g == group) {
                Some((_, items)) => items.push(n),
                None => groups.push((group, vec![n])),
            }
        }
        groups.sort();
        let mut out = Vec::new();
        let group = |out: &mut Vec<Row>, title: &str, count: usize| {
            let expanded = self.is_open(title, true);
            out.push(Row {
                key: title.to_owned(),
                level: 1,
                text: title.to_owned(),
                more: count.to_string(),
                warning: None,
                expanded: Some(expanded),
                go: None,
                item: None,
            });
            expanded
        };
        let problems: Vec<(usize, _)> = (all.problems.iter().enumerate())
            .filter(|(_, p)| words.is_empty() || has(&p.message))
            .filter(|(_, p)| {
                only.is_none_or(|o| p.asks.iter().any(|a| o.contains(&all.asks[*a].item)))
            })
            .collect();
        if !problems.is_empty() && group(&mut out, PROBLEMS, problems.len()) {
            for (_, p) in &problems {
                let first = p.asks.first().copied();
                out.push(Row {
                    key: format!("problem {}", p.message),
                    level: 2,
                    text: String::new(),
                    more: String::new(),
                    warning: Some(p.message.clone()),
                    expanded: None,
                    go: first.map(Go::Asked),
                    item: first.map(|a| all.asks[a].item),
                });
            }
        }
        for ((_, title), mut items) in groups {
            if !group(&mut out, &title, items.len()) {
                continue;
            }
            items.sort_by_key(|n| (all.items[*n].name.to_lowercase(), *n));
            for n in items {
                let wrong = problem_of[n].len();
                self.item_rows(wired, root, n, wrong, only.is_some(), &mut out);
            }
        }
        out
    }

    fn item_rows(
        &self,
        wired: &Wired,
        root: Option<&Path>,
        n: usize,
        wrong: usize,
        open: bool,
        out: &mut Vec<Row>,
    ) {
        let all = &wired.all;
        let item = &all.items[n];
        // Two of the same name are told apart by where they are.
        let place = wired.place_of(n);
        let key = match place {
            Some(p) => format!("{} {}", item.name, p.path.display()),
            None => item.name.clone(),
        };
        let mut services: Vec<&str> = (item.registered.iter())
            .flat_map(|r| &all.registrations[*r].provided.services)
            .map(String::as_str)
            .filter(|s| simple(s) != item.name)
            .collect();
        services.dedup();
        let mut more: Vec<String> = Vec::new();
        if !services.is_empty() {
            more.push(format!("as {}", services.join(", ")));
        }
        if let [one] = item.registered[..] {
            more.extend(terms(&all.registrations[one]));
        }
        let expanded = self.is_open(&key, open);
        let inner = item.registered.len() + item.asks.len() + item.asked_by.len();
        out.push(Row {
            key: key.clone(),
            level: 2,
            text: item.name.clone(),
            more: more.join(", "),
            warning: match wrong {
                0 => None,
                1 => Some("1 problem".into()),
                n => Some(format!("{n} problems")),
            },
            expanded: (inner > 0).then_some(expanded),
            go: place.is_some().then_some(Go::Item(n)),
            item: Some(n),
        });
        if !expanded {
            return;
        }
        let mut line = |kind: &str, at: usize, text: String, more: String, go: Go| {
            out.push(Row {
                key: format!("{key} {kind} {text} {at}"),
                level: 3,
                text,
                more,
                warning: None,
                expanded: None,
                go: Some(go),
                item: Some(n),
            });
        };
        for (at, r) in item.registered.iter().enumerate() {
            let of = &all.registrations[*r];
            let mut more = terms(of);
            more.insert(0, short(&wired.registered[*r], root));
            line(
                "registered",
                at,
                format!("Registered as {}", of.provided.services.join(", ")),
                more.join(", "),
                Go::Registration(*r),
            );
        }
        let name = |r: &usize| all.items[all.registrations[*r].item].name.as_str();
        let names = |all: &[usize], between: &str| {
            let names: Vec<&str> = all.iter().map(name).collect();
            names.join(between)
        };
        for (at, a) in item.asks.iter().enumerate() {
            let ask = &all.asks[*a];
            let gets = match &ask.answer {
                Answer::One(r) => name(r).to_owned(),
                Answer::All(all) => format!("all: {}", names(all, ", ")),
                Answer::Several(all) => format!("one of {}", names(all, ", ")),
                Answer::Itself(_) => String::new(),
                Answer::Framework => "from the framework".into(),
                Answer::Nothing => "no registration found".into(),
            };
            let asked = &ask.asked;
            let gets = (gets != simple(&asked.service)).then_some(gets);
            let key = asked.key.as_ref().map(|k| format!("key {k}"));
            let how = [(asked.optional, "optional"), (asked.later, "later")];
            let how = how
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, w)| (*w).to_owned());
            let more: Vec<String> = (gets.into_iter().filter(|g| !g.is_empty()))
                .chain(key)
                .chain(how)
                .collect();
            line(
                "asks",
                at,
                format!("Asks for {}", asked.service),
                more.join(", "),
                Go::Asked(*a),
            );
        }
        for (at, a) in item.asked_by.iter().enumerate() {
            let ask = &all.asks[*a];
            let who = &all.items[ask.item].name;
            let more = match simple(&ask.asked.service) == item.name {
                true => String::new(),
                false => format!("as {}", ask.asked.service),
            };
            line(
                "asked",
                at,
                format!("Asked for by {who}"),
                more,
                Go::Asked(*a),
            );
        }
    }
}

fn counted(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// What was read, in one line.
pub fn summary(wired: &Wired) -> String {
    let all = &wired.all;
    format!(
        "{}, {}, {}. Read from the source; nothing was run.",
        counted(all.registrations.len(), "registration", "registrations"),
        counted(all.asks.len(), "question", "questions"),
        counted(all.problems.len(), "problem", "problems"),
    )
}

/// The place that a row leads to.
pub fn place_of<'a>(wired: &'a Wired, go: &Go) -> Option<&'a Place> {
    match go {
        Go::Item(n) => wired.place_of(*n),
        Go::Registration(r) => wired.registered.get(*r),
        Go::Asked(a) => wired.asked.get(*a),
    }
}
