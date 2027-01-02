//! Reads `.feature` files: features, rules, scenarios, steps, tables and
//! texts, with where each of them is.
//!
//! The parsers of Cucumber stop at the first fault. An editor sees half
//! written files all the time, so this one reads on and says what is wrong.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

pub use ide_language_api::steps::StepKind;

/// Most blocks, steps and rows together that are read of one file.
const MAX_PARTS: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Feature,
    Rule,
    Background,
    /// Also one with examples.
    Scenario,
    Examples,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// With its `@`.
    pub name: String,
    pub at: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Without the escapes.
    pub text: String,
    pub at: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The whole row, from its first `|` to its last.
    pub at: Range<usize>,
    pub cells: Vec<Cell>,
}

/// The text under a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocText {
    /// What follows its first delimiter: `json`.
    pub media: String,
    /// Without the indent of the delimiter.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// As written, without the space after it.
    pub keyword: String,
    /// `And` and `But` are as the step before them, and `*` is for any.
    pub kind: StepKind,
    pub text: String,
    /// Keyword and text.
    pub at: Range<usize>,
    pub text_at: Range<usize>,
    /// A step can have a table and a text.
    pub table: Option<Vec<Row>>,
    pub text_below: Option<DocText>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    /// As written, without the colon.
    pub keyword: String,
    pub name: String,
    pub tags: Vec<Tag>,
    /// Keyword and name.
    pub at: Range<usize>,
    /// Where the last of it ends.
    pub end: usize,
    pub parent: Option<usize>,
    pub steps: Vec<Step>,
    /// Of examples: the first is the head.
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub at: Range<usize>,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feature {
    /// Its code, as in `# language: de`.
    pub language: String,
    /// In the order of the file.
    pub blocks: Vec<Block>,
    pub comments: Vec<Range<usize>>,
    pub faults: Vec<Fault>,
    /// False if the file has more than is read.
    pub complete: bool,
}

/// The words of one language, the longest first.
#[derive(Debug)]
pub struct Words {
    /// In English.
    pub name: String,
    /// The usual ones: of a feature, and of each kind of step.
    usual: [String; 4],
    blocks: Vec<(String, BlockKind)>,
    /// With the space after them where there is one.
    steps: Vec<(String, Option<StepKind>)>,
}

impl Words {
    /// The words that begin a block, and those that begin a step.
    pub fn all(&self) -> (impl Iterator<Item = &str>, impl Iterator<Item = &str>) {
        let blocks = self.blocks.iter().map(|(w, _)| w.as_str());
        (blocks, self.steps.iter().map(|(w, _)| w.trim_end()))
    }

    /// The length of the word at the beginning that opens a block, without
    /// its colon.
    pub(crate) fn block_at(&self, said: &str) -> Option<usize> {
        self.block(said).map(|(w, _)| w.len())
    }

    fn block(&self, said: &str) -> Option<&(String, BlockKind)> {
        self.blocks.iter().find(|(w, _)| {
            let rest = said.strip_prefix(w.as_str());
            rest.is_some_and(|rest| rest.starts_with(':'))
        })
    }

    /// The length of the word for a step, without the space after it.
    pub(crate) fn step_at(&self, said: &str) -> Option<usize> {
        self.step_word(said).map(|(w, _)| w.trim_end().len())
    }

    fn step_word(&self, said: &str) -> Option<&(String, Option<StepKind>)> {
        self.steps.iter().find(|(w, _)| {
            // A step without a text is still a step.
            said.starts_with(w.as_str()) || w.ends_with(' ') && said == w.trim_end()
        })
    }

    /// The first word for a kind of step.
    pub fn step(&self, kind: StepKind) -> &str {
        match kind {
            StepKind::Given => &self.usual[1],
            StepKind::When => &self.usual[2],
            StepKind::Then => &self.usual[3],
            StepKind::Any => "*",
        }
    }
}

/// The words of every language that Cucumber knows.
pub fn languages() -> &'static HashMap<String, Words> {
    static ALL: OnceLock<HashMap<String, Words>> = OnceLock::new();
    ALL.get_or_init(|| {
        // `gherkin-languages.json` of Cucumber (MIT, see LICENSE-languages)
        // without the names of its keys.
        type Row = (String, [Vec<String>; 11]);
        let text = include_str!("languages.json");
        let read: HashMap<String, serde_json::Value> =
            serde_json::from_str(text).unwrap_or_default();
        let words = read.into_iter().filter_map(|(code, mut row)| {
            let row = row.as_array_mut()?;
            let name = row.first()?.as_str()?.to_owned();
            let lists = serde_json::Value::Array(row.split_off(1));
            let (name, lists): Row = (name, serde_json::from_value(lists).ok()?);
            Some((code, words(name, lists)))
        });
        words.collect()
    })
}

fn words(name: String, lists: [Vec<String>; 11]) -> Words {
    use BlockKind::{Background, Examples, Feature, Rule, Scenario};
    let [
        feature,
        rule,
        background,
        scenario,
        outline,
        examples,
        given,
        when,
        then,
        and,
        but,
    ] = lists;
    let usual = [&feature, &given, &when, &then].map(|list| {
        let word = list.iter().find(|w| *w != "* ");
        word.map_or("*", |w| w.trim_end()).to_owned()
    });
    let mut blocks = Vec::new();
    for (list, kind) in [
        (feature, Feature),
        (rule, Rule),
        (background, Background),
        (scenario, Scenario),
        (outline, Scenario),
        (examples, Examples),
    ] {
        blocks.extend(list.into_iter().map(|w| (w, kind)));
    }
    let mut steps: Vec<(String, Option<StepKind>)> = Vec::new();
    for (list, kind) in [
        (given, Some(StepKind::Given)),
        (when, Some(StepKind::When)),
        (then, Some(StepKind::Then)),
        (and, None),
        (but, None),
    ] {
        for word in list {
            let word_kind = if word == "* " {
                Some(StepKind::Any)
            } else {
                kind
            };
            if !steps.iter().any(|(w, _)| *w == word) {
                steps.push((word, word_kind));
            }
        }
    }
    blocks.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    steps.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    Words {
        name,
        usual,
        blocks,
        steps,
    }
}

/// The language that a comment at the top names.
pub(crate) fn named_language(comment: &str) -> Option<&str> {
    let rest = comment.trim_start_matches('#').trim_start();
    let rest = rest.strip_prefix("language")?.trim_start();
    Some(rest.strip_prefix(':')?.trim())
}

struct Reading<'a> {
    text: &'a str,
    out: Feature,
    words: &'static Words,
    tags: Vec<Tag>,
    parts: usize,
    /// What `And` stands for.
    last: StepKind,
}

/// Read a file. `unless_said` is its language when it does not name one.
pub fn read(text: &str, unless_said: &str) -> Option<Feature> {
    let all = languages();
    let (language, words) = match all.get_key_value(unless_said) {
        Some(found) => found,
        None => all.get_key_value("en")?,
    };
    let mut reading = Reading {
        text,
        out: Feature {
            language: language.clone(),
            complete: true,
            ..Feature::default()
        },
        words,
        tags: Vec::new(),
        parts: 0,
        last: StepKind::Any,
    };
    reading.all();
    Some(reading.out)
}

/// The next line from `at` and where the one after it begins.
fn line(text: &str, at: usize) -> (Range<usize>, usize) {
    let rest = &text[at..];
    let len = rest.find('\n').unwrap_or(rest.len());
    let next = at + (len + 1).min(rest.len());
    let shown = rest[..len].trim_end_matches('\r').len();
    (at..at + shown, next)
}

/// Without the space around it.
fn trimmed(text: &str, at: &Range<usize>) -> Range<usize> {
    let said = &text[at.clone()];
    let begin = at.start + (said.len() - said.trim_start().len());
    begin..begin + said.trim().len()
}

impl Reading<'_> {
    fn fault(&mut self, at: Range<usize>, message: impl Into<String>) {
        self.out.faults.push(Fault {
            at,
            message: message.into(),
        });
    }

    fn all(&mut self) {
        let mut at = if self.text.starts_with('\u{feff}') {
            3
        } else {
            0
        };
        while at < self.text.len() {
            if self.parts > MAX_PARTS {
                self.out.complete = false;
                break;
            }
            let (whole, next) = line(self.text, at);
            at = self.line(trimmed(self.text, &whole), next);
        }
        if let Some(tag) = self.tags.first() {
            let at = tag.at.clone();
            self.fault(at, "This tag stands at nothing.");
        }
        self.look_over();
    }

    /// Read a line that stands at `at`. Returns where to go on.
    fn line(&mut self, at: Range<usize>, next: usize) -> usize {
        let text = self.text;
        let said = &text[at.clone()];
        if said.is_empty() {
            return next;
        }
        if said.starts_with('#') {
            if self.out.blocks.is_empty()
                && let Some(code) = named_language(said)
            {
                match languages().get_key_value(code) {
                    Some((code, words)) => {
                        self.words = words;
                        self.out.language.clone_from(code);
                    }
                    None => self.fault(at.clone(), format!("Cucumber knows no language “{code}”.")),
                }
            }
            self.out.comments.push(at);
            return next;
        }
        if said.starts_with('@') {
            self.read_tags(&at);
            return next;
        }
        if let Some((keyword, kind)) = self.words.block(said).cloned() {
            self.parts += 1;
            self.begin(at, keyword, kind);
            return next;
        }
        let Some(open) = self.out.blocks.len().checked_sub(1) else {
            let message = format!("A file begins with “{}:”.", self.words.usual[0]);
            if self.out.faults.is_empty() {
                self.fault(at, message);
            }
            return next;
        };
        let kind = self.out.blocks[open].kind;
        if matches!(kind, BlockKind::Background | BlockKind::Scenario) {
            if let Some((word, step_kind)) = self.words.step_word(said) {
                self.parts += 1;
                self.step(open, at, word, *step_kind);
                return next;
            }
            // behave also takes the third.
            if ["\"\"\"", "```", "'''"].iter().any(|f| said.starts_with(f)) {
                return self.doc_text(open, at, next);
            }
        }
        if said.starts_with('|') && self.takes_rows(open) {
            self.parts += 1;
            self.row(open, at);
            return next;
        }
        let begun = &self.out.blocks[open];
        if !begun.steps.is_empty() || !begun.rows.is_empty() {
            let message = if said.starts_with('|') {
                "A table belongs to a step or to examples."
            } else {
                "This is no step: it begins with none of the words for one."
            };
            self.fault(at, message);
        }
        // Everything else is the description.
        next
    }

    fn takes_rows(&self, open: usize) -> bool {
        let block = &self.out.blocks[open];
        match block.kind {
            BlockKind::Examples => true,
            BlockKind::Background | BlockKind::Scenario => !block.steps.is_empty(),
            BlockKind::Feature | BlockKind::Rule => false,
        }
    }

    fn read_tags(&mut self, at: &Range<usize>) {
        let text = self.text;
        let mut from = at.start;
        while from < at.end {
            let rest = &text[from..at.end];
            let gap = rest.len() - rest.trim_start().len();
            let word = rest.trim_start();
            if word.is_empty() || word.starts_with('#') {
                return;
            }
            let len = word.find(char::is_whitespace).unwrap_or(word.len());
            // `@a@b` are two tags.
            let mut signs = word[..len].char_indices().skip(1);
            let len = signs.find(|(_, c)| *c == '@').map_or(len, |(n, _)| n);
            let place = from + gap..from + gap + len;
            if word.starts_with('@') && len > 1 {
                self.tags.push(Tag {
                    name: word[..len].to_owned(),
                    at: place,
                });
            } else {
                self.fault(place, "A tag begins with @ and has no space in it.");
            }
            from += gap + len;
        }
    }

    fn begin(&mut self, at: Range<usize>, keyword: String, kind: BlockKind) {
        use BlockKind::{Background, Examples, Feature, Rule, Scenario};
        let blocks = &self.out.blocks;
        let last = |kinds: &[BlockKind]| blocks.iter().rposition(|b| kinds.contains(&b.kind));
        let feature = last(&[Feature]);
        let parent = match kind {
            Feature => None,
            Rule => feature,
            Background | Scenario => last(&[Feature, Rule]),
            Examples => {
                last(&[Scenario, Background, Rule, Feature]).filter(|n| blocks[*n].kind == Scenario)
            }
        };
        let wrong = match kind {
            Feature if feature.is_some() => Some("A file has one feature."),
            Feature => None,
            _ if feature.is_none() => Some("This belongs into a feature, and there is none."),
            Examples if parent.is_none() => Some("Examples belong to a scenario."),
            Background => {
                let others = || blocks.iter().filter(|b| b.parent == parent);
                if others().any(|b| b.kind == Background) {
                    Some("There is a background already.")
                } else if others().any(|b| b.kind != Background) {
                    Some("A background stands before the scenarios.")
                } else {
                    None
                }
            }
            _ => None,
        };
        let tags = std::mem::take(&mut self.tags);
        if kind == Background
            && let Some(tag) = tags.first()
        {
            self.fault(tag.at.clone(), "A background has no tags.");
        }
        if let Some(wrong) = wrong {
            self.fault(at.clone(), wrong);
        }
        let name = self.text[at.start + keyword.len() + 1..at.end].trim();
        self.last = StepKind::Any;
        self.out.blocks.push(Block {
            kind,
            keyword,
            name: name.to_owned(),
            tags,
            end: at.end,
            at,
            parent,
            steps: Vec::new(),
            rows: Vec::new(),
        });
    }

    fn step(&mut self, open: usize, at: Range<usize>, word: &str, kind: Option<StepKind>) {
        let begin = (at.start + word.len()).min(at.end);
        let text_at = trimmed(self.text, &(begin..at.end));
        let kind = kind.unwrap_or(self.last);
        self.last = kind;
        if let Some(tag) = self.tags.first() {
            let tag = tag.at.clone();
            self.tags.clear();
            self.fault(tag, "A step has no tags.");
        }
        let block = &mut self.out.blocks[open];
        block.end = at.end;
        block.steps.push(Step {
            keyword: word.trim_end().to_owned(),
            kind,
            text: self.text[text_at.clone()].to_owned(),
            at,
            text_at,
            table: None,
            text_below: None,
        });
    }

    fn doc_text(&mut self, open: usize, at: Range<usize>, next: usize) -> usize {
        let text = self.text;
        let fence = &text[at.start..at.start + 3];
        let media = text[at.start + 3..at.end].trim().to_owned();
        let begun = text[..at.start].rfind('\n').map_or(0, |n| n + 1);
        let indent = text[begun..at.start].chars().count();
        let escaped: String = fence.chars().flat_map(|c| ['\\', c]).collect();
        let mut lines = Vec::new();
        let (mut from, mut end) = (next, None);
        while from < text.len() {
            let (whole, after) = line(text, from);
            from = after;
            let said = &text[whole.clone()];
            if said.trim() == fence {
                end = Some(whole.start + said.trim_end().len());
                break;
            }
            let space = said.chars().take(indent).take_while(|c| c.is_whitespace());
            let cut: usize = space.map(char::len_utf8).sum();
            lines.push(said[cut..].replace(&escaped, fence));
        }
        if end.is_none() {
            self.fault(at.clone(), format!("This text is not closed by {fence}."));
        }
        let begin_step = self.out.blocks[open].steps.last_mut();
        let below = DocText {
            media,
            text: lines.join("\n"),
        };
        let wrong = match begin_step {
            None => Some("A text belongs to a step."),
            Some(step) if step.text_below.is_some() => Some("A step has one text."),
            Some(step) => {
                step.text_below = Some(below);
                None
            }
        };
        if let Some(wrong) = wrong {
            self.fault(at, wrong);
        }
        self.out.blocks[open].end = end.unwrap_or(text.len());
        from
    }

    fn row(&mut self, open: usize, at: Range<usize>) {
        let (row, closed) = cells(self.text, at.clone());
        if !closed {
            self.fault(at.clone(), "A row ends with |.");
        }
        let block = &mut self.out.blocks[open];
        block.end = at.end;
        if block.kind == BlockKind::Examples {
            block.rows.push(row);
            return;
        }
        let Some(step) = block.steps.last_mut() else {
            return;
        };
        match &mut step.table {
            None => step.table = Some(vec![row]),
            Some(rows) => rows.push(row),
        }
    }

    /// What can only be said when the whole file is known.
    fn look_over(&mut self) {
        let mut found = Vec::new();
        for block in &self.out.blocks {
            let tables = block.steps.iter().filter_map(|s| s.table.as_ref());
            for rows in tables.chain([&block.rows]) {
                let wide = rows.first().map_or(0, |r| r.cells.len());
                for row in rows.iter().filter(|r| r.cells.len() != wide) {
                    let n = row.cells.len();
                    let message = format!("This row has {n} cells and the first has {wide}.");
                    found.push(Fault {
                        at: row.at.clone(),
                        message,
                    });
                }
            }
        }
        self.out.faults.append(&mut found);
        self.out.faults.sort_by_key(|f| f.at.start);
    }
}

/// The cells of a row, and whether its last `|` is there.
fn cells(text: &str, at: Range<usize>) -> (Row, bool) {
    let said = &text[at.clone()];
    let mut cells = Vec::new();
    let mut from = at.start + 1;
    let mut value = String::new();
    let mut chars = said[1..].char_indices().peekable();
    while let Some((n, c)) = chars.next() {
        let here = at.start + 1 + n;
        match c {
            '|' => {
                let place = trimmed(text, &(from..here));
                cells.push(Cell {
                    text: std::mem::take(&mut value)
                        .trim_matches([' ', '\t'])
                        .to_owned(),
                    at: place,
                });
                from = here + 1;
            }
            '\\' => match chars.peek().map(|(_, c)| *c) {
                Some(c @ ('|' | '\\')) => {
                    value.push(c);
                    chars.next();
                }
                Some('n') => {
                    value.push('\n');
                    chars.next();
                }
                _ => value.push('\\'),
            },
            c => value.push(c),
        }
    }
    let closed = from == at.end;
    (Row { at, cells }, closed)
}
