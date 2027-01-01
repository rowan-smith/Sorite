//! CSV and TSV files with Rainbow CSV on (`sorite.rainbow-csv`, P4E-052):
//! where the records of the document in front stand, for the column that the
//! caret is in, the steps from field to field, and what is wrong in the
//! file. Read by `ide_text::delimited` on the background lanes, for the one
//! document that is shown, and forgotten when it is not.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::Origin;
use ide_data_tools::table::names;
use ide_extensions::settings::SettingData;
use ide_text::delimited::{self, Flaw, Index, Mistake};
use ide_text::{Document, Rope};

use super::{DocumentId, Ide, PendingJob};
use crate::background::{Job, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Presentation, Side, StatusItemDescriptor, StatusText};

pub const EXTENSION: &str = "sorite.rainbow-csv";
pub const STATUS: &str = "sorite.status.csv";
const COMMAND_OWNER: &str = "sorite.rainbow-csv";

/// Largest text that is read.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// A text that is being changed is read again after this long.
const PAUSE: Duration = Duration::from_millis(200);
/// Longest record whose fields are looked at for the caret.
const MAX_RECORD: usize = 1024 * 1024;
/// Longest name of a column that is shown, in characters.
const MAX_NAME: usize = 60;

/// Where a step leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    NextColumn,
    PreviousColumn,
    /// The same column one record further.
    NextRecord,
    PreviousRecord,
    NextMistake,
    PreviousMistake,
}

/// The commands, and what each does.
pub const COMMANDS: [(&str, &str, Step); 6] = [
    (
        "sorite.rainbow-csv.nextColumn",
        "Go to Next Column",
        Step::NextColumn,
    ),
    (
        "sorite.rainbow-csv.previousColumn",
        "Go to Previous Column",
        Step::PreviousColumn,
    ),
    (
        "sorite.rainbow-csv.nextRecord",
        "Go to Next Record in the Same Column",
        Step::NextRecord,
    ),
    (
        "sorite.rainbow-csv.previousRecord",
        "Go to Previous Record in the Same Column",
        Step::PreviousRecord,
    ),
    (
        "sorite.rainbow-csv.nextMistake",
        "Go to Next Mistake in the Table",
        Step::NextMistake,
    ),
    (
        "sorite.rainbow-csv.previousMistake",
        "Go to Previous Mistake in the Table",
        Step::PreviousMistake,
    ),
];

/// A text to read.
#[derive(Debug, Clone)]
pub struct TableJob {
    of: Of,
    text: Rope,
}

impl TableJob {
    pub(crate) fn run(&self) -> Option<Index> {
        Index::read(&self.text, self.of.separator, &|| true)
    }
}

/// What an index is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Of {
    doc: DocumentId,
    revision: u64,
    separator: Option<char>,
}

#[derive(Debug, Default)]
pub(crate) struct Tables {
    /// The document in front, if it is a table.
    of: Option<Of>,
    /// Since when `of` is so.
    since: Option<Instant>,
    read: Option<(Of, Arc<Index>)>,
    running: Option<Of>,
    /// The caret's place, as last known: with the revision and character.
    caret: Option<(u64, usize, Option<Place>)>,
    /// What could not be read is not tried again until it changes.
    failed: Option<Of>,
}

/// Where a place in a table is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// From 0.
    pub record: usize,
    pub column: usize,
    /// Of the first record.
    pub columns: usize,
    /// From the first record, when it is a header.
    pub name: Option<String>,
}

/// What a file as a whole is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub records: usize,
    /// There are more.
    pub cut_off: bool,
    pub columns: usize,
    pub separator: char,
    pub mistakes: usize,
}

/// The separator in words.
pub fn called(separator: char) -> &'static str {
    match separator {
        ',' => "comma",
        ';' => "semicolon",
        '\t' => "tab",
        '|' => "pipe",
        _ => "other",
    }
}

/// What a mistake is, as a sentence.
pub fn says(mistake: Mistake) -> String {
    match mistake {
        Mistake::Fields { has, wants } => {
            let s = if has == 1 { "" } else { "s" };
            format!("This record has {has} field{s}. The first one has {wants}.")
        }
        Mistake::Quote(Flaw::AfterQuote) => {
            "Text stands between a closing quote and the separator.".into()
        }
        Mistake::Quote(Flaw::LoneQuote) => {
            "A quote stands inside a field that does not begin with one.".into()
        }
        Mistake::Unclosed => {
            "This quote is never closed: the rest of the file is one field.".into()
        }
    }
}

/// The record's text with its first byte in the document.
fn record_text(text: &Document, index: &Index, record: usize) -> Option<(usize, String)> {
    let r = index.records.get(record)?;
    let (start, end) = (r.start as usize, r.end as usize);
    if end - start > MAX_RECORD {
        return None;
    }
    let chars = text.byte_to_char(start)..text.byte_to_char(end);
    Some((start, text.slice_to_string(chars)))
}

impl Ide {
    /// Register the status item and the commands while the extension is
    /// on, and forget everything when it goes.
    pub(crate) fn tables_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.tables_offered() {
            return;
        }
        if want {
            let commands = COMMANDS.map(|(id, title, _)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Go", &[])
            });
            for err in self.register_commands(commands) {
                debug_assert!(false, "Rainbow CSV command: {err}");
            }
            let item = Presentation::StatusItem(StatusItemDescriptor {
                id: STATUS.into(),
                side: Side::Right,
                priority: 5,
                command: None,
                text: StatusText::BuiltIn,
                label: None,
                refresh_on: Vec::new(),
                tooltip: None,
                origin: Origin::BuiltIn,
            });
            if let Err(err) = self.register_presentation(item) {
                debug_assert!(false, "Rainbow CSV status: {err}");
            }
        } else {
            self.unregister_first_party_presentation(STATUS);
            for (id, _, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
            self.tables = Tables::default();
        }
    }

    fn tables_offered(&self) -> bool {
        self.presentation().status_item(STATUS).is_some()
    }

    /// The separator that the person chose or the kind of file has.
    /// None: the first line decides.
    pub fn table_separator(&self, doc: DocumentId) -> Option<char> {
        let doc = self.documents.get(&doc)?;
        let language = doc.language.as_str();
        let set = self.extension_setting(EXTENSION, "separator", Some(language));
        let set = match set.map(|s| s.value) {
            Some(SettingData::Text(text)) => text,
            _ => String::new(),
        };
        match &*set {
            "comma" => Some(','),
            "semicolon" => Some(';'),
            "tab" => Some('\t'),
            "pipe" => Some('|'),
            _ => {
                let extension = doc.path.extension().and_then(|e| e.to_str());
                let tabs = language == "tsv"
                    || extension.is_some_and(|e| {
                        e.eq_ignore_ascii_case("tsv") || e.eq_ignore_ascii_case("tab")
                    });
                tabs.then_some('\t')
            }
        }
    }

    /// Keep up with the document in front. How long until this should be
    /// called again. Call it with each frame.
    pub fn follow_table(&mut self, active: Option<DocumentId>, now: Instant) -> Option<Duration> {
        if !self.tables_offered() {
            return None;
        }
        let of = active.and_then(|id| {
            let doc = self.documents.get(&id)?;
            let table =
                matches!(doc.language.as_str(), "csv" | "tsv") && doc.text.len_bytes() <= MAX_BYTES;
            table.then(|| Of {
                doc: id,
                revision: doc.revision().0,
                separator: self.table_separator(id),
            })
        });
        let Some(of) = of else {
            let running = self.tables.running;
            self.tables = Tables {
                running,
                ..Tables::default()
            };
            return None;
        };
        let state = &mut self.tables;
        if state.of != Some(of) {
            // The same file with another text: someone is writing.
            let writing = state.of.is_some_and(|o| o.doc == of.doc)
                && state.read.as_ref().is_some_and(|(o, _)| o.doc == of.doc);
            state.since = writing.then_some(now);
            state.of = Some(of);
            if state.read.as_ref().is_some_and(|(o, _)| o.doc != of.doc) {
                state.read = None;
                state.caret = None;
            }
        }
        if state.read.as_ref().is_some_and(|(o, _)| *o == of) {
            let at = self.documents.get(&of.doc)?.selection.head;
            let known = self.tables.caret.as_ref();
            if known.is_none_or(|(r, a, _)| (*r, *a) != (of.revision, at)) {
                let place = self.table_place(of.doc, at);
                self.tables.caret = Some((of.revision, at, place));
            }
            return None;
        }
        if state.running.is_some() || state.failed == Some(of) {
            return None;
        }
        if let Some(since) = state.since {
            let left = PAUSE.saturating_sub(now.saturating_duration_since(since));
            if !left.is_zero() {
                return Some(left);
            }
        }
        let text = self.documents.get(&of.doc)?.text.snapshot().rope;
        match self.background.submit(Job::Table(TableJob { of, text })) {
            Ok(ticket) => {
                self.jobs.insert(ticket, PendingJob::Table);
                self.tables.running = Some(of);
                None
            }
            Err(_) => Some(PAUSE),
        }
    }

    pub(super) fn finish_table(&mut self, outcome: Outcome) {
        let state = &mut self.tables;
        let Some(ran) = state.running.take() else {
            return;
        };
        // One of another document is of no use; an older one of this
        // document still says how many records there are.
        if state.of.is_none_or(|of| of.doc != ran.doc) {
            return;
        }
        match outcome {
            Outcome::Table(Some(index)) => {
                state.read = Some((ran, Arc::new(index)));
                state.caret = None;
            }
            _ => state.failed = Some(ran),
        }
    }

    /// The index of the text as it is now.
    fn table_now(&self, doc: DocumentId) -> Option<(&Document, &Index)> {
        let d = self.documents.get(&doc)?;
        let (of, index) = self.tables.read.as_ref()?;
        (of.doc == doc && of.revision == d.revision().0).then_some((&d.text, &**index))
    }

    /// What the file is, by the last reading of it.
    pub fn table_summary(&self, doc: DocumentId) -> Option<Summary> {
        let (of, index) = self.tables.read.as_ref().filter(|(of, _)| of.doc == doc)?;
        debug_assert_eq!(of.doc, doc);
        Some(Summary {
            records: index.records.len(),
            cut_off: index.cut_off,
            columns: index.records.first().map_or(0, |r| r.fields as usize),
            separator: index.separator,
            mistakes: index.mistake_count,
        })
    }

    /// Where character `at` is. None between records, in a text that has
    /// not been read since it changed, and in a record over 1 MiB.
    pub fn table_place(&self, doc: DocumentId, at: usize) -> Option<Place> {
        let (text, index) = self.table_now(doc)?;
        let byte = text.char_to_byte(at);
        let record = index.record_at(u32::try_from(byte).ok()?)?;
        let (start, own) = record_text(text, index, record)?;
        let column = column_at(&own, index.separator, byte - start);
        let first = record_text(text, index, 0);
        let names = first.and_then(|(_, first)| names(&first, index.separator));
        Some(Place {
            record,
            column,
            columns: index.records[0].fields as usize,
            name: names
                .and_then(|n| n.into_iter().nth(column))
                .map(|n| n.trim().chars().take(MAX_NAME).collect()),
        })
    }

    /// Where the caret is, as last known: while a changed text is being
    /// read, where it was.
    pub fn table_caret(&self, doc: DocumentId) -> Option<&Place> {
        let (_, _, place) = self.tables.caret.as_ref()?;
        place.as_ref().filter(|_| self.serves_table(doc))
    }

    /// What is wrong in the record of character `at`.
    pub fn table_mistakes(&self, doc: DocumentId, at: usize) -> Vec<Mistake> {
        let Some((text, index)) = self.table_now(doc) else {
            return Vec::new();
        };
        let byte = u32::try_from(text.char_to_byte(at)).unwrap_or(u32::MAX);
        let Some(record) = index.record_at(byte).map(|r| index.records[r]) else {
            return Vec::new();
        };
        let from = index.mistakes.partition_point(|(b, _)| *b < record.start);
        let here = index.mistakes[from..].iter();
        here.take_while(|(b, _)| *b <= record.end)
            .map(|(_, m)| *m)
            .collect()
    }

    /// The mistake that stands at character `at`.
    pub fn table_mistake_at(&self, doc: DocumentId, at: usize) -> Option<Mistake> {
        let (text, index) = self.table_now(doc)?;
        let byte = u32::try_from(text.char_to_byte(at)).ok()?;
        let found = index.mistakes.iter().find(|(b, _)| *b == byte);
        found.map(|(_, m)| *m)
    }

    /// Where a step from character `at` leads. None at the end of the way.
    ///
    /// # Errors
    ///
    /// When the file has not been read since it changed.
    pub fn table_step(
        &self,
        doc: DocumentId,
        at: usize,
        step: Step,
    ) -> Result<Option<usize>, &'static str> {
        let (text, index) = self
            .table_now(doc)
            .ok_or("Sorite is still reading this table. Try again in a moment.")?;
        let byte = text.char_to_byte(at);
        let at = u32::try_from(byte).unwrap_or(u32::MAX);
        let found = match step {
            // Round and round: after the last one the first.
            Step::NextMistake => {
                let after = index.mistakes.iter().find(|(b, _)| *b > at);
                after.or(index.mistakes.first()).map(|m| m.0)
            }
            Step::PreviousMistake => {
                let before = index.mistakes.iter().rev().find(|(b, _)| *b < at);
                before.or(index.mistakes.last()).map(|m| m.0)
            }
            _ => index
                .record_at(at)
                .and_then(|record| field_step(text, index, record, byte, step)),
        };
        Ok(found.map(|b| text.byte_to_char(b as usize)))
    }

    /// The hover of character `at` in a table.
    pub(crate) fn table_hover(&self, doc: DocumentId, at: usize) -> Option<String> {
        let place = self.table_place(doc, at)?;
        let mut said = format!("Column {} of {}", place.column + 1, place.columns);
        if let Some(name) = &place.name {
            // As code: a name can hold marks of Markdown.
            let name = name.replace('`', "'").replace(['\n', '\r'], " ");
            said = format!("`{name}`\n\n{said}");
        }
        said.push_str(&format!(", record {}", place.record + 1));
        for mistake in self.table_mistakes(doc, at).into_iter().take(5) {
            said.push_str("\n\n");
            said.push_str(&says(mistake));
        }
        Some(said)
    }

    /// Whether [`Ide::table_hover`] answers for a document.
    pub(crate) fn serves_table(&self, doc: DocumentId) -> bool {
        self.tables.of.is_some_and(|of| of.doc == doc)
    }
}

/// The column of a byte of a record.
fn column_at(record: &str, separator: char, byte: usize) -> usize {
    let fields = delimited::fields(record, separator);
    fields
        .partition_point(|f| f.start <= byte)
        .saturating_sub(1)
}

fn field_step(
    text: &Document,
    index: &Index,
    record: usize,
    byte: usize,
    step: Step,
) -> Option<u32> {
    let (start, own) = record_text(text, index, record)?;
    let column = column_at(&own, index.separator, byte - start);
    let field = |record: usize, column: Option<usize>| {
        let (start, text) = record_text(text, index, record)?;
        let fields = delimited::fields(&text, index.separator);
        // A short record: its last field.
        let last = fields.len().checked_sub(1)?;
        let field = &fields[column.unwrap_or(last).min(last)];
        u32::try_from(start + field.start).ok()
    };
    let last = index.records[record].fields as usize - 1;
    match step {
        Step::NextColumn if column < last => field(record, Some(column + 1)),
        Step::NextColumn => field(record + 1, Some(0)),
        Step::PreviousColumn if column > 0 => field(record, Some(column - 1)),
        Step::PreviousColumn => field(record.checked_sub(1)?, None),
        Step::NextRecord => field(record + 1, Some(column)),
        Step::PreviousRecord => field(record.checked_sub(1)?, Some(column)),
        Step::NextMistake | Step::PreviousMistake => None,
    }
}
