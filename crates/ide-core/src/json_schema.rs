//! JSON Schema Studio (`sorite.json-schema`, P4E-059): the host's side.
//! Schemas are read and values checked by the one schema engine that the
//! editor has (`ide_languages::structured::schema`); what two versions
//! differ in is `ide-json-schema`; made-up data is `ide-data-tools`. This
//! reads the files, on the background lanes, and keeps the answers.
//!
//! Files are read only inside the workspace folder of the schema, open
//! ones with their unsaved text, and a file that the person chose to check
//! or compare. A schema on the web is taken from those that came with
//! Sorite or were downloaded with the person's consent before; nothing is
//! sent or fetched. While the extension is off nothing of this is kept.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use ide_contracts::Origin;
use ide_contracts::tree::{Node, Value as Data};
use ide_json_schema::compare::{Comparison, compare};
use ide_json_schema::words;
use ide_languages::structured::schema::{
    self, Dialect, Missing, Part, Remark, SchemaDoc, SchemaLimits, SchemaProblem, SchemaSet,
};
use ide_languages::structured::{self, Analysis, Format, Limits, Segment, Severity};
use ide_text::{Revision, Utf16Position};
use serde_json::Value;

use super::api_contracts::{Against, Lines, Reach, format_of};
use super::{DocumentId, Ide, IdeEvent, Notice, PendingJob};
use crate::background::{Job, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::semantics::{LocationItem, LocationList};
use crate::session::supporting::StructuredCompletion;

pub use ide_json_schema as tools;
pub use ide_languages::structured::schema as engine;

pub const EXTENSION: &str = "sorite.json-schema";
pub const VIEW: &str = "sorite.json-schema.studio";
pub const SHOW: &str = "sorite.json-schema.show";
const COMMAND_OWNER: &str = "sorite.json-schema";
/// What the remarks in Problems are of.
pub const SOURCE: &str = "json-schema";

/// Most schemas read for one.
const MAX_FILES: usize = 64;
/// Most files of the workspace that are looked through for uses.
const MAX_LOOKED: usize = 20_000;
/// Questions that wait.
const MAX_WAITING: usize = 32;
/// Most samples made at once.
pub const MAX_SAMPLES: usize = 1000;
/// Most problems of one check.
pub const MAX_FOUND: usize = 500;

/// A check that a person asked for may take longer than one while typing.
const LIMITS: SchemaLimits = SchemaLimits {
    max_steps: 20_000_000,
    max_ref_depth: 64,
    max_problems: MAX_FOUND,
    max_time: Duration::from_secs(10),
};

// ---- reading ------------------------------------------------------------------

/// Data of a text as the schema engine takes schemas.
pub(super) fn json_of(node: &Node) -> Value {
    match &node.value {
        Data::Null => Value::Null,
        Data::Bool(b) => Value::Bool(*b),
        Data::Number(n) => serde_json::from_str(n)
            .ok()
            .or_else(|| Some(n.trim_start_matches('+').parse::<f64>().ok()?.into()))
            .unwrap_or_else(|| Value::String(n.clone())),
        Data::Text(t) | Data::DateTime(t) => Value::String(t.clone()),
        Data::List(items) => Value::Array(items.iter().map(json_of).collect()),
        Data::Map(members) => Value::Object(
            members
                .iter()
                .map(|(k, n)| (k.clone(), json_of(n)))
                .collect(),
        ),
    }
}

/// The address of a file.
pub(super) fn address(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    format!("file:///{}", path.trim_start_matches('/'))
}

/// The file at an address of one.
pub(super) fn path_at(address: &str) -> Option<PathBuf> {
    let path = address.strip_prefix("file://")?.replace("%20", " ");
    // `/C:/work` on Windows.
    let plain = path.trim_start_matches('/');
    Some(match plain.as_bytes().get(1) {
        Some(b':') => PathBuf::from(plain),
        _ => PathBuf::from(path),
    })
}

/// Add to a schema those that it names, and those that they name. `find`
/// gives one by what is missing, with the name it is then known by.
pub(super) fn with_others(
    main: SchemaDoc,
    mut find: impl FnMut(&Missing) -> Option<SchemaDoc>,
) -> SchemaSet {
    let mut set = SchemaSet {
        main,
        others: Vec::new(),
    };
    let mut asked = std::collections::BTreeSet::new();
    loop {
        let new: Vec<Missing> = (schema::missing(&set).into_iter())
            .filter(|m| asked.insert(m.address.clone()))
            .collect();
        let before = set.others.len();
        for one in new {
            if set.others.len() >= MAX_FILES {
                return set;
            }
            set.others.extend(find(&one));
        }
        if set.others.len() == before {
            return set;
        }
    }
}

/// A schema that came with Sorite or was downloaded before.
pub(super) fn kept_schema(address: &str, cache: &Path, most: usize) -> Option<SchemaDoc> {
    let root = match ide_schemas::bundled::find(address) {
        Some(b) => b.value(),
        None if address.starts_with("https://") || address.starts_with("http://") => {
            Arc::new(ide_schemas::fetch::cached(cache, address, most)?)
        }
        None => return None,
    };
    Some(SchemaDoc {
        id: address.to_owned(),
        root,
    })
}

/// A file of a question, read once.
struct File {
    analysis: Arc<Analysis>,
    value: Arc<Value>,
    /// The nodes by their JSON pointers.
    places: HashMap<String, usize>,
}

impl File {
    /// The characters of what a pointer names: a member's name, or the
    /// beginning of a value. Of what is not there, the nearest around it.
    fn range(&self, pointer: &str) -> Range<usize> {
        let mut pointer = pointer;
        let node = loop {
            if let Some(node) = self.places.get(pointer) {
                break *node;
            }
            let Some(end) = pointer.rfind('/') else {
                return 0..0;
            };
            pointer = &pointer[..end];
        };
        let node = &self.analysis.nodes[node];
        match &node.key {
            Some(key) if !key.range.is_empty() => key.range.clone(),
            _ if node.kind.is_container() => node.range.start..node.range.start,
            _ => node.range.clone(),
        }
    }
}

struct Reader<'a> {
    reach: &'a Reach,
    /// Where downloaded schemas are kept.
    cache: PathBuf,
    files: RefCell<BTreeMap<String, Result<Rc<File>, String>>>,
}

/// A schema with those it names, and the files that they are, by the names
/// they have in the set.
struct Whole {
    set: SchemaSet,
    files: BTreeMap<String, String>,
}

impl<'a> Reader<'a> {
    fn new(reach: &'a Reach, cache: PathBuf) -> Self {
        Self {
            reach,
            cache,
            files: RefCell::default(),
        }
    }

    fn open(&self, file: &str) -> Result<Rc<File>, String> {
        if let Some(known) = self.files.borrow().get(file) {
            return known.clone();
        }
        let read = self.read(file).map(Rc::new);
        self.files
            .borrow_mut()
            .insert(file.to_owned(), read.clone());
        read
    }

    fn read(&self, file: &str) -> Result<File, String> {
        let (text, format, analysis) = self.reach.text(file)?;
        let analysis = analysis
            .unwrap_or_else(|| Arc::new(structured::analyze(format, &text, Limits::default())));
        let data = super::data_tools::first_document(&analysis)?;
        let mut places = HashMap::new();
        let mut stack: Vec<(usize, String)> = (analysis.documents.first().into_iter())
            .map(|d| (*d, String::new()))
            .collect();
        while let Some((node, at)) = stack.pop() {
            for (i, child) in analysis.nodes[node].children.iter().enumerate() {
                let step = match &analysis.nodes[*child].key {
                    Some(key) => Segment::Key(key.name.clone()),
                    None => Segment::Index(i),
                };
                let at = format!("{at}{}", schema::pointer(&[step]));
                stack.push((*child, at));
            }
            places.insert(at, node);
        }
        Ok(File {
            value: Arc::new(json_of(&data)),
            analysis,
            places,
        })
    }

    fn address(&self, file: &str) -> String {
        address(&self.reach.root.join(file))
    }

    /// The file at an address, when it is one of this folder.
    fn file_at(&self, address: &str) -> Option<String> {
        let root = self::address(&self.reach.root);
        let file = address.strip_prefix(&root)?.strip_prefix('/')?;
        Some(file.replace("%20", " "))
    }

    /// A schema with an address on the web can have the next one beside it
    /// all the same, when that one says so itself.
    fn beside(&self, files: &BTreeMap<String, String>, missing: &Missing) -> Option<String> {
        let from = self.address(files.get(&missing.document)?);
        let here = schema::join_url(&from, &missing.written);
        let file = self.file_at(&here)?;
        let found = self.open(&file).ok()?;
        let id = found.value.get("$id").or_else(|| found.value.get("id"))?;
        let id = schema::join_url(&here, id.as_str()?);
        (id.trim_end_matches('#') == missing.address).then_some(file)
    }

    fn schema(&self, file: &str) -> Result<Whole, String> {
        let main = self.open(file)?;
        if !main.value.is_object() && !main.value.is_boolean() {
            return Err("A JSON Schema is an object.".into());
        }
        let main = SchemaDoc {
            id: self.address(file),
            root: Arc::clone(&main.value),
        };
        let mut files = BTreeMap::from([(main.id.clone(), file.to_owned())]);
        let set = with_others(main, |missing| {
            let file = match self.file_at(&missing.address) {
                Some(file) => file,
                None => {
                    let most = super::supporting::MAX_SCHEMA_BYTES;
                    let kept = kept_schema(&missing.address, &self.cache, most);
                    if kept.is_some() {
                        return kept;
                    }
                    self.beside(&files, missing)?
                }
            };
            let root = Arc::clone(&self.open(&file).ok()?.value);
            files.insert(missing.address.clone(), file);
            Some(SchemaDoc {
                id: missing.address.clone(),
                root,
            })
        });
        Ok(Whole { set, files })
    }

    /// Where a place of a schema is written.
    fn spot(&self, whole: &Whole, document: &str, pointer: &str) -> Option<(String, Range<usize>)> {
        let file = whole.files.get(document)?;
        let range = self.open(file).ok()?.range(pointer);
        Some((file.clone(), range))
    }
}

/// A place in a file of the workspace folder, or beside a chosen file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub path: PathBuf,
    pub position: Utf16Position,
}

fn spot(reach: &Reach, lines: &Lines, (file, range): &(String, Range<usize>)) -> Spot {
    Spot {
        path: reach.root.join(file),
        position: lines.position(file, range.start),
    }
}

// ---- answers ------------------------------------------------------------------

/// A schema as it was read.
#[derive(Debug, Clone)]
pub struct Described {
    /// The draft it says it is written in. None: it says none, or one that
    /// Sorite does not have, and every keyword counts.
    pub dialect: Option<Dialect>,
    /// What its `$schema` says.
    pub says: Option<String>,
    pub parts: Vec<Part>,
    /// Where each part is written, and where what it names is.
    pub places: Vec<(Spot, Option<Spot>)>,
    pub more: bool,
    pub remarks: Vec<(Remark, Spot)>,
    /// What a check with it does not look at.
    pub unchecked: Vec<String>,
    /// The other schemas it was read with: file, or address.
    pub others: Vec<String>,
}

/// Where a value does not follow a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub message: String,
    /// The value, as a JSON pointer.
    pub instance: String,
    /// Where it is. None in a sample, which is in no file.
    pub at: Option<Spot>,
    /// The keyword that is not followed, as a JSON pointer, and where that
    /// is when it is in a file.
    pub schema: String,
    pub rule: Option<Spot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checked {
    pub found: Vec<Found>,
    /// Values that should not be used any more: accepted all the same.
    pub deprecated: usize,
    /// Why not everything was checked.
    pub stopped: Option<String>,
}

/// Made-up data and how it follows the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub text: String,
    pub made: usize,
    /// How many of them do not follow the schema.
    pub wrong: usize,
    pub checked: Checked,
    /// What was not looked at while they were made.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Difference {
    pub comparison: Comparison,
    /// Where each change is written, in the older schema when it is gone.
    pub places: Vec<Spot>,
}

/// Something asked about the shown schema, and what came of it.
#[derive(Debug, Clone)]
pub struct Asked<Q, A> {
    pub of: Q,
    /// `None` while it is worked out.
    pub answer: Option<Result<Arc<A>, String>>,
}

impl<Q, A> Asked<Q, A> {
    fn new(of: Q) -> Self {
        Self { of, answer: None }
    }
}

/// What the window shows.
#[derive(Debug)]
pub struct Shown {
    pub path: PathBuf,
    root: PathBuf,
    /// The last one that could be read; an older one while the text has a
    /// mistake, or a new one is read.
    pub schema: Option<Arc<Described>>,
    /// Goes up with each new one.
    pub turn: u64,
    /// Why there is none, or none newer.
    pub problem: Option<String>,
    pub reading: bool,
    /// A file that is checked.
    pub check: Option<Asked<PathBuf, Checked>>,
    /// How many samples, and the seed.
    pub sample: Option<Asked<(usize, u64), Sample>>,
    pub compared: Option<Asked<Against, Difference>>,
}

// ---- questions ----------------------------------------------------------------

/// A question, as light as it waits.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    /// The remarks about an open schema.
    Remarks(DocumentId),
    Read,
    Check(PathBuf),
    Sample(usize, u64),
    Compare(Against),
    Definition(DocumentId, usize, Revision),
    Uses(DocumentId, usize, Revision),
}

/// A question with what it needs, for the background.
#[derive(Debug)]
pub(crate) struct Work {
    reach: Reach,
    file: String,
    cache: PathBuf,
    what: What,
}

enum What {
    Remarks,
    Read,
    Check(Box<Reach>, String),
    Sample(usize, u64),
    Compare(Box<Reach>, String),
    Definition(usize),
    Uses(usize, Option<Box<crate::session::search::SearchJob>>),
}

impl fmt::Debug for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("What")
    }
}

#[derive(Debug)]
pub(crate) enum Done {
    /// The remarks with their characters, and the files they depend on.
    Remarks(Vec<(Remark, Range<usize>)>, Vec<String>),
    Read(Result<Box<Described>, String>),
    Checked(Result<Checked, String>),
    Made(Result<Sample, String>),
    Compared(Result<Difference, String>),
    Went(Result<LocationItem, String>),
    Used(Result<LocationList, String>),
}

fn describe(reader: &Reader<'_>, file: &str) -> Result<Described, String> {
    let whole = reader.schema(file)?;
    let (mut parts, more) = schema::parts(&whole.set);
    let own = reader.open(file)?;
    // As they are written: what is inside begins after what is around it.
    parts.sort_by_cached_key(|p| (own.range(&p.pointer).start, p.depth));
    let mut remarks = schema::remarks(&whole.set);
    remarks.sort_by_cached_key(|r| own.range(&r.pointer).start);
    let ranges: Vec<_> = parts
        .iter()
        .map(|p| {
            let target = p.reference.as_ref().and_then(|l| l.target.as_ref());
            (
                (file.to_owned(), own.range(&p.pointer)),
                target.and_then(|(doc, at)| reader.spot(&whole, doc, at)),
            )
        })
        .collect();
    let lines = reader.reach.lines();
    let here = |r: &(String, Range<usize>)| spot(reader.reach, &lines, r);
    let others = (whole.set.others.iter())
        .map(|d| whole.files.get(&d.id).unwrap_or(&d.id).clone())
        .collect();
    Ok(Described {
        dialect: Dialect::of(&own.value),
        says: (own.value.get("$schema").and_then(Value::as_str)).map(str::to_owned),
        places: ranges
            .iter()
            .map(|(own, target)| (here(own), target.as_ref().map(here)))
            .collect(),
        remarks: (remarks.into_iter())
            .map(|r| {
                let at = here(&(file.to_owned(), own.range(&r.pointer)));
                (r, at)
            })
            .collect(),
        unchecked: schema::unchecked(&whole.set),
        parts,
        more,
        others,
    })
}

/// What a check found, in words and places.
fn told(
    reader: &Reader<'_>,
    whole: &Whole,
    analysis: &Analysis,
    problems: &[SchemaProblem],
    at: impl Fn(&SchemaProblem) -> Option<Spot>,
) -> Checked {
    let wrong: Vec<SchemaProblem> = (problems.iter())
        .filter(|p| p.code == "schema")
        .cloned()
        .collect();
    let places = schema::places(analysis, &whole.set, &wrong);
    let rules: Vec<_> = (places.iter())
        .map(|p| reader.spot(whole, &p.document, &p.schema))
        .collect();
    let lines = reader.reach.lines();
    let found = (wrong.iter().zip(places).zip(rules)).map(|((p, place), rule)| Found {
        message: p.message.clone(),
        instance: place.instance,
        at: at(p),
        schema: match whole.files.contains_key(&place.document) {
            // In a schema of its own it says which.
            false => format!("{}#{}", place.document, place.schema),
            true => place.schema,
        },
        rule: rule.map(|r| spot(reader.reach, &lines, &r)),
    });
    Checked {
        found: found.collect(),
        deprecated: problems.iter().filter(|p| p.code == "deprecated").count(),
        stopped: (problems.iter().find(|p| p.code == "schema-incomplete"))
            .map(|p| p.message.clone())
            .or_else(|| {
                (wrong.len() >= MAX_FOUND).then(|| format!("Only the first {MAX_FOUND} are shown"))
            }),
    }
}

/// The data of a file, where it can be checked.
fn readable(analysis: &Analysis) -> Result<(), String> {
    if let Some(p) = (analysis.problems.iter()).find(|p| p.severity == Severity::Error) {
        return Err(format!("The file has a mistake: {}", p.message));
    }
    if analysis.truncated {
        return Err("The file has too many values to check.".into());
    }
    if analysis.documents.is_empty() {
        return Err("There is no data in the file.".into());
    }
    Ok(())
}

/// A schema and those it refers to as one: the others stand under a member
/// of the first that no schema has, and each `$ref` leads there.
fn one_schema(set: &SchemaSet) -> Value {
    const OTHERS: &str = "x-sorite-others";
    let docs: Vec<&SchemaDoc> = std::iter::once(&set.main).chain(&set.others).collect();
    let base = |n: usize| match n {
        0 => String::new(),
        n => format!("/{OTHERS}/{n}"),
    };
    let mut roots = docs.iter().enumerate().map(|(n, doc)| {
        let mut root = (*doc.root).clone();
        let others = docs.iter().enumerate().filter(|(m, _)| *m != n);
        let own = SchemaSet {
            main: (*doc).clone(),
            others: others.map(|(_, d)| (*d).clone()).collect(),
        };
        for part in schema::parts(&own).0 {
            let Some((named, pointer)) = part.reference.and_then(|r| r.target) else {
                continue;
            };
            let to = docs.iter().position(|d| d.id == named);
            let at = root.pointer_mut(&format!("{}/$ref", part.pointer));
            if let (Some(to), Some(at)) = (to, at) {
                *at = Value::String(format!("#{}{pointer}", base(to)));
            }
        }
        root
    });
    let mut one = roots.next().unwrap_or_default();
    let others = roots
        .enumerate()
        .map(|(n, root)| ((n + 1).to_string(), root));
    let others = Value::Object(others.collect());
    if let Some(one) = one.as_object_mut() {
        one.insert(OTHERS.into(), others);
    }
    one
}

fn sample(reader: &Reader<'_>, file: &str, count: usize, seed: u64) -> Result<Sample, String> {
    let whole = reader.schema(file)?;
    let data = match whole.set.others.is_empty() {
        true => super::data_tools::first_document(&reader.open(file)?.analysis)?,
        // The maker knows one file.
        false => {
            let one = one_schema(&whole.set).to_string();
            let analysis = structured::analyze(Format::Json, &one, Limits::default());
            readable(&analysis)?;
            super::data_tools::first_document(&analysis)?
        }
    };
    let made = ide_data_tools::generate::from_schema(&data, count, seed)?;
    let written =
        ide_data_tools::convert::write(&made.node, ide_data_tools::convert::Format::Json)?;
    let mut analysis = structured::analyze(Format::Json, &written.text, Limits::default());
    readable(&analysis)?;
    // Each of them is a value for the schema, not the list.
    if count > 1
        && let Some(list) = analysis.documents.first().copied()
    {
        analysis.documents = analysis.nodes[list].children.clone();
    }
    let problems = schema::validate_with_room(&analysis, &whole.set, LIMITS);
    let checked = told(reader, &whole, &analysis, &problems, |_| None);
    let mut wrong: Vec<&str> = (checked.found.iter())
        .map(|f| match count {
            1 => "",
            _ => f.instance[1..].split('/').next().unwrap_or(""),
        })
        .collect();
    wrong.sort_unstable();
    wrong.dedup();
    let mut notes = made.notes;
    notes.extend(written.lost);
    Ok(Sample {
        wrong: wrong.len(),
        made: analysis.documents.len(),
        text: written.text,
        checked,
        notes,
    })
}

fn difference(
    reader: &Reader<'_>,
    file: &str,
    (old, old_file): (&Reader<'_>, &str),
) -> Result<Difference, String> {
    let new = reader.open(file)?;
    let before = (old.open(old_file)).map_err(|e| format!("The older schema: {e}"))?;
    let comparison = compare(&before.value, &new.value);
    let (new_lines, old_lines) = (reader.reach.lines(), old.reach.lines());
    let places = comparison.changes.iter().map(|c| match c.gone {
        true => spot(
            old.reach,
            &old_lines,
            &(old_file.to_owned(), before.range(&c.pointer)),
        ),
        false => spot(
            reader.reach,
            &new_lines,
            &(file.to_owned(), new.range(&c.pointer)),
        ),
    });
    Ok(Difference {
        places: places.collect(),
        comparison,
    })
}

/// What the caret in a schema names: the document by its name in the set,
/// and a pointer.
fn named(
    reader: &Reader<'_>,
    whole: &Whole,
    file: &str,
    at: usize,
) -> Result<(String, String), String> {
    let none = || "There is no reference or schema here.".to_owned();
    let analysis = Arc::clone(&reader.open(file)?.analysis);
    let node = analysis.node_at(at).ok_or_else(none)?;
    let path = analysis.path_of(node);
    let on_key = (analysis.nodes[node].key.as_ref())
        .is_some_and(|k| k.range.start <= at && at <= k.range.end);
    let (parts, _) = schema::parts(&whole.set);
    if let Some((Segment::Key(word), within)) = path.split_last()
        && is_reference(word)
        && schema::is_schema_at(within)
    {
        let within = schema::pointer(within);
        let link = (parts.iter().find(|p| p.pointer == within)).and_then(|p| p.reference.clone());
        let link = link.ok_or_else(none)?;
        return link.target.ok_or_else(|| {
            format!(
                "`{}` leads nowhere: no file here, no built-in schema and no downloaded one has it.",
                link.written
            )
        });
    }
    if on_key && schema::is_schema_at(&path) {
        return Ok((whole.set.main.id.clone(), schema::pointer(&path)));
    }
    Err(none())
}

fn is_reference(word: &str) -> bool {
    matches!(word, "$ref" | "$dynamicRef" | "$recursiveRef")
}

fn definition(reader: &Reader<'_>, file: &str, at: usize) -> Result<LocationItem, String> {
    let whole = reader.schema(file)?;
    let (document, pointer) = named(reader, &whole, file, at)?;
    let Some((file, range)) = reader.spot(&whole, &document, &pointer) else {
        return Err(format!(
            "{document} came with Sorite or was downloaded; it is in no file here."
        ));
    };
    let items = reader.reach.items(&[(file, range.start..range.start)]);
    (items.into_iter().next()).ok_or_else(|| "The file changed meanwhile.".to_owned())
}

fn uses(
    reader: &Reader<'_>,
    file: &str,
    at: usize,
    listing: Option<crate::session::search::SearchJob>,
) -> Result<LocationList, String> {
    let whole = reader.schema(file)?;
    let (document, pointer) = named(reader, &whole, file, at)?;
    let target = whole.files.get(&document).cloned();
    // A file is named by the end of its own address or of its path.
    let mut ends: Vec<String> = Vec::new();
    let address = whole.set.main.root.get("$id").and_then(Value::as_str);
    let own = (document == whole.set.main.id).then_some(address).flatten();
    for name in [Some(document.as_str()), target.as_deref(), own]
        .into_iter()
        .flatten()
    {
        let name = name.trim_end_matches('#');
        ends.push(name.rsplit('/').next().unwrap_or(name).to_owned());
    }
    let mut files = vec![file.to_owned()];
    files.extend(target.clone().filter(|t| t != file));
    let mut left_out = Vec::new();
    if let Some(crate::session::search::SearchOutput::Files(all, cut, _)) = listing.map(|l| l.run())
    {
        left_out.extend(cut.map(|why| format!("Not every file was looked at: {why}")));
        for path in all {
            let Ok(relative) = path.strip_prefix(&reader.reach.root) else {
                continue;
            };
            let other = relative.to_string_lossy().replace('\\', "/");
            if matches!(format_of(&other), None | Some(Format::Toml)) || files.contains(&other) {
                continue;
            }
            match reader.reach.text(&other) {
                Ok((text, ..)) => {
                    let names = text.contains("$ref") || text.contains("$dynamicRef");
                    if names && ends.iter().any(|e| text.contains(e.as_str())) {
                        files.push(other);
                    } else {
                        reader.reach.forget(&other);
                    }
                }
                Err(why) => left_out.push(format!("Not looked at: {other}: {why}")),
            }
        }
    }
    let mut places = Vec::new();
    if let Some(own) = reader.spot(&whole, &document, &pointer) {
        places.push(own);
    }
    // The same place has another name in a set that came to it another way.
    let wanted = (target.unwrap_or(document), pointer);
    for file in files {
        let Ok(whole) = reader.schema(&file) else {
            left_out.push(format!("Not looked at: {file} could not be read"));
            continue;
        };
        let before = places.len();
        for part in schema::parts(&whole.set).0 {
            let target = part.reference.and_then(|l| Some((l.written, l.target?)));
            let Some((_, (document, pointer))) = target else {
                continue;
            };
            let document = whole.files.get(&document).cloned().unwrap_or(document);
            if (document, pointer) == wanted {
                let own = reader.open(&file)?;
                let word = ["$ref", "$dynamicRef", "$recursiveRef"].into_iter();
                let place = word
                    .map(|w| format!("{}/{w}", part.pointer))
                    .find(|p| own.places.contains_key(p));
                let node = place.and_then(|p| own.places.get(&p).copied());
                places.extend(node.map(|n| (file.clone(), own.analysis.nodes[n].range.clone())));
            }
        }
        places[before..].sort_by_key(|(_, r)| r.start);
    }
    let count = places.len().saturating_sub(1);
    let name = wanted.1.rsplit('/').next().filter(|n| !n.is_empty());
    Ok(LocationList {
        title: format!(
            "{}: {count} {}",
            name.unwrap_or(&wanted.0),
            if count == 1 { "use" } else { "uses" }
        ),
        references: true,
        items: reader.reach.items(&places),
        partial: left_out.into_iter().take(20).collect(),
        ..LocationList::default()
    })
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let Self {
            reach,
            file,
            cache,
            what,
        } = self;
        let reader = Reader::new(&reach, cache.clone());
        match what {
            What::Remarks => {
                let found = (|| {
                    let whole = reader.schema(&file)?;
                    let own = reader.open(&file)?;
                    let all: Vec<_> = (schema::remarks(&whole.set).into_iter())
                        .map(|r| {
                            let range = own.range(&r.pointer);
                            (r, range)
                        })
                        .collect();
                    Ok::<_, String>(all)
                })();
                // Also files that could not be read: they can be there later.
                let files = reader.files.borrow().keys().cloned().collect();
                Done::Remarks(found.unwrap_or_default(), files)
            }
            What::Read => Done::Read(describe(&reader, &file).map(Box::new)),
            What::Check(other, instance) => Done::Checked((|| {
                let whole = reader.schema(&file)?;
                let (text, format, analysis) = other.text(&instance)?;
                let analysis = analysis.unwrap_or_else(|| {
                    Arc::new(structured::analyze(format, &text, Limits::default()))
                });
                readable(&analysis)?;
                let problems = schema::validate_with_room(&analysis, &whole.set, LIMITS);
                let lines = other.lines();
                Ok(told(&reader, &whole, &analysis, &problems, |p| {
                    Some(spot(&other, &lines, &(instance.clone(), p.range.clone())))
                }))
            })()),
            What::Sample(count, seed) => Done::Made(sample(&reader, &file, count, seed)),
            What::Compare(old, old_file) => {
                let old = Reader::new(&old, cache);
                Done::Compared(difference(&reader, &file, (&old, &old_file)))
            }
            What::Definition(at) => Done::Went(definition(&reader, &file, at)),
            What::Uses(at, listing) => Done::Used(uses(&reader, &file, at, listing.map(|l| *l))),
        }
    }
}

// ---- the session --------------------------------------------------------------

/// What is known of an open schema.
#[derive(Debug)]
struct Known {
    revision: u64,
    remarks: Vec<(Remark, Range<usize>)>,
    /// The files it was read from.
    files: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct JsonSchemas {
    on: bool,
    shown: Option<Shown>,
    known: BTreeMap<DocumentId, Known>,
    running: Option<Ask>,
    waiting: VecDeque<Ask>,
    turns: u64,
    /// The comparison waits until the repositories are known.
    wants_repository: bool,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "JSON Schema".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// Whether the first document says that it is a JSON Schema, of a draft
/// that Sorite has. Looks at the names of its first level only.
fn is_schema(analysis: &Analysis) -> bool {
    let root = analysis.documents.first().map(|r| &analysis.nodes[*r]);
    root.into_iter().flat_map(|r| &r.children).any(|c| {
        let child = &analysis.nodes[*c];
        child.key.as_ref().is_some_and(|k| k.name == "$schema")
            && (child.value.as_deref()).is_some_and(|v| Dialect::named(v).is_some())
    })
}

/// Whether a file is named as a schema is.
fn named_as_schema(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    name.is_some_and(|n| {
        [".schema.json", ".schema.yaml", ".schema.yml"]
            .iter()
            .any(|e| n.ends_with(e))
            || n == "schema.json"
    })
}

impl Ide {
    /// Register the view and its command while the extension is on, and
    /// forget everything when it goes.
    pub(crate) fn json_schema_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.json_schemas.on {
            return;
        }
        self.json_schemas = JsonSchemas {
            on: want,
            ..JsonSchemas::default()
        };
        // Schemas are checked by the schema of their draft while it is on.
        self.rebuild_schema_associations();
        if want {
            let show = CommandDescriptor::frontend(
                COMMAND_OWNER,
                SHOW,
                "Show JSON Schema Studio",
                "View",
                &[],
            );
            for err in self.register_commands([show]) {
                debug_assert!(false, "JSON Schema command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "JSON Schema view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            self.unregister_command(SHOW, &CommandSource::Frontend(COMMAND_OWNER.into()));
        }
        let open: Vec<DocumentId> = (self.documents.iter())
            .filter(|(id, _)| (self.structured_analysis(**id)).is_some_and(|(_, a)| is_schema(a)))
            .map(|(id, _)| *id)
            .collect();
        for id in open {
            match want {
                true => self.json_schema_ask(Ask::Remarks(id)),
                false => {
                    self.refresh_structured_diagnostics(id);
                }
            }
        }
    }

    pub(super) fn json_schemas_on(&self) -> bool {
        self.json_schemas.on
    }

    /// Whether the document is a JSON Schema: it says so, or is named so.
    pub fn is_json_schema(&self, id: DocumentId) -> bool {
        self.json_schemas.on
            && self.documents.get(&id).is_some_and(|d| {
                self.structured_analysis(id)
                    .is_some_and(|(_, a)| is_schema(a) || named_as_schema(&d.path))
            })
    }

    /// The remarks about a document that belong to this revision of it.
    pub(crate) fn json_schema_remarks(
        &self,
        id: DocumentId,
        revision: u64,
    ) -> &[(Remark, Range<usize>)] {
        let known = self.json_schemas.known.get(&id);
        (known.filter(|c| c.revision == revision)).map_or(&[], |c| &c.remarks)
    }

    /// A document was analysed: look at it, and read again what was read
    /// from it.
    pub(crate) fn json_schema_analysed(&mut self, id: DocumentId) {
        if !self.json_schemas.on {
            return;
        }
        if self.is_json_schema(id) {
            self.json_schema_ask(Ask::Remarks(id));
        } else {
            self.json_schemas.known.remove(&id);
        }
        let Some((root, file)) = self.api_place(id) else {
            return;
        };
        let others: Vec<DocumentId> = (self.json_schemas.known.iter())
            .filter(|(other, c)| **other != id && c.files.contains(&file))
            .map(|(other, _)| *other)
            .collect();
        for other in others {
            self.json_schema_ask(Ask::Remarks(other));
        }
        let Some(shown) = &self.json_schemas.shown else {
            return;
        };
        let path = root.join(&file);
        let read = (shown.schema.as_ref()).is_some_and(|s| s.others.contains(&file));
        if shown.root == root && (shown.path == path || read) {
            self.json_schema_ask(Ask::Read);
        } else if let Some(check) = &shown.check
            && check.of == path
        {
            let again = check.of.clone();
            self.json_schema_ask(Ask::Check(again));
        }
    }

    fn json_schema_ask(&mut self, ask: Ask) {
        if !self.json_schemas.on {
            return;
        }
        // The newest question of a kind counts.
        self.json_schemas.waiting.retain(|w| match (w, &ask) {
            (Ask::Remarks(a), Ask::Remarks(b)) => a != b,
            _ => std::mem::discriminant(w) != std::mem::discriminant(&ask),
        });
        if self.json_schemas.waiting.len() < MAX_WAITING {
            self.json_schemas.waiting.push_back(ask);
        }
        self.json_schema_next();
    }

    fn json_schema_next(&mut self) {
        while self.json_schemas.running.is_none() {
            // What a person waits for goes before remarks.
            let waiting = &mut self.json_schemas.waiting;
            let first = (waiting.iter()).position(|a| !matches!(a, Ask::Remarks(_)));
            let Some(ask) = waiting.remove(first.unwrap_or(0)) else {
                return;
            };
            let Some(work) = self.json_schema_work(&ask) else {
                continue;
            };
            match self.background.submit(Job::JsonSchema(Box::new(work))) {
                Ok(ticket) => {
                    self.jobs.insert(ticket, PendingJob::JsonSchema);
                    self.json_schemas.running = Some(ask);
                }
                Err(busy) => {
                    if !matches!(ask, Ask::Remarks(_)) {
                        self.notices.push(Notice::Warning(busy.to_string()));
                    }
                    if let Some(shown) = &mut self.json_schemas.shown {
                        shown.reading = false;
                    }
                    return;
                }
            }
        }
    }

    /// Where a file is that a person chose, and what may be read with it.
    fn json_schema_other(&self, path: &Path) -> Option<(Reach, String)> {
        if let Some((root, file)) = self.api_place_of(path) {
            return Some((self.api_reach(&root), file));
        }
        let real = crate::workspace::canonicalize(path).ok()?;
        let file = real.file_name()?.to_string_lossy().into_owned();
        Some((self.api_reach(real.parent()?), file))
    }

    fn json_schema_work(&mut self, ask: &Ask) -> Option<Work> {
        let shown = (self.json_schemas.shown.as_ref()).map(|s| (s.path.clone(), s.root.clone()));
        let of_shown = || {
            let (path, root) = shown.clone()?;
            let file = path.strip_prefix(&root).ok()?;
            Some((root, file.to_string_lossy().replace('\\', "/")))
        };
        let current = |ide: &Self, id: DocumentId, revision: Revision| {
            let doc = ide.documents.get(&id).filter(|d| d.revision() == revision);
            doc.and_then(|_| ide.api_place(id))
        };
        let (place, what) = match ask {
            Ask::Remarks(id) => {
                self.structured_analysis(*id)?;
                (self.api_place(*id)?, What::Remarks)
            }
            Ask::Read => {
                self.json_schemas.shown.as_mut()?.reading = true;
                (of_shown()?, What::Read)
            }
            Ask::Check(path) => match self.json_schema_other(path) {
                Some((reach, file)) => (of_shown()?, What::Check(Box::new(reach), file)),
                None => {
                    let check = self.json_schemas.shown.as_mut()?.check.as_mut()?;
                    check.answer = Some(Err("The file is not there.".into()));
                    return None;
                }
            },
            Ask::Sample(count, seed) => (of_shown()?, What::Sample(*count, *seed)),
            Ask::Compare(Against::File(path)) => match self.json_schema_other(path) {
                Some((reach, file)) => (of_shown()?, What::Compare(Box::new(reach), file)),
                None => {
                    let compared = self.json_schemas.shown.as_mut()?.compared.as_mut()?;
                    compared.answer = Some(Err("The file is not there.".into()));
                    return None;
                }
            },
            Ask::Compare(Against::Revision(revision)) => {
                let (root, file) = of_shown()?;
                let path = root.join(&file);
                let reader = self.vcs_revision_reader(&path, false, ide_vcs::Cancel::default());
                if reader.is_none() && self.vcs_discovering() {
                    // Asked again when the folders were looked at.
                    self.json_schemas.wants_repository = true;
                    return None;
                }
                let Some(reader) = reader else {
                    let compared = self.json_schemas.shown.as_mut()?.compared.as_mut()?;
                    compared.answer = Some(Err("The file is not in a repository.".into()));
                    return None;
                };
                let mut reach = self.api_reach(&root);
                reach.open.clear();
                reach.revision = Some((reader, revision.clone()));
                ((root, file.clone()), What::Compare(Box::new(reach), file))
            }
            Ask::Definition(id, at, revision) => {
                (current(self, *id, *revision)?, What::Definition(*at))
            }
            Ask::Uses(id, at, revision) => {
                let place = current(self, *id, *revision)?;
                let limits = crate::search::SearchLimits {
                    max_files: MAX_LOOKED,
                    ..crate::search::SearchLimits::default()
                };
                let all = crate::search_targets::SearchTarget::Workspace;
                let listing = self.plan_listing_job(&all, limits, Arc::new(AtomicBool::new(false)));
                (place, What::Uses(*at, listing.ok().map(Box::new)))
            }
        };
        Some(Work {
            reach: self.api_reach(&place.0),
            file: place.1,
            cache: self.paths.schema_cache(),
            what,
        })
    }

    pub(super) fn finish_json_schema(&mut self, outcome: Outcome, events: &mut Vec<IdeEvent>) {
        let Some(ask) = self.json_schemas.running.take() else {
            return;
        };
        if let Outcome::JsonSchema(done) = outcome {
            self.json_schema_done(ask, *done, events);
        } else if let Some(shown) = &mut self.json_schemas.shown {
            shown.reading = false;
        }
        self.json_schema_next();
    }

    fn json_schema_done(&mut self, ask: Ask, done: Done, events: &mut Vec<IdeEvent>) {
        fn keep<Q: PartialEq, A>(
            asked: &mut Option<Asked<Q, A>>,
            of: &Q,
            answer: Result<A, String>,
        ) {
            // The question can have changed meanwhile.
            if let Some(asked) = asked.as_mut().filter(|a| a.of == *of) {
                asked.answer = Some(answer.map(Arc::new));
            }
        }
        let mut tell = |why: String| events.push(IdeEvent::Notice(Notice::Info(why)));
        match (ask, done) {
            (Ask::Remarks(id), Done::Remarks(remarks, files)) => {
                // What was read is the text of this moment or an older
                // one; that one is looked at again already.
                if !self.is_json_schema(id) || self.json_schemas.waiting.contains(&Ask::Remarks(id))
                {
                    return;
                }
                let revision = self.documents[&id].revision().0;
                let known = Known {
                    revision,
                    remarks,
                    files,
                };
                self.json_schemas.known.insert(id, known);
                self.refresh_structured_diagnostics(id);
            }
            (Ask::Read, Done::Read(read)) => {
                self.json_schemas.turns += 1;
                let turn = self.json_schemas.turns;
                let Some(shown) = &mut self.json_schemas.shown else {
                    return;
                };
                shown.reading = false;
                match read {
                    Ok(schema) => {
                        shown.schema = Some(Arc::from(schema));
                        shown.turn = turn;
                        shown.problem = None;
                        // What was worked out with the one before.
                        let mut again = Vec::new();
                        again.extend(shown.check.as_ref().map(|c| Ask::Check(c.of.clone())));
                        again.extend((shown.sample.as_ref()).map(|s| Ask::Sample(s.of.0, s.of.1)));
                        again.extend((shown.compared.as_ref()).map(|c| Ask::Compare(c.of.clone())));
                        for ask in again {
                            let kind = std::mem::discriminant(&ask);
                            let waiting = &mut self.json_schemas.waiting;
                            waiting.retain(|w| std::mem::discriminant(w) != kind);
                            waiting.push_back(ask);
                        }
                    }
                    Err(why) => shown.problem = Some(why),
                }
            }
            (Ask::Check(path), Done::Checked(found)) => {
                if let Some(shown) = &mut self.json_schemas.shown {
                    keep(&mut shown.check, &path, found);
                }
            }
            (Ask::Sample(count, seed), Done::Made(made)) => {
                if let Some(shown) = &mut self.json_schemas.shown {
                    keep(&mut shown.sample, &(count, seed), made);
                }
            }
            (Ask::Compare(against), Done::Compared(found)) => {
                if let Some(shown) = &mut self.json_schemas.shown {
                    keep(&mut shown.compared, &against, found);
                }
            }
            (Ask::Definition(..), Done::Went(Ok(item))) => {
                self.go_to_path(&item.path, item.position, events);
            }
            (Ask::Uses(..), Done::Used(Ok(list))) => self.semantic.locations = Some(list),
            (_, Done::Went(Err(why)) | Done::Used(Err(why))) => tell(why),
            _ => {}
        }
    }

    /// The repositories are known: make the comparison that waits for it.
    pub(crate) fn json_schema_vcs_tick(&mut self) {
        if !self.json_schemas.wants_repository || self.vcs_discovering() {
            return;
        }
        self.json_schemas.wants_repository = false;
        let waits = (self.json_schemas.shown.as_ref()).and_then(|s| s.compared.as_ref());
        if let Some(against) = (waits.filter(|c| c.answer.is_none())).map(|c| c.of.clone()) {
            self.json_schema_ask(Ask::Compare(against));
        }
    }

    // ---- the window -------------------------------------------------------

    /// Show the schema in a document. Nothing changes when it is shown
    /// already, or is the older side of the comparison that is shown.
    pub fn show_json_schema(&mut self, id: DocumentId) {
        let Some((root, file)) = self.api_place(id).filter(|_| self.is_json_schema(id)) else {
            return;
        };
        let path = root.join(file);
        if self.json_schemas.shown.as_ref().is_some_and(|s| {
            let older = s.compared.as_ref().map(|c| &c.of);
            s.path == path
                || matches!(older, Some(Against::File(f)) if *f == path)
                || s.check.as_ref().is_some_and(|c| c.of == path)
        }) {
            return;
        }
        self.json_schemas.shown = Some(Shown {
            path,
            root,
            schema: None,
            turn: 0,
            problem: None,
            reading: true,
            check: None,
            sample: None,
            compared: None,
        });
        self.json_schema_ask(Ask::Read);
    }

    /// Read the shown schema again, for files that changed on disk.
    pub fn read_json_schema_again(&mut self) {
        self.json_schema_ask(Ask::Read);
    }

    /// Forget what the window shows (it closed).
    pub fn close_json_schema(&mut self) {
        self.json_schemas.shown = None;
    }

    pub fn shown_json_schema(&self) -> Option<&Shown> {
        self.json_schemas.shown.as_ref()
    }

    /// Check a file with the shown schema.
    pub fn check_with_json_schema(&mut self, path: &Path) {
        // As documents name their files, whatever a dialog wrote.
        let path = crate::workspace::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(shown) = &mut self.json_schemas.shown {
            shown.check = Some(Asked::new(path.clone()));
            self.json_schema_ask(Ask::Check(path));
        }
    }

    /// Make data that follows the shown schema, as far as that is possible.
    /// The same seed gives the same data.
    pub fn sample_json_schema(&mut self, count: usize, seed: u64) {
        let count = count.clamp(1, MAX_SAMPLES);
        if let Some(shown) = &mut self.json_schemas.shown {
            shown.sample = Some(Asked::new((count, seed)));
            self.json_schema_ask(Ask::Sample(count, seed));
        }
    }

    /// The made data as a new document without a file.
    pub fn open_json_schema_sample(&mut self) -> Option<DocumentId> {
        let sample = self.json_schemas.shown.as_ref()?.sample.as_ref()?;
        let text = sample.answer.clone()?.ok()?;
        Some(self.new_untitled_as(&text.text, "json"))
    }

    /// Compare the shown schema with an older one.
    pub fn compare_json_schema(&mut self, mut against: Against) {
        if let Against::File(file) = &mut against
            && let Ok(named) = crate::workspace::canonicalize(file)
        {
            *file = named;
        }
        if matches!(against, Against::Revision(_)) {
            self.vcs_activate();
        }
        if let Some(shown) = &mut self.json_schemas.shown {
            shown.compared = Some(Asked::new(against.clone()));
            self.json_schema_ask(Ask::Compare(against));
        }
    }

    pub fn open_json_schema_spot(&mut self, spot: &Spot) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        self.go_to_path(&spot.path, spot.position, &mut events);
        events
    }

    /// The patterns that bind files to the shown schema, and whose they
    /// are: the person's settings or the project's file.
    pub fn json_schema_files(&self) -> Vec<(String, &'static str)> {
        let Some(shown) = &self.json_schemas.shown else {
            return Vec::new();
        };
        let is = |target: &str, base: &Path| match ide_schemas::resolve(target, base) {
            ide_schemas::SchemaRef::File(f) => {
                crate::workspace::canonicalize(&f).is_ok_and(|f| f == shown.path)
            }
            _ => false,
        };
        let own = (self.settings.schemas.associations.iter())
            .filter(|(_, target)| Path::new(target).is_absolute() && is(target, &shown.root))
            .map(|(glob, _)| (glob.clone(), "your settings"));
        let project = self.project_associations(&shown.root);
        let project = (project.iter())
            .filter(|(_, target)| is(target, &shown.root))
            .map(|(glob, _)| (glob.clone(), ide_schemas::PROJECT_FILE));
        own.chain(project).collect()
    }

    /// Bind files to the shown schema: a line in the project's
    /// [`ide_schemas::PROJECT_FILE`], which opens with it, unsaved. One that
    /// is there already for the same files is changed.
    ///
    /// # Errors
    ///
    /// Why that cannot be written.
    pub fn use_json_schema_for(&mut self, files: &str) -> Result<DocumentId, String> {
        let files = files.trim();
        if files.is_empty() || files.chars().any(char::is_control) {
            return Err("Say which files, such as `config/*.json`.".into());
        }
        let shown = self
            .json_schemas
            .shown
            .as_ref()
            .ok_or("No schema is shown.")?;
        let schema = (shown.path.strip_prefix(&shown.root))
            .map_err(|_| "The schema is in no workspace folder.")?
            .to_string_lossy()
            .replace('\\', "/");
        let path = shown.root.join(ide_schemas::PROJECT_FILE);
        let id = match self.open_document_id(&path) {
            Some(id) => id,
            None if path.exists() => self.open_file(&path).map_err(|e| e.to_string())?,
            None => self.insert_new_file(path),
        };
        let text = self.documents[&id].text.text();
        let new = with_association(&text, files, &schema)?;
        self.replace_all_text(id, new);
        Ok(id)
    }

    // ---- in the editor ----------------------------------------------------

    fn json_schema_name_at(&self, id: DocumentId) -> Option<(usize, Revision)> {
        if !self.is_json_schema(id) {
            return None;
        }
        let (_, analysis) = self.structured_analysis(id)?;
        let doc = self.documents.get(&id)?;
        let caret = doc.selection.head;
        let node = analysis.node_at(caret)?;
        let path = analysis.path_of(node);
        let (last, within) = path.split_last()?;
        let refers =
            matches!(last, Segment::Key(k) if is_reference(k)) && schema::is_schema_at(within);
        ((refers || schema::is_schema_at(&path)) && self.api_place(id).is_some())
            .then(|| (caret, doc.revision()))
    }

    /// Go to Definition of a reference. `false` when the caret is on none.
    pub(crate) fn json_schema_definition(&mut self, id: DocumentId) -> bool {
        let Some((at, revision)) = self.json_schema_name_at(id) else {
            return false;
        };
        self.json_schema_ask(Ask::Definition(id, at, revision));
        true
    }

    /// Find References of a schema. `false` when the caret is on none.
    pub(crate) fn json_schema_uses(&mut self, id: DocumentId) -> bool {
        let Some((at, revision)) = self.json_schema_name_at(id) else {
            return false;
        };
        self.json_schema_ask(Ask::Uses(id, at, revision));
        true
    }

    /// The schemas of this document that a `$ref` at the caret can name.
    pub(crate) fn json_schema_names(
        &self,
        id: DocumentId,
        format: Format,
        analysis: &Analysis,
        ctx: &structured::context::Context,
        before: &str,
    ) -> Vec<StructuredCompletion> {
        let of_ref = ctx.value.as_deref().and_then(<[Segment]>::split_last);
        let Some((Segment::Key(last), _)) = of_ref else {
            return Vec::new();
        };
        if last != "$ref" || !self.is_json_schema(id) {
            return Vec::new();
        }
        let mut names = vec!["#".to_owned()];
        let root = analysis.documents.first().copied();
        for word in ["$defs", "definitions"] {
            let Some(all) = root.and_then(|r| analysis.member(r, word)) else {
                continue;
            };
            names.extend(analysis.nodes[all].children.iter().filter_map(|c| {
                let name = analysis.nodes[*c].key.as_ref()?.name.clone();
                let steps = [Segment::Key(word.to_owned()), Segment::Key(name)];
                Some(format!("#{}", schema::pointer(&steps)))
            }));
        }
        super::api_contracts::reference_names(format, ctx, before, names)
    }

    /// What the keyword at the caret means, in the draft of the document.
    pub(crate) fn json_schema_hover(&self, id: DocumentId, offset: usize) -> Option<String> {
        if !self.is_json_schema(id) {
            return None;
        }
        let (_, analysis) = self.structured_analysis(id)?;
        let node = analysis.node_at(offset)?;
        let key = analysis.nodes[node].key.as_ref()?;
        if !(key.range.start <= offset && offset <= key.range.end) {
            return None;
        }
        let path = analysis.path_of(node);
        let (Segment::Key(word), within) = path.split_last()? else {
            return None;
        };
        let meaning = words::meaning(word).filter(|_| schema::is_schema_at(within))?;
        let root = *analysis.documents.first()?;
        let draft = (analysis.member(root, "$schema"))
            .and_then(|n| Dialect::named(analysis.nodes[n].value.as_deref()?));
        let mut text = format!("**{word}**\n\n{meaning}");
        if let Some((first, last)) = schema::life(word) {
            let when = match (first, last) {
                (a, b) if a == b => format!("Only in {}", a.called()),
                (a, Dialect::Draft2020) => format!("Since {}", a.called()),
                (Dialect::Draft4, b) => format!("Up to {}", b.called()),
                (a, b) => format!("From {} to {}", a.called(), b.called()),
            };
            text.push_str(&format!("\n\n{when}."));
            if let Some(draft) = draft.filter(|d| !d.knows(word)) {
                let none = format!(" This schema is {}, where it does nothing.", draft.called());
                text.push_str(&none);
            }
        }
        Some(text)
    }
}

/// The text of a project's association file with one more line.
fn with_association(text: &str, files: &str, schema: &str) -> Result<String, String> {
    if !text.trim().is_empty() {
        toml::from_str::<toml::Table>(text).map_err(|e| {
            format!(
                "{} has a mistake: {}",
                ide_schemas::PROJECT_FILE,
                e.message()
            )
        })?;
    }
    let quoted = |s: &str| toml::Value::String(s.to_owned()).to_string();
    let line = format!("{} = {}", quoted(files), quoted(schema));
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let Some(head) = (lines.iter()).position(|l| l.trim() == "[associations]") else {
        if text.contains("associations") && !text.trim_start().starts_with('#') {
            return Err(format!(
                "{} is written in a way that a line cannot be added to.",
                ide_schemas::PROJECT_FILE
            ));
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(["[associations]".to_owned(), line]);
        return Ok(lines.join("\n") + "\n");
    };
    let end = (lines.iter().skip(head + 1))
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |n| head + 1 + n);
    let same = lines[head + 1..end].iter().position(|l| {
        let one = toml::from_str::<toml::Table>(l).ok();
        one.is_some_and(|t| t.contains_key(files))
    });
    match same {
        Some(i) => lines[head + 1 + i] = line,
        None => {
            let mut at = end;
            while at > head + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            lines.insert(at, line);
        }
    }
    Ok(lines.join("\n") + "\n")
}
