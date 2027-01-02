//! The Style Sheets window (P4E-045): what the core read
//! ([`ide_core::stylesheets::Known`]) as rows: variables in groups by what
//! they are, classes, sheets, and what has to be so for rules to hold.
//! Made again only when what was read, the filter or the choice changed.

use std::collections::BTreeSet;
use std::sync::Arc;

use ide_core::contracts::colour::Colour;
use ide_core::frameworks::Place;
use ide_core::stylesheets::{
    Class, Definition, Kind, Known, Made, Spot, Variable, Wanted, colour_of,
};

/// What the window lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    #[default]
    Variables,
    Classes,
    Sheets,
    Conditions,
}

pub const LISTS: [(List, &str); 4] = [
    (List::Variables, "Variables"),
    (List::Classes, "Classes"),
    (List::Sheets, "Sheets"),
    (List::Conditions, "Conditions"),
];

const KINDS: [(Kind, &str); 7] = [
    (Kind::Colour, "Colours"),
    (Kind::Size, "Sizes"),
    (Kind::Font, "Fonts"),
    (Kind::Shadow, "Shadows"),
    (Kind::Time, "Times"),
    (Kind::Number, "Numbers"),
    (Kind::Other, "Others"),
];

const MAX_ROWS: usize = 20_000;
/// Places that are listed of one thing. All are counted.
const MAX_PLACES: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What it is known by. It stays the same when the files are read again.
    pub key: String,
    /// 1 for the outermost.
    pub level: usize,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    pub expanded: Option<bool>,
    pub go: Option<Place>,
    /// The variable that it is: index into the variables.
    pub variable: Option<usize>,
    /// The colour that it is, to be shown beside it.
    pub colour: Option<Colour>,
    /// It does not work as it is written.
    pub wrong: bool,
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
    wrong: bool,
    turns: usize,
}

#[derive(Debug, Default)]
pub struct StylesModel {
    pub list: List,
    pub filter: String,
    /// Only what nobody was found to use.
    pub unused: bool,
    /// Only what does not work as it is written.
    pub wrong: bool,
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
    let named = all.variables.iter().filter(|v| !v.definitions.is_empty());
    format!(
        "{}, {} in {}. Names were looked for in {}.",
        counted(named.count(), "variable", "variables"),
        counted(all.classes.len(), "class", "classes"),
        counted(all.sheets.len(), "sheet", "sheets"),
        counted(all.pages, "page or code file", "pages and code files"),
    )
}

/// What could not be read.
pub fn gaps(known: &Known) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(cut) = known.cut {
        out.push(cut.to_owned());
    }
    if known.unread > 0 {
        let files = counted(known.unread, "file", "files");
        out.push(format!("{files} could not be read or are over 2 MiB."));
    }
    out
}

/// What a class or variable has to be found by.
struct Rows<'a> {
    known: &'a Known,
    model: &'a StylesModel,
    out: Vec<Row>,
}

impl Rows<'_> {
    fn full(&self) -> bool {
        self.out.len() >= MAX_ROWS
    }

    fn at(&self, spot: &Spot) -> String {
        format!("{}:{}", self.known.all.files[spot.file], spot.line + 1)
    }

    fn row(key: String, level: usize, text: impl Into<String>, more: impl Into<String>) -> Row {
        Row {
            key,
            level,
            text: text.into(),
            more: more.into(),
            expanded: None,
            go: None,
            variable: None,
            colour: None,
            wrong: false,
        }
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

    /// A row that leads to a place.
    fn place(&mut self, key: String, level: usize, text: String, more: String, at: &Spot) {
        let go = Some(self.known.place(at, &text));
        let row = Self::row(key, level, text, more);
        self.out.push(Row { go, ..row });
    }

    /// A group of places, and how many more there are.
    fn places(&mut self, key: &str, level: usize, name: &str, all: &[(String, String, &Spot)]) {
        if all.is_empty() {
            return;
        }
        let key = format!("{key}/{name}");
        let row = Self::row(key.clone(), level, name, all.len().to_string());
        if !self.open(row, true, true) {
            return;
        }
        for (n, (text, more, at)) in all.iter().take(MAX_PLACES).enumerate() {
            self.place(
                format!("{key}/{n}"),
                level + 1,
                text.clone(),
                more.clone(),
                at,
            );
        }
        if let Some(more) = all.len().checked_sub(MAX_PLACES + 1) {
            let text = format!("And {} more", more + 1);
            self.out
                .push(Self::row(format!("{key}/more"), level + 1, text, ""));
        }
    }

    fn definition(&self, d: &Definition) -> (String, String, Option<Colour>) {
        let all = &self.known.all;
        let worth = all.worth(&d.value, &d.reads);
        let colour = worth.as_deref().and_then(colour_of);
        let text = match d.value.is_empty() {
            true => "empty".to_owned(),
            false => d.value.clone(),
        };
        let mut more = Vec::new();
        if let Some(worth) = worth.filter(|w| *w != d.value) {
            more.push(format!("that is {worth}"));
        }
        match d.made {
            Made::Declared => {}
            Made::Default => more.push("when it has no value yet".into()),
            Made::Registered => more.push("registered with this first value".into()),
            Made::Theme => more.push("theme".into()),
        }
        if !d.selector.is_empty() {
            more.push(format!("in {}", d.selector));
        }
        more.extend(d.conditions.iter().cloned());
        more.push(self.at(&d.at));
        (text, more.join(", "), colour)
    }

    fn variable(&mut self, n: usize, level: usize, otherwise: bool) {
        let all = &self.known.all;
        let v = &all.variables[n];
        let file = v.file.map(|f| all.files[f].as_str());
        let key = format!("variable/{}/{}", v.name, file.unwrap_or(""));
        let mut more = Vec::new();
        if let Some(worth) = &v.worth {
            more.push(worth.clone());
        }
        if v.definitions.len() > 1 {
            more.push(format!("{} values", v.definitions.len()));
        }
        let wrong = v.missing || v.circle;
        if v.missing {
            more.push("read, but no value was found here".into());
        } else if v.circle {
            more.push("made of itself, so it has no value".into());
        } else if !v.is_used() {
            more.push("no use found".into());
        }
        if let Some(file) = file {
            more.push(file.into());
        }
        let first = (v.definitions.first().map(|d| &all.definitions[*d].at))
            .or_else(|| v.uses.first().map(|u| &u.at));
        let row = Row {
            go: first.map(|at| self.known.place(at, &v.name)),
            variable: Some(n),
            colour: v.worth.as_deref().and_then(colour_of),
            wrong,
            ..Self::row(key.clone(), level, v.name.clone(), more.join(", "))
        };
        if !self.open(row, true, otherwise) {
            return;
        }
        for (i, d) in v.definitions.iter().enumerate().take(MAX_PLACES) {
            let d = &all.definitions[*d];
            let (text, more, colour) = self.definition(d);
            self.out.push(Row {
                go: Some(self.known.place(&d.at, &v.name)),
                colour,
                ..Self::row(format!("{key}/value/{i}"), level + 1, text, more)
            });
        }
        let used: Vec<(String, String, &Spot)> = (v.uses.iter())
            .map(|u| {
                let text = match (u.defines, u.within.as_str()) {
                    (Some(d), _) => all.variables[d].name.clone(),
                    (None, "") => "in a page or code".into(),
                    (None, within) => within.to_owned(),
                };
                let mut more = Vec::new();
                if let Some(other) = &u.fallback {
                    more.push(format!("otherwise {other}"));
                }
                if !u.selector.is_empty() {
                    more.push(format!("in {}", u.selector));
                }
                more.push(self.at(&u.at));
                (text, more.join(", "), &u.at)
            })
            .collect();
        self.places(&key, level + 1, "Read By", &used);
        let given: Vec<_> = (v.given.iter())
            .map(|g| ("a page or code".to_owned(), self.at(g), g))
            .collect();
        self.places(&key, level + 1, "Given a Value By", &given);
        let classes: Vec<_> = (v.utilities.iter())
            .map(|(class, at)| (class.clone(), self.at(at), at))
            .collect();
        self.places(&key, level + 1, "Classes Made of It", &classes);
    }

    fn class(&mut self, class: &Class, otherwise: bool) {
        let all = &self.known.all;
        let file = class.file.map(|f| all.files[f].as_str());
        let key = format!("class/{}/{}", class.name, file.unwrap_or(""));
        let mut more = vec![counted(class.rules.len(), "rule", "rules")];
        if class.begins {
            more.push("the sheet makes the rest".into());
        } else if !class.uses.is_empty() {
            more.push(format!(
                "named {}",
                counted(class.uses.len(), "time", "times")
            ));
        } else if !class.maybe.is_empty() {
            more.push("code may make this name".into());
        } else if !class.words.is_empty() {
            more.push("only the word is in code".into());
        } else {
            more.push("no use found".into());
        }
        if let Some(file) = file {
            more.push(format!("only in {file}"));
        }
        let row = Row {
            go: (class.rules.first()).map(|r| self.known.place(&r.at, &class.name)),
            ..Self::row(key.clone(), 1, format!(".{}", class.name), more.join(", "))
        };
        if !self.open(row, true, otherwise) {
            return;
        }
        let rules: Vec<_> = (class.rules.iter())
            .map(|r| {
                let mut more = r.conditions.clone();
                more.push(self.at(&r.at));
                (r.selector.clone(), more.join(", "), &r.at)
            })
            .collect();
        self.places(&key, 2, "Rules", &rules);
        let uses: Vec<_> = (class.uses.iter())
            .map(|(at, by)| (self.at(at), by.unwrap_or("").to_owned(), at))
            .collect();
        self.places(&key, 2, "Named In", &uses);
        let maybe: Vec<_> = class
            .maybe
            .iter()
            .map(|at| (self.at(at), String::new(), at))
            .collect();
        self.places(&key, 2, "Can Be Made In", &maybe);
        for (n, file) in class.words.iter().take(MAX_PLACES).enumerate() {
            let text = format!("The word is in {}", all.files[*file]);
            self.out
                .push(Self::row(format!("{key}/word/{n}"), 2, text, ""));
        }
    }

    fn sheet(&mut self, n: usize) {
        let all = &self.known.all;
        let sheet = &all.sheets[n];
        let name = &all.files[sheet.file];
        let key = format!("sheet/{name}/{n}");
        let mut more = vec![
            counted(sheet.rules, "rule", "rules"),
            counted(sheet.variables, "variable", "variables"),
            counted(sheet.classes, "class", "classes"),
        ];
        if let Some((why, at)) = &sheet.broken {
            more.push(format!("{why}, line {}", at.line + 1));
        }
        let top = Spot {
            file: sheet.file,
            line: 0,
            character: 0,
            bytes: 0..0,
        };
        let at = sheet.broken.as_ref().map_or(&top, |(_, at)| at);
        let row = Row {
            go: Some(self.known.place(at, name)),
            wrong: sheet.broken.is_some() || sheet.imports.iter().any(|i| i.missing),
            ..Self::row(key.clone(), 1, name.clone(), more.join(", "))
        };
        let inner = !(sheet.imports.is_empty() && sheet.loaded.is_empty());
        if !self.open(row, inner, false) {
            return;
        }
        let imports: Vec<_> = (sheet.imports.iter())
            .map(|i| {
                let mut more = Vec::new();
                match i.to {
                    Some(to) => more.push(all.files[to].clone()),
                    None if i.missing => more.push("not found".into()),
                    None => more.push("outside of the open folders".into()),
                }
                if !i.with.is_empty() {
                    more.push(i.with.clone());
                }
                (i.target.clone(), more.join(", "), &i.at)
            })
            .collect();
        self.places(&key, 2, "Brings In", &imports);
        let loaded: Vec<_> = sheet
            .loaded
            .iter()
            .map(|at| (self.at(at), String::new(), at))
            .collect();
        self.places(&key, 2, "Loaded By", &loaded);
    }
}

impl StylesModel {
    /// Bring the rows up to what is known.
    pub fn view(&mut self, known: &Arc<Known>) {
        let asked = Asked {
            list: self.list,
            filter: self.filter.clone(),
            unused: self.unused,
            wrong: self.wrong,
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
            let same = |all: &mut dyn Iterator<Item = (usize, &str)>| {
                all.filter(|(_, name)| *name == about.name)
                    .map(|(n, _)| n)
                    .collect::<Vec<_>>()
            };
            let variables = known.all.variables.iter().map(|v| v.name.as_str());
            let classes = known.all.classes.iter().map(|c| c.name.as_str());
            if about.classes.is_empty() {
                about.variables = same(&mut variables.enumerate());
            } else {
                about.classes = same(&mut classes.enumerate());
            }
            if about.variables.is_empty() && about.classes.is_empty() {
                self.about = None;
            }
        }
        self.rows = self.rows_for(known);
        self.rows_of = Some((Arc::clone(known), asked));
    }

    fn rows_for(&self, known: &Known) -> Vec<Row> {
        let all = &known.all;
        let mut rows = Rows {
            known,
            model: self,
            out: Vec::new(),
        };
        if let Some(about) = &self.about {
            for n in &about.variables {
                rows.variable(*n, 1, true);
            }
            for n in &about.classes {
                rows.class(&all.classes[*n], true);
            }
            return rows.out;
        }
        let words = self.filter.trim().to_lowercase();
        let fits = |name: &str| words.is_empty() || name.to_lowercase().contains(&words);
        match self.list {
            List::Variables => {
                // A value fits too: who has this colour?
                let shown = |v: &Variable| {
                    (fits(&v.name) || v.worth.as_deref().is_some_and(fits))
                        && (!self.unused || !v.is_used())
                        && (!self.wrong || v.missing || v.circle)
                        && !(v.definitions.is_empty() && v.given.is_empty() && !v.missing)
                };
                for (kind, name) in KINDS {
                    let mut of: Vec<usize> = (0..all.variables.len())
                        .filter(|n| all.variables[*n].kind == kind && shown(&all.variables[*n]))
                        .collect();
                    if of.is_empty() {
                        continue;
                    }
                    of.sort_by_key(|n| (all.variables[*n].name.to_lowercase(), *n));
                    let row = Rows::row(format!("kind/{name}"), 1, name, of.len().to_string());
                    if rows.open(row, true, true) {
                        for n in of {
                            if !rows.full() {
                                rows.variable(n, 2, false);
                            }
                        }
                    }
                }
            }
            List::Classes => {
                for class in &all.classes {
                    let unused = !self.unused || !class.begins && all.is_unused(class);
                    if !rows.full() && unused && fits(&class.name) {
                        rows.class(class, false);
                    }
                }
            }
            List::Sheets => {
                for (n, sheet) in all.sheets.iter().enumerate() {
                    let wrong = sheet.broken.is_some() || sheet.imports.iter().any(|i| i.missing);
                    if !rows.full() && fits(&all.files[sheet.file]) && (!self.wrong || wrong) {
                        rows.sheet(n);
                    }
                }
            }
            List::Conditions => {
                let groups = [("Layers", &all.layers), ("Conditions", &all.conditions)];
                for (name, of) in groups {
                    for (text, places) in of.iter().filter(|(t, _)| fits(t)) {
                        let text = match name {
                            "Layers" => format!("@layer {text}"),
                            _ => text.clone(),
                        };
                        let places: Vec<_> = places
                            .iter()
                            .map(|at| (rows.at(at), String::new(), at))
                            .collect();
                        let key = format!("{name}/{text}");
                        let row = Rows::row(
                            key.clone(),
                            1,
                            text,
                            counted(places.len(), "place", "places"),
                        );
                        if !rows.full() && rows.open(row, true, false) {
                            for (n, (text, more, at)) in
                                places.into_iter().take(MAX_PLACES).enumerate()
                            {
                                rows.place(format!("{key}/{n}"), 2, text, more, at);
                            }
                        }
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
            (self.unused, self.wrong) = (false, false);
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
