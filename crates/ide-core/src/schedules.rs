//! Cron Studio (`sorite.cron`, P4E-062): the host's side. Finds schedules
//! in open files where `ide-cron` says that a file of this kind has them
//! and whose rules they follow. They go back as a change for review.
//! Nothing is run, scheduled, read from disk or saved.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use ide_contracts::Origin;
use ide_contracts::decorations::{LineDecoration, LineForm, Tone};
use ide_cron::{Dialect, Problem, Schedule};
use ide_extensions::settings::SettingData;
use ide_languages::structured::Analysis;

use super::Ide;
use crate::commands::{CommandDescriptor, CommandSource, MenuLocation};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::transaction::{
    ChangeKind, ChangeRange, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub use ide_cron as cron;

pub const EXTENSION: &str = "sorite.cron";
pub const VIEW: &str = "sorite.cron.studio";
pub const SHOW: &str = "sorite.cron.showStudio";
pub const OPEN: &str = "sorite.cron.openInStudio";
const COMMAND_OWNER: &str = "sorite.cron";

/// Most schedules that are found in one file.
pub const MAX_FOUND: usize = 200;
/// Largest crontab that is read, in bytes.
const MAX_CRONTAB: usize = 1024 * 1024;

/// A schedule as a file has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub text: String,
    /// `None` when it is the person's selection: they say whose it is.
    pub dialect: Option<Dialect>,
    /// The time zone that the file names for it.
    pub zone: Option<String>,
    /// What runs: a job's name or its command.
    pub job: String,
    /// 0-based line.
    pub line: usize,
    /// Chars of the text, without quotes.
    range: Range<usize>,
    /// Whether YAML would read some schedules otherwise here.
    bare: bool,
}

impl Found {
    /// What the schedule says, by the rules of its kind.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn read(&self) -> Option<Result<Schedule, Problem>> {
        self.dialect.map(|dialect| cron::parse(&self.text, dialect))
    }
}

/// Where the schedule in the window came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub doc: DocumentId,
    pub found: Found,
    revision: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Schedules {
    /// Those of each open file, with the revision they are of.
    found: HashMap<DocumentId, (u64, Arc<Vec<Found>>)>,
    source: Option<Arc<Source>>,
    /// Counts the schedules taken from a text.
    taken: u64,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Cron Studio".into(),
        icon: Some("history".into()),
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// The schedules of a crontab: five fields or a shortcut, then a command.
fn in_crontab(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut zone: Option<String> = None;
    let mut start = 0;
    for (number, line) in text.split('\n').enumerate() {
        let chars = line.chars().count() + 1;
        let (at, begin) = (start, line.len() - line.trim_start().len());
        start += chars;
        let rest = line.trim();
        let first = rest.split_whitespace().next().unwrap_or_default();
        if first.is_empty() || first.starts_with('#') {
            continue;
        }
        // A setting: `NAME = value`.
        let name = rest.split('=').next().unwrap_or_default().trim();
        if rest.contains('=') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            if name == "CRON_TZ" {
                let value = rest[rest.find('=').unwrap_or_default() + 1..].trim();
                let value = value.trim_matches(['"', '\'']);
                zone = (!value.is_empty()).then(|| value.to_owned());
            }
            continue;
        }
        let words = if first.starts_with('@') { 1 } else { 5 };
        let Some(end) = nth_word_end(rest, words) else {
            continue;
        };
        found.push(Found {
            text: rest[..end].to_owned(),
            dialect: Some(Dialect::Crontab),
            zone: zone.clone(),
            job: rest[end..].trim().chars().take(120).collect(),
            line: number,
            // Blanks before it, and what a schedule is made of, have one
            // char a byte; names in other letters are counted.
            range: at + line[..begin].chars().count()..at + line[..begin + end].chars().count(),
            bare: false,
        });
        if found.len() == MAX_FOUND {
            break;
        }
    }
    found
}

/// Where the word number `count` ends.
fn nth_word_end(text: &str, count: usize) -> Option<usize> {
    let mut words = 0;
    let mut inside = false;
    for (at, letter) in text.char_indices() {
        if letter.is_whitespace() {
            if inside && words == count {
                return Some(at);
            }
            inside = false;
        } else if !inside {
            inside = true;
            words += 1;
        }
    }
    (inside && words == count).then_some(text.len())
}

/// The schedules that YAML says by its keys.
fn in_yaml(path: &Path, text: &ide_text::Rope, analysis: &Analysis) -> Vec<Found> {
    let node = |parent: usize, name: &str| {
        analysis
            .member(parent, name)
            .map(|found| analysis.resolve(found))
    };
    let value = |parent: usize, name: &str| {
        node(parent, name).and_then(|found| analysis.nodes[found].value.clone())
    };
    let mut found = Vec::new();
    let mut take =
        |parent: usize, key: &str, dialect: Dialect, zone: Option<String>, job: String| {
            let Some(at) = node(parent, key) else { return };
            let (written, range) = (&analysis.nodes[at].value, analysis.nodes[at].range.clone());
            let Some(written) = written else { return };
            if found.len() == MAX_FOUND || range.end > text.len_chars() || written.contains("{{") {
                return;
            }
            let raw = text.slice(range.clone()).to_string();
            let quoted = raw.len() > 1 && raw.starts_with(['"', '\'']) && raw.ends_with(&raw[..1]);
            let inner = if quoted {
                &raw[1..raw.len() - 1]
            } else {
                &raw[..]
            };
            // Written over several lines or with escapes: not read here.
            if inner != written {
                return;
            }
            let range = if quoted {
                range.start + 1..range.end - 1
            } else {
                range
            };
            found.push(Found {
                text: written.clone(),
                dialect: Some(dialect),
                zone,
                job,
                line: text.char_to_line(range.start),
                range,
                bare: !quoted,
            });
        };
    let stem = || {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    for &root in &analysis.documents {
        let root = analysis.resolve(root);
        let (kind, api) = (value(root, "kind"), value(root, "apiVersion"));
        let Some(place) = cron::place(path, kind.as_deref(), api.as_deref()) else {
            continue;
        };
        let down = |keys: &[&str]| keys.iter().try_fold(root, |parent, key| node(parent, key));
        let name = match place.name {
            [] => None,
            [above @ .., last] => down(above).and_then(|parent| value(parent, last)),
        };
        let name = name.unwrap_or_else(stem);
        let Some(holder) = down(place.holder) else {
            continue;
        };
        let holders = if place.list {
            let items = &analysis.nodes[holder].children;
            items.iter().map(|item| analysis.resolve(*item)).collect()
        } else {
            vec![holder]
        };
        for holder in holders {
            let zone = place.zone.and_then(|key| value(holder, key));
            let own = place.own_name.and_then(|key| value(holder, key));
            let job = own.unwrap_or_else(|| name.clone());
            take(holder, place.schedule, place.dialect, zone, job);
        }
    }
    found
}

/// Text that YAML would not take as a plain value.
fn needs_quotes(text: &str) -> bool {
    text.starts_with([
        '*', '@', '?', '#', '!', '&', '%', '|', '>', '"', '\'', '-', '[', '{',
    ]) || text.contains(": ")
        || text.contains(" #")
}

impl Ide {
    /// Register the view and its commands while the extension is on, and
    /// forget everything when it goes.
    pub(crate) fn schedules_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.schedules_offered() {
            return;
        }
        if want {
            let command =
                |id, title| CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[]);
            let mut open = command(OPEN, "Open in Cron Studio");
            open.meta.menus.push(MenuLocation::EditorContext);
            for err in self.register_commands([command(SHOW, "Show Cron Studio"), open]) {
                debug_assert!(false, "Cron Studio command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Cron Studio view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for id in [SHOW, OPEN] {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
            self.schedules = Schedules::default();
        }
    }

    fn schedules_offered(&self) -> bool {
        self.presentation().view(VIEW).is_some()
    }

    /// Find the schedules of the files that changed. Files of other kinds
    /// cost one look at their path.
    pub(crate) fn refresh_schedules(&mut self) -> bool {
        if !self.schedules_offered() {
            return false;
        }
        let documents = &self.documents;
        self.schedules
            .found
            .retain(|id, _| documents.contains_key(id));
        let mut changed = false;
        for (id, doc) in documents {
            let revision = doc.revision().0;
            if self
                .schedules
                .found
                .get(id)
                .is_some_and(|(of, _)| *of == revision)
            {
                continue;
            }
            let found = if cron::is_crontab(&doc.path) {
                if doc.text.len_bytes() > MAX_CRONTAB {
                    continue;
                }
                in_crontab(&doc.text.text())
            } else if doc.language.as_str() == "yaml" {
                let analysis = doc.structured.as_ref().and_then(|s| s.analysis.as_ref());
                match analysis {
                    Some((of, analysis)) if *of == revision => {
                        in_yaml(&doc.path, doc.text.rope(), analysis)
                    }
                    // It is on its way.
                    _ => continue,
                }
            } else {
                Vec::new()
            };
            let before = self
                .schedules
                .found
                .insert(*id, (revision, Arc::new(found)));
            let now = &self.schedules.found[id].1;
            changed |= before.map_or(!now.is_empty(), |(_, before)| before != *now);
        }
        changed
    }

    /// The schedules of an open file, as far as its text is read.
    pub fn schedules(&self, doc: DocumentId) -> Option<&Arc<Vec<Found>>> {
        let (revision, found) = self.schedules.found.get(&doc)?;
        let current = self.documents.get(&doc)?.revision().0;
        (*revision == current).then_some(found)
    }

    /// What each schedule on `lines` says, after the end of its line.
    pub(crate) fn schedule_notes(
        &self,
        doc: DocumentId,
        lines: &Range<usize>,
    ) -> Vec<LineDecoration> {
        let Some(all) = self.schedules(doc).filter(|all| !all.is_empty()) else {
            return Vec::new();
        };
        let language = self.documents.get(&doc).map(|d| d.language.as_str());
        let set = self.extension_setting(EXTENSION, "notes", language);
        if matches!(set.map(|set| set.value), Some(SettingData::Bool(false))) {
            return Vec::new();
        }
        all.iter()
            .filter(|found| lines.contains(&found.line))
            .filter_map(|found| {
                let (text, tone) = match found.read()? {
                    Ok(schedule) => (schedule.explain(), Tone::Hint),
                    Err(problem) => (problem.what, Tone::Warning),
                };
                let form = LineForm::Note {
                    text,
                    tone,
                    about: None,
                };
                Some(LineDecoration {
                    line: found.line,
                    form,
                })
            })
            .collect()
    }

    /// Whether [`Ide::take_schedule`] would find one.
    pub fn has_schedule(&self, doc: DocumentId) -> bool {
        self.schedules_offered()
            && self.documents.get(&doc).is_some_and(|d| {
                let line = d
                    .text
                    .char_to_line(d.selection.head.min(d.text.len_chars()));
                !d.selection.is_empty()
                    || self
                        .schedules(doc)
                        .is_some_and(|all| all.iter().any(|f| f.line == line))
            })
    }

    /// Take the schedule of the caret's line, or the selected text. It is
    /// [`Ide::schedule_source`] then, with a new [`Ide::schedules_taken`].
    ///
    /// # Errors
    ///
    /// When there is none.
    pub fn take_schedule(&mut self, doc: DocumentId) -> Result<(), String> {
        if !self.schedules_offered() {
            return Err("The Cron Studio extension is off.".into());
        }
        let d = self.documents.get(&doc).ok_or("There is no open file.")?;
        let line = d
            .text
            .char_to_line(d.selection.head.min(d.text.len_chars()));
        let here = self
            .schedules(doc)
            .and_then(|all| all.iter().find(|found| found.line == line).cloned());
        let selected = || {
            let range = d.selection.range();
            let text = d.text.rope().slice(range.clone()).to_string();
            let trimmed = text.trim();
            let before = text[..text.len() - text.trim_start().len()].chars().count();
            let start = range.start + before;
            (!trimmed.is_empty() && trimmed.len() <= cron::MAX_TEXT && !trimmed.contains('\n'))
                .then(|| Found {
                    text: trimmed.to_owned(),
                    dialect: None,
                    zone: None,
                    job: String::new(),
                    line: d.text.char_to_line(start),
                    range: start..start + trimmed.chars().count(),
                    bare: false,
                })
        };
        let found = here.or_else(selected).ok_or(
            "There is no schedule in this line that Sorite knows. Select the schedule and try \
             again.",
        )?;
        let revision = d.revision().0;
        self.schedules.source = Some(Arc::new(Source {
            doc,
            found,
            revision,
        }));
        self.schedules.taken += 1;
        Ok(())
    }

    /// Take a schedule of [`Ide::schedules`] by its place in the list.
    pub fn choose_schedule(&mut self, doc: DocumentId, index: usize) {
        let found = self.schedules(doc).and_then(|all| all.get(index).cloned());
        if let (Some(found), Some(d)) = (found, self.documents.get(&doc)) {
            let revision = d.revision().0;
            self.schedules.source = Some(Arc::new(Source {
                doc,
                found,
                revision,
            }));
            self.schedules.taken += 1;
        }
    }

    /// Where the schedule came from that was taken last.
    pub fn schedule_source(&self) -> Option<&Arc<Source>> {
        self.schedules.source.as_ref()
    }

    /// Counts the schedules that were taken.
    pub fn schedules_taken(&self) -> u64 {
        self.schedules.taken
    }

    /// Put `schedule` where the taken one stands, for review.
    ///
    /// # Errors
    ///
    /// When the file changed since, or this is no schedule of its kind.
    pub fn schedule_proposal(
        &self,
        schedule: &str,
        dialect: Dialect,
    ) -> Result<EditProposal, String> {
        let source = self
            .schedule_source()
            .ok_or("This schedule was not taken from a file.")?;
        let doc = self
            .documents
            .get(&source.doc)
            .ok_or("The file of this schedule is closed.")?;
        if doc.revision().0 != source.revision {
            return Err(
                "The file changed since the schedule was taken. Open it again there.".into(),
            );
        }
        let Found {
            text, range, bare, ..
        } = &source.found;
        let schedule = schedule.trim();
        if schedule == text {
            return Err("The schedule is as the file has it.".into());
        }
        let dialect = source.found.dialect.unwrap_or(dialect);
        cron::parse(schedule, dialect).map_err(|problem| problem.what)?;
        let new_text = if *bare && needs_quotes(schedule) {
            format!("\"{schedule}\"")
        } else {
            schedule.to_owned()
        };
        Ok(EditProposal {
            kind: ChangeKind::General,
            title: "Change Schedule".into(),
            source: ProposalSource::User,
            explanation: format!("Line {}", source.found.line + 1),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id: doc.id,
                    revision: doc.revision(),
                },
                edits: vec![TextChange {
                    range: ChangeRange::Chars(range.clone()),
                    expected: Some(text.clone()),
                    new_text,
                }],
            }],
        })
    }
}
