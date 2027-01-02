//! The Steps window (P4E-060): what was read of the feature files and their
//! step definitions ([`ide_core::gherkin::Book`]) as rows, and the one that
//! is chosen with what can be done. Made again only when the book, the
//! filter or the choice changed.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ide_core::frameworks::Place;
use ide_core::gherkin::{Book, Defined, Fit, StepKind, Stood, Why};

/// What the window lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    /// Steps without a definition, or with several.
    #[default]
    ToDo,
    /// Steps of which it cannot be told.
    NotKnown,
    Features,
    Definitions,
    /// Definitions that no step means.
    Unused,
    Tags,
}

pub const LISTS: [(List, &str); 6] = [
    (List::ToDo, "To Do"),
    (List::NotKnown, "Not Known"),
    (List::Features, "Features"),
    (List::Definitions, "Definitions"),
    (List::Unused, "Unused"),
    (List::Tags, "Tags"),
];

/// Rows of one group. All are counted.
const MAX_OF_GROUP: usize = 2_000;

/// What stands before a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    None,
    /// Something is wrong.
    Wrong,
    /// It cannot be told.
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Feature(usize),
    Step(usize, usize),
    Definition(usize),
    Tag,
    /// A feature file and a line.
    At(usize, u32),
    More,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What it is known by. It stays the same when the files are read again.
    pub key: String,
    /// 1 for a group, 2 for what is in it.
    pub level: usize,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    pub expanded: Option<bool>,
    pub sign: Sign,
    item: Item,
    group: String,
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

/// What is chosen, to be read and acted on.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub title: String,
    /// What is so, a line each.
    pub said: Vec<String>,
    /// Where it can lead, with the words of each button.
    pub places: Vec<(String, Place)>,
    /// A step that gets a definition when asked.
    pub write: Option<Write>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    pub feature: PathBuf,
    pub line: u32,
    /// Files of the project with step definitions, the fullest first.
    pub files: Vec<(PathBuf, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    list: List,
    filter: String,
    turns: usize,
}

#[derive(Debug, Default)]
pub struct StepsModel {
    pub list: List,
    pub filter: String,
    /// Where new definitions go, when the person chose.
    pub into: Option<PathBuf>,
    /// Groups that are not as they are at first.
    turned: BTreeSet<String>,
    chosen: Option<String>,
    turns: usize,
    rows: Vec<Row>,
    rows_of: Option<(Arc<Book>, Asked)>,
}

fn counted(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// What was read, in one line.
pub fn summary(book: &Book) -> String {
    let steps: usize = book.features.iter().map(|f| f.steps.len()).sum();
    let (missing, several, unknown) = book.counts();
    let mut out = format!(
        "{}, {}, {}",
        counted(book.features.len(), "feature file", "feature files"),
        counted(steps, "step", "steps"),
        counted(
            book.definitions.len(),
            "step definition",
            "step definitions"
        ),
    );
    for (n, what) in [
        (missing, "without a definition"),
        (several, "with more than one"),
        (unknown, "not known"),
    ] {
        if n > 0 {
            out += &format!(", {n} {what}");
        }
    }
    out + "."
}

/// What was not read, or cannot be said.
pub fn gaps(book: &Book) -> Vec<String> {
    let mut out = Vec::new();
    if book.features.is_empty() && book.cut.is_none() {
        out.push("There is no feature file in this folder.".to_owned());
    }
    out.extend(book.cut.map(str::to_owned));
    if book.unread > 0 {
        let files = counted(book.unread, "feature file is", "feature files are");
        out.push(format!("{files} over 2 MiB, or could not be read."));
    }
    let faulty = book.features.iter().filter(|f| f.faults > 0).count();
    if faulty > 0 {
        let files = counted(faulty, "feature file has", "feature files have");
        out.push(format!("{files} lines that are no Gherkin."));
    }
    let closed = book.definitions.iter().filter(|d| d.why.is_some()).count();
    if closed > 0 {
        let some = counted(closed, "step definition", "step definitions");
        out.push(format!(
            "{some} cannot be tried. They are under Definitions."
        ));
    }
    out
}

fn kind(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Given => "Given",
        StepKind::When => "When",
        StepKind::Then => "Then",
        StepKind::Any => "Any step",
    }
}

fn place_of(d: &Defined) -> String {
    format!("{}:{}", d.label, d.line + 1)
}

fn why(d: &Defined) -> Option<String> {
    d.why.as_ref().map(|w| match w {
        Why::Wrong(what) => format!("It is wrong: {what}."),
        Why::NotRead(what) => format!("It cannot be tried: {what}."),
    })
}

fn of_step(step: &Stood) -> (String, Sign) {
    match &step.fit {
        Fit::Found(all) if all.len() > 1 => (format!("{} definitions", all.len()), Sign::None),
        Fit::Found(_) => (String::new(), Sign::None),
        Fit::Elsewhere(_) => ("only in another project".into(), Sign::Open),
        Fit::Several(all) => (format!("{} definitions fit", all.len()), Sign::Wrong),
        Fit::Missing => ("no definition".into(), Sign::Wrong),
        Fit::NotKnown(_) => ("not known".into(), Sign::Open),
    }
}

/// A group, and what is in it.
type Group = (Row, Vec<Row>);

impl StepsModel {
    /// Bring the rows up to date.
    pub fn view(&mut self, book: &Arc<Book>) {
        let asked = Asked {
            list: self.list,
            filter: self.filter.trim().to_lowercase(),
            turns: self.turns,
        };
        let same = self.rows_of.as_ref();
        if same.is_some_and(|(of, by)| Arc::ptr_eq(of, book) && *by == asked) {
            return;
        }
        let groups = match self.list {
            List::ToDo => self.steps(book, &asked.filter, |f| {
                matches!(f, Fit::Missing | Fit::Several(_))
            }),
            List::NotKnown => self.steps(book, &asked.filter, |f| {
                matches!(f, Fit::NotKnown(_) | Fit::Elsewhere(_))
            }),
            List::Features => self.steps(book, &asked.filter, |_| true),
            List::Definitions => self.definitions(book, &asked.filter, |_| true),
            List::Unused => self.definitions(book, &asked.filter, |d| book.unused(d)),
            List::Tags => self.tags(book, &asked.filter),
        };
        self.rows.clear();
        for (group, inside) in groups {
            let open = group.expanded == Some(true);
            let (count, key) = (inside.len(), group.key.clone());
            self.rows.push(group);
            if !open {
                continue;
            }
            self.rows.extend(inside.into_iter().take(MAX_OF_GROUP));
            if count > MAX_OF_GROUP {
                self.rows.push(Row {
                    key: format!("{key}/more"),
                    level: 2,
                    text: format!("And {} more", count - MAX_OF_GROUP),
                    more: String::new(),
                    expanded: None,
                    sign: Sign::None,
                    item: Item::More,
                    group: key,
                });
            }
        }
        self.rows_of = Some((Arc::clone(book), asked));
    }

    /// Whether a group shows what is in it. With a filter all do.
    fn open(&self, key: &str, words: &str) -> bool {
        let at_first = matches!(self.list, List::ToDo | List::NotKnown) || !words.is_empty();
        at_first != self.turned.contains(key)
    }

    fn steps(&self, book: &Book, words: &str, listed: impl Fn(&Fit) -> bool) -> Vec<Group> {
        let mut out = Vec::new();
        for (f, file) in book.features.iter().enumerate() {
            let name = format!("{} {}", file.name, file.label).to_lowercase();
            let all = name.contains(words);
            let fits = |s: &Stood| all || s.text.to_lowercase().contains(words);
            let key = format!("feature/{}", file.label);
            let (mut inside, mut keys) = (Vec::new(), BTreeSet::new());
            let steps = file.steps.iter().enumerate();
            for (s, step) in steps.filter(|(_, s)| listed(&s.fit) && fits(s)) {
                let mut own = format!("{key}/{}", step.text);
                while !keys.insert(own.clone()) {
                    own.push('+');
                }
                let (said, sign) = of_step(step);
                let line = format!("line {}", step.line + 1);
                inside.push(Row {
                    key: own,
                    level: 2,
                    text: format!("{} {}", step.keyword, step.text),
                    more: match said.is_empty() {
                        true => line,
                        false => format!("{said}, {line}"),
                    },
                    expanded: None,
                    sign,
                    item: Item::Step(f, s),
                    group: key.clone(),
                });
            }
            let features = self.list == List::Features;
            if inside.is_empty() && !(features && all) {
                continue;
            }
            let wrong = inside.iter().any(|r| r.sign == Sign::Wrong);
            let more = match features {
                true => format!(
                    "{}, {}, {}",
                    file.label,
                    counted(file.scenarios, "scenario", "scenarios"),
                    counted(file.cases, "run", "runs"),
                ),
                false => format!("{}, {}", file.label, inside.len()),
            };
            let group = Row {
                level: 1,
                text: match file.name.as_str() {
                    "" => "Feature without a name".into(),
                    name => name.to_owned(),
                },
                more,
                expanded: Some(self.open(&key, words)),
                sign: if wrong { Sign::Wrong } else { Sign::None },
                item: Item::Feature(f),
                group: key.clone(),
                key,
            };
            out.push((group, inside));
        }
        out
    }

    fn definitions(
        &self,
        book: &Book,
        words: &str,
        listed: impl Fn(&Defined) -> bool,
    ) -> Vec<Group> {
        let mut out: Vec<Group> = Vec::new();
        let mut keys = BTreeSet::new();
        for (n, d) in book.definitions.iter().enumerate() {
            let fits = || {
                let said = format!(
                    "{} {} {}",
                    d.text(),
                    d.label,
                    d.name.as_deref().unwrap_or("")
                );
                said.to_lowercase().contains(words)
            };
            if !listed(d) || !fits() {
                continue;
            }
            let group = format!("file/{}", d.label);
            if out.last().is_none_or(|(g, _)| g.key != group) {
                out.push((
                    Row {
                        key: group.clone(),
                        level: 1,
                        text: d.label.clone(),
                        more: String::new(),
                        expanded: Some(self.open(&group, words)),
                        sign: Sign::None,
                        item: Item::More,
                        group: group.clone(),
                    },
                    Vec::new(),
                ));
            }
            let mut key = format!("{group}/{}", d.text());
            while !keys.insert(key.clone()) {
                key.push('+');
            }
            let used = match (&d.why, d.uses.len()) {
                (Some(Why::Wrong(_)), _) => "wrong".to_owned(),
                (Some(Why::NotRead(_)), _) => "cannot be tried".to_owned(),
                (None, 0) => "no step".to_owned(),
                (None, n) => counted(n, "step", "steps"),
            };
            if let Some((_, inside)) = out.last_mut() {
                inside.push(Row {
                    key,
                    level: 2,
                    text: format!("{} {}", kind(d.kind), d.text()),
                    more: format!("{used}, line {}", d.line + 1),
                    expanded: None,
                    sign: match d.why {
                        Some(Why::Wrong(_)) => Sign::Wrong,
                        Some(Why::NotRead(_)) => Sign::Open,
                        None => Sign::None,
                    },
                    item: Item::Definition(n),
                    group,
                });
            }
        }
        for (group, inside) in &mut out {
            group.more = inside.len().to_string();
        }
        out
    }

    fn tags(&self, book: &Book, words: &str) -> Vec<Group> {
        let fits = book.tags.iter();
        fits.filter(|t| t.name.to_lowercase().contains(words))
            .map(|tag| {
                let key = format!("tag/{}", tag.name);
                let inside = tag.places.iter().map(|(f, line)| {
                    let file = &book.features[*f];
                    Row {
                        key: format!("{key}/{}:{line}", file.label),
                        level: 2,
                        text: file.name.clone(),
                        more: format!("{}:{}", file.label, line + 1),
                        expanded: None,
                        sign: Sign::None,
                        item: Item::At(*f, *line),
                        group: key.clone(),
                    }
                });
                let group = Row {
                    level: 1,
                    text: tag.name.clone(),
                    more: tag.places.len().to_string(),
                    expanded: Some(self.open(&key, words)),
                    sign: Sign::None,
                    item: Item::Tag,
                    group: key.clone(),
                    key: key.clone(),
                };
                (group, inside.collect())
            })
            .collect()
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

    /// Where a double click leads.
    pub fn place(&self) -> Option<Place> {
        let (book, _) = self.rows_of.as_ref()?;
        let row = self.rows.iter().find(|r| self.is_chosen(r))?;
        let at = |f: usize, line: u32| {
            let file = &book.features[f];
            place(&file.path, line, 0, &file.label)
        };
        match row.item {
            Item::Step(f, s) => Some(at(f, book.features[f].steps[s].line)),
            Item::At(f, line) => Some(at(f, line)),
            Item::Definition(d) => Some(go(&book.definitions[d])),
            Item::Feature(f) => Some(at(f, 0)),
            Item::Tag | Item::More => None,
        }
    }

    /// The chosen row, when it is listed and there is more to say.
    pub fn detail(&self) -> Option<Detail> {
        let (book, _) = self.rows_of.as_ref()?;
        let row = self.rows.iter().find(|r| self.is_chosen(r))?;
        let here = self.place()?;
        match row.item {
            Item::Step(f, s) => {
                let (file, step) = (&book.features[f], &book.features[f].steps[s]);
                let mut said = Vec::new();
                if let Some(filled) = &step.filled {
                    said.push(format!("With a row of its examples: {filled}"));
                }
                let mut places = vec![(format!("Go to {}", here.name), here)];
                let mut lead = |all: &[usize]| {
                    for d in all.iter().take(8) {
                        let d = &book.definitions[*d];
                        places.push((format!("Definition in {}", place_of(d)), go(d)));
                    }
                };
                match &step.fit {
                    Fit::Found(all) => {
                        lead(all);
                        let d = &book.definitions[all[0]];
                        said.push(format!("It means “{}”.", d.text()));
                        if let Some(name) = d.unknown().first() {
                            said.push(format!(
                                "Sorite does not know what {{{name}}} stands for, so this may be another."
                            ));
                        }
                    }
                    Fit::Elsewhere(all) => {
                        lead(all);
                        said.push(format!(
                            "No definition of its own project fits, and one of {} does. Sorite does not know whether it is used here.",
                            book.projects[book.definitions[all[0]].project].1
                        ));
                    }
                    Fit::Several(all) => {
                        lead(all);
                        said.push(
                            "More than one definition fits. Cucumber stops at such a step.".into(),
                        );
                    }
                    Fit::Missing => said.push("No step definition fits it.".into()),
                    Fit::NotKnown(why) => said.push(why.clone()),
                }
                let write = (step.fit == Fit::Missing).then(|| Write {
                    feature: file.path.clone(),
                    line: step.line,
                    files: files_of(book, file.project),
                });
                Some(Detail {
                    title: format!("{} {}", step.keyword, step.text),
                    said,
                    places,
                    write,
                })
            }
            Item::Definition(d) => {
                let d = &book.definitions[d];
                let mut said = Vec::new();
                said.extend(d.name.as_ref().map(|n| format!("Function {n}")));
                said.extend(why(d));
                if d.scoped {
                    said.push("It has a scope, so it only counts in some scenarios.".into());
                }
                for name in d.unknown() {
                    said.push(format!("Nobody here says what {{{name}}} stands for."));
                }
                if d.uses.is_empty() && d.why.is_none() {
                    said.push(match book.unused(d) {
                        true => "No step of these folders means it.".into(),
                        false => "No step that was read means it.".into(),
                    });
                }
                let mut places = vec![(format!("Go to {}", here.name), here)];
                for (f, s) in d.uses.iter().take(8) {
                    let file = &book.features[*f];
                    let line = file.steps[*s].line;
                    let to = place(&file.path, line, 0, &file.label);
                    places.push((format!("Step in {}", to.name), to));
                }
                if d.uses.len() > 8 {
                    said.push(format!(
                        "{} steps mean it. The first are here.",
                        d.uses.len()
                    ));
                }
                Some(Detail {
                    title: format!("{} {}", kind(d.kind), d.text()),
                    said,
                    places,
                    write: None,
                })
            }
            Item::Feature(_) | Item::At(..) | Item::Tag | Item::More => None,
        }
    }

    /// Open a group or close it.
    pub fn toggle(&mut self, row: &Row) {
        if row.expanded.is_none() {
            return;
        }
        if !self.turned.remove(&row.key) {
            self.turned.insert(row.key.clone());
        }
        self.turns += 1;
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.chosen = self.rows.get(to).map(|r| r.key.clone());
    }

    /// Choose the group that the chosen row is in.
    pub fn up(&mut self) {
        let of = self.rows.iter().find(|r| self.is_chosen(r));
        self.chosen = of.map(|r| r.group.clone());
    }
}

fn place(path: &std::path::Path, line: u32, character: u32, label: &str) -> Place {
    Place {
        path: path.to_path_buf(),
        line,
        character,
        name: format!("{label}:{}", line + 1),
    }
}

fn go(d: &Defined) -> Place {
    place(&d.path, d.line, d.character, &d.label)
}

fn files_of(book: &Book, project: usize) -> Vec<(PathBuf, String)> {
    let mut all: Vec<(usize, &PathBuf, &str)> = Vec::new();
    for d in book.definitions.iter().filter(|d| d.project == project) {
        match all.iter_mut().find(|(_, path, _)| *path == &d.path) {
            Some(known) => known.0 += 1,
            None => all.push((1, &d.path, &d.label)),
        }
    }
    all.sort_by_key(|(n, _, label)| (std::cmp::Reverse(*n), *label));
    let files = all.into_iter();
    files.map(|(_, p, l)| (p.clone(), l.to_owned())).collect()
}
