//! The Data Tools window (P4E-007): which tool is asked about which text,
//! when it is asked again, and what its answer says. The tools are
//! `ide_core::data_tools`; the texts typed here live in this window alone.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::data_tools::tools::convert::Format as Target;
use ide_core::data_tools::tools::diff::Lists;
use ide_core::data_tools::tools::encode::Encoding;
use ide_core::data_tools::tools::jwt::{Signature, Standing};
use ide_core::data_tools::tools::table::{Table, View};
use ide_core::data_tools::{Answer, Input, Key, Request, Row, Told, Tool};
use ide_core::documents::{DocumentId, OpenDocument};
use ide_core::languages::structured::Format;
use ide_core::text::{EditCommand, LineEnding, Selection};

/// A question waits this long after the last change of what it is about.
const PAUSE: Duration = Duration::from_millis(250);

/// The tools, in the order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToolKind {
    #[default]
    Query,
    Convert,
    Compare,
    Table,
    Make,
    Encode,
    Decode,
    Hash,
    Token,
}

impl ToolKind {
    pub const ALL: [Self; 9] = [
        Self::Query,
        Self::Convert,
        Self::Compare,
        Self::Table,
        Self::Make,
        Self::Encode,
        Self::Decode,
        Self::Hash,
        Self::Token,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Query => "Query",
            Self::Convert => "Convert",
            Self::Compare => "Compare",
            Self::Table => "Table",
            Self::Make => "Make Data",
            Self::Encode => "Encode",
            Self::Decode => "Decode",
            Self::Hash => "Hash",
            Self::Token => "Read Token",
        }
    }

    /// What it does, in a few words.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Query => "Find values in JSON, YAML or TOML with a JSONPath.",
            Self::Convert => "Write JSON, YAML or TOML as another of them.",
            Self::Compare => "See which values differ, whatever the order and the format.",
            Self::Table => "See a CSV or TSV file as a table, ordered by a column or filtered.",
            Self::Make => "Make up data like an example, or from a JSON Schema.",
            Self::Encode => "Write a text as Base64, for a URL, as hex, for HTML or for JSON.",
            Self::Decode => "Read such a text back.",
            Self::Hash => "SHA-256, SHA-512, SHA-1 and MD5 of a text.",
            Self::Token => "See what a JSON Web Token says, and check its signature.",
        }
    }
}

/// What the person chose. Everything that changes the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    pub tool: ToolKind,
    /// The text typed here, not the editor's.
    pub own: bool,
    pub query: String,
    /// Only records that have this are in the table.
    pub filter: String,
    /// The column that orders the table, and whether the last come first.
    pub order: Option<(usize, bool)>,
    pub target: Target,
    pub encoding: Encoding,
    pub lists: Lists,
    /// The document compared with.
    pub other: Option<DocumentId>,
    pub schema: bool,
    pub count: usize,
    pub seed: u64,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            tool: ToolKind::default(),
            own: false,
            query: "$".into(),
            filter: String::new(),
            order: None,
            target: Target::Yaml,
            encoding: Encoding::Base64,
            lists: Lists::default(),
            other: None,
            schema: false,
            count: 10,
            seed: 1,
        }
    }
}

impl Choices {
    /// What is chosen, without what is typed.
    fn without_words(&self) -> Self {
        Self {
            query: String::new(),
            filter: String::new(),
            ..self.clone()
        }
    }

    /// A click on the head of a column: in its order, then the other way
    /// round, then as in the file.
    pub fn order_by(&mut self, column: usize) {
        self.order = match self.order {
            Some((c, false)) if c == column => Some((column, true)),
            Some((c, true)) if c == column => None,
            _ => Some((column, false)),
        };
    }
}

/// What a question was about, without its text.
#[derive(Clone, PartialEq)]
struct About {
    choices: Choices,
    /// The editor's text: document, revision and characters.
    editor: Option<(DocumentId, u64, Range<usize>)>,
    other: Option<(DocumentId, u64)>,
    /// Of a table, where it is known.
    separator: Option<char>,
    /// How often the text typed here has changed.
    typed: u64,
}

#[derive(Default)]
pub struct DataToolsModel {
    pub choices: Choices,
    /// The text typed here. It is saved nowhere.
    pub text: String,
    /// A key for the signature of a token. It is saved nowhere.
    pub key: String,
    typed: u64,
    /// What the last question was about.
    asked: Option<About>,
    /// What is asked next, and since when it is so.
    next: Option<(About, Instant)>,
    /// A selection whose value was gone to: it is still what is asked about
    /// while the caret stays there. Document, revision, characters, caret.
    held: Option<(DocumentId, u64, Range<usize>, usize)>,
    /// Why there is no question.
    missing: Option<&'static str>,
}

/// Not the texts typed here.
impl std::fmt::Debug for DataToolsModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataToolsModel")
            .field("tool", &self.choices.tool)
            .finish_non_exhaustive()
    }
}

/// The format of a document that the tools read.
fn format_of(ide: &Ide, doc: DocumentId) -> Option<Format> {
    let format = Format::for_language(ide.document(doc)?.language.as_str())?;
    matches!(
        format,
        Format::Json | Format::Jsonc | Format::Yaml | Format::Toml
    )
    .then_some(format)
}

impl DataToolsModel {
    /// The text typed here or the key changed.
    pub fn typed(&mut self) {
        self.typed += 1;
    }

    /// The document asked about: the active one, but not the one that it
    /// is compared with, which a click on a difference can show.
    fn subject(&self, active: Option<DocumentId>) -> Option<DocumentId> {
        if self.choices.tool != ToolKind::Compare || active != self.choices.other {
            return active;
        }
        let asked = self.asked.as_ref().and_then(|a| a.editor.as_ref());
        asked.map(|(doc, ..)| *doc).or(active)
    }

    /// The characters asked about, and whether they are a part chosen by
    /// the person.
    fn part(&self, doc: &OpenDocument) -> (Range<usize>, bool) {
        if !doc.selection.is_empty() {
            return (doc.selection.range(), true);
        }
        match &self.held {
            Some((id, revision, range, caret))
                if *id == doc.id
                    && *revision == doc.revision().0
                    && *caret == doc.selection.head =>
            {
                (range.clone(), true)
            }
            _ => (0..doc.text.len_chars(), false),
        }
    }

    /// The caret is about to go to `at` in `doc`: what was asked about
    /// stays so, also if it was a selection.
    pub fn hold(&mut self, ide: &Ide, doc: DocumentId, at: usize) {
        let asked = self.asked.as_ref().and_then(|a| a.editor.clone());
        let Some((id, revision, range)) = asked.filter(|(id, ..)| *id == doc) else {
            return;
        };
        let whole = ide.document(id).is_none_or(|d| !self.part(d).1);
        self.held = (!whole).then_some((id, revision, range, at));
    }

    /// The name of the text asked about.
    pub fn source(&self, ide: &Ide, active: Option<DocumentId>) -> String {
        let Some(doc) = self.subject(active).and_then(|d| ide.document(d)) else {
            return "No file is open".into();
        };
        let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
        if self.part(doc).1 {
            format!("Selection in {name}")
        } else {
            name.into_owned()
        }
    }

    /// The open documents that can be compared with the active one.
    pub fn others(&self, ide: &Ide, active: Option<DocumentId>) -> Vec<(DocumentId, String)> {
        let mut out: Vec<(DocumentId, String)> = ide
            .documents()
            .filter(|d| Some(d.id) != self.subject(active) || self.choices.own)
            .filter(|d| format_of(ide, d.id).is_some())
            .map(|d| {
                let name = d.path.file_name().unwrap_or_default().to_string_lossy();
                (d.id, name.into_owned())
            })
            .collect();
        out.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
        out
    }

    fn about(&self, ide: &Ide, active: Option<DocumentId>) -> Result<About, &'static str> {
        let c = &self.choices;
        let editor = if c.own {
            if self.text.is_empty() {
                return Err("Type or paste a text above.");
            }
            None
        } else {
            let doc = self
                .subject(active)
                .and_then(|d| ide.document(d))
                .ok_or("Open a file, or choose Own Text.")?;
            let (range, _) = self.part(doc);
            if range.is_empty() {
                return Err("The file is empty.");
            }
            Some((doc.id, doc.revision().0, range))
        };
        let other = if c.tool == ToolKind::Compare {
            let other = c
                .other
                .and_then(|d| ide.document(d))
                .ok_or("Choose the file to compare with. It has to be open.")?;
            Some((other.id, other.revision().0))
        } else {
            None
        };
        let table = editor.as_ref().filter(|_| c.tool == ToolKind::Table);
        Ok(About {
            choices: c.clone(),
            separator: table.and_then(|(doc, ..)| ide.table_separator(*doc)),
            editor,
            other,
            typed: if c.own || c.tool == ToolKind::Token {
                self.typed
            } else {
                0
            },
        })
    }

    /// Ask when what is asked about has changed and then stood still for a
    /// moment. How long until this should be called again. Call it while
    /// the window is shown, and only then.
    pub fn follow(
        &mut self,
        ide: &mut Ide,
        active: Option<DocumentId>,
        now: Instant,
    ) -> Option<Duration> {
        let about = match self.about(ide, active) {
            Ok(about) => about,
            Err(why) => {
                self.missing = Some(why);
                if self.asked.take().is_some() || self.next.take().is_some() {
                    ide.clear_data_tools();
                }
                return None;
            }
        };
        self.missing = None;
        if self.asked.as_ref() == Some(&about) {
            self.next = None;
            return None;
        }
        // A choice is answered at once; a text that is being typed is not.
        let chosen = self.asked.as_ref().is_none_or(|a| {
            a.choices.tool != about.choices.tool
                || a.choices.without_words() != about.choices.without_words()
        });
        let since = match &self.next {
            Some((next, since)) if *next == about => *since,
            _ => {
                self.next = Some((about.clone(), now));
                now
            }
        };
        let left = PAUSE.saturating_sub(now.saturating_duration_since(since));
        if !chosen && !left.is_zero() {
            return Some(left);
        }
        if let Some(request) = self.request(ide, &about) {
            ide.ask_data_tools(request);
        }
        self.asked = Some(about);
        self.next = None;
        None
    }

    fn request(&self, ide: &Ide, about: &About) -> Option<Request> {
        let c = &about.choices;
        let input = match &about.editor {
            None => Input {
                text: self.text.as_str().into(),
                format: None,
                offset: 0,
            },
            Some((doc, _, range)) => {
                let d = ide.document(*doc)?;
                let whole = *range == (0..d.text.len_chars());
                let mut text = d.text.slice_to_string(range.clone());
                if c.tool == ToolKind::Hash && whole {
                    // The hash of the file as it is saved.
                    if d.text.line_ending() == LineEnding::Crlf {
                        text = text.replace('\n', "\r\n");
                    }
                    if d.text.encoding().bom {
                        text.insert(0, '\u{feff}');
                    }
                }
                Input {
                    text: text.into(),
                    format: format_of(ide, *doc),
                    offset: range.start,
                }
            }
        };
        let tool = match c.tool {
            ToolKind::Query => Tool::Query(c.query.clone()),
            ToolKind::Convert => Tool::Convert(c.target),
            ToolKind::Encode => Tool::Encode(c.encoding),
            ToolKind::Decode => Tool::Decode(c.encoding),
            ToolKind::Hash => Tool::Hashes,
            ToolKind::Table => Tool::Table(View {
                separator: about.separator,
                order: c.order,
                filter: c.filter.clone(),
            }),
            ToolKind::Token => Tool::Token(Key(self.key.clone())),
            ToolKind::Make => Tool::Make {
                schema: c.schema,
                count: c.count,
                seed: c.seed,
                target: c.target,
            },
            ToolKind::Compare => {
                let (other, _) = about.other?;
                let text = ide.document(other)?.text.text();
                let other = Input {
                    text: text.into(),
                    format: format_of(ide, other),
                    offset: 0,
                };
                Tool::Compare(other, c.lists)
            }
        };
        Some(Request { input, tool })
    }

    /// Whether the core holds a question of this window.
    pub fn is_asking(&self) -> bool {
        self.asked.is_some()
    }

    /// Whether a change waits until it has stood still for a moment.
    pub fn is_waiting(&self) -> bool {
        self.next.is_some()
    }

    /// The window is not shown any more: forget the question and the
    /// answer. What was typed stays until Sorite ends.
    pub fn rest(&mut self, ide: &mut Ide) {
        self.asked = None;
        self.next = None;
        ide.clear_data_tools();
    }

    /// Why there is nothing to show.
    pub fn missing(&self) -> Option<&'static str> {
        self.missing
    }

    /// The answer, while it is the one to what is chosen now.
    pub fn answer(&self, ide: &Ide) -> Option<Arc<Answer>> {
        let asked = self.asked.as_ref()?;
        (asked.choices == self.choices)
            .then(|| ide.data_tools_answer().cloned())
            .flatten()
    }

    /// The document and characters of a row, if its text is still the one
    /// asked about. `other`: in the text compared with.
    pub fn place(&self, ide: &Ide, row: &Row, other: bool) -> Option<(DocumentId, Range<usize>)> {
        let asked = self.asked.as_ref()?;
        let (doc, revision, range) = if other {
            let (doc, revision) = asked.other?;
            (doc, revision, row.other_range.clone()?)
        } else {
            let (doc, revision, _) = asked.editor.clone()?;
            (doc, revision, row.range.clone()?)
        };
        let d = ide.document(doc)?;
        (d.revision().0 == revision && range.end <= d.text.len_chars()).then_some((doc, range))
    }

    /// Where a byte of the text asked about is, unless that has changed.
    pub fn byte(&self, ide: &Ide, byte: usize) -> Option<(DocumentId, usize)> {
        let (doc, revision, range) = self.asked.as_ref()?.editor.clone()?;
        let d = ide.document(doc)?;
        if d.revision().0 != revision {
            return None;
        }
        let from = d.text.char_to_byte(range.start);
        Some((doc, d.text.byte_to_char(from + byte)))
    }

    /// Put `text` where the text asked about stands, as one step to undo.
    pub fn replace(&self, ide: &mut Ide, text: &str) -> Result<DocumentId, &'static str> {
        const CHANGED: &str = "The text changed meanwhile, so it was left as it is.";
        let (doc, revision, range) = self
            .asked
            .as_ref()
            .and_then(|a| a.editor.clone())
            .ok_or(CHANGED)?;
        let now = ide.document(doc).map(|d| d.revision().0);
        if now != Some(revision) {
            return Err(CHANGED);
        }
        if ide.is_read_only(doc) {
            return Err("This file is read-only.");
        }
        ide.set_selection(doc, Selection::new(range.start, range.end));
        ide.edit(doc, EditCommand::Insert(text.to_owned()));
        Ok(doc)
    }

    /// Whether the answer can take the place of the text it is about.
    pub fn can_replace(&self) -> bool {
        self.asked.as_ref().is_some_and(|a| a.editor.is_some())
            && matches!(
                self.choices.tool,
                ToolKind::Convert | ToolKind::Encode | ToolKind::Decode
            )
    }
}

/// How many rows there are, for people.
pub fn counted(rows: usize, more: bool, tool: ToolKind) -> String {
    let (one, many, none) = match tool {
        ToolKind::Compare => ("difference", "differences", "Both say the same."),
        _ => ("match", "matches", "Nothing matches."),
    };
    match (rows, more) {
        (0, false) => none.into(),
        (0, true) => "Stopped: the query takes too long on this much data.".into(),
        (1, false) => format!("1 {one}"),
        (n, false) => format!("{n} {many}"),
        (n, true) => format!("The first {n} {many}; there may be more"),
    }
}

/// How many records a table has and shows, and what is wrong in it.
pub fn table_says(table: &Table, filtered: bool) -> String {
    let all = table.index.records.len() - usize::from(table.names.is_some());
    let count = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    let mut said = if table.index.cut_off {
        format!("The first {}", count(all, "record"))
    } else {
        count(all, "record")
    };
    if filtered {
        said = format!("{} of {said}", table.rows.len());
    }
    if table.index.mistake_count > 0 {
        said = format!("{said}, {}", count(table.index.mistake_count, "mistake"));
    }
    said
}

/// A difference in words: what it is, and the values.
pub fn changed(row: &Row) -> (&'static str, String) {
    match (&row.look, &row.other) {
        (Some(old), Some(new)) => ("changed", format!("{old} → {new}")),
        (Some(old), None) => ("only here", old.clone()),
        (None, Some(new)) => ("only in the other", new.clone()),
        (None, None) => ("", String::new()),
    }
}

/// What a token's own times and its signature say, most important first.
/// Whether each is a warning.
pub fn judged(told: &Told) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    out.push(match &told.signature {
        None => (
            true,
            format!(
                "The signature ({}) is not checked: anyone could have written this.",
                told.algorithm
            ),
        ),
        Some(Signature::Matches) => (false, "The signature matches the key.".into()),
        Some(Signature::Differs) => (true, "The signature does not match the key.".into()),
        Some(Signature::Unchecked(why)) => (true, why.clone()),
    });
    out.push(match told.standing {
        Standing::Endless => (true, "It names no end: it never expires.".into()),
        Standing::Current => (false, "It counts now, by its own times.".into()),
        Standing::NotYet => (true, "It does not count yet.".into()),
        Standing::Expired => (true, "It has expired.".into()),
    });
    out.extend(told.times.iter().map(|(claim, meaning, at)| {
        let when = ide_core::contracts::quantity::instant(i128::from(*at) * 1_000_000_000)
            .unwrap_or_else(|| at.to_string());
        (false, format!("{claim}: {meaning} {when}"))
    }));
    out
}
