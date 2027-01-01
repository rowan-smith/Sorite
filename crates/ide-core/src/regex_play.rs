//! The Regex Playground (`sorite.regex`, P4E-009): the host's side. A
//! pattern is tried by `ide_lang_regex::play` on the background lanes; the
//! last question counts and stops the one before. A pattern is taken from
//! the text at the caret through the language's own reader of literals
//! (ADR 0096), and goes back the same way as a change for review. Nothing
//! is read from disk, sent, logged or saved, and no program is started.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_contracts::Origin;
use ide_languages::embedded::{
    self, EmbeddedRegion, HostLiteral, LiteralCodec, Provenance, RegionSource, Target,
};
use ide_languages::syntax::{GrammarId, HighlightClass, SyntaxTree};
use serde::{Deserialize, Serialize};

use super::{Ide, PendingJob};
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource, MenuLocation};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::transaction::{
    ChangeKind, ChangeRange, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub use ide_languages::regex_play::{self as play, Answer, Flags, Mistake, Question};

pub const EXTENSION: &str = "sorite.regex";
pub const VIEW: &str = "sorite.regex.playground";
pub const SHOW: &str = "sorite.regex.showPlayground";
pub const OPEN: &str = "sorite.regex.openInPlayground";
const COMMAND_OWNER: &str = "sorite.regex";

/// The node of a regular expression as JavaScript writes it: `/a+/i`.
const SLASHED: &str = "regex";

/// Where a pattern in the playground came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub doc: DocumentId,
    /// The language of the text.
    pub language: String,
    /// The pattern as the program has it, without the marks and escapes of
    /// the literal.
    pub pattern: String,
    pub flags: Flags,
    /// 0-based line.
    pub line: usize,
    written: Written,
    revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Written {
    Literal {
        /// Delimiters included, in bytes of the text.
        literal: Range<usize>,
        region: Box<EmbeddedRegion>,
    },
    /// Between the slashes.
    Slashes(Range<usize>),
}

impl Source {
    /// The engine that the program itself will use, as people call it.
    pub fn engine(&self) -> &'static str {
        match self.language.as_str() {
            "rust" => "the regex crate",
            "python" => "Python's re",
            "java" | "kotlin" => "java.util.regex",
            "csharp" => ".NET's Regex",
            "javascript" | "javascriptreact" | "typescript" | "typescriptreact" => {
                "JavaScript's RegExp"
            }
            "cpp" | "c" => "a C++ engine",
            _ => "another engine",
        }
    }

    /// Whether what the playground shows is what the program gets.
    pub fn is_same_engine(&self) -> bool {
        self.language == "rust"
    }
}

/// The pattern that stands at a place of a text.
#[derive(Debug)]
pub(crate) struct Look {
    doc: DocumentId,
    revision: u64,
    language: String,
    grammar: GrammarId,
    rope: ide_text::Rope,
    at: usize,
    codec: Option<Arc<dyn LiteralCodec>>,
}

/// What the background is given.
#[derive(Debug)]
pub(crate) enum Work {
    Try(Arc<Question>, Arc<AtomicBool>),
    Look(Look),
}

pub(crate) enum Done {
    Tried(Result<Answer, Mistake>),
    Found(Result<Source, &'static str>),
}

const NOWHERE: &str = "The caret is not in a string or a regular expression.";

impl Work {
    pub(crate) fn run(self) -> Done {
        match self {
            Work::Try(question, stop) => {
                Done::Tried(play::run(&question, &|| stop.load(Ordering::Relaxed)))
            }
            Work::Look(look) => Done::Found(look.run()),
        }
    }
}

impl Look {
    fn run(self) -> Result<Source, &'static str> {
        let mut tree = SyntaxTree::new(self.grammar).map_err(|_| NOWHERE)?;
        if !tree.parse(&self.rope) {
            return Err("This file is too large to look for the pattern in it.");
        }
        let kinds = self.codec.as_ref().map_or(&[][..], |c| c.literal_kinds());
        let text: String = self.rope.chunks().collect();
        let source = |pattern: String, flags: Flags, start: usize, written: Written| Source {
            doc: self.doc,
            language: self.language.clone(),
            pattern,
            flags,
            line: self.rope.byte_to_line(start),
            written,
            revision: self.revision,
        };
        if let Some(range) = tree.literal_at(&[SLASHED], self.at) {
            let whole = &text[range.clone()];
            let close = whole.rfind('/').filter(|c| *c > 0).ok_or(NOWHERE)?;
            let set = &whole[close + 1..];
            let flags = Flags {
                ignore_case: set.contains('i'),
                multi_line: set.contains('m'),
                dot_all: set.contains('s'),
                ..Flags::default()
            };
            let inner = range.start + 1..range.start + close;
            let pattern = text[inner.clone()].to_owned();
            return Ok(source(pattern, flags, range.start, Written::Slashes(inner)));
        }
        let literal = tree.literal_at(kinds, self.at).ok_or(NOWHERE)?;
        let codec = self.codec.as_ref().ok_or(NOWHERE)?;
        let decoded = codec
            .decode(&text, literal.clone(), &embedded::default_placeholder)
            .map_err(|_| "Sorite cannot read this kind of string.")?;
        if !decoded.holes.is_empty() {
            return Err("This string is put together while the program runs.");
        }
        let region = EmbeddedRegion {
            host: decoded.map.host(),
            literal: literal.clone(),
            target: Target {
                language: ide_languages::LanguageId::new("regex"),
                dialect: None,
            },
            text: decoded.text.clone(),
            map: decoded.map,
            provenance: Provenance {
                source: RegionSource::Annotation,
                contributor: EXTENSION.into(),
                activation: 0,
                host_revision: self.revision,
            },
            depth: 0,
        };
        let start = literal.start;
        let written = Written::Literal {
            literal,
            region: Box::new(region),
        };
        Ok(source(decoded.text, Flags::default(), start, written))
    }
}

const FORMAT: u32 = 1;
/// Most test cases of a pattern.
pub const MAX_CASES: usize = 1000;

/// A pattern with its test cases, as a file holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    /// The format of the file; set when it is written.
    pub sorite_regex: u32,
    pub pattern: String,
    /// The letters that are on: `i`, `m`, `s`, `x` and `u`.
    pub flags: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub does_not_match: Vec<String>,
}

/// The flags with the letter of each.
fn letters(flags: &mut Flags) -> [(char, &mut bool); 5] {
    [
        ('i', &mut flags.ignore_case),
        ('m', &mut flags.multi_line),
        ('s', &mut flags.dot_all),
        ('x', &mut flags.extended),
        ('u', &mut flags.unicode),
    ]
}

impl Saved {
    pub fn set_flags(&mut self, mut flags: Flags) {
        let on = letters(&mut flags).into_iter().filter(|(_, on)| **on);
        self.flags = on.map(|(letter, _)| letter).collect();
    }

    /// The flags, or the letter that is none.
    ///
    /// # Errors
    ///
    /// The first letter that is no flag.
    pub fn read_flags(&self) -> Result<Flags, char> {
        let mut flags = Flags {
            unicode: false,
            ..Flags::default()
        };
        for letter in self.flags.chars() {
            let all = letters(&mut flags);
            let (_, on) = all.into_iter().find(|f| f.0 == letter).ok_or(letter)?;
            *on = true;
        }
        Ok(flags)
    }
}

#[derive(Debug, Default)]
pub(crate) struct RegexPlay {
    asked: Option<Arc<Question>>,
    answer: Option<Arc<Result<Answer, Mistake>>>,
    /// The question that the background has, and how to stop it.
    running: Option<(JobId, Arc<Question>, Arc<AtomicBool>)>,
    looking: Option<JobId>,
    source: Option<Arc<Source>>,
    /// Counts the patterns taken from a text, and why the last look found
    /// none.
    taken: u64,
    missed: Option<&'static str>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Regex Playground".into(),
        icon: Some("beaker".into()),
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// The change that makes `old` into `new`: what differs in the middle.
fn middle(old: &str, new: &str) -> (Range<usize>, String) {
    let common = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b)
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>()
    };
    let front = common(&mut old.chars(), &mut new.chars());
    let back = common(
        &mut old[front..].chars().rev(),
        &mut new[front..].chars().rev(),
    );
    (
        front..old.len() - back,
        new[front..new.len() - back].to_owned(),
    )
}

/// A pattern between slashes: a slash in it would end it.
fn slashed(pattern: &str) -> Result<String, String> {
    if pattern.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return Err("A regular expression between slashes has no line end.".into());
    }
    if pattern.is_empty() {
        // Two slashes begin a comment.
        return Ok("(?:)".into());
    }
    let (mut out, mut escaped, mut class) = (String::new(), false, false);
    for c in pattern.chars() {
        if c == '/' && !escaped && !class {
            out.push('\\');
        }
        match c {
            _ if escaped => {}
            '[' => class = true,
            ']' => class = false,
            _ => {}
        }
        escaped = c == '\\' && !escaped;
        out.push(c);
    }
    if escaped {
        return Err("The pattern ends in a single backslash.".into());
    }
    Ok(out)
}

impl Ide {
    /// Register the view and its commands while the extension is on, and
    /// forget everything when it goes.
    pub(crate) fn regex_play_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.regex_play_offered() {
            return;
        }
        if want {
            let command =
                |id, title| CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[]);
            let mut open = command(OPEN, "Open in Regex Playground");
            open.meta.menus.push(MenuLocation::EditorContext);
            for err in self.register_commands([command(SHOW, "Show Regex Playground"), open]) {
                debug_assert!(false, "Regex Playground command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Regex Playground view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for id in [SHOW, OPEN] {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
            self.clear_regex();
            let play = &mut self.regex_play;
            (play.source, play.missed, play.looking) = (None, None, None);
        }
    }

    fn regex_play_offered(&self) -> bool {
        self.presentation().view(VIEW).is_some()
    }

    /// Try a pattern. The last question counts: the one before is stopped.
    /// Does nothing while the extension is off.
    pub fn ask_regex(&mut self, question: Question) {
        if !self.regex_play_offered() || self.regex_play.asked.as_deref() == Some(&question) {
            return;
        }
        self.regex_play.asked = Some(Arc::new(question));
        self.regex_play.answer = None;
        self.stop_regex();
        self.regex_next();
    }

    /// Forget the question and its answer.
    pub fn clear_regex(&mut self) {
        self.regex_play.asked = None;
        self.regex_play.answer = None;
        self.stop_regex();
    }

    fn stop_regex(&self) {
        if let Some((job, _, stop)) = &self.regex_play.running {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(*job);
        }
    }

    /// The answer to the last question, once it is there.
    pub fn regex_answer(&self) -> Option<&Arc<Result<Answer, Mistake>>> {
        self.regex_play.answer.as_ref()
    }

    /// The question that the answer is for, or will be.
    pub fn regex_question(&self) -> Option<&Question> {
        self.regex_play.asked.as_deref()
    }

    fn regex_next(&mut self) {
        let state = &self.regex_play;
        let (None, None, Some(question)) = (&state.running, &state.answer, &state.asked) else {
            return;
        };
        let (question, stop) = (Arc::clone(question), Arc::new(AtomicBool::new(false)));
        let work = Work::Try(Arc::clone(&question), Arc::clone(&stop));
        match self.background.submit(Job::Regex(Box::new(work))) {
            Ok(job) => {
                self.jobs.insert(job, PendingJob::Regex);
                self.regex_play.running = Some((job, question, stop));
            }
            Err(_) => {
                let what = "Sorite is busy. Try again in a moment.".to_owned();
                self.regex_play.answer = Some(Arc::new(Err(Mistake { range: 0..0, what })));
            }
        }
    }

    /// Whether a character of a document stands in a string or a regular
    /// expression, as far as its colours say.
    pub fn may_be_regex(&self, doc: DocumentId, at: usize) -> bool {
        let Some(d) = self.documents.get(&doc) else {
            return false;
        };
        if !self.regex_play_offered() || d.syntax.is_none() {
            return false;
        }
        let line = d.text.char_to_line(at.min(d.text.len_chars()));
        let string = |class| matches!(class, HighlightClass::String | HighlightClass::Escape);
        // An annotated pattern has colours of its own.
        self.region_at(doc, at).is_some()
            || self
                .syntax_spans(doc, line..line + 1)
                .iter()
                .any(|(range, class)| string(*class) && range.start <= at && at <= range.end)
    }

    /// Look for the pattern at a character of a document: in a string, or
    /// between slashes in JavaScript. What is found is
    /// [`Ide::regex_source`], with a new [`Ide::regex_taken`].
    ///
    /// # Errors
    ///
    /// When there is nothing to look in.
    pub fn take_regex(&mut self, doc: DocumentId, at: usize) -> Result<(), String> {
        if !self.regex_play_offered() {
            return Err("The Regular expressions extension is off.".into());
        }
        let d = self.documents.get(&doc).ok_or("There is no open file.")?;
        let grammar = d.syntax.as_ref().ok_or(NOWHERE)?.grammar;
        let codec = self.literals_binding(doc).map(|(_, codec)| codec);
        let look = Look {
            doc,
            revision: d.revision().0,
            language: d.language.to_string(),
            grammar,
            at: d.text.char_to_byte(at.min(d.text.len_chars())),
            rope: d.text.rope().clone(),
            codec,
        };
        let work = Job::Regex(Box::new(Work::Look(look)));
        let job = self
            .background
            .submit(work)
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, PendingJob::Regex);
        self.regex_play.looking = Some(job);
        self.regex_play.missed = None;
        Ok(())
    }

    /// Where the pattern came from that was taken last.
    pub fn regex_source(&self) -> Option<&Arc<Source>> {
        self.regex_play.source.as_ref()
    }

    /// Counts the patterns that were taken.
    pub fn regex_taken(&self) -> u64 {
        self.regex_play.taken
    }

    /// Why the last look found nothing; said once.
    pub fn regex_missed(&mut self) -> Option<&'static str> {
        self.regex_play.missed.take()
    }

    /// The pattern in the playground belongs to no text any more.
    pub fn forget_regex_source(&mut self) {
        self.regex_play.source = None;
    }

    /// Put `pattern` where the taken one stands, written as its string is
    /// written, for review.
    ///
    /// # Errors
    ///
    /// When the text changed since, or the string cannot hold the pattern.
    pub fn regex_proposal(&self, pattern: &str) -> Result<EditProposal, String> {
        let source = self
            .regex_source()
            .ok_or("This pattern was not taken from a file.")?;
        let doc = self
            .documents
            .get(&source.doc)
            .ok_or("The file of this pattern is closed.")?;
        if doc.revision().0 != source.revision {
            return Err(
                "The file changed since the pattern was taken. Open it again there.".into(),
            );
        }
        if pattern == source.pattern {
            return Err("The pattern is as the file has it.".into());
        }
        let text = doc.text.text();
        let (range, new_text) = match &source.written {
            Written::Slashes(range) => (range.clone(), slashed(pattern)?),
            Written::Literal { literal, region } => {
                let (_, codec) = self
                    .literals_binding(doc.id)
                    .ok_or("The language of this file is off.")?;
                let host = HostLiteral {
                    text: &text,
                    revision: source.revision,
                    literal,
                    codec: &*codec,
                    placeholder: &embedded::default_placeholder,
                };
                // What did not change keeps its spelling where it can.
                let (part, by) = middle(&region.text, pattern);
                let whole = || {
                    embedded::edit_to_host(&host, region, 0..region.text.len(), pattern)
                        .map_err(|e| format!("Nothing was changed: {e}."))
                };
                embedded::edit_to_host(&host, region, part, &by).or_else(|_| whole())?
            }
        };
        let chars = doc.text.byte_to_char(range.start)..doc.text.byte_to_char(range.end);
        Ok(EditProposal {
            kind: ChangeKind::General,
            title: "Change Regular Expression".into(),
            source: ProposalSource::User,
            explanation: format!("Line {}", source.line + 1),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id: doc.id,
                    revision: doc.revision(),
                },
                edits: vec![TextChange {
                    range: ChangeRange::Chars(chars),
                    expected: Some(text[range].to_owned()),
                    new_text,
                }],
            }],
        })
    }

    /// Write a pattern and its test cases as a new document, which the
    /// person saves where they like.
    ///
    /// # Errors
    ///
    /// When there is no pattern.
    pub fn save_regex(&mut self, mut saved: Saved) -> Result<DocumentId, String> {
        if saved.pattern.is_empty() {
            return Err("There is no pattern to save.".into());
        }
        saved.sorite_regex = FORMAT;
        let text = toml::to_string(&saved).map_err(|e| e.to_string())?;
        Ok(self.new_untitled_as(&text, "toml"))
    }

    /// Read a pattern and its test cases from an open document.
    ///
    /// # Errors
    ///
    /// When the document is no such file, or holds too much.
    pub fn saved_regex(&self, doc: DocumentId) -> Result<Saved, String> {
        let d = self.documents.get(&doc).ok_or("There is no open file.")?;
        if d.text.len_bytes() > 4 * (play::MAX_TEXT + play::MAX_PATTERN) {
            return Err("This file is too large for a saved pattern.".into());
        }
        let saved: Saved = toml::from_str(&d.text.text())
            .map_err(|e| format!("This is no saved pattern: {}.", e.message()))?;
        if saved.sorite_regex != FORMAT {
            let found = saved.sorite_regex;
            return Err(format!(
                "This file has format {found}, and Sorite reads {FORMAT}."
            ));
        }
        if let Err(letter) = saved.read_flags() {
            return Err(format!("This file names a flag that is none: {letter}."));
        }
        if saved.matches.len() + saved.does_not_match.len() > MAX_CASES {
            return Err(format!("This file has more than {MAX_CASES} test cases."));
        }
        let mut cases = saved.matches.iter().chain(&saved.does_not_match);
        if cases.any(|c| c.contains(['\n', '\r'])) {
            return Err("A test case of this file has more than one line.".into());
        }
        Ok(saved)
    }

    pub(super) fn finish_regex(&mut self, outcome: Outcome) {
        let done = match outcome {
            Outcome::Regex(done) => *done,
            // Stopped before it began, or the lane failed.
            _ => Done::Tried(Err(Mistake {
                range: 0..0,
                what: "The search stopped before it had an answer.".to_owned(),
            })),
        };
        match done {
            Done::Found(found) => {
                // Turned off meanwhile.
                if self.regex_play.looking.take().is_none() {
                    return;
                }
                match found {
                    Ok(source) => {
                        self.regex_play.source = Some(Arc::new(source));
                        self.regex_play.taken += 1;
                    }
                    Err(why) => self.regex_play.missed = Some(why),
                }
            }
            Done::Tried(answer) => {
                let ran = self.regex_play.running.take();
                if ran.is_some_and(|(_, q, _)| Some(q) == self.regex_play.asked) {
                    self.regex_play.answer = Some(Arc::new(answer));
                }
                self.regex_next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_differs_is_written() {
        assert_eq!(middle("abc", "abXc"), (2..2, "X".into()));
        assert_eq!(middle("aa", "aaa"), (2..2, "a".into()));
        assert_eq!(middle("é-", "è-"), (0..2, "è".into()));
        assert_eq!(middle("a", ""), (0..1, String::new()));
    }

    #[test]
    fn a_slash_does_not_end_the_pattern() {
        assert_eq!(slashed("a/b").unwrap(), "a\\/b");
        assert_eq!(slashed(r"a\/[/]\\/").unwrap(), r"a\/[/]\\\/");
        assert_eq!(slashed("").unwrap(), "(?:)");
        assert!(slashed("a\nb").is_err() && slashed("a\\").is_err());
    }
}
