//! API descriptions (`sorite.openapi`, P4E-017): the host's side. What an
//! OpenAPI document says is worked out by `ide-openapi`, from data; this
//! reads the files, on the background lanes, and keeps the answers.
//!
//! Files are read only inside the workspace folder of the document, open
//! ones with their unsaved text. A reference to the web is never opened,
//! nothing is sent, and no generator runs. While the extension is off
//! nothing of this is kept and nothing is looked at.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ide_contracts::Origin;
use ide_contracts::api::{Api, ApiProvider, Files, Operation, Place, Unknown};
use ide_contracts::tree::{Node, Value};
use ide_languages::frameworks::FactKind;
use ide_languages::structured::schema::{SchemaLimits, SchemaSet, validate};
use ide_languages::structured::{self, Analysis, Format, Kind, Limits, Segment, Severity};
use ide_openapi::compare::{Comparison, compare};
use ide_openapi::document::{self, Mistake, Weight};
use ide_openapi::example::Way;
use ide_openapi::implemented::{Implemented, implemented};
use ide_openapi::reference::{Library, Target, pointer};
use ide_openapi::{OpenApi, version};
use ide_text::{Revision, Utf16Position};

use super::frameworks::ReportState;
use super::http_client::HttpExchangeId;
use super::{DocumentId, Ide, IdeEvent, Notice, PendingJob};
use crate::background::{Job, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::semantics::{LocationItem, LocationList, RenameTarget};
use crate::session::supporting::StructuredCompletion;
use crate::session::transaction::{
    ChangeKind, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub use ide_contracts::api as contract;
pub use ide_openapi as tools;

pub const EXTENSION: &str = "sorite.openapi";
pub const VIEW: &str = "sorite.openapi.explorer";
pub const SHOW: &str = "sorite.openapi.show";
const COMMAND_OWNER: &str = "sorite.openapi";
/// What the mistakes in Problems are of.
pub const SOURCE: &str = "openapi";

/// Largest file that is read, in bytes.
pub const MAX_FILE: usize = structured::MAX_ANALYSIS_BYTES;
/// Most bytes that one question reads.
const MAX_ALL: usize = 64 * 1024 * 1024;
/// Most files of the workspace that are looked through for uses.
const MAX_LOOKED: usize = 20_000;
/// Questions that wait.
const MAX_WAITING: usize = 32;
/// Mistakes of an answer that are shown.
const MAX_ANSWER: usize = 50;

fn format_of(file: &str) -> Option<Format> {
    let extension = file.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "json" => Some(Format::Json),
        "jsonc" => Some(Format::Jsonc),
        "yaml" | "yml" => Some(Format::Yaml),
        _ => None,
    }
}

/// An open text, as the background gets it.
struct Open {
    format: Format,
    analysis: Option<Arc<Analysis>>,
    document: DocumentId,
    revision: Revision,
    /// Shares its text with the document.
    rope: ide_text::Rope,
}

/// A text that was read for a question.
struct Kept {
    text: Arc<str>,
    target: ChangeTarget,
}

/// What a question may read: one workspace folder.
struct Reach {
    root: PathBuf,
    open: BTreeMap<String, Open>,
    /// Instead of the files on disk, those of a revision.
    revision: Option<(crate::vcs::diff::RevisionReader, String)>,
    kept: RefCell<BTreeMap<String, Kept>>,
    left: RefCell<usize>,
}

impl fmt::Debug for Reach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reach")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// The text of a file, its form, and what was worked out of it already.
type Text = (Arc<str>, Format, Option<Arc<Analysis>>);

impl Reach {
    fn keep(&self, file: &str, text: Arc<str>, target: ChangeTarget) -> Result<(), String> {
        let mut left = self.left.borrow_mut();
        *left = left
            .checked_sub(text.len())
            .ok_or("the files are too large together")?;
        self.kept
            .borrow_mut()
            .insert(file.to_owned(), Kept { text, target });
        Ok(())
    }

    /// The text of a file and, of an open one, what was read of it.
    fn text(&self, file: &str) -> Result<Text, String> {
        let path = self.root.join(file);
        if let Some((reader, revision)) = &self.revision {
            let format = format_of(file).ok_or("it is no JSON or YAML file")?;
            let text =
                (reader.read(&path, revision)).ok_or_else(|| format!("it is not in {revision}"))?;
            if text.len() > MAX_FILE {
                return Err("it is too large".into());
            }
            let text: Arc<str> = text.into();
            let target = ChangeTarget::File {
                path,
                version: None,
            };
            self.keep(file, Arc::clone(&text), target)?;
            return Ok((text, format, None));
        }
        if let Some(open) = self.open.get(file) {
            if open.rope.len_bytes() > MAX_FILE {
                return Err("it is too large".into());
            }
            let text: Arc<str> = open.rope.to_string().into();
            let target = ChangeTarget::Document {
                id: open.document,
                revision: open.revision,
            };
            self.keep(file, Arc::clone(&text), target)?;
            return Ok((text, open.format, open.analysis.clone()));
        }
        let format = format_of(file).ok_or("it is no JSON or YAML file")?;
        // A link can lead out of the folder.
        let real = crate::workspace::canonicalize(&path).map_err(|e| e.kind().to_string())?;
        if !real.starts_with(&self.root) {
            return Err("it is outside the workspace folder".into());
        }
        let (read, version) =
            crate::documents::read_document(&real, MAX_FILE).map_err(|e| e.to_string())?;
        let text: Arc<str> = read.text().into();
        let target = ChangeTarget::File {
            path,
            version: Some(version),
        };
        self.keep(file, Arc::clone(&text), target)?;
        Ok((text, format, None))
    }

    fn lines(&self) -> Lines {
        let kept = self.kept.borrow();
        let of = |text: &str| -> Vec<usize> {
            let ends = text.chars().enumerate().filter(|(_, c)| *c == '\n');
            std::iter::once(0).chain(ends.map(|(i, _)| i + 1)).collect()
        };
        Lines(kept.iter().map(|(f, k)| (f.clone(), of(&k.text))).collect())
    }

    /// Places for a list, in the order given.
    fn items(&self, places: &[(String, Range<usize>)]) -> Vec<LocationItem> {
        let (lines, kept) = (self.lines(), self.kept.borrow());
        let item = |(file, range): &(String, Range<usize>)| {
            let position = lines.position(file, range.start);
            let line = kept.get(file)?.text.lines().nth(position.line as usize)?;
            let column = position.character as usize;
            let wide = line
                .chars()
                .take(column)
                .map(char::len_utf16)
                .sum::<usize>();
            Some(LocationItem {
                path: self.root.join(file),
                position: Utf16Position {
                    line: position.line,
                    character: u32::try_from(wide).unwrap_or(0),
                },
                preview: Some(line.trim().chars().take(200).collect()),
                ..LocationItem::default()
            })
        };
        places.iter().filter_map(item).collect()
    }
}

impl Files for Reach {
    fn read(&self, file: &str) -> Result<Arc<Node>, String> {
        let (text, format, analysis) = self.text(file)?;
        let analysis = analysis
            .unwrap_or_else(|| Arc::new(structured::analyze(format, &text, Limits::default())));
        super::data_tools::first_document(&analysis).map(Arc::new)
    }
}

/// Where the lines of files begin, in characters.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lines(BTreeMap<String, Vec<usize>>);

impl Lines {
    /// Line and character. A character outside the first plane before it
    /// in the line counts as one here; names have none.
    fn position(&self, file: &str, at: usize) -> Utf16Position {
        let Some(starts) = self.0.get(file) else {
            return Utf16Position::default();
        };
        let line = starts.partition_point(|s| *s <= at).saturating_sub(1);
        let small = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Utf16Position {
            line: small(line),
            character: small(at - starts[line]),
        }
    }
}

/// What a description is compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Against {
    /// The same files at a revision of version control.
    Revision(String),
    File(PathBuf),
}

/// A question, as light as it waits.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Check(DocumentId),
    Read,
    Definition(DocumentId, usize, Revision),
    Uses(DocumentId, usize, Revision),
    PrepareRename(DocumentId, usize, Revision),
    Rename(DocumentId, usize, Revision, String),
    Compare(Against),
    Answer(HttpExchangeId),
}

/// A question with what it needs, for the background.
#[derive(Debug)]
pub(crate) struct Work {
    reach: Reach,
    file: String,
    what: What,
}

enum What {
    Check,
    Describe,
    Definition(usize),
    Uses(usize, Option<crate::session::search::SearchJob>),
    PrepareRename(usize),
    Rename(usize, String, Option<crate::session::search::SearchJob>),
    Compare(Arc<Api>, Box<Reach>, String),
    Answer(Arc<Api>, Box<Got>),
}

impl fmt::Debug for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("What")
    }
}

/// An answer of the HTTP client that is checked.
struct Got {
    method: String,
    url: String,
    status: u16,
    kind: Option<String>,
    body: Option<String>,
}

#[derive(Debug)]
pub(crate) enum Done {
    Checked(Vec<Mistake>, Vec<String>),
    Described(Result<(Arc<Api>, Lines), String>),
    Went(Result<(PathBuf, Utf16Position), String>),
    Used(Result<LocationList, String>),
    Named(Result<(String, Range<usize>), String>),
    Renamed(Result<Box<EditProposal>, String>),
    Compared(Result<(Comparison, Lines), String>),
    Answered(AnswerCheck),
}

/// The files that can use a name: JSON and YAML of the workspace that
/// have the name of its file in them.
fn users(
    reach: &Reach,
    library: &mut Library<'_>,
    from: &str,
    of: &Target,
    listing: Option<crate::session::search::SearchJob>,
) -> (Vec<(String, Arc<Node>)>, Vec<String>) {
    let (mut out, mut left_out) = (BTreeMap::new(), Vec::new());
    for file in [of.file.as_str(), from] {
        if let Ok(root) = library.open(file) {
            out.insert(file.to_owned(), root);
        }
    }
    let name = of.file.rsplit('/').next().unwrap_or(&of.file);
    if let Some(crate::session::search::SearchOutput::Files(files, cut, _)) =
        listing.map(|l| l.run())
    {
        left_out.extend(cut.map(|why| format!("Not every file was looked at: {why}")));
        for path in files {
            let Ok(relative) = path.strip_prefix(&reach.root) else {
                continue;
            };
            let file = relative.to_string_lossy().replace('\\', "/");
            if format_of(&file).is_none() || out.contains_key(&file) {
                continue;
            }
            match reach.text(&file) {
                // A file that names it has the name of its file in it, and
                // is the only kind that is parsed.
                Ok((text, ..)) if text.contains(name) => match library.open(&file) {
                    Ok(root) => {
                        out.insert(file, root);
                    }
                    Err(why) => left_out.push(format!("Not looked at: {why}")),
                },
                Ok(_) => {
                    let gone = reach.kept.borrow_mut().remove(&file);
                    *reach.left.borrow_mut() += gone.map_or(0, |k| k.text.len());
                }
                Err(why) => left_out.push(format!("Not looked at: {file}: {why}")),
            }
        }
    }
    (out.into_iter().collect(), left_out)
}

fn named(
    library: &mut Library<'_>,
    file: &str,
    at: usize,
) -> Result<(Target, Range<usize>), String> {
    let root = library.open(file).map_err(|e| e.to_string())?;
    document::name_at(file, &root, at)
        .ok_or_else(|| "There is no reference or name of the document here.".to_owned())
}

/// The last step, for people.
fn called(of: &Target) -> String {
    of.steps.last().cloned().unwrap_or_else(|| of.file.clone())
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let Self { reach, file, what } = self;
        let mut library = Library::new(&reach);
        match what {
            What::Check => {
                let found = document::mistakes(&file, &mut library);
                Done::Checked(found, library.names())
            }
            What::Describe => {
                let api = OpenApi.describe(&file, &reach);
                Done::Described(api.map(|api| (Arc::new(api), reach.lines())))
            }
            What::Definition(at) => Done::Went((|| {
                let root = library.open(&file).map_err(|e| e.to_string())?;
                let found = document::references(&file, &root)
                    .into_iter()
                    .find(|r| r.range.start <= at && at <= r.range.end);
                // Why it leads nowhere is better than that it does.
                if let Some(ide_openapi::document::Reference {
                    target: Err(lost), ..
                }) = &found
                {
                    return Err(format!("The reference leads nowhere: {lost}."));
                }
                let (target, _) = named(&mut library, &file, at)?;
                let root = library.open(&target.file).map_err(|e| e.to_string())?;
                let node = ide_openapi::reference::at(&root, &target.steps)
                    .ok_or_else(|| format!("{} has no {}", target.file, pointer(&target.steps)))?;
                let start = match node.key.is_empty() {
                    true => node.range.start,
                    false => node.key.start,
                };
                let item = reach.items(&[(target.file, start..start)]);
                let item = item
                    .into_iter()
                    .next()
                    .ok_or("The file changed meanwhile.")?;
                Ok((item.path, item.position))
            })()),
            What::Uses(at, listing) => Done::Used((|| {
                let (target, _) = named(&mut library, &file, at)?;
                let (files, left_out) = users(&reach, &mut library, &file, &target, listing);
                let mut places = Vec::new();
                let root = files.iter().find(|(f, _)| *f == target.file);
                if let Some(own) =
                    root.and_then(|(_, r)| ide_openapi::reference::at(r, &target.steps))
                {
                    places.push((target.file.clone(), own.key.clone()));
                }
                let uses = document::uses(&files, &target);
                let title = format!("{}: {} uses", called(&target), uses.len());
                places.extend(uses);
                Ok(LocationList {
                    title,
                    references: true,
                    items: reach.items(&places),
                    partial: left_out.into_iter().take(20).collect(),
                    ..LocationList::default()
                })
            })()),
            What::PrepareRename(at) => Done::Named((|| {
                let (target, range) = named(&mut library, &file, at)?;
                let name = called(&target);
                // Nothing is changed: whether it can be.
                let root = library.open(&target.file).map_err(|e| e.to_string())?;
                let files = [(target.file.clone(), root)];
                document::rename(&files, &target, &name, |_| None)?;
                // The name alone, at the end of a reference.
                let kept = reach.kept.borrow();
                let text = kept
                    .get(&file)
                    .map(|k| Arc::clone(&k.text))
                    .unwrap_or_default();
                let written: String = text.chars().skip(range.start).take(range.len()).collect();
                let start = written
                    .rfind(name.as_str())
                    .map(|b| written[..b].chars().count());
                let start = range.start + start.ok_or("The name is written with escapes here.")?;
                Ok((name.clone(), start..start + name.chars().count()))
            })()),
            What::Rename(at, new, listing) => Done::Renamed((|| {
                let (target, _) = named(&mut library, &file, at)?;
                let (files, left_out) = users(&reach, &mut library, &file, &target, listing);
                let text = |file: &str| {
                    let kept = reach.kept.borrow();
                    kept.get(file).map(|k| k.text.to_string())
                };
                let edits = document::rename(&files, &target, &new, text)?;
                let old = called(&target);
                let mut changes: Vec<(String, FileChange)> = Vec::new();
                for edit in edits {
                    let change = TextChange::chars(edit.range, edit.text).expecting(old.clone());
                    match changes.last_mut().filter(|(f, _)| *f == edit.file) {
                        Some((_, c)) => c.edits.push(change),
                        None => {
                            let kept = reach.kept.borrow();
                            let target = kept.get(&edit.file).map(|k| k.target.clone());
                            let change = FileChange {
                                target: target.ok_or("A file changed meanwhile.")?,
                                edits: vec![change],
                            };
                            changes.push((edit.file, change));
                        }
                    }
                }
                if changes.is_empty() {
                    return Err("The name stays the same.".into());
                }
                Ok(Box::new(EditProposal {
                    title: format!("Rename {old} to {new}"),
                    source: ProposalSource::User,
                    explanation: format!(
                        "{} and every reference to it that the files of the workspace folder have.",
                        pointer(&target.steps)
                    ),
                    evidence: left_out.into_iter().take(20).collect(),
                    changes: changes.into_iter().map(|(_, c)| c).collect(),
                    resources: Vec::new(),
                    kind: ChangeKind::General,
                }))
            })()),
            What::Compare(new, old, old_file) => {
                let api = OpenApi.describe(&old_file, &*old);
                Done::Compared(api.map(|api| (compare(&api, &new), old.lines())))
            }
            What::Answer(api, got) => Done::Answered(check_answer(&api, &got)),
        }
    }
}

/// What the description says about an answer that came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerCheck {
    /// `GET /orders/{id}`; `None` when no operation fits the request.
    pub operation: Option<String>,
    /// `GET https://… answered 200`.
    pub of: String,
    /// What does not fit, with the line of the body.
    pub problems: Vec<(Option<usize>, String)>,
    /// What was not checked, and why.
    pub notes: Vec<String>,
}

fn check_answer(api: &Api, got: &Got) -> AnswerCheck {
    let mut out = AnswerCheck {
        operation: None,
        of: format!("{} {} answered {}", got.method, got.url, got.status),
        problems: Vec::new(),
        notes: Vec::new(),
    };
    let Some(i) = ide_openapi::implemented::find(api, &got.method, &got.url) else {
        out.notes
            .push("No operation of the document fits this request.".into());
        return out;
    };
    let operation = &api.operations[i];
    out.operation = Some(operation.name());
    let status = got.status.to_string();
    let group = format!("{}XX", &status[..1]);
    let by = |s: &str| {
        operation
            .answers
            .iter()
            .find(|a| a.status.eq_ignore_ascii_case(s))
    };
    let Some(answer) = by(&status).or_else(|| by(&group)).or_else(|| by("default")) else {
        out.problems
            .push((None, format!("The answer {status} is not described.")));
        return out;
    };
    let plain = |k: &str| k.split(';').next().unwrap_or(k).trim().to_ascii_lowercase();
    let empty = got.body.as_deref().is_some_and(str::is_empty);
    if answer.content.is_empty() {
        if !empty {
            out.problems.push((
                None,
                format!("The answer {} is described without a body.", answer.status),
            ));
        }
        return out;
    }
    let kind = got.kind.as_deref().map(plain).unwrap_or_default();
    let fits = |described: &str| {
        let described = plain(described);
        let (a, b) = described.split_once('/').unwrap_or((&described, "*"));
        let (c, d) = kind.split_once('/').unwrap_or((&kind, ""));
        (a == "*" || a == c) && (b == "*" || b == d)
    };
    let Some(media) = answer.content.iter().find(|m| fits(&m.kind)) else {
        let named: Vec<&str> = answer.content.iter().map(|m| m.kind.as_str()).collect();
        let message = format!("The body is `{kind}`; described is {}.", named.join(", "));
        out.problems.push((None, message));
        return out;
    };
    let Some(schema) = &media.schema else {
        out.notes
            .push("The document does not say what the body holds.".into());
        return out;
    };
    if !(kind.ends_with("/json") || kind.ends_with("+json")) {
        out.notes.push(format!("A body of {kind} is not checked."));
        return out;
    }
    let Some(body) = &got.body else {
        out.notes
            .push("The body came only in part, or is no text.".into());
        return out;
    };
    let analysis = structured::analyze(Format::Json, body, Limits::default());
    let schema = ide_openapi::schema::json_schema(api, schema, Way::Got);
    let set = SchemaSet::single("sorite:answer", schema);
    let schema_problems = validate(&analysis, &set, SchemaLimits::default());
    let line = |at: usize| body.chars().take(at).filter(|c| *c == '\n').count() + 1;
    let syntax = (analysis.problems.iter())
        .filter(|p| p.severity == Severity::Error)
        .map(|p| (Some(line(p.range.start)), p.message.clone()));
    let wrong = schema_problems
        .iter()
        .map(|p| (Some(line(p.range.start)), p.message.clone()));
    out.problems.extend(syntax.chain(wrong).take(MAX_ANSWER));
    out
}

/// What is known of an open document.
#[derive(Debug)]
struct Checked {
    revision: u64,
    mistakes: Vec<Mistake>,
    /// The files it was read from.
    files: Vec<String>,
}

/// The comparison in the window.
#[derive(Debug, Clone)]
pub struct Compared {
    pub against: Against,
    /// `None` while it is worked out.
    pub answer: Option<Result<Arc<Comparison>, String>>,
}

/// What the explorer shows.
#[derive(Debug)]
pub struct Shown {
    pub path: PathBuf,
    root: PathBuf,
    /// The last description that could be read; an older one while the
    /// text has a mistake, or a new one is read.
    pub api: Option<Arc<Api>>,
    /// Goes up with each new description.
    pub turn: u64,
    /// Why there is none, or none newer.
    pub problem: Option<String>,
    pub reading: bool,
    lines: Lines,
    pub compared: Option<Compared>,
    old_lines: Lines,
    old_root: PathBuf,
    /// The project that its operations are looked for in.
    pub project: Option<String>,
    /// The endpoints of that project, each an index of a fact of the
    /// framework report, and how they fit.
    pub code: Option<(Arc<Api>, Arc<Implemented>)>,
    pub answer: Option<(HttpExchangeId, AnswerCheck)>,
}

#[derive(Debug, Default)]
pub(crate) struct ApiContracts {
    on: bool,
    shown: Option<Shown>,
    checked: BTreeMap<DocumentId, Checked>,
    running: Option<Ask>,
    waiting: VecDeque<Ask>,
    turns: u64,
    /// The comparison waits until the repositories are known.
    wants_repository: bool,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "API Explorer".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// Whether the first document says that it is OpenAPI 3. Looks at the
/// names of its first level only.
fn is_api(analysis: &Analysis) -> bool {
    let Some(root) = analysis.documents.first().map(|r| &analysis.nodes[*r]) else {
        return false;
    };
    root.children.iter().any(|c| {
        let child = &analysis.nodes[*c];
        child.key.as_ref().is_some_and(|k| k.name == "openapi")
            && child.value.as_deref().is_some_and(|v| v.starts_with("3."))
    })
}

/// Whether the caret is on something that names a part of a document, by
/// what is around it. Whether it does is found out in the background.
fn on_a_name(analysis: &Analysis, caret: usize) -> bool {
    let word = |s: Option<&Segment>, w: &str| matches!(s, Some(Segment::Key(k)) if k == w);
    let Some(node) = analysis.node_at(caret) else {
        return false;
    };
    let on_key = |n: usize| {
        let key = analysis.nodes[n].key.as_ref();
        key.is_some_and(|k| k.range.start <= caret && caret <= k.range.end)
    };
    let path = analysis.path_of(node);
    let n = path.len();
    let value = analysis.nodes[node].kind == Kind::String && !on_key(node);
    if value {
        return word(path.last(), "$ref")
            || word(path.last(), "operationRef")
            || (n > 2 && word(path.get(n - 2), "mapping"));
    }
    // A name under `components` or `$defs`, or a scheme under `security`.
    (n == 3 && word(path.first(), "components"))
        || (n > 1 && (word(path.get(n - 2), "$defs") || word(path.get(n - 2), "definitions")))
        || (n > 2 && word(path.get(n - 3), "security"))
}

impl Ide {
    /// Register the view and its command while the extension is on, and
    /// forget everything when it goes.
    pub(crate) fn api_contracts_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.api.on {
            return;
        }
        self.api = ApiContracts {
            on: want,
            ..ApiContracts::default()
        };
        if want {
            let show =
                CommandDescriptor::frontend(COMMAND_OWNER, SHOW, "Show API Explorer", "View", &[]);
            for err in self.register_commands([show]) {
                debug_assert!(false, "API Explorer command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "API Explorer view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            self.unregister_command(SHOW, &CommandSource::Frontend(COMMAND_OWNER.into()));
        }
        // What the documents say about themselves changes with it.
        let open: Vec<DocumentId> = (self.documents.iter())
            .filter(|(id, _)| {
                self.structured_analysis(**id)
                    .is_some_and(|(_, a)| is_api(a))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in open {
            match want {
                true => self.api_ask(Ask::Check(id)),
                false => {
                    self.refresh_structured_diagnostics(id);
                }
            }
        }
    }

    /// The mistakes of a document that belong to this revision of it.
    pub(crate) fn api_mistakes(&self, id: DocumentId, revision: u64) -> &[Mistake] {
        let checked = self.api.checked.get(&id);
        (checked.filter(|c| c.revision == revision)).map_or(&[], |c| &c.mistakes)
    }

    /// A document was analysed: check it, and read again what was read
    /// from it.
    pub(crate) fn api_analysed(&mut self, id: DocumentId, analysis: &Analysis) {
        if !self.api.on {
            return;
        }
        if is_api(analysis) {
            self.api_ask(Ask::Check(id));
        } else {
            self.api.checked.remove(&id);
        }
        let Some((root, file)) = self.api_place(id) else {
            return;
        };
        let others: Vec<DocumentId> = (self.api.checked.iter())
            .filter(|(other, c)| **other != id && c.files.contains(&file))
            .map(|(other, _)| *other)
            .collect();
        for other in others {
            self.api_ask(Ask::Check(other));
        }
        let of_shown = self.api.shown.as_ref().is_some_and(|s| {
            s.root == root && (s.lines.0.contains_key(&file) || s.path == root.join(&file))
        });
        if of_shown {
            self.api_ask(Ask::Read);
        }
    }

    /// The workspace folder of a document and its place there.
    fn api_place(&self, id: DocumentId) -> Option<(PathBuf, String)> {
        let doc = self.documents.get(&id)?;
        self.api_place_of(&doc.path)
    }

    fn api_place_of(&self, path: &Path) -> Option<(PathBuf, String)> {
        let root = self.owner_root(path)?.root().to_path_buf();
        let file = path
            .strip_prefix(&root)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        Some((root, file))
    }

    fn api_reach(&self, root: &Path) -> Reach {
        let open = self.documents.iter().filter_map(|(id, doc)| {
            let format = doc.structured.as_ref()?.format;
            let fits = matches!(format, Format::Json | Format::Jsonc | Format::Yaml);
            let file = doc
                .path
                .strip_prefix(root)
                .ok()
                .filter(|_| fits && !doc.untitled)?;
            let open = Open {
                format,
                analysis: self.structured_analysis(*id).map(|(_, a)| Arc::clone(a)),
                document: *id,
                revision: doc.revision(),
                rope: doc.text.rope().clone(),
            };
            Some((file.to_string_lossy().replace('\\', "/"), open))
        });
        Reach {
            root: root.to_path_buf(),
            open: open.collect(),
            revision: None,
            kept: RefCell::default(),
            left: RefCell::new(MAX_ALL),
        }
    }

    fn api_ask(&mut self, ask: Ask) {
        if !self.api.on {
            return;
        }
        // The newest question of a kind counts.
        self.api.waiting.retain(|w| match (w, &ask) {
            (Ask::Check(a), Ask::Check(b)) => a != b,
            _ => std::mem::discriminant(w) != std::mem::discriminant(&ask),
        });
        if self.api.waiting.len() < MAX_WAITING {
            self.api.waiting.push_back(ask);
        }
        self.api_next();
    }

    fn api_next(&mut self) {
        while self.api.running.is_none() {
            // What a person waits for goes before checks.
            let first = (self.api.waiting.iter()).position(|a| !matches!(a, Ask::Check(_)));
            let Some(ask) = self.api.waiting.remove(first.unwrap_or(0)) else {
                return;
            };
            let Some(work) = self.api_work(&ask) else {
                continue;
            };
            match self.background.submit(Job::Api(Box::new(work))) {
                Ok(ticket) => {
                    self.jobs.insert(ticket, PendingJob::Api);
                    self.api.running = Some(ask);
                }
                Err(busy) => {
                    if !matches!(ask, Ask::Check(_)) {
                        self.notices.push(Notice::Warning(busy.to_string()));
                    }
                    if let Some(shown) = &mut self.api.shown {
                        shown.reading = false;
                    }
                    return;
                }
            }
        }
    }

    /// The JSON and YAML files of the folders, to look through.
    fn api_listing(&mut self) -> Option<crate::session::search::SearchJob> {
        let limits = crate::search::SearchLimits {
            max_files: MAX_LOOKED,
            ..crate::search::SearchLimits::default()
        };
        let target = crate::search_targets::SearchTarget::Workspace;
        self.plan_listing_job(&target, limits, Arc::new(AtomicBool::new(false)))
            .ok()
    }

    fn api_work(&mut self, ask: &Ask) -> Option<Work> {
        let current = |ide: &Self, id: DocumentId, revision: Revision| {
            let doc = ide.documents.get(&id).filter(|d| d.revision() == revision);
            doc.and_then(|_| ide.api_place(id))
        };
        let (place, what) = match ask {
            Ask::Check(id) => {
                self.structured_analysis(*id)?;
                (self.api_place(*id)?, What::Check)
            }
            Ask::Read => {
                let shown = self.api.shown.as_mut()?;
                shown.reading = true;
                let path = shown.path.clone();
                (self.api_place_of(&path)?, What::Describe)
            }
            Ask::Definition(id, at, revision) => {
                (current(self, *id, *revision)?, What::Definition(*at))
            }
            Ask::PrepareRename(id, at, revision) => {
                (current(self, *id, *revision)?, What::PrepareRename(*at))
            }
            Ask::Uses(id, at, revision) => {
                let place = current(self, *id, *revision)?;
                (place, What::Uses(*at, self.api_listing()))
            }
            Ask::Rename(id, at, revision, new) => {
                let place = current(self, *id, *revision)?;
                (place, What::Rename(*at, new.clone(), self.api_listing()))
            }
            Ask::Compare(against) => {
                let shown = self.api.shown.as_ref()?;
                let (api, path) = (shown.api.clone()?, shown.path.clone());
                let place = self.api_place_of(&path)?;
                let (old, file) = match against {
                    Against::Revision(revision) => {
                        let mut reach = self.api_reach(&place.0);
                        reach.open.clear();
                        let reader =
                            self.vcs_revision_reader(&path, false, ide_vcs::Cancel::default());
                        if reader.is_none() && self.vcs_discovering() {
                            // Asked again when the folders were looked at.
                            self.api.wants_repository = true;
                            return None;
                        }
                        let Some(reader) = reader else {
                            let why = "The file is not in a repository.".to_owned();
                            let compared = self.api.shown.as_mut()?.compared.as_mut()?;
                            compared.answer = Some(Err(why));
                            return None;
                        };
                        reach.revision = Some((reader, revision.clone()));
                        (reach, place.1.clone())
                    }
                    Against::File(other) => match self.api_place_of(other) {
                        Some((root, file)) => (self.api_reach(&root), file),
                        // A file from elsewhere that the person chose: its
                        // own folder is what it may name files of.
                        None => {
                            let real = crate::workspace::canonicalize(other).ok()?;
                            let file = real.file_name()?.to_string_lossy().into_owned();
                            (self.api_reach(real.parent()?), file)
                        }
                    },
                };
                self.api.shown.as_mut()?.old_root = old.root.clone();
                (place, What::Compare(api, Box::new(old), file))
            }
            Ask::Answer(id) => {
                let shown = self.api.shown.as_ref()?;
                let (api, path) = (shown.api.clone()?, shown.path.clone());
                let exchange = self.http_exchange(*id)?;
                let ide_http::send::Outcome::Response(r) = &exchange.outcome else {
                    return None;
                };
                let whole = (!r.truncated).then(|| String::from_utf8(r.body.clone()).ok());
                let got = Got {
                    method: exchange.sent.method.clone(),
                    url: exchange.sent.url.clone(),
                    status: r.status,
                    kind: r.header("content-type").map(str::to_owned),
                    body: whole.flatten(),
                };
                (self.api_place_of(&path)?, What::Answer(api, Box::new(got)))
            }
        };
        Some(Work {
            reach: self.api_reach(&place.0),
            file: place.1,
            what,
        })
    }

    pub(super) fn finish_api(&mut self, outcome: Outcome, events: &mut Vec<IdeEvent>) {
        let Some(ask) = self.api.running.take() else {
            return;
        };
        if let Outcome::Api(done) = outcome {
            self.api_done(ask, *done, events);
        } else if let Some(shown) = &mut self.api.shown {
            shown.reading = false;
        }
        self.api_next();
    }

    fn api_done(&mut self, ask: Ask, done: Done, events: &mut Vec<IdeEvent>) {
        let mut tell = |why: String| events.push(IdeEvent::Notice(Notice::Info(why)));
        match (ask, done) {
            (Ask::Check(id), Done::Checked(mistakes, files)) => {
                // What was read is the text of this moment or an older
                // one; that one is checked again already.
                let Some((_, analysis)) = self.structured_analysis(id) else {
                    return;
                };
                if !is_api(analysis) || self.api.waiting.contains(&Ask::Check(id)) {
                    return;
                }
                let revision = self.documents[&id].revision().0;
                let checked = Checked {
                    revision,
                    mistakes,
                    files,
                };
                self.api.checked.insert(id, checked);
                self.refresh_structured_diagnostics(id);
            }
            (Ask::Read, Done::Described(read)) => {
                self.api.turns += 1;
                let turn = self.api.turns;
                let Some(shown) = &mut self.api.shown else {
                    return;
                };
                shown.reading = false;
                match read {
                    Ok((api, lines)) => {
                        shown.api = Some(api);
                        shown.lines = lines;
                        shown.turn = turn;
                        shown.problem = None;
                        shown.code = None;
                        if let Some(c) = &shown.compared {
                            let again = Ask::Compare(c.against.clone());
                            self.api.waiting.push_back(again);
                        }
                        self.api_code_tick();
                    }
                    Err(why) => shown.problem = Some(why),
                }
            }
            (Ask::Definition(..), Done::Went(Ok((path, position)))) => {
                self.go_to_path(&path, position, events);
            }
            (Ask::Uses(..), Done::Used(Ok(list))) => self.semantic.locations = Some(list),
            (Ask::PrepareRename(doc, _, revision), Done::Named(Ok((placeholder, range)))) => {
                if self
                    .documents
                    .get(&doc)
                    .is_some_and(|d| d.revision() == revision)
                {
                    self.semantic.rename = Some(RenameTarget {
                        doc,
                        placeholder,
                        range,
                    });
                }
            }
            (Ask::Rename(..), Done::Renamed(Ok(proposal))) => {
                events.push(IdeEvent::Review(proposal));
            }
            (_, Done::Went(Err(why)) | Done::Used(Err(why))) => tell(why),
            (_, Done::Named(Err(why)) | Done::Renamed(Err(why))) => tell(why),
            (Ask::Compare(against), Done::Compared(found)) => {
                let Some(shown) = &mut self.api.shown else {
                    return;
                };
                let Some(compared) = shown.compared.as_mut().filter(|c| c.against == against)
                else {
                    return;
                };
                compared.answer = Some(match found {
                    Ok((comparison, lines)) => {
                        shown.old_lines = lines;
                        Ok(Arc::new(comparison))
                    }
                    Err(why) => Err(why),
                });
            }
            (Ask::Answer(id), Done::Answered(check)) => {
                if let Some(shown) = &mut self.api.shown {
                    shown.answer = Some((id, check));
                }
            }
            _ => {}
        }
    }

    /// The repositories are known: make the comparison that waits for it.
    pub(crate) fn api_vcs_tick(&mut self) {
        if !self.api.wants_repository || self.vcs_discovering() {
            return;
        }
        self.api.wants_repository = false;
        let waits = self.api.shown.as_ref().and_then(|s| s.compared.as_ref());
        if let Some(against) = waits
            .filter(|c| c.answer.is_none())
            .map(|c| c.against.clone())
        {
            self.api_ask(Ask::Compare(against));
        }
    }

    /// Whether the document is an OpenAPI description, as far as its
    /// first level says.
    pub fn is_api_description(&self, id: DocumentId) -> bool {
        self.api.on && self.structured_analysis(id).is_some_and(|(_, a)| is_api(a))
    }

    /// Show the description in a document in the explorer. Nothing
    /// changes when it is shown already, or when it is the older side of
    /// the comparison that is shown: going there must not end it.
    pub fn show_api(&mut self, id: DocumentId) {
        let Some((root, _)) = self.api_place(id).filter(|_| self.is_api_description(id)) else {
            return;
        };
        let path = self.documents[&id].path.clone();
        if self.api.shown.as_ref().is_some_and(|s| {
            let older = s.compared.as_ref().map(|c| &c.against);
            s.path == path || matches!(older, Some(Against::File(f)) if *f == path)
        }) {
            return;
        }
        self.api.shown = Some(Shown {
            path,
            old_root: root.clone(),
            root,
            api: None,
            turn: 0,
            problem: None,
            reading: true,
            lines: Lines::default(),
            compared: None,
            old_lines: Lines::default(),
            project: None,
            code: None,
            answer: None,
        });
        self.api_ask(Ask::Read);
    }

    /// Read the shown description again, for files that changed on disk.
    pub fn read_api_again(&mut self) {
        self.api_ask(Ask::Read);
    }

    /// Forget what the explorer shows (its window closed).
    pub fn close_api(&mut self) {
        self.api.shown = None;
    }

    pub fn shown_api(&self) -> Option<&Shown> {
        self.api.shown.as_ref()
    }

    /// Compare the shown description with an older one.
    pub fn compare_api(&mut self, mut against: Against) {
        // As documents name their files, whatever a dialog wrote.
        if let Against::File(file) = &mut against
            && let Ok(named) = crate::workspace::canonicalize(file)
        {
            *file = named;
        }
        if matches!(against, Against::Revision(_)) {
            self.vcs_activate();
        }
        if let Some(shown) = &mut self.api.shown {
            shown.compared = Some(Compared {
                against: against.clone(),
                answer: None,
            });
            self.api_ask(Ask::Compare(against));
        }
    }

    pub fn end_api_comparison(&mut self) {
        if let Some(shown) = &mut self.api.shown {
            shown.compared = None;
        }
    }

    /// Go to a place of the shown description, or of the older one that
    /// it is compared with.
    pub fn open_api_place(&mut self, place: &Place, old: bool) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        let Some(shown) = &self.api.shown else {
            return events;
        };
        let (root, lines) = match old {
            true => (&shown.old_root, &shown.old_lines),
            false => (&shown.root, &shown.lines),
        };
        let (path, position) = (
            root.join(&place.file),
            lines.position(&place.file, place.start),
        );
        self.go_to_path(&path, position, &mut events);
        events
    }

    /// A request of an operation as a new `.http` document without a
    /// file. Nothing is sent.
    pub fn new_api_request(&mut self, operation: usize, server: usize) -> Option<DocumentId> {
        let api = self.api.shown.as_ref()?.api.clone()?;
        let operation: &Operation = api.operations.get(operation)?;
        let servers = ide_openapi::request::servers(&api, operation);
        let server = servers.get(server).map_or("", |s| s.url.as_str());
        let request = ide_openapi::request::request(&api, operation, server);
        for note in request.notes {
            self.notices.push(Notice::Info(note));
        }
        Some(self.new_untitled_as(&request.text, "http"))
    }

    /// Check an answer of the HTTP client against the shown description.
    pub fn check_api_answer(&mut self, id: HttpExchangeId) {
        self.api_ask(Ask::Answer(id));
    }

    /// The last finished exchange that a check can be of.
    pub fn last_http_answer(&self) -> Option<HttpExchangeId> {
        let history = self.http_history();
        let found = history.iter().rev().find(|e| {
            let exchange = self.http_exchange(e.id);
            exchange.is_some_and(|x| matches!(x.outcome, ide_http::send::Outcome::Response(_)))
        });
        found.map(|e| e.id)
    }

    /// The projects whose code endpoints can be found in: id and name.
    pub fn api_code_projects(&self) -> Vec<(String, String)> {
        let Some(report) = self.current_or_stale_projects() else {
            return Vec::new();
        };
        let with = |provider: &ide_languages::provider::ProviderId| {
            self.providers().iter().any(|p| {
                let all = p.framework_modules();
                p.id() == provider
                    && all
                        .iter()
                        .any(|m| m.spec().kinds.contains(&FactKind::Endpoint))
            })
        };
        let projects = report.projects.iter().filter(|p| with(&p.provider));
        let name = |root: &Path| {
            let folder = self.owner_root(root).map_or(root, |w| {
                root.strip_prefix(w.root())
                    .ok()
                    .filter(|r| !r.as_os_str().is_empty())
                    .unwrap_or(w.root())
            });
            match folder.is_absolute() {
                true => folder
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                false => folder.display().to_string(),
            }
        };
        projects
            .map(|p| {
                (
                    p.id.clone(),
                    format!("{} ({})", name(&p.root), p.language.as_str()),
                )
            })
            .collect()
    }

    /// Look for the operations in the code of a project, with the
    /// framework modules of its language.
    ///
    /// # Errors
    ///
    /// Why the project cannot be read.
    pub fn find_api_in_code(&mut self, project: &str) -> Result<(), String> {
        self.request_framework_facts(project)?;
        if let Some(shown) = &mut self.api.shown {
            shown.project = Some(project.to_owned());
            shown.code = None;
        }
        Ok(())
    }

    /// Put the endpoints of a finished framework report beside the
    /// operations.
    pub(crate) fn api_code_tick(&mut self) {
        let Some(shown) = &self.api.shown else {
            return;
        };
        let (Some(api), Some(project), None) = (&shown.api, &shown.project, &shown.code) else {
            return;
        };
        let report = self.framework_report().filter(|r| r.project == *project);
        let Some(report) = report.filter(|r| r.state == ReportState::Done) else {
            return;
        };
        let code = Arc::new(endpoints(report));
        let found = Arc::new(implemented(api, &code));
        if let Some(shown) = &mut self.api.shown {
            shown.code = Some((code, found));
        }
    }

    /// Go to an endpoint of [`Shown::code`].
    pub fn open_api_code(&mut self, operation: usize) -> Vec<IdeEvent> {
        let place = self.framework_report().and_then(|r| {
            let mut all = r.of_kind(FactKind::Endpoint);
            all.nth(operation).map(|(_, f)| f.place.clone())
        });
        place.map_or_else(Vec::new, |p| self.open_framework_place(&p))
    }

    // ---- in the editor ----------------------------------------------------

    fn api_name_at(&self, id: DocumentId) -> Option<(usize, Revision)> {
        if !self.api.on {
            return None;
        }
        let (format, analysis) = self.structured_analysis(id)?;
        let doc = self.documents.get(&id)?;
        let caret = doc.selection.head;
        let fits = matches!(format, Format::Json | Format::Jsonc | Format::Yaml);
        (fits && on_a_name(analysis, caret) && self.api_place(id).is_some())
            .then(|| (caret, doc.revision()))
    }

    /// Go to Definition of a reference. `false` when the caret is on none.
    pub(crate) fn api_definition(&mut self, id: DocumentId) -> bool {
        let Some((at, revision)) = self.api_name_at(id) else {
            return false;
        };
        self.api_ask(Ask::Definition(id, at, revision));
        true
    }

    /// Find References of a part of a description. `false` when the caret
    /// is on none.
    pub(crate) fn api_uses(&mut self, id: DocumentId) -> bool {
        let Some((at, revision)) = self.api_name_at(id) else {
            return false;
        };
        self.api_ask(Ask::Uses(id, at, revision));
        true
    }

    /// Start to rename a part of a description. `false` when the caret is
    /// on none.
    pub(crate) fn api_prepare_rename(&mut self, id: DocumentId) -> bool {
        let Some((at, revision)) = self.api_name_at(id) else {
            return false;
        };
        self.api_ask(Ask::PrepareRename(id, at, revision));
        true
    }

    /// Work out a rename. `false` when `target` is none of a description.
    pub(crate) fn api_rename(&mut self, target: &RenameTarget, new: &str) -> bool {
        let Some(doc) = self.documents.get(&target.doc).filter(|_| self.api.on) else {
            return false;
        };
        let (at, revision) = (target.range.start, doc.revision());
        let on = self
            .structured_analysis(target.doc)
            .is_some_and(|(_, a)| on_a_name(a, at));
        if on {
            self.api_ask(Ask::Rename(target.doc, at, revision, new.to_owned()));
        }
        on
    }

    /// The parts of this document that a `$ref` at the caret can name.
    pub(crate) fn api_completions(
        &self,
        format: Format,
        analysis: &Analysis,
        ctx: &structured::context::Context,
        before: &str,
    ) -> Vec<StructuredCompletion> {
        let of_ref = ctx.value.as_deref().and_then(<[Segment]>::split_last);
        let Some((Segment::Key(last), within)) = of_ref else {
            return Vec::new();
        };
        if !self.api.on || last != "$ref" {
            return Vec::new();
        }
        let line = before.rsplit('\n').next().unwrap_or(before);
        let Some((_, written)) = line.rsplit_once("$ref") else {
            return Vec::new();
        };
        let written = written.split_once(':').map_or("", |(_, w)| w.trim_start());
        let quoted = written.starts_with(['"', '\'']);
        let written = written.trim_start_matches(['"', '\'']);
        let kept: String = {
            let n = written.chars().count().saturating_sub(ctx.typed);
            written.chars().take(n).collect()
        };
        let within: Vec<String> = (within.iter())
            .map(|s| match s {
                Segment::Key(k) => k.clone(),
                Segment::Index(i) => i.to_string(),
            })
            .collect();
        let names = components(analysis);
        let names = names.iter().map(|(k, n)| (k.as_str(), n.as_str()));
        let all = document::fitting(names, &within);
        let insert = |reference: &str| {
            let rest = reference.strip_prefix(&kept)?;
            // `#` begins a comment in YAML.
            Some(match (format, quoted) {
                (Format::Yaml, false) if kept.is_empty() => format!("'{rest}'"),
                (Format::Json | Format::Jsonc, false) => format!("\"{rest}\""),
                // The quote behind the caret is replaced with it.
                (Format::Json | Format::Jsonc, true) => format!("{rest}\""),
                _ => rest.to_owned(),
            })
        };
        (all.into_iter())
            .filter_map(|r| {
                Some(StructuredCompletion {
                    insert: insert(&r)?,
                    label: r,
                    kind: ide_languages::lsp::lsp_types::CompletionItemKind::REFERENCE,
                    detail: None,
                    documentation: None,
                    deprecated: false,
                })
            })
            .collect()
    }
}

/// Kind and name of every part under `components`.
fn components(analysis: &Analysis) -> Vec<(String, String)> {
    let child = |node: usize, name: &str| {
        let all = analysis.nodes[node].children.iter().copied();
        let mut all = all.filter(|c| {
            analysis.nodes[*c]
                .key
                .as_ref()
                .is_some_and(|k| k.name == name)
        });
        all.next()
    };
    let root = analysis.documents.first().copied();
    let Some(components) = root.and_then(|r| child(r, "components")) else {
        return Vec::new();
    };
    let named = |node: usize| {
        let all = analysis.nodes[node].children.iter();
        all.filter_map(|c| Some((*c, analysis.nodes[*c].key.as_ref()?.name.clone())))
    };
    named(components)
        .flat_map(|(kind, name)| named(kind).map(move |(_, n)| (name.clone(), n)))
        .collect()
}

/// The endpoints of a framework report in the shared form, in its order.
fn endpoints(report: &super::frameworks::FrameworkReport) -> Api {
    let operations = report.of_kind(FactKind::Endpoint).map(|(_, f)| {
        let (method, path) = match f.name.split_once(' ') {
            Some((m, p)) if m.chars().all(|c| c.is_ascii_uppercase()) => (m, p.trim()),
            _ => ("", f.name.as_str()),
        };
        Operation {
            method: method.to_owned(),
            path: path.to_owned(),
            summary: f.detail.clone(),
            ..Operation::default()
        }
    });
    Api {
        operations: operations.collect(),
        unknown: vec![
            Unknown::Parameters,
            Unknown::Bodies,
            Unknown::Answers,
            Unknown::SignIn,
        ],
        notes: report.truncated.iter().cloned().collect(),
        ..Api::default()
    }
}

/// How a mistake is told in Problems.
pub(crate) fn severity(weight: Weight) -> crate::documents::Severity {
    match weight {
        Weight::Error => crate::documents::Severity::Error,
        Weight::Warning => crate::documents::Severity::Warning,
        Weight::Info => crate::documents::Severity::Hint,
    }
}

/// The version of OpenAPI that data says it is of.
pub fn api_version(root: &Node) -> Option<&str> {
    version(root).filter(|_| matches!(root.value, Value::Map(_)))
}
