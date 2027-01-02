//! JSON Schema Studio (P4E-059): the schema that the core read
//! ([`ide_core::json_schema`]) as the rows of a tree, and the words for what
//! was found. The rows are made again only when the schema, the filter or
//! what is folded changed.

use std::collections::BTreeSet;
use std::ops::Range;

use ide_core::json_schema::engine::Part;
use ide_core::json_schema::tools::compare::{Comparison, Effect};
use ide_core::json_schema::{Checked, Described, Found, Sample, Shown};

/// What the window shows of a schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Structure,
    Check,
    Samples,
    Compare,
    Files,
}

impl Page {
    pub const ALL: [Self; 5] = [
        Self::Structure,
        Self::Check,
        Self::Samples,
        Self::Compare,
        Self::Files,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Structure => "Structure",
            Self::Check => "Check",
            Self::Samples => "Samples",
            Self::Compare => "Compare",
            Self::Files => "Files",
        }
    }
}

/// A row: a part by its number, and whether what is in it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub part: usize,
    /// `None` when nothing is in it.
    pub expanded: Option<bool>,
}

#[derive(Debug)]
pub struct JsonSchemaModel {
    pub page: Page,
    pub filter: String,
    /// The revision to compare with, as it is typed.
    pub revision: String,
    /// Only what accepts less or is unclear, in a comparison.
    pub risky_only: bool,
    /// Which files the schema is for, as it is typed.
    pub files: String,
    pub count: usize,
    pub seed: u64,
    /// The active document that was last asked to be shown.
    pub followed: Option<ide_core::documents::DocumentId>,
    /// By its pointer: it stays chosen when the text changes.
    chosen: Option<String>,
    /// Parts that are not as they begin: the definitions open and what is
    /// deeper than they are closed.
    turned: BTreeSet<String>,
    turns: usize,
    rows: Vec<Row>,
    rows_of: Option<(u64, String, usize)>,
}

impl Default for JsonSchemaModel {
    fn default() -> Self {
        Self {
            page: Page::default(),
            filter: String::new(),
            revision: String::new(),
            risky_only: false,
            files: String::new(),
            count: 3,
            seed: 1,
            followed: None,
            chosen: None,
            turned: BTreeSet::new(),
            turns: 0,
            rows: Vec::new(),
            rows_of: None,
        }
    }
}

/// How deep the parts are shown before someone opens them.
const OPEN_TO: usize = 1;

/// The parts inside a part: they follow it and are deeper.
fn inside(parts: &[Part], at: usize) -> Range<usize> {
    let depth = parts[at].depth;
    let more = parts[at + 1..].iter().take_while(|p| p.depth > depth);
    at + 1..at + 1 + more.count()
}

/// What a part is called in the tree.
pub fn called(part: &Part) -> String {
    match (&part.name, &*part.keyword) {
        (None, "") => "Whole schema".into(),
        (None, keyword) => keyword.into(),
        (Some(name), "properties") => name.clone(),
        (Some(name), keyword) => format!("{keyword} {name}"),
    }
}

/// What a row says to someone who hears it.
pub fn spoken(part: &Part) -> String {
    let mut out = called(part);
    if part.required {
        out.push_str(", required");
    }
    if !part.says.is_empty() {
        out.push_str(", ");
        out.push_str(&part.says);
    }
    if let Some(link) = &part.reference {
        out.push_str(", refers to ");
        out.push_str(&link.written);
    }
    out
}

fn fits(part: &Part, words: &[String]) -> bool {
    let link = part.reference.as_ref().map_or("", |l| &l.written);
    let title = part.title.as_deref().unwrap_or_default();
    let text = format!("{} {} {title} {link}", part.pointer, part.says).to_lowercase();
    words.iter().all(|w| text.contains(w))
}

impl JsonSchemaModel {
    /// Bring the rows up to what is shown.
    pub fn view(&mut self, shown: &Shown) {
        let Some(schema) = &shown.schema else {
            self.rows.clear();
            self.rows_of = None;
            return;
        };
        let of = (shown.turn, self.filter.clone(), self.turns);
        if self.rows_of.as_ref() != Some(&of) {
            self.rows = self.rows_for(&schema.parts);
            self.rows_of = Some(of);
        }
    }

    fn open(&self, part: &Part) -> bool {
        (part.depth < OPEN_TO) != self.turned.contains(&part.pointer)
    }

    fn rows_for(&self, parts: &[Part]) -> Vec<Row> {
        let words: Vec<String> = (self.filter.split_whitespace())
            .map(str::to_lowercase)
            .collect();
        let has_inside = |at: usize| parts.get(at + 1).is_some_and(|p| p.depth > parts[at].depth);
        let mut rows = Vec::new();
        if !words.is_empty() {
            // What fits, and what it is in.
            let mut show = vec![false; parts.len()];
            let mut above: Vec<usize> = Vec::new();
            for (at, part) in parts.iter().enumerate() {
                above.retain(|a| parts[*a].depth < part.depth);
                above.push(at);
                if fits(part, &words) {
                    for a in &above {
                        show[*a] = true;
                    }
                }
            }
            return (0..parts.len())
                .filter(|at| show[*at])
                .map(|part| Row {
                    part,
                    expanded: show[inside(parts, part)].contains(&true).then_some(true),
                })
                .collect();
        }
        let mut at = 0;
        while at < parts.len() {
            let expanded = has_inside(at).then(|| self.open(&parts[at]));
            rows.push(Row { part: at, expanded });
            at = match expanded {
                Some(false) => inside(parts, at).end,
                _ => at + 1,
            };
        }
        rows
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn choose(&mut self, schema: &Described, part: usize) {
        self.chosen = Some(schema.parts[part].pointer.clone());
    }

    /// Open or close what is in a part. Nothing while there is a filter,
    /// which shows all that fits.
    pub fn toggle(&mut self, schema: &Described, part: usize) {
        let pointer = &schema.parts[part].pointer;
        if !self.turned.remove(pointer) {
            self.turned.insert(pointer.clone());
        }
        self.turns += 1;
    }

    /// The chosen part, when it is still there.
    pub fn chosen(&self, schema: &Described) -> Option<usize> {
        let pointer = self.chosen.as_ref()?;
        schema.parts.iter().position(|p| p.pointer == *pointer)
    }

    /// Choose the row so many below the chosen one.
    pub fn step(&mut self, schema: &Described, by: isize) {
        let chosen = self.chosen(schema);
        let now = self.rows.iter().position(|r| Some(r.part) == chosen);
        let last = self.rows.len().saturating_sub(1);
        let next = now.map_or(0, |n| n.saturating_add_signed(by).min(last));
        if let Some(row) = self.rows.get(next) {
            self.choose(schema, row.part);
        }
    }

    /// Show a part whatever is folded, and choose it.
    pub fn reveal(&mut self, schema: &Described, pointer: &str) {
        let Some(at) = schema.parts.iter().position(|p| p.pointer == pointer) else {
            return;
        };
        self.filter.clear();
        let mut depth = schema.parts[at].depth;
        for part in schema.parts[..at].iter().rev() {
            if part.depth < depth {
                depth = part.depth;
                if !self.open(part) && !self.turned.remove(&part.pointer) {
                    self.turned.insert(part.pointer.clone());
                }
            }
        }
        self.turns += 1;
        self.choose(schema, at);
        self.page = Page::Structure;
    }
}

fn counted(n: usize, one: &str, more: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {more}"),
    }
}

/// The draft, and what else the schema was read with.
pub fn about(schema: &Described) -> String {
    let draft = match (schema.dialect, &schema.says) {
        (Some(d), _) => d.called().to_owned(),
        (None, Some(says)) => {
            format!("Written for {says}, which Sorite does not have: every keyword counts")
        }
        (None, None) => "Says no draft, so every keyword counts".into(),
    };
    let mut out = draft;
    out.push_str(", ");
    out.push_str(&counted(schema.parts.len(), "schema", "schemas"));
    if schema.more {
        out.push_str(" and more that are not shown");
    }
    if !schema.others.is_empty() {
        let n = schema.others.len();
        out.push_str(&format!(
            ", with {}",
            counted(n, "other file", "other files")
        ));
    }
    out
}

/// What a check came to, in a sentence that claims no more than it did.
pub fn judged(checked: &Checked, schema: &Described) -> String {
    let mut out = match (checked.found.len(), &checked.stopped) {
        (0, None) if schema.unchecked.is_empty() => "Follows the schema.".to_owned(),
        (0, None) => "Nothing was found, but not everything could be checked.".to_owned(),
        (0, Some(_)) => "The check did not get to its end.".to_owned(),
        (n, _) => format!(
            "Does not follow the schema in {}.",
            counted(n, "place", "places")
        ),
    };
    if let Some(why) = &checked.stopped {
        out.push(' ');
        out.push_str(why);
    }
    if checked.deprecated > 0 {
        out.push(' ');
        out.push_str(&counted(checked.deprecated, "value is", "values are"));
        out.push_str(" deprecated.");
    }
    out
}

/// Where a value is, in words.
pub fn instance(found: &Found) -> &str {
    match found.instance.as_str() {
        "" => "the whole value",
        pointer => pointer,
    }
}

/// What came of making samples.
pub fn made(sample: &Sample) -> String {
    let all = counted(sample.made, "value", "values");
    match sample.wrong {
        0 => format!("Made {all}. No mistake was found."),
        1 if sample.made == 1 => format!("Made {all}. It does not follow the schema."),
        n if n == sample.made => format!("Made {all}. None of them follows the schema."),
        n => format!("Made {all}. {n} of them do not follow the schema."),
    }
}

pub fn effect(effect: Effect) -> &'static str {
    match effect {
        Effect::Less => "Accepts less",
        Effect::Unclear => "Unclear",
        Effect::More => "Accepts more",
        Effect::Note => "Note",
    }
}

/// `2 accept less, 1 unclear, 4 accept more`.
pub fn summary(c: &Comparison) -> String {
    if c.changes.is_empty() {
        return "Nothing that is checked has changed.".into();
    }
    let parts = [
        (Effect::Less, "accept less"),
        (Effect::Unclear, "unclear"),
        (Effect::More, "accept more"),
        (Effect::Note, "only in notes"),
    ];
    let said: Vec<String> = (parts.iter())
        .map(|(e, says)| (c.count(*e), says))
        .filter(|(n, _)| *n > 0)
        .map(|(n, says)| format!("{n} {says}"))
        .collect();
    let all = counted(c.changes.len(), "change", "changes");
    let more = if c.more { " and more" } else { "" };
    format!("{all}{more}: {}", said.join(", "))
}
