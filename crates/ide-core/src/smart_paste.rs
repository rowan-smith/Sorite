//! Smart Paste (`sorite.smart-paste`, P4E-051): what the clipboard holds,
//! written the way a place needs it. The window hands the text over when
//! the person pastes; it is never read, kept, logged or sent from here. The
//! ways are worked out on the background lanes and shown before one is
//! chosen. Strings are written by their language's own literals (ADR 0096),
//! and structured data by Data Tools.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use ide_data_tools::convert::Format;
use ide_data_tools::encode::{Encoding, encode};
use ide_extensions::settings::SettingData;
use ide_languages::embedded::{self, LiteralCodec};
use ide_languages::syntax::{GrammarId, HighlightClass, SyntaxTree};
use ide_text::{Edit, EditCommand, EditGroupHint, IndentUnit, Rope, Selection, SelectionSet};

use super::{Ide, PendingJob, data_tools};
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandContext, CommandDescriptor, CommandSource, MenuLocation};
use crate::documents::DocumentId;

pub const EXTENSION: &str = "sorite.smart-paste";
pub const PASTE: &str = "sorite.smart-paste.pasteSpecial";
const COMMAND_OWNER: &str = "sorite.smart-paste";

/// Largest text that is written in another way, in bytes.
pub const MAX_TEXT: usize = 1024 * 1024;
/// Most carets that are written for one by one.
const MAX_CARETS: usize = 200;
/// Most bytes that all carets get together.
const MAX_WRITTEN: usize = 16 * 1024 * 1024;

/// One way to paste.
#[derive(Clone, PartialEq, Eq)]
pub struct Way {
    pub name: String,
    /// What the text does not say any more, written like this.
    pub notes: Vec<String>,
    /// For each caret, first to last. One text is for all of them.
    texts: Vec<String>,
}

impl Way {
    /// What the first caret gets.
    pub fn text(&self) -> &str {
        self.texts.first().map_or("", String::as_str)
    }
}

impl fmt::Debug for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Way").field(&self.name).finish()
    }
}

/// The ways to paste one text at the carets of a document.
#[derive(Clone, PartialEq, Eq)]
pub struct Ways {
    pub doc: DocumentId,
    revision: u64,
    /// First to last, with the place of the one that was set last.
    carets: Vec<Selection>,
    primary: usize,
    /// The blanks before the first caret, when there is nothing else.
    pub before: String,
    pub ways: Vec<Way>,
    /// What was not possible, and why.
    pub missing: Vec<String>,
}

/// The clipboard can hold a secret.
impl fmt::Debug for Ways {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.ways.iter().map(|way| way.name.as_str()).collect();
        f.debug_struct("Ways")
            .field("ways", &names)
            .finish_non_exhaustive()
    }
}

/// What the background is given.
pub(crate) struct Work {
    doc: DocumentId,
    revision: u64,
    language: String,
    grammar: Option<GrammarId>,
    codec: Option<Arc<dyn LiteralCodec>>,
    unit: IndentUnit,
    rope: Rope,
    carets: Vec<Selection>,
    primary: usize,
    text: String,
}

impl fmt::Debug for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub(crate) struct SmartPaste {
    on: bool,
    asked: Option<JobId>,
    ways: Option<Arc<Ways>>,
}

/// The blanks that a line begins with.
fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The indentation that the block had where it was copied. The first line
/// is often copied without its own, so the others decide; where they stand
/// deeper than it, only a line that closes the block tells how much of
/// that is the block's own shape.
fn base<'a>(lines: &[&'a str]) -> &'a str {
    let filled = || {
        lines
            .iter()
            .copied()
            .filter(|line: &&str| !line.trim().is_empty())
    };
    let common = |all: &mut dyn Iterator<Item = &'a str>| -> Option<&'a str> {
        let first = indent_of(all.next()?);
        Some(all.fold(first, |common, line| {
            let same = common
                .bytes()
                .zip(indent_of(line).bytes())
                .take_while(|(a, b)| a == b)
                .count();
            &common[..same]
        }))
    };
    let Some(first) = filled().next() else {
        return "";
    };
    if !indent_of(first).is_empty() || first != lines[0] {
        return common(&mut filled()).unwrap_or("");
    }
    let closes = |line: &&str| {
        let rest = line.trim_start();
        rest.starts_with(['}', ')', ']']) || rest.starts_with("</") || rest == "end"
    };
    match filled().next_back().filter(closes) {
        // `    }` after `fn a() {`: the block stood at the brace.
        Some(last) => common(&mut filled().skip(1))
            .filter(|common| *common == indent_of(last))
            .unwrap_or(""),
        None => "",
    }
}

/// `text` with the indentation of a place: its own shape stays, in steps of
/// `unit`. The first line goes where the caret is, so it gets none. `None`
/// when that changes nothing.
pub fn reindent(text: &str, here: &str, unit: IndentUnit) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let base = base(&lines);
    let from = step_of(&lines, base);
    let step = unit.text();
    let mut out = String::with_capacity(text.len());
    for (number, line) in lines.iter().enumerate() {
        if number > 0 {
            out.push('\n');
        }
        // A blank line stays without blanks; the end of the text goes on
        // where the line of the caret does.
        let last = number + 1 == lines.len();
        if line.trim().is_empty() && !last {
            continue;
        }
        let line = line.strip_prefix(base).unwrap_or(line);
        let own = indent_of(line);
        if number > 0 && !(last && line.is_empty()) {
            out.push_str(here);
        }
        match steps(own, from) {
            Some((deep, rest)) if from.is_some_and(|from| from != unit) => {
                out.push_str(&step.repeat(deep));
                out.push_str(&" ".repeat(rest));
            }
            _ => out.push_str(own),
        }
        out.push_str(&line[own.len()..]);
    }
    (out != text).then_some(out)
}

/// The step that a text is indented by. A few lines are too few to count,
/// so their smallest indentation tells, when it is a usual one.
fn step_of(lines: &[&str], base: &str) -> Option<IndentUnit> {
    if let Some(unit) = ide_text::detect_indent(lines.iter().copied()) {
        return Some(unit);
    }
    let own = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| indent_of(line.strip_prefix(base).unwrap_or(line)))
        .filter(|own| !own.is_empty());
    let least = own.min_by_key(|own| own.len())?;
    match least.len() {
        _ if least.starts_with('\t') => Some(IndentUnit::Tab),
        width @ (2 | 4 | 8) => Some(IndentUnit::Spaces(width as u8)),
        _ => None,
    }
}

/// Whether a literal is one between single or double quotes, on one line.
fn is_plain(literal: &str) -> bool {
    let quoted = literal.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    quoted.starts_with(['"', '\''])
        && !quoted.starts_with("\"\"\"")
        && !quoted.starts_with("'''")
        && !quoted.contains('\n')
}

/// How many steps of `from` an indentation is, and the blanks that are
/// left. `None` when it mixes both kinds.
fn steps(own: &str, from: Option<IndentUnit>) -> Option<(usize, usize)> {
    let tabs = own.bytes().take_while(|b| *b == b'\t').count();
    let blanks = own.len() - tabs;
    if own[tabs..].contains('\t') {
        return None;
    }
    match from? {
        IndentUnit::Tab => Some((tabs, blanks)),
        IndentUnit::Spaces(width) if tabs == 0 => {
            let width = usize::from(width.max(1));
            Some((blanks / width, blanks % width))
        }
        IndentUnit::Spaces(_) => None,
    }
}

/// A string where it stands.
struct Inside {
    /// Of the document, in bytes, with its quotes.
    literal: Range<usize>,
}

impl Work {
    pub(crate) fn run(self) -> Ways {
        let mut ways = Vec::new();
        let mut missing = Vec::new();
        let inside = self.inside();
        if inside.iter().all(Option::is_some) && !inside.is_empty() {
            match self.each(|at| self.escaped(at, inside[at].as_ref())) {
                Ok(texts) => ways.push(way("Escaped for This String", texts)),
                Err(why) => missing.push(why),
            }
        } else {
            self.beside_strings(&mut ways, &mut missing);
        }
        // What changes nothing is no way of its own.
        ways.retain(|way| way.texts.iter().any(|text| *text != self.text) || !way.notes.is_empty());
        ways.push(way("As It Is", vec![self.text.clone()]));
        let first = self.carets.first().map_or(0, Selection::start);
        let line = self.rope.line_to_char(self.rope.char_to_line(first));
        let before = self.rope.slice(line..first).to_string();
        Ways {
            doc: self.doc,
            revision: self.revision,
            carets: self.carets,
            primary: self.primary,
            before: if before.trim().is_empty() {
                before
            } else {
                String::new()
            },
            ways,
            missing,
        }
    }

    fn each(&self, one: impl Fn(usize) -> Result<String, String>) -> Result<Vec<String>, String> {
        let mut all = Vec::with_capacity(self.carets.len());
        let mut size = 0;
        for at in 0..self.carets.len() {
            let text = one(at)?;
            size += text.len();
            if size > MAX_WRITTEN {
                return Err("This is too much text for so many carets.".into());
            }
            all.push(text);
        }
        Ok(all)
    }

    /// The strings that the carets stand in.
    fn inside(&self) -> Vec<Option<Inside>> {
        let kinds: &[&str] = match (&self.codec, self.language.as_str()) {
            (Some(codec), _) => codec.literal_kinds(),
            (None, "json" | "jsonc") => &["string"],
            _ => &[],
        };
        let tree = self
            .grammar
            .filter(|_| !kinds.is_empty())
            .and_then(|grammar| SyntaxTree::new(grammar).ok())
            .and_then(|mut tree| tree.parse(&self.rope).then_some(tree));
        let find = |caret: &Selection| {
            let bytes = self.rope.char_to_byte(caret.start())..self.rope.char_to_byte(caret.end());
            let literal = tree.as_ref()?.literal_at(kinds, bytes.start)?;
            // Beside its quotes is not in it.
            (literal.start < bytes.start && bytes.end < literal.end).then_some(Inside { literal })
        };
        self.carets.iter().map(find).collect()
    }

    fn spelled(&self, literal: &str) -> Result<String, String> {
        match &self.codec {
            Some(codec) => {
                let text = codec
                    .encode(literal, 0..literal.len(), &self.text)
                    .map_err(|why| format!("This string cannot hold the text: {why}."))?;
                // Rust takes a line break as it is, which would pull the
                // string over lines. Whether the escape means the same is
                // seen when the string is read again.
                Ok(if is_plain(literal) {
                    text.replace('\n', "\\n")
                } else {
                    text
                })
            }
            None => Ok(encode(&self.text, Encoding::JsonText)),
        }
    }

    /// What the program has of a literal.
    fn meaning(&self, literal: &str) -> Option<String> {
        match &self.codec {
            Some(codec) => codec
                .decode(literal, 0..literal.len(), &embedded::default_placeholder)
                .ok()
                .map(|decoded| decoded.text),
            None => serde_json::from_str(literal).ok(),
        }
    }

    /// The text as the string at a caret writes it. The string is read
    /// again with it, and has to say what it said before and the text.
    fn escaped(&self, at: usize, inside: Option<&Inside>) -> Result<String, String> {
        const BROKEN: &str = "The text cannot be escaped at this place of the string.";
        let literal = &inside.ok_or(BROKEN)?.literal;
        let caret = &self.carets[at];
        let whole = self.rope.byte_slice(literal.clone()).to_string();
        let start = self.rope.char_to_byte(caret.start()) - literal.start;
        let end = self.rope.char_to_byte(caret.end()) - literal.start;
        let text = self.spelled(&whole)?;
        let without = format!("{}{}", &whole[..start], &whole[end..]);
        let with = format!("{}{text}{}", &whole[..start], &whole[end..]);
        let (before, after) = (self.meaning(&without), self.meaning(&with));
        let (Some(before), Some(after)) = (before, after) else {
            return Err(BROKEN.into());
        };
        if inserted(&before, &after, &self.text) {
            Ok(text)
        } else {
            Err(BROKEN.into())
        }
    }

    fn here(&self, at: usize) -> String {
        let caret = self.carets[at].start();
        let line = self.rope.line_to_char(self.rope.char_to_line(caret));
        let before = self.rope.slice(line..caret).chars();
        before.take_while(|c| *c == ' ' || *c == '\t').collect()
    }

    /// Where the carets stand in the text of a program or of data.
    fn beside_strings(&self, ways: &mut Vec<Way>, missing: &mut Vec<String>) {
        let indented = |text: &str| {
            self.each(|at| {
                let fit = reindent(text, &self.here(at), self.unit);
                Ok(fit.unwrap_or_else(|| text.to_owned()))
            })
        };
        let to = match self.language.as_str() {
            "json" | "jsonc" => Some(Format::Json),
            "yaml" => Some(Format::Yaml),
            "toml" => Some(Format::Toml),
            _ => None,
        };
        if let Some(to) = to {
            match data_tools::converted(&self.text, to) {
                Ok(Some((text, notes))) => {
                    let text = text.trim_end_matches('\n');
                    let texts = if to == Format::Toml {
                        Ok(vec![text.to_owned()])
                    } else {
                        indented(text)
                    };
                    match texts {
                        Ok(texts) => ways.push(Way {
                            name: format!("As {}", to.called()),
                            notes,
                            texts,
                        }),
                        Err(why) => missing.push(why),
                    }
                }
                Ok(None) => {}
                Err(why) => missing.push(format!("Not as {}: {why}", to.called())),
            }
        }
        match indented(&self.text) {
            Ok(texts) => ways.push(way("With the Indentation Here", texts)),
            Err(why) => missing.push(why),
        }
        if matches!(self.language.as_str(), "html" | "xml" | "vue" | "svelte") {
            let text = encode(&self.text, Encoding::Html);
            ways.push(way("Escaped for Markup", vec![text]));
        }
        let json = self.codec.is_none() && matches!(self.language.as_str(), "json" | "jsonc");
        if self.codec.is_some() || json {
            // Read again, as the one in a string is.
            let new = self.spelled("\"\"").map(|text| format!("\"{text}\""));
            match new {
                Ok(new) if self.meaning(&new).as_deref() == Some(&*self.text) => {
                    ways.push(way("As a New String", vec![new]));
                }
                _ => missing.push("This language cannot write the text as one string.".into()),
            }
        }
    }
}

fn way(name: &str, texts: Vec<String>) -> Way {
    Way {
        name: name.into(),
        notes: Vec::new(),
        texts,
    }
}

/// Whether `after` is `before` with `text` put in at one place.
fn inserted(before: &str, after: &str, text: &str) -> bool {
    if after.len() != before.len() + text.len() {
        return false;
    }
    let same = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let end = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (before, after, text) = (before.as_bytes(), after.as_bytes(), text.as_bytes());
    (before.len() - end.min(before.len())..=same)
        .any(|at| after[at..at + text.len()] == *text && after[at + text.len()..] == before[at..])
}

impl Ide {
    /// Register the command while the extension is on.
    pub(crate) fn smart_paste_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.smart_paste.on {
            return;
        }
        if want {
            let when = [CommandContext::Editor];
            let mut paste =
                CommandDescriptor::frontend(COMMAND_OWNER, PASTE, "Paste Special…", "Edit", &when);
            paste = paste.with_default_shortcut("Ctrl+Shift+V");
            paste.meta.menus.push(MenuLocation::EditorContext);
            for err in self.register_commands([paste]) {
                debug_assert!(false, "Smart Paste command: {err}");
            }
        } else {
            self.unregister_command(PASTE, &CommandSource::Frontend(COMMAND_OWNER.into()));
        }
        self.smart_paste = SmartPaste {
            on: want,
            ..SmartPaste::default()
        };
    }

    /// Work out the ways to paste `text` at the carets of a document. The
    /// answer is [`Ide::paste_ways`]; the last question counts.
    ///
    /// # Errors
    ///
    /// When nothing can be pasted there.
    pub fn ask_paste(&mut self, doc: DocumentId, text: String) -> Result<(), String> {
        self.forget_paste();
        if !self.smart_paste.on {
            return Err("The Smart Paste extension is off.".into());
        }
        let d = self.documents.get(&doc).ok_or("There is no open file.")?;
        if self.is_read_only(doc) {
            return Err("This file cannot be changed.".into());
        }
        if text.is_empty() {
            return Err("There is no text in the clipboard.".into());
        }
        if text.len() > MAX_TEXT {
            return Err("The clipboard has more than 1 MiB. Paste it as it is.".into());
        }
        let set = SelectionSet::new(d.selection, d.secondary_selections.clone())
            .clamped(d.text.len_chars())
            .normalized();
        let (carets, primary) = set.ordered();
        if carets.len() > MAX_CARETS {
            return Err(format!("There are more than {MAX_CARETS} carets."));
        }
        let work = Work {
            doc,
            revision: d.revision().0,
            language: d.language.to_string(),
            grammar: d.syntax.as_ref().map(|s| s.grammar),
            codec: self.literals_binding(doc).map(|(_, codec)| codec),
            unit: self.indent_unit_of(doc),
            rope: d.text.rope().clone(),
            carets,
            primary,
            text,
        };
        let job = self
            .background
            .submit(Job::Paste(Box::new(work)))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, PendingJob::Paste);
        self.smart_paste.asked = Some(job);
        Ok(())
    }

    /// The ways to paste that were asked for last, once they are there.
    pub fn paste_ways(&self) -> Option<&Arc<Ways>> {
        self.smart_paste.ways.as_ref()
    }

    /// Forget the text of the clipboard.
    pub fn forget_paste(&mut self) {
        if let Some(job) = self.smart_paste.asked.take() {
            self.background.cancel(job);
        }
        self.smart_paste.ways = None;
    }

    pub(super) fn finish_paste(&mut self, job: JobId, outcome: Outcome) {
        if self.smart_paste.asked != Some(job) {
            return;
        }
        self.smart_paste.asked = None;
        match outcome {
            Outcome::Paste(ways) => self.smart_paste.ways = Some(Arc::new(*ways)),
            _ => self.notices.push(crate::Notice::Warning(
                "The text could not be pasted.".into(),
            )),
        }
    }

    /// Paste the way number `index`, as one step for all carets.
    ///
    /// # Errors
    ///
    /// When the file changed since the ways were worked out.
    pub fn paste_way(&mut self, index: usize) -> Result<(), String> {
        let ways = self.smart_paste.ways.take().ok_or("Nothing to paste.")?;
        let way = ways.ways.get(index).ok_or("Nothing to paste.")?;
        let current = self.documents.get(&ways.doc).map(|d| d.revision().0);
        if current != Some(ways.revision) {
            return Err("The file changed meanwhile. Paste again.".into());
        }
        self.write_each(ways.doc, &ways.carets, ways.primary, &way.texts)
    }

    /// An ordinary paste. With the setting for it, several lines at the
    /// beginning of a line take the indentation of that place.
    pub fn paste(&mut self, doc: DocumentId, text: String) {
        if let Some((carets, primary, texts)) = self.adapted(doc, &text) {
            match self.write_each(doc, &carets, primary, &texts) {
                Ok(()) => return,
                Err(why) => self.notices.push(crate::Notice::Error(why)),
            }
        }
        self.edit(doc, EditCommand::Insert(text));
    }

    #[allow(clippy::type_complexity)]
    fn adapted(&self, doc: DocumentId, text: &str) -> Option<(Vec<Selection>, usize, Vec<String>)> {
        if !self.smart_paste.on || !text.contains('\n') || text.len() > MAX_TEXT {
            return None;
        }
        let d = self
            .documents
            .get(&doc)
            .filter(|_| !self.is_read_only(doc))?;
        let set = self.extension_setting(EXTENSION, "adapt", Some(d.language.as_str()));
        if !matches!(set.map(|set| set.value), Some(SettingData::Bool(true))) {
            return None;
        }
        let set = SelectionSet::new(d.selection, d.secondary_selections.clone()).normalized();
        let (carets, primary) = set.ordered();
        if carets.len() > MAX_CARETS || carets.len() * text.len() > MAX_WRITTEN {
            return None;
        }
        let unit = self.indent_unit_of(doc);
        let mut texts = Vec::with_capacity(carets.len());
        for caret in &carets {
            let line = d.text.char_to_line(caret.start());
            let here = d
                .text
                .slice_to_string(d.text.line_to_char(line)..caret.start());
            // After other text, and in a string of several lines, the
            // blanks may mean something.
            if !here.trim_start_matches([' ', '\t']).is_empty() || self.in_string(doc, caret) {
                return None;
            }
            let fit = reindent(text, &here, unit);
            texts.push(fit.unwrap_or_else(|| text.to_owned()));
        }
        Some((carets, primary, texts))
    }

    /// Whether a caret is in a string, as far as the colours say. Yes
    /// where they are not known yet: then nothing is changed.
    fn in_string(&self, doc: DocumentId, caret: &Selection) -> bool {
        let Some(d) = self.documents.get(&doc) else {
            return true;
        };
        if let Some(syntax) = d.syntax.as_ref().filter(|syntax| syntax.failed.is_none()) {
            let at = d.text.char_to_byte(caret.start());
            let known = syntax.highlights.as_ref();
            if !known.is_some_and(|known| known.window.start <= at && at <= known.window.end) {
                return true;
            }
        }
        let line = d.text.char_to_line(caret.start());
        self.syntax_spans(doc, line..line + 1)
            .iter()
            .any(|(range, class)| {
                matches!(class, HighlightClass::String | HighlightClass::Escape)
                    && range.start <= caret.start()
                    && caret.start() < range.end
            })
    }

    /// Put a text at each caret, as one step that undo takes back.
    fn write_each(
        &mut self,
        doc: DocumentId,
        carets: &[Selection],
        primary: usize,
        texts: &[String],
    ) -> Result<(), String> {
        let d = self.documents.get_mut(&doc).ok_or("The file is closed.")?;
        let text = |at: usize| texts.get(at).or(texts.first()).map_or("", String::as_str);
        let added: usize = (0..carets.len()).map(|at| text(at).len()).sum();
        if d.text.len_bytes() + added > ide_text::MAX_DOCUMENT_BYTES {
            return Err("The file would become too large.".into());
        }
        let mut after = Vec::with_capacity(carets.len());
        let (mut came, mut went) = (0, 0);
        for (at, caret) in carets.iter().enumerate() {
            came += text(at).chars().count();
            after.push(Selection::caret(caret.start() - went + came));
            went += caret.end() - caret.start();
        }
        // From the last, so that the places before it stay.
        let edits = carets
            .iter()
            .enumerate()
            .rev()
            .map(|(at, caret)| Edit::replace(caret.range(), text(at)))
            .collect();
        let set = |mut all: Vec<Selection>| {
            let first = all.remove(primary);
            SelectionSet::new(first, all)
        };
        let after = set(after);
        let changes = d
            .text
            .apply_set(
                edits,
                set(carets.to_vec()),
                after.clone(),
                EditGroupHint::Standalone,
            )
            .map_err(|why| format!("Nothing was pasted: {why}"))?;
        d.selection = after.primary;
        d.preferred_column = None;
        self.after_changes(doc, &changes);
        self.set_secondary_selections(doc, after.secondary);
        self.semantics_caret_moved(doc);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOUR: IndentUnit = IndentUnit::Spaces(4);

    fn fit(text: &str, here: &str, unit: IndentUnit) -> String {
        reindent(text, here, unit).unwrap_or_else(|| text.into())
    }

    #[test]
    fn a_block_takes_the_indentation_of_its_place() {
        let whole = "        if a {\n            b();\n\n        }\n";
        let want = "if a {\n        b();\n\n    }\n";
        assert_eq!(fit(whole, "    ", FOUR), want);
        // The first line is often copied without its blanks.
        assert_eq!(fit(whole.trim_start(), "    ", FOUR), want);
        assert_eq!(reindent("one line", "    ", FOUR), None);
        assert_eq!(reindent("a\nb", "", FOUR), None);
    }

    #[test]
    fn a_shape_that_cannot_be_told_from_an_indentation_stays() {
        let python = "if a:\n    b()\n";
        assert_eq!(fit(python, "", FOUR), python);
        assert_eq!(fit(python, "    ", FOUR), "if a:\n        b()\n");
        // A blank first line: the others begin at a line of their own.
        assert_eq!(fit("\n    a\n        b", "", FOUR), "\na\n    b");
    }

    #[test]
    fn steps_become_those_of_the_file() {
        let two = "a {\n  b {\n    c\n  }\n}";
        assert_eq!(fit(two, "", IndentUnit::Tab), "a {\n\tb {\n\t\tc\n\t}\n}");
        assert_eq!(fit(two, "", FOUR), "a {\n    b {\n        c\n    }\n}");
        let tabs = "a {\n\tb {\n\t\tc\n\t}\n}";
        assert_eq!(
            fit(tabs, "  ", IndentUnit::Spaces(2)),
            "a {\n    b {\n      c\n    }\n  }"
        );
        // What lines up with something above keeps its blanks.
        let lined = "f(a,\n  b) {\n  c\n    d\n}";
        assert_eq!(fit(lined, "", IndentUnit::Spaces(2)), lined);
    }

    #[test]
    fn a_text_is_found_where_it_was_put() {
        assert!(inserted("ab", "axb", "x"));
        assert!(inserted("aa", "aaa", "a"));
        assert!(inserted("", "x", "x"));
        assert!(!inserted("ab", "ayb", "x"));
        assert!(!inserted("ab", "xabb", "x"));
        assert!(!inserted("ab", "ab", "x"));
    }
}
