//! Accessibility of what files write (P4E-046, `sorite.accessibility-lens`).
//!
//! Open files are looked at on a worker, one at a time and as they are now,
//! and what is found is among their problems. A whole folder is looked at
//! when a person asks. The rules are [`ide_languages::accessibility`]: they
//! decide from the source alone, and no page is opened and nothing runs.
//!
//! A change is a proposal that the person reviews, like every other.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use ide_contracts::Origin;
use ide_languages::accessibility::{self as rules, Finding, Html};
use ide_languages::inspections::{Certainty, InspectionFamily, SourceKind};
use ide_languages::lsp::lsp_types;
use ide_languages::markup::MarkupReader;

use super::stylesheets::{Lines, ending, stopped};
use super::{Ide, IdeEvent, Notice};
use crate::background::{Job, JobId, Outcome};
use crate::code_health::{is_generated, is_vendored};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, DocumentId, Severity};
use crate::inspections::Inspections;
use crate::invalidations::Invalidation;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::{SearchLimits, SearchOutput};
use crate::transaction::{
    ChangeKind, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub use ide_languages::accessibility::{RULES, RULES_VERSION, Rule};

/// The bundled extension that the window belongs to.
pub const EXTENSION: &str = "sorite.accessibility-lens";
pub const VIEW: &str = "sorite.accessibility-lens.findings";
/// Opens the window.
pub const SHOW: &str = "sorite.accessibility-lens.show";
/// Lets the finding at the caret stay, with a reason.
pub const ALLOW: &str = "sorite.accessibility-lens.allow";
const COMMANDS: [(&str, &str, &str); 2] = [
    (SHOW, "Show Accessibility", "View"),
    (ALLOW, "Allow Accessibility Finding…", "Refactor"),
];

/// What the findings say they are from, in the problems and the settings.
pub const SOURCE: &str = "Accessibility";

/// Says that an action is ours and not of a language server.
pub(crate) const FIX_KIND: &str = "quickfix.sorite-accessibility";

const MAX_LISTED: usize = 100_000;
pub const MAX_FILES: usize = 20_000;
/// Larger files are not read.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Findings that are kept of a folder. All are counted.
pub const MAX_FINDINGS: usize = 20_000;
/// Findings of one open file.
const MAX_SHOWN: usize = 500;

pub(crate) fn families() -> [InspectionFamily; 1] {
    [InspectionFamily {
        sources: &[SOURCE],
        code_prefixes: &[],
        kind: SourceKind::Sorite,
        certainty: Certainty::Heuristic,
        category: "Accessibility",
        explanation: "What the elements of this file say to people who use a screen reader, the keyboard or larger text, as far as the source alone tells it. A warning is wrong as it is written; a hint is something to look at.",
        docs: Some("https://sorite.dev/guides/accessibility-lens#{code}"),
        docs_lowercase: true,
        suppress: None,
        suppress_skip_extensions: &[],
    }]
}

/// What is asked of a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// One of its fixes, by number.
    Fix(usize),
    /// It may stay: why.
    Allow(String),
}

/// A finding of a folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub rule: &'static Rule,
    pub line: u32,
    /// UTF-16.
    pub character: u32,
    pub message: String,
    /// It is wrong as it is written. Otherwise a person has to look.
    pub sure: bool,
    /// Why it may stay, when a comment says so.
    pub allowed: Option<String>,
    /// Titles.
    pub fixes: Vec<String>,
    /// The line, or the part of it that it is about.
    pub excerpt: String,
    /// It was not there at the last look.
    pub new: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookedAt {
    pub path: PathBuf,
    pub label: String,
    pub found: Vec<Told>,
}

/// What is different from the last look at the same folders.
#[derive(Debug, Clone, PartialEq)]
pub struct Compared {
    pub at: SystemTime,
    pub new: usize,
    /// File, rule and excerpt of what is not there any more.
    pub gone: Vec<(String, &'static str, String)>,
}

/// A look at the open folders.
#[derive(Debug, Clone, PartialEq)]
pub struct Audit {
    pub at: SystemTime,
    pub roots: Vec<PathBuf>,
    /// Those with findings, by name.
    pub files: Vec<LookedAt>,
    /// Files with elements, which were looked at, by ending.
    pub looked: BTreeMap<String, usize>,
    /// Files that could not be read, or are too large.
    pub unread: usize,
    /// Files with more elements than are looked at.
    pub partly: usize,
    /// Findings that the settings hide.
    pub hidden: usize,
    /// Findings that are not kept.
    pub more: usize,
    pub cut: Option<&'static str>,
    pub before: Option<Compared>,
}

impl Audit {
    pub fn findings(&self) -> impl Iterator<Item = (&LookedAt, &Told)> {
        self.files
            .iter()
            .flat_map(|f| f.found.iter().map(move |t| (f, t)))
    }

    /// What was looked at, and what was found, to be kept or sent: the same
    /// files give the same text but for its first lines.
    pub fn report(&self, when: &str) -> String {
        use std::fmt::Write as _;
        let mut out = format!(
            "# Accessibility\n\nLooked at on {when} with Sorite {} and version {RULES_VERSION} of its rules.\n\n",
            env!("CARGO_PKG_VERSION")
        );
        for root in &self.roots {
            let name = root.file_name().and_then(|n| n.to_str()).unwrap_or("/");
            let _ = writeln!(out, "- Folder: {name}");
        }
        for (ending, count) in &self.looked {
            let _ = writeln!(out, "- .{ending}: {count} files");
        }
        for (count, what) in [
            (self.unread, "files could not be read"),
            (self.partly, "files were looked at in part"),
            (self.hidden, "findings are hidden by the settings"),
            (self.more, "findings are not listed"),
        ] {
            if count > 0 {
                let _ = writeln!(out, "- {count} {what}");
            }
        }
        if let Some(cut) = self.cut {
            let _ = writeln!(out, "- {cut}");
        }
        out.push_str("\nThis is what the source alone tells. It is no statement that a page is accessible: use it with a keyboard and a screen reader, and with people who do.\n");
        for rule in RULES {
            let of: Vec<_> = self.findings().filter(|(_, t)| t.rule == *rule).collect();
            if of.is_empty() {
                continue;
            }
            let _ = write!(out, "\n## {} ({})\n\n{}\n", rule.title, rule.id, rule.help);
            if let Some(criterion) = rule.criterion {
                let _ = writeln!(out, "\nWCAG 2.2: {criterion}");
            }
            out.push('\n');
            for (file, told) in of {
                let sure = if told.sure { "" } else { "To look at: " };
                let _ = write!(
                    out,
                    "- {}:{}: {sure}{}",
                    file.label,
                    told.line + 1,
                    told.message
                );
                if let Some(why) = &told.allowed {
                    let _ = write!(out, " Allowed: {why}");
                }
                out.push('\n');
            }
        }
        out
    }
}

type Readers = Vec<&'static dyn MarkupReader>;

fn reader_of(readers: &Readers, path: &Path) -> Option<&'static dyn MarkupReader> {
    let ending = ending(path);
    let fits = |r: &&&'static dyn MarkupReader| r.extensions().contains(&ending.as_str());
    readers.iter().find(fits).copied()
}

pub(crate) enum Work {
    /// At one open file.
    Look {
        id: DocumentId,
        revision: u64,
        name: String,
        text: ide_text::Rope,
        reader: &'static dyn MarkupReader,
    },
    Audit(Box<Auditing>),
    Change(Box<Changing>),
}

pub(crate) struct Auditing {
    listing: crate::search::SearchJob,
    roots: Vec<(PathBuf, Inspections)>,
    open: HashMap<PathBuf, String>,
    readers: Readers,
    last: Option<Arc<Audit>>,
    stop: Arc<AtomicBool>,
}

pub(crate) struct Changing {
    path: PathBuf,
    /// When it is open.
    open: Option<(ChangeTarget, String)>,
    reader: &'static dyn MarkupReader,
    rule: String,
    line: u32,
    character: u32,
    change: Change,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) enum Done {
    Looked {
        id: DocumentId,
        revision: u64,
        /// None when it cannot be read.
        found: Option<Vec<Finding>>,
    },
    Audit(Arc<AtomicBool>, Result<Audit, String>),
    Change(Arc<AtomicBool>, Result<EditProposal, String>),
}

impl Work {
    pub(crate) fn run(self) -> Done {
        match self {
            Work::Look {
                id,
                revision,
                name,
                text,
                reader,
            } => {
                let text = text.to_string();
                let read = reader.read(&name, &text);
                let found = read.map(|m| {
                    let mut all = rules::look(&text, &m);
                    all.retain(|f| f.allowed.is_none());
                    all.truncate(MAX_SHOWN);
                    all
                });
                Done::Looked {
                    id,
                    revision,
                    found,
                }
            }
            Work::Audit(work) => {
                let audit = work.audit();
                Done::Audit(work.stop, audit)
            }
            Work::Change(work) => {
                let proposal = work.proposal();
                Done::Change(work.stop, proposal)
            }
        }
    }
}

/// The line that a place is in, or what is around it in a long one.
fn excerpt(text: &str, at: &Range<usize>) -> String {
    const MOST: usize = 160;
    let begin = text[..at.start].rfind('\n').map_or(0, |n| n + 1);
    let end = text[at.start..]
        .find('\n')
        .map_or(text.len(), |n| at.start + n);
    let line = text[begin..end].trim();
    if line.len() <= MOST {
        return line.to_owned();
    }
    let mut from = at.start.saturating_sub(MOST / 4).max(begin);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let part: String = text[from..end].chars().take(MOST).collect();
    let before = if from > begin { "…" } else { "" };
    format!("{before}{}…", part.trim())
}

fn weight(sure: bool) -> Severity {
    match sure {
        true => Severity::Warning,
        false => Severity::Information,
    }
}

impl Auditing {
    fn audit(&self) -> Result<Audit, String> {
        let SearchOutput::Files(listed, more, _) = self.listing.run() else {
            return Err("The files could not be listed.".into());
        };
        let mut audit = Audit {
            at: SystemTime::now(),
            roots: self.roots.iter().map(|(r, _)| r.clone()).collect(),
            files: Vec::new(),
            looked: BTreeMap::new(),
            unread: 0,
            partly: 0,
            hidden: 0,
            more: 0,
            cut: more.map(|_| "There are more files than are listed."),
            before: None,
        };
        let (mut looked, mut kept) = (0, 0);
        for path in &listed {
            let Some(reader) = reader_of(&self.readers, path) else {
                continue;
            };
            let root = (self.roots.iter())
                .filter(|(r, _)| path.starts_with(r))
                .max_by_key(|(r, _)| r.as_os_str().len());
            let Some((root, inspections)) = root else {
                continue;
            };
            let within = path.strip_prefix(root).unwrap_or(path);
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_vendored(within) || name.contains(".min.") {
                continue;
            }
            stopped(&self.stop)?;
            if looked == MAX_FILES {
                audit.cut = Some("There are more files than are looked at.");
                break;
            }
            let text = match self.open.get(path) {
                Some(text) => Some(text.clone()),
                None => ide_languages::support::read_small_file(path, MAX_BYTES),
            };
            let Some(text) = text.filter(|t| !t.contains('\0')) else {
                audit.unread += 1;
                continue;
            };
            if is_generated(&text) {
                continue;
            }
            let Some(markup) = reader.read(name, &text) else {
                audit.unread += 1;
                continue;
            };
            // Most programs write no elements.
            if markup.elements.is_empty() && markup.complete {
                continue;
            }
            looked += 1;
            audit.partly += usize::from(!markup.complete);
            *audit.looked.entry(ending(path)).or_default() += 1;
            let found = rules::look(&text, &markup);
            if found.is_empty() {
                continue;
            }
            let lines = Lines::new(&text);
            let mut told = Vec::new();
            for f in found {
                let severity =
                    inspections.severity(weight(f.sure), Some(SOURCE), Some(f.rule.id), within);
                if severity.is_none() {
                    audit.hidden += 1;
                    continue;
                }
                if kept == MAX_FINDINGS {
                    audit.more += 1;
                    continue;
                }
                kept += 1;
                let (line, character) = lines.place(f.at.start);
                told.push(Told {
                    rule: f.rule,
                    line,
                    character,
                    sure: f.sure,
                    allowed: f.allowed,
                    fixes: f.fixes.into_iter().map(|x| x.title).collect(),
                    excerpt: excerpt(&text, &f.at),
                    message: f.message,
                    new: false,
                });
            }
            if !told.is_empty() {
                let label = within.to_string_lossy().replace('\\', "/");
                let label = match self.roots.len() {
                    1 => label,
                    _ => {
                        let root = root.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        format!("{root}/{label}")
                    }
                };
                audit.files.push(LookedAt {
                    path: path.clone(),
                    label,
                    found: told,
                });
            }
        }
        audit.files.sort_by(|a, b| a.label.cmp(&b.label));
        // What was not looked at is not gone.
        let whole = |a: &Audit| a.cut.is_none() && a.more == 0;
        if let Some(last) = self.last.as_deref()
            && last.roots == audit.roots
            && whole(last)
            && whole(&audit)
        {
            compare(&mut audit, last);
        }
        Ok(audit)
    }
}

/// Say what is new and what is gone. A line that only moved is the same.
fn compare(audit: &mut Audit, last: &Audit) {
    let open = |t: &&Told| t.allowed.is_none();
    let mut was: BTreeMap<(&str, &'static str, &str), usize> = BTreeMap::new();
    for file in &last.files {
        for told in file.found.iter().filter(open) {
            *was.entry((&file.label, told.rule.id, &told.excerpt))
                .or_default() += 1;
        }
    }
    let mut new = 0;
    for file in &mut audit.files {
        for told in file.found.iter_mut().filter(|t| t.allowed.is_none()) {
            let key = (file.label.as_str(), told.rule.id, told.excerpt.as_str());
            match was.get_mut(&key).filter(|n| **n > 0) {
                Some(n) => *n -= 1,
                None => {
                    told.new = true;
                    new += 1;
                }
            }
        }
    }
    let gone = was
        .into_iter()
        .flat_map(|((file, rule, line), n)| {
            std::iter::repeat_n((file.to_owned(), rule, line.to_owned()), n)
        })
        .collect();
    audit.before = Some(Compared {
        at: last.at,
        new,
        gone,
    });
}

impl Changing {
    fn proposal(&self) -> Result<EditProposal, String> {
        stopped(&self.stop)?;
        let read;
        let (target, text) = match &self.open {
            Some((target, text)) => (target.clone(), text),
            None => {
                let limit = usize::try_from(MAX_BYTES).unwrap_or(usize::MAX);
                let (text, version) = crate::documents::read_document(&self.path, limit)
                    .map_err(|e| format!("{}: {e}", self.path.display()))?;
                read = text.text();
                let target = ChangeTarget::File {
                    path: self.path.clone(),
                    version: Some(version),
                };
                (target, &read)
            }
        };
        let name = self.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let changed = "The file changed since it was looked at. Look again.";
        let markup = self.reader.read(name, text).ok_or(changed)?;
        let lines = Lines::new(text);
        let found = rules::look(text, &markup);
        let finding = found
            .iter()
            .find(|f| {
                f.rule.id == self.rule && lines.place(f.at.start) == (self.line, self.character)
            })
            .ok_or(changed)?;
        let (title, at, with, explanation) = match &self.change {
            Change::Fix(n) => {
                let fix = finding.fixes.get(*n).ok_or(changed)?;
                (
                    fix.title.clone(),
                    fix.at.clone(),
                    fix.with.clone(),
                    finding.rule.help.to_owned(),
                )
            }
            Change::Allow(reason) => {
                let said = rules::allowance(finding.rule, reason)?;
                let element = &markup.elements[finding.element];
                let (at, with) = self.reader.comment(text, element, &said);
                (
                    format!("Allow “{}” Here", finding.rule.title),
                    at..at,
                    with,
                    "A comment at the element says why this may stay. It counts for this element only.".to_owned(),
                )
            }
        };
        let from = text[..at.start].chars().count();
        let there = text[at].to_owned();
        let to = from + there.chars().count();
        Ok(EditProposal {
            kind: ChangeKind::Syntactic,
            title,
            source: ProposalSource::User,
            explanation,
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target,
                edits: vec![TextChange::chars(from..to, with).expecting(there)],
            }],
        })
    }
}

/// What was found in an open file.
struct Live {
    revision: u64,
    found: Vec<Finding>,
    /// How many of them are among its problems.
    shown: usize,
}

struct Running {
    job: JobId,
    stop: Arc<AtomicBool>,
    change: bool,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Lens {
    on: bool,
    live: HashMap<DocumentId, Live>,
    looking: Option<JobId>,
    audit: Option<Arc<Audit>>,
    running: Option<Running>,
    failure: Option<String>,
    proposal: Option<EditProposal>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Accessibility".into(),
        icon: None,
        default_dock: Dock::Bottom,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    pub fn accessibility_on(&self) -> bool {
        self.accessibility.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was found when it goes.
    pub(crate) fn accessibility_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.accessibility.on {
            return;
        }
        self.cancel_accessibility();
        if let Some(job) = self.accessibility.looking {
            self.background.cancel(job);
        }
        let live = std::mem::take(&mut self.accessibility).live;
        for id in live.into_keys() {
            self.accessibility_put(id, Vec::new());
        }
        self.accessibility.on = want;
        if want {
            let all = COMMANDS.map(|(id, title, category)| {
                CommandDescriptor::frontend(EXTENSION, id, title, category, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "accessibility command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "accessibility view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(EXTENSION.into()));
            }
        }
    }

    fn markup_readers(&self) -> Readers {
        let html: &'static dyn MarkupReader = &Html;
        let more = self.providers().iter().filter_map(|p| p.markup());
        std::iter::once(html).chain(more).collect()
    }

    /// Look at the next open file that changed, and keep what was found
    /// among its problems.
    pub(crate) fn accessibility_tick(&mut self) {
        if !self.accessibility.on {
            return;
        }
        let documents = &self.documents;
        self.accessibility
            .live
            .retain(|id, _| documents.contains_key(id));
        // Others put their problems in place of all.
        let lost: Vec<DocumentId> = (self.accessibility.live.iter())
            .filter(|(id, live)| {
                let doc = &self.documents[id];
                let ours = |d: &&DocumentDiagnostic| d.source.as_deref() == Some(SOURCE);
                live.revision == doc.revision().0
                    && doc.diagnostics.iter().filter(ours).count() != live.shown
            })
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.accessibility_publish(id);
        }
        if self.accessibility.looking.is_some() {
            return;
        }
        let changed = |(id, doc): &(&DocumentId, &crate::documents::OpenDocument)| {
            let live = self.accessibility.live.get(id);
            live.is_none_or(|l| l.revision != doc.revision().0) && !doc.is_large()
        };
        if !self.documents.iter().any(|d| changed(&d)) {
            return;
        }
        let readers = self.markup_readers();
        let next = (self.documents.iter())
            .filter(changed)
            .find_map(|(id, doc)| Some((id, doc, reader_of(&readers, &doc.path)?)));
        let Some((id, doc, reader)) = next else {
            return;
        };
        let work = Work::Look {
            id: *id,
            revision: doc.revision().0,
            name: doc.file_name(),
            text: doc.text.rope().clone(),
            reader,
        };
        // When others are before it, the next tick asks again.
        if let Ok(job) = self.background.submit(Job::Accessibility(Box::new(work))) {
            self.jobs.insert(job, super::PendingJob::Accessibility);
            self.accessibility.looking = Some(job);
        }
    }

    fn accessibility_problems(&self, id: DocumentId) -> Vec<DocumentDiagnostic> {
        let (Some(doc), Some(live)) = (self.documents.get(&id), self.accessibility.live.get(&id))
        else {
            return Vec::new();
        };
        let inspections = self.inspections_for(&doc.path);
        let root = self.owner_root(&doc.path);
        let relative = root.and_then(|w| doc.path.strip_prefix(w.root()).ok());
        let relative = relative.unwrap_or(&doc.path);
        let problem = |f: &Finding| {
            let severity =
                inspections.severity(weight(f.sure), Some(SOURCE), Some(f.rule.id), relative)?;
            Some(DocumentDiagnostic {
                range: doc.text.byte_to_char(f.at.start)..doc.text.byte_to_char(f.at.end),
                severity,
                message: f.message.clone(),
                source: Some(SOURCE.into()),
                code: Some(f.rule.id.into()),
                unnecessary: false,
            })
        };
        live.found.iter().filter_map(problem).collect()
    }

    fn accessibility_publish(&mut self, id: DocumentId) {
        let problems = self.accessibility_problems(id);
        if let Some(live) = self.accessibility.live.get_mut(&id) {
            live.shown = problems.len();
        }
        self.accessibility_put(id, problems);
    }

    /// Put these in place of our problems of a file; others' stay.
    fn accessibility_put(&mut self, id: DocumentId, problems: Vec<DocumentDiagnostic>) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let ours = |d: &&DocumentDiagnostic| d.source.as_deref() == Some(SOURCE);
        if doc.diagnostics.iter().filter(ours).eq(problems.iter()) {
            return;
        }
        doc.diagnostics
            .retain(|d| d.source.as_deref() != Some(SOURCE));
        doc.diagnostics.extend(problems);
        if doc.service.is_none() {
            doc.diagnostics_freshness = DiagnosticsFreshness::Versioned {
                version: doc.lsp_version(),
                mapped: false,
            };
        }
        self.mark(Invalidation::Diagnostics { doc: None });
    }

    /// The settings or a file of them changed.
    pub(crate) fn accessibility_settings_changed(&mut self) {
        let all: Vec<DocumentId> = self.accessibility.live.keys().copied().collect();
        for id in all {
            if self.accessibility.live[&id].revision == self.documents[&id].revision().0 {
                self.accessibility_publish(id);
            }
        }
    }

    /// The fixes for what is found at `range` (chars) of an open file.
    pub(crate) fn accessibility_actions(
        &self,
        id: DocumentId,
        range: &Range<usize>,
    ) -> Vec<lsp_types::CodeActionOrCommand> {
        let (Some(doc), Some(live)) = (self.documents.get(&id), self.accessibility.live.get(&id))
        else {
            return Vec::new();
        };
        let Some(uri) = ide_languages::lsp::path_to_uri(&doc.path) else {
            return Vec::new();
        };
        if live.revision != doc.revision().0 {
            return Vec::new();
        }
        let position = |byte: usize| {
            let p = doc.text.char_to_utf16(doc.text.byte_to_char(byte));
            lsp_types::Position::new(p.line, p.character)
        };
        let (start, end) = (
            doc.text.char_to_byte(range.start),
            doc.text.char_to_byte(range.end),
        );
        (live.found.iter())
            .filter(|f| f.at.start <= end && start <= f.at.end)
            .flat_map(|f| &f.fixes)
            .map(|fix| {
                let edit = lsp_types::TextEdit {
                    range: lsp_types::Range::new(position(fix.at.start), position(fix.at.end)),
                    new_text: fix.with.clone(),
                };
                lsp_types::CodeActionOrCommand::CodeAction(lsp_types::CodeAction {
                    title: fix.title.clone(),
                    kind: Some(lsp_types::CodeActionKind::new(FIX_KIND)),
                    edit: Some(lsp_types::WorkspaceEdit {
                        changes: Some(HashMap::from([(uri.clone(), vec![edit])])),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Look at every file of the open folders. Replaces what is running.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn audit_accessibility(&mut self) -> Result<(), String> {
        if !self.accessibility.on {
            return Err("Sorite Accessibility Lens is off.".into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        self.cancel_accessibility();
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                max_file_bytes: MAX_BYTES,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        let work = Work::Audit(Box::new(Auditing {
            listing,
            roots: (self.roots().iter())
                .map(|r| (r.root().to_path_buf(), self.inspections_for(r.root())))
                .collect(),
            open: (self.documents.values())
                .filter(|d| d.is_dirty())
                .map(|d| (d.path.clone(), d.text.text()))
                .collect(),
            readers: self.markup_readers(),
            last: self.accessibility.audit.clone(),
            stop: Arc::clone(&stop),
        }));
        self.run_accessibility(work, stop, false)
    }

    fn run_accessibility(
        &mut self,
        work: Work,
        stop: Arc<AtomicBool>,
        change: bool,
    ) -> Result<(), String> {
        let job = (self.background.submit(Job::Accessibility(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Accessibility);
        self.accessibility.running = Some(Running { job, stop, change });
        Ok(())
    }

    /// Stop the look at the folder, or a change; what was found stays.
    pub fn cancel_accessibility(&mut self) {
        let state = &mut self.accessibility;
        (state.failure, state.proposal) = (None, None);
        if let Some(running) = state.running.take() {
            running.stop.store(true, Ordering::Relaxed);
            self.background.cancel(running.job);
        }
    }

    pub(super) fn finish_accessibility(
        &mut self,
        job: JobId,
        outcome: Outcome,
        events: &mut Vec<IdeEvent>,
    ) {
        let state = &mut self.accessibility;
        // Also when it was given up or failed.
        state.looking.take_if(|j| *j == job);
        let Outcome::Accessibility(done) = outcome else {
            if let Some(r) = state.running.take_if(|r| r.job == job) {
                r.stop.store(true, Ordering::Relaxed);
                state.failure = Some("This could not be done.".into());
            }
            return;
        };
        let mut ours = |stop: &Arc<AtomicBool>| {
            let same = |r: &mut Running| Arc::ptr_eq(&r.stop, stop);
            state.running.take_if(same).is_some()
        };
        match *done {
            Done::Looked {
                id,
                revision,
                found,
            } => {
                if !state.on {
                    return;
                }
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let now = doc.revision().0;
                let live = Live {
                    revision,
                    found: found.unwrap_or_default(),
                    shown: 0,
                };
                state.live.insert(id, live);
                // What was typed since is looked at next.
                if revision == now {
                    self.accessibility_publish(id);
                }
            }
            Done::Audit(stop, audit) if ours(&stop) => match audit {
                Ok(audit) => state.audit = Some(Arc::new(audit)),
                Err(why) => state.failure = Some(why),
            },
            Done::Change(stop, change) if ours(&stop) => match change {
                Ok(proposal) => state.proposal = Some(proposal),
                Err(why) => events.push(IdeEvent::Notice(Notice::Warning(why))),
            },
            _ => {}
        }
    }

    /// Folders were closed or opened: what was found is of others.
    pub(crate) fn recheck_accessibility(&mut self) {
        let Some(audit) = &self.accessibility.audit else {
            return;
        };
        let now = self.roots().iter().map(|r| r.root());
        if !now.eq(audit.roots.iter().map(PathBuf::as_path)) {
            self.cancel_accessibility();
            self.accessibility.audit = None;
        }
    }

    /// The last look at the open folders.
    pub fn accessibility_audit(&self) -> Option<&Arc<Audit>> {
        self.accessibility.audit.as_ref()
    }

    /// Whether the folder is looked at at this moment.
    pub fn auditing_accessibility(&self) -> bool {
        (self.accessibility.running.as_ref()).is_some_and(|r| !r.change)
    }

    pub fn accessibility_failure(&self) -> Option<&str> {
        self.accessibility.failure.as_deref()
    }

    /// The finding at the caret of an open file: its rule, its place, and
    /// what is so.
    pub fn accessibility_at_caret(&self, id: DocumentId) -> Option<(&'static Rule, u32, u32)> {
        let doc = self.documents.get(&id)?;
        let live = self.accessibility.live.get(&id)?;
        if live.revision != doc.revision().0 {
            return None;
        }
        let caret = doc.text.char_to_byte(doc.selection.head);
        let found = (live.found.iter()).find(|f| f.at.start <= caret && caret <= f.at.end)?;
        let at = doc
            .text
            .char_to_utf16(doc.text.byte_to_char(found.at.start));
        Some((found.rule, at.line, at.character))
    }

    /// Fix a finding, or let it stay. The change is made on a worker, from
    /// the file as it is now, and comes as a proposal
    /// ([`Ide::take_accessibility_proposal`]).
    ///
    /// # Errors
    ///
    /// Why it cannot be.
    pub fn change_accessibility(
        &mut self,
        path: &Path,
        rule: &'static Rule,
        (line, character): (u32, u32),
        change: Change,
    ) -> Result<(), String> {
        if !self.accessibility.on {
            return Err("Sorite Accessibility Lens is off.".into());
        }
        if let Change::Allow(reason) = &change {
            rules::allowance(rule, reason)?;
        }
        let reader = reader_of(&self.markup_readers(), path)
            .ok_or("The extension that reads this file is off.")?;
        let stop = Arc::new(AtomicBool::new(false));
        let open = self.documents.values().find(|d| d.path == path).map(|d| {
            let target = ChangeTarget::Document {
                id: d.id,
                revision: d.revision(),
            };
            (target, d.text.text())
        });
        self.cancel_accessibility();
        let work = Work::Change(Box::new(Changing {
            path: path.to_path_buf(),
            open,
            reader,
            rule: rule.id.into(),
            line,
            character,
            change,
            stop: Arc::clone(&stop),
        }));
        self.run_accessibility(work, stop, true)
    }

    /// The change that is ready to be reviewed, once.
    pub fn take_accessibility_proposal(&mut self) -> Option<EditProposal> {
        self.accessibility.proposal.take()
    }

    /// The last look as a new text, to be kept or sent.
    ///
    /// # Errors
    ///
    /// When there was none.
    pub fn open_accessibility_report(&mut self, when: &str) -> Result<DocumentId, String> {
        let audit = self.accessibility.audit.clone();
        let audit = audit.ok_or("The folder was not looked at yet.")?;
        Ok(self.new_untitled_as(&audit.report(when), "md"))
    }
}
