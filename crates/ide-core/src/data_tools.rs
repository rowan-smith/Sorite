//! Data Tools (`sorite.data-tools`, P4E-007): the host's side. The tools are
//! functions of `ide-data-tools`; this reads structured text with the one
//! parser that the editor has, runs a tool on the background lanes, and
//! keeps the last answer. Nothing is read from disk, sent, logged or saved:
//! what is asked about is an open text or one that the person typed.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ide_contracts::Origin;
use ide_data_tools::convert::{self, Format as Target};
use ide_data_tools::diff::{self, Lists};
use ide_data_tools::encode::{self, Encoding};
use ide_data_tools::generate;
use ide_data_tools::hash::Hash;
use ide_data_tools::jwt::{self, Signature, Standing};
use ide_data_tools::query::Query;
use ide_data_tools::table::{Table, View};
use ide_data_tools::value::{Node, Value, place};
use ide_languages::structured::{self, Analysis, Format, Kind, Limits, Severity};

use super::{Ide, PendingJob};
use crate::background::{Job, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};

pub use ide_data_tools as tools;

pub const EXTENSION: &str = "sorite.data-tools";
pub const VIEW: &str = "sorite.data-tools.tools";
pub const SHOW: &str = "sorite.data-tools.show";
pub const SHOW_TABLE: &str = "sorite.data-tools.showTable";
const COMMAND_OWNER: &str = "sorite.data-tools";

/// Largest text that is shown as a table, in bytes.
pub const MAX_TABLE: usize = 32 * 1024 * 1024;
/// Largest text another tool takes, in bytes.
pub const MAX_INPUT: usize = structured::MAX_ANALYSIS_BYTES;
/// Most rows of an answer.
pub const MAX_ROWS: usize = 1000;
/// Values a query looks at.
const MAX_WORK: usize = 5_000_000;
/// Values of one text, after the aliases of YAML are written out.
const MAX_VALUES: usize = 500_000;
/// Longest look at a value in a row.
const MAX_LOOK: usize = 200;

/// A text that a tool is asked about.
#[derive(Clone, PartialEq, Eq)]
pub struct Input {
    pub text: Arc<str>,
    /// Of structured data; `None` takes whichever fits.
    pub format: Option<Format>,
    /// Where the text begins in the document it is of.
    pub offset: usize,
}

/// Not its text: it can be a token or a password.
impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("bytes", &self.text.len())
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

/// A key that is never shown.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Key(pub String);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tool {
    /// A JSONPath.
    Query(String),
    Convert(Target),
    Encode(Encoding),
    Decode(Encoding),
    Hashes,
    /// Decode a JSON Web Token, and check it where there is a key.
    Token(Key),
    /// CSV as a table.
    Table(View),
    /// Against the other text.
    Compare(Input, Lists),
    Make {
        /// The text is a JSON Schema, not an example.
        schema: bool,
        count: usize,
        seed: u64,
        target: Target,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub input: Input,
    pub tool: Tool,
}

/// A match or a difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// As a JSONPath.
    pub place: String,
    /// The beginning of the value; of the old one where it changed.
    pub look: Option<String>,
    /// The value in the other text.
    pub other: Option<String>,
    /// Its characters in the document, and in the other one.
    pub range: Option<Range<usize>>,
    pub other_range: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub header: String,
    pub claims: String,
    pub algorithm: String,
    /// Claim, what it means, seconds since 1970.
    pub times: Vec<(&'static str, &'static str, i64)>,
    pub standing: Standing,
    /// None without a key.
    pub signature: Option<Signature>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    Matches {
        rows: Vec<Row>,
        more: bool,
    },
    Changes {
        rows: Vec<Row>,
        more: bool,
    },
    /// A new text, and what it does not say any more.
    Text {
        text: String,
        target: Option<Target>,
        notes: Vec<String>,
    },
    Hashes(Vec<(Hash, String)>),
    Table(Box<Table>),
    Token(Box<Told>),
    Refused(String),
}

/// What was asked about can be a secret.
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Matches { .. } => "Matches",
            Self::Changes { .. } => "Changes",
            Self::Text { .. } => "Text",
            Self::Hashes(_) => "Hashes",
            Self::Table(_) => "Table",
            Self::Token(_) => "Token",
            Self::Refused(_) => "Refused",
        })
    }
}

impl Request {
    /// Carry it out. Never on the window's thread.
    pub(crate) fn run(&self) -> Answer {
        self.answer().unwrap_or_else(Answer::Refused)
    }

    fn answer(&self) -> Result<Answer, String> {
        let text = &*self.input.text;
        let (who, most) = match self.tool {
            Tool::Table(_) => ("A table takes", MAX_TABLE),
            _ => ("Data Tools take", MAX_INPUT),
        };
        if text.len() > most {
            let most = most / (1024 * 1024);
            return Err(format!("{who} up to {most} MiB. This is larger."));
        }
        let written = |text: String| Answer::Text {
            text,
            target: None,
            notes: Vec::new(),
        };
        Ok(match &self.tool {
            Tool::Encode(e) => written(encode::encode(text, *e)),
            Tool::Decode(e) => written(encode::decode(text, *e)?),
            Tool::Hashes => Answer::Hashes(
                Hash::ALL
                    .iter()
                    .map(|h| (*h, h.of(text.as_bytes())))
                    .collect(),
            ),
            Tool::Token(key) => token(text, key)?,
            Tool::Table(view) => Answer::Table(Box::new(Table::read(text, view)?)),
            Tool::Query(query) => {
                let query = Query::parse(query)
                    .map_err(|m| format!("Character {} of the query: {}.", m.at + 1, m.what))?;
                let data = read(&self.input)?;
                let found = query.ask(&data.node, MAX_ROWS, MAX_WORK);
                let rows = found.found.iter().map(|f| Row {
                    place: place(&f.steps),
                    look: Some(look(&f.node.value)),
                    other: None,
                    range: Some(moved(&f.node.range, self.input.offset)),
                    other_range: None,
                });
                Answer::Matches {
                    rows: rows.collect(),
                    more: found.more,
                }
            }
            Tool::Convert(target) => {
                let data = read(&self.input)?;
                text_of(&data.node, *target, data.notes)?
            }
            Tool::Make {
                schema,
                count,
                seed,
                target,
            } => {
                let data = read(&self.input)?;
                let made = if *schema {
                    generate::from_schema(&data.node, *count, *seed)?
                } else {
                    generate::from_example(&data.node, *count, *seed)?
                };
                text_of(&made.node, *target, made.notes)?
            }
            Tool::Compare(other, lists) => {
                let (old, new) = (read(&self.input)?, {
                    read(other).map_err(|e| format!("The other text: {e}"))?
                });
                let found = diff::compare(&old.node, &new.node, *lists, MAX_ROWS);
                let rows = found.changes.iter().map(|c| Row {
                    place: place(&c.at),
                    look: c.old.map(|n| look(&n.value)),
                    other: c.new.map(|n| look(&n.value)),
                    range: c.old.map(|n| moved(&n.range, self.input.offset)),
                    other_range: c.new.map(|n| moved(&n.range, other.offset)),
                });
                Answer::Changes {
                    rows: rows.collect(),
                    more: found.more,
                }
            }
        })
    }
}

fn moved(range: &Range<usize>, by: usize) -> Range<usize> {
    range.start + by..range.end + by
}

fn token(text: &str, key: &Key) -> Result<Answer, String> {
    let token = jwt::decode(text)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let signature = (!key.0.is_empty()).then(|| token.check(key.0.as_bytes()));
    Ok(Answer::Token(Box::new(Told {
        standing: token.standing(now),
        signature,
        header: token.header,
        claims: token.claims,
        algorithm: token.algorithm,
        times: token.times,
    })))
}

fn text_of(node: &Node, target: Target, mut notes: Vec<String>) -> Result<Answer, String> {
    let written = convert::write(node, target)?;
    notes.extend(written.lost);
    Ok(Answer::Text {
        text: written.text,
        target: Some(target),
        notes,
    })
}

/// A text of another format written as `target`, with what that does not
/// say any more (P4E-051). `None` when it is of that format already, or of
/// none.
pub(crate) fn converted(
    text: &str,
    target: Target,
) -> Result<Option<(String, Vec<String>)>, String> {
    if text.len() > MAX_INPUT {
        return Ok(None);
    }
    let input = |format| Input {
        text: text.into(),
        format,
        offset: 0,
    };
    let Ok(data) = read(&input(None)) else {
        return Ok(None);
    };
    let begins = text.trim_start().starts_with(['{', '[']) && !looks_like_toml(text);
    let same = match target {
        Target::Json => begins,
        Target::Toml => !begins && read(&input(Some(Format::Toml))).is_ok(),
        // Nearly all JSON is YAML too, but nobody writes it there so.
        Target::Yaml => !begins && read(&input(Some(Format::Toml))).is_err(),
    };
    if same || !data.node.value.is_container() {
        return Ok(None);
    }
    let written = convert::write(&data.node, target)?;
    let mut notes = data.notes;
    notes.extend(written.lost);
    Ok(Some((written.text, notes)))
}

/// The beginning of a value, on one line.
fn look(value: &Value) -> String {
    let mut out = String::new();
    look_into(value, &mut out);
    if out.chars().count() > MAX_LOOK {
        out = out.chars().take(MAX_LOOK).collect();
        out.push('…');
    }
    out
}

fn look_into(value: &Value, out: &mut String) {
    // Bytes are never fewer than characters, so this ends soon enough.
    if out.len() > MAX_LOOK * 4 {
        return;
    }
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) | Value::DateTime(n) => out.push_str(n),
        Value::Text(t) => {
            let short: String = t.chars().take(MAX_LOOK + 1).collect();
            out.push_str(&format!("{short:?}"));
        }
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate().take(MAX_LOOK) {
                out.push_str(if i == 0 { "" } else { ", " });
                look_into(&item.value, out);
            }
            out.push(']');
        }
        Value::Map(members) => {
            out.push('{');
            for (i, (key, item)) in members.iter().enumerate().take(MAX_LOOK) {
                out.push_str(if i == 0 { "" } else { ", " });
                out.push_str(key);
                out.push_str(": ");
                look_into(&item.value, out);
            }
            out.push('}');
        }
    }
}

struct Data {
    node: Node,
    /// What of the text is not in the tree.
    notes: Vec<String>,
}

/// Read structured text. A format that is not given is found by trying.
fn read(input: &Input) -> Result<Data, String> {
    let text = &*input.text;
    if text.trim().is_empty() {
        return Err("There is no text.".to_owned());
    }
    let limits = Limits {
        max_scalar: MAX_INPUT,
        max_nodes: MAX_VALUES,
        ..Limits::default()
    };
    let of = |format: Format| {
        let analysis = structured::analyze(format, text, limits);
        data(text, format, &analysis)
    };
    if let Some(format) = input.format {
        return of(format);
    }
    if text.trim_start().starts_with(['{', '[']) && !looks_like_toml(text) {
        return of(Format::Jsonc);
    }
    // TOML before YAML, which takes nearly any text as one long word.
    of(Format::Toml).or_else(|_| {
        let data = of(Format::Yaml)?;
        if data.node.value.is_container() {
            Ok(data)
        } else {
            Err("This is no JSON, YAML or TOML with names or a list.".to_owned())
        }
    })
}

/// A first line such as `[package]`.
fn looks_like_toml(text: &str) -> bool {
    let first = text.trim_start().lines().next().unwrap_or("").trim();
    let name = first.trim_matches(['[', ']']);
    first.ends_with(']')
        && !name.is_empty()
        && name.parse::<f64>().is_err()
        && !name.contains([',', '[', '{'])
        && !matches!(name, "true" | "false" | "null")
        && !name.starts_with('"')
}

fn data(text: &str, format: Format, analysis: &Analysis) -> Result<Data, String> {
    if let Some(p) = analysis
        .problems
        .iter()
        .find(|p| p.severity == Severity::Error)
    {
        let line = text
            .chars()
            .take(p.range.start)
            .filter(|c| *c == '\n')
            .count()
            + 1;
        let name = format.source().to_uppercase().replace("JSONC", "JSON");
        return Err(format!(
            "The {name} has a mistake in line {line}: {}",
            p.message
        ));
    }
    if analysis.truncated {
        return Err("The text has too many values, or they are nested too deeply.".to_owned());
    }
    let mut reader = Reader {
        analysis,
        left: MAX_VALUES,
        merged: false,
    };
    let mut documents = Vec::new();
    for root in &analysis.documents {
        documents.push(reader.node(*root, 0)?);
    }
    let mut notes = Vec::new();
    if has_comments(text, format, analysis) {
        notes.push("Comments are not taken over.".to_owned());
    }
    if analysis.nodes.iter().any(|n| n.alias.is_some()) {
        notes.push("Aliases of YAML are written out.".to_owned());
    }
    if reader.merged {
        notes.push("Merged members (<<) are written out.".to_owned());
    }
    let node = match documents.len() {
        0 => return Err("There is no data in the text.".to_owned()),
        1 => documents.remove(0),
        n => {
            notes.push(format!(
                "The {n} documents of the text are items of a list."
            ));
            let end = documents.last().map_or(0, |d| d.range.end);
            Node {
                value: Value::List(documents),
                range: 0..end,
                key: 0..0,
            }
        }
    };
    Ok(Data { node, notes })
}

/// The data of an analysed text; of YAML with several documents, the first.
pub(crate) fn first_document(analysis: &Analysis) -> Result<Node, String> {
    let mut all = analysis.problems.iter();
    if let Some(p) = all.find(|p| p.severity == Severity::Error) {
        return Err(format!("it has a mistake: {}", p.message));
    }
    if analysis.truncated {
        return Err("it has too many values, or they are nested too deeply".to_owned());
    }
    let root = analysis.documents.first().ok_or("there is no data in it")?;
    let mut reader = Reader {
        analysis,
        left: MAX_VALUES,
        merged: false,
    };
    reader.node(*root, 0)
}

struct Reader<'a> {
    analysis: &'a Analysis,
    left: usize,
    merged: bool,
}

impl Reader<'_> {
    fn node(&mut self, id: usize, depth: usize) -> Result<Node, String> {
        // Aliases can name what holds many aliases: the text stays small
        // and the data does not.
        self.left = self
            .left
            .checked_sub(1)
            .filter(|_| depth <= 256)
            .ok_or("The aliases of this YAML stand for too much data.")?;
        let own = &self.analysis.nodes[id];
        let key = own.key.as_ref().map_or(0..0, |k| k.range.clone());
        if own.kind == Kind::Alias {
            let target = self.analysis.resolve(id);
            if target == id {
                return Err(format!(
                    "The alias *{} names nothing.",
                    own.alias.as_deref().unwrap_or_default()
                ));
            }
            // Its place is where it is written.
            return Ok(Node {
                value: self.node(target, depth + 1)?.value,
                range: own.range.clone(),
                key,
            });
        }
        let text = || own.value.clone().unwrap_or_default();
        let value = match own.kind {
            Kind::Null => Value::Null,
            Kind::Bool => Value::Bool(text().eq_ignore_ascii_case("true")),
            Kind::Integer | Kind::Float => Value::Number(text()),
            Kind::DateTime => Value::DateTime(text()),
            Kind::String | Kind::Alias => Value::Text(text()),
            Kind::Array => {
                let items = own.children.iter().map(|c| self.node(*c, depth + 1));
                Value::List(items.collect::<Result<_, _>>()?)
            }
            Kind::Object => {
                let mut members: Vec<(String, Node)> = Vec::new();
                let mut merge = Vec::new();
                for child in &own.children {
                    let node = self.node(*child, depth + 1)?;
                    let key = self.analysis.nodes[*child].key.as_ref();
                    let key = key.map(|k| k.name.clone()).unwrap_or_default();
                    if key == "<<" && self.analysis.nodes[*child].alias.is_some() {
                        merge.push(node.value);
                    } else {
                        members.push((key, node));
                    }
                }
                for value in merge {
                    self.merged = true;
                    let Value::Map(more) = value else { continue };
                    for (key, node) in more {
                        if !members.iter().any(|(k, _)| *k == key) {
                            members.push((key, node));
                        }
                    }
                }
                Value::Map(members)
            }
        };
        Ok(Node {
            value,
            range: own.range.clone(),
            key,
        })
    }
}

/// Whether a mark of a comment stands outside every key and value.
fn has_comments(text: &str, format: Format, analysis: &Analysis) -> bool {
    let marks: &[char] = match format {
        Format::Yaml | Format::Toml => &['#'],
        Format::Jsonc => &['/'],
        _ => return false,
    };
    if !text.contains(marks) {
        return false;
    }
    let mut taken: Vec<&Range<usize>> = analysis
        .nodes
        .iter()
        .flat_map(|n| {
            let value = (!n.kind.is_container()).then_some(&n.range);
            value.into_iter().chain(n.key.as_ref().map(|k| &k.range))
        })
        .collect();
    taken.sort_unstable_by_key(|r| (r.start, r.end));
    let mut next = 0;
    for (at, c) in text.chars().enumerate() {
        while next < taken.len() && taken[next].end <= at {
            next += 1;
        }
        let inside = taken.get(next).is_some_and(|r| r.contains(&at));
        if !inside && marks.contains(&c) {
            return true;
        }
    }
    false
}

/// The last question, and what came of it.
#[derive(Debug, Default)]
pub(crate) struct DataTools {
    asked: Option<Arc<Request>>,
    answer: Option<Arc<Answer>>,
    /// The question that the background has; another waits for its end.
    running: Option<Arc<Request>>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Data Tools".into(),
        icon: Some("edit".into()),
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    /// Register the view and its command while the extension is on, and
    /// forget everything when it goes.
    pub(crate) fn data_tools_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.data_tools_offered() {
            return;
        }
        if want {
            let show =
                CommandDescriptor::frontend(COMMAND_OWNER, SHOW, "Show Data Tools", "View", &[]);
            let table = CommandDescriptor::frontend(
                COMMAND_OWNER,
                SHOW_TABLE,
                "Show CSV File as Table",
                "View",
                &[],
            );
            for err in self.register_commands([show, table]) {
                debug_assert!(false, "Data Tools command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Data Tools view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for id in [SHOW, SHOW_TABLE] {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
            self.data_tools = DataTools::default();
        }
    }

    fn data_tools_offered(&self) -> bool {
        self.presentation().view(VIEW).is_some()
    }

    /// Ask. The last question counts: an earlier one that waits is dropped.
    /// Does nothing while the extension is off.
    pub fn ask_data_tools(&mut self, request: Request) {
        if !self.data_tools_offered() || self.data_tools.asked.as_deref() == Some(&request) {
            return;
        }
        self.data_tools.asked = Some(Arc::new(request));
        self.data_tools.answer = None;
        self.data_tools_next();
    }

    /// Forget the question and its answer.
    pub fn clear_data_tools(&mut self) {
        self.data_tools.asked = None;
        self.data_tools.answer = None;
    }

    /// The answer to the last question, once it is there.
    pub fn data_tools_answer(&self) -> Option<&Arc<Answer>> {
        self.data_tools.answer.as_ref()
    }

    /// The question that the answer is for, or will be.
    pub fn data_tools_question(&self) -> Option<&Request> {
        self.data_tools.asked.as_deref()
    }

    fn data_tools_next(&mut self) {
        let state = &self.data_tools;
        let (None, None, Some(request)) = (&state.running, &state.answer, &state.asked) else {
            return;
        };
        let request = Arc::clone(request);
        match self.background.submit(Job::Data(Arc::clone(&request))) {
            Ok(ticket) => {
                self.jobs.insert(ticket, PendingJob::Data);
                self.data_tools.running = Some(request);
            }
            Err(_) => {
                let busy = "Sorite is busy. Try again in a moment.".to_owned();
                self.data_tools.answer = Some(Arc::new(Answer::Refused(busy)));
            }
        }
    }

    pub(super) fn finish_data_tool(&mut self, outcome: Outcome) {
        let ran = self.data_tools.running.take();
        let answer = match outcome {
            Outcome::Data(answer) => answer,
            _ => Answer::Refused("The tool stopped before it had an answer.".to_owned()),
        };
        if ran.is_some() && ran == self.data_tools.asked {
            self.data_tools.answer = Some(Arc::new(answer));
        }
        self.data_tools_next();
    }

    /// The answer's text as a new document without a file.
    pub fn open_data_result(&mut self) -> Option<super::DocumentId> {
        let Answer::Text { text, target, .. } = &**self.data_tools.answer.as_ref()? else {
            return None;
        };
        let (text, target) = (text.clone(), *target);
        Some(match target {
            None => self.new_untitled_with(&text),
            Some(Target::Json) => self.new_untitled_as(&text, "json"),
            Some(Target::Yaml) => self.new_untitled_as(&text, "yaml"),
            Some(Target::Toml) => self.new_untitled_as(&text, "toml"),
        })
    }
}

#[cfg(test)]
#[path = "data_tools_tests.rs"]
mod tests;
