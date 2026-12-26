//! Project files in agent runs (AW-015, ADR 0115 amendment): what the
//! person may choose for one run, the review before anything is sent, and
//! the check before each request.
//!
//! Test builds only until the owner turns it on ([`RUN_FILES_AVAILABLE`]).
//! The text itself lives in the run ([`ide_ai::run_guidance`]).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ide_ai::agent::AgentStartRequest;
use ide_ai::host::{ContextItem, HostError};
use ide_ai::run_guidance::{RunFile, RunGuidance};

use super::formats::{self, GuidanceFormat, GuidanceKind};
use super::{MAX_BODY_BYTES, digest, too_large};
use crate::Ide;

/// Whether agent runs take project files in this build: only one compiled
/// for tests. A compile-time fact, like the agent build permission.
pub const RUN_FILES_AVAILABLE: bool = crate::access::AGENT_TEST_BUILD;

/// Lines longer than this are named in the review: their end is easy to
/// miss.
const LONG_LINE: usize = 1_000;
/// Most findings listed for one file.
const MAX_FINDINGS: usize = 20;

/// One file as the review shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewedFile {
    pub path: PathBuf,
    pub name: String,
    pub kind: String,
    /// What it applies to, in words.
    pub applies_to: String,
    pub digest: String,
    /// Whether version control has this text, in words.
    pub revision: String,
    /// Bytes and tokens (an estimate) in one request.
    pub bytes: usize,
    pub tokens: u64,
    pub findings: Vec<String>,
    /// The person reviewed this very text before.
    pub reviewed_before: bool,
    /// The file as it is sent, with characters nobody can see written out.
    pub shown: String,
}

/// What the person approves before a run with files sends anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReview {
    /// Names exactly this request: approving it approves nothing else.
    pub approval: String,
    pub destination: String,
    pub files: Vec<ReviewedFile>,
    /// Tokens of the files in one request, and in every request the run may
    /// make (estimates).
    pub tokens: u64,
    pub requests: u32,
    /// The whole first request as it is sent, hidden characters written out.
    pub request: String,
}

impl RunReview {
    /// What the files cost over the whole run at most.
    pub fn tokens_over_run(&self) -> u64 {
        self.tokens.saturating_mul(u64::from(self.requests))
    }
}

/// A character a reader does not see, by name.
fn hidden(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{61c}' => {
            "changes the direction of text"
        }
        '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{2064}' | '\u{feff}' | '\u{ad}' | '\u{180e}' => {
            "has no width"
        }
        '\u{e0000}'..='\u{e007f}' => "is an invisible tag character",
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' => "is an invisible variation mark",
        '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{2800}' => "looks like a space",
        '\n' | '\t' => return None,
        '\u{2028}' | '\u{2029}' => "breaks the line",
        c if c.is_control() => "is a control character",
        c if ide_contracts::invisible(c) => "is invisible or changes how others are shown",
        '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}' => "has no agreed meaning",
        _ => return None,
    })
}

/// `text` with every hidden character written out, and what was found.
fn reveal(text: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut findings = Vec::new();
    let mut more = 0usize;
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            out.push('\n');
        }
        // A carriage return right before the line's end is how it ends.
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut first: Option<(char, &'static str)> = None;
        let mut count = 0usize;
        for c in line.chars() {
            if let Some(what) = hidden(c) {
                first.get_or_insert((c, what));
                count += 1;
                let _ = write!(out, "[U+{:04X}]", u32::from(c));
            } else {
                out.push(c);
            }
        }
        let long = line.chars().count();
        let found = [
            first.map(|(c, what)| {
                let others = match count {
                    1 => String::new(),
                    n => format!(", and {} more hidden characters", n - 1),
                };
                format!(
                    "Line {}: U+{:04X} {what}{others}. It is written out below.",
                    at + 1,
                    u32::from(c)
                )
            }),
            (long > LONG_LINE).then(|| {
                format!(
                    "Line {} is {long} characters long. Read it to its end.",
                    at + 1
                )
            }),
        ];
        for finding in found.into_iter().flatten() {
            if findings.len() < MAX_FINDINGS {
                findings.push(finding);
            } else {
                more += 1;
            }
        }
    }
    if more > 0 {
        findings.push(format!("{more} more lines like these."));
    }
    (out, findings)
}

/// How a kind is named to the model and in the review.
fn kind_word(kind: GuidanceKind) -> &'static str {
    match kind {
        GuidanceKind::Agent => "agent definition",
        GuidanceKind::Skill => "skill",
        GuidanceKind::Instructions => "instructions",
    }
}

/// A file of the open folders that a run may carry now.
struct Source {
    item: ContextItem,
    format: GuidanceFormat,
    scope: String,
    name: String,
}

impl Ide {
    /// Read `path` for a run, by the same rules as every other text that is
    /// shared: an open folder, no links, sharing, exclusions. Files of the
    /// personal folders are refused wherever they lie.
    fn run_source(&self, path: &Path) -> Result<Source, HostError> {
        if !RUN_FILES_AVAILABLE {
            return Err(HostError::Unavailable(
                "project files in agent runs are not available in this build".into(),
            ));
        }
        self.not_personal(path)?;
        let relative = self
            .relative_in_root(path)
            .ok_or_else(|| HostError::Unavailable("outside the open folders".into()))?;
        let parts: Vec<&str> = relative.split('/').collect();
        let (format, scope) = formats::recognise(&parts).ok_or_else(|| {
            HostError::Unavailable("not instructions, a skill or an agent definition".into())
        })?;
        let scope = parts[..scope].join("/");
        let item = self.file_context(path)?;
        if item.text.len() > MAX_BODY_BYTES {
            return Err(HostError::Unavailable(too_large()));
        }
        let shown = self.relative_display(path).unwrap_or(relative);
        Ok(Source {
            item,
            format,
            scope,
            name: shown,
        })
    }

    /// The digest of the text `path` has now, or why a run may not carry it.
    pub(crate) fn run_file_digest(&self, path: &Path) -> Result<String, HostError> {
        self.run_source(path).map(|s| digest(&s.item.text))
    }

    fn run_file(&self, path: &Path) -> Result<(RunFile, GuidanceKind), String> {
        let named = |e: HostError| format!("{} cannot go with the run: {e}", path.display());
        let source = self.run_source(path).map_err(named)?;
        let kind = source.format.kind();
        Ok((
            RunFile::new(
                path.to_path_buf(),
                source.name,
                kind_word(kind),
                source.scope,
                digest(&source.item.text),
                &source.item.text,
            ),
            kind,
        ))
    }

    /// The files the person ticked, read now. At most one agent definition.
    pub(crate) fn run_guidance(&self, files: &[PathBuf]) -> Result<RunGuidance, String> {
        // Refused before anything is read.
        if files.len() > ide_ai::run_guidance::MAX_RUN_FILES {
            return Err(format!(
                "at most {} files can go with a run",
                ide_ai::run_guidance::MAX_RUN_FILES
            ));
        }
        let mut held = Vec::new();
        let mut definitions = 0;
        for path in files {
            let (file, kind) = self.run_file(path)?;
            definitions += usize::from(kind == GuidanceKind::Agent);
            if definitions > 1 {
                return Err("a run takes at most one agent definition".into());
            }
            held.push(file);
        }
        RunGuidance::new(held)
    }

    fn reviewed(&self, file: &RunFile) -> ReviewedFile {
        use ide_vcs::model::Change;
        let framed = file.framed();
        let (shown, mut findings) = reveal(&framed);
        if file.redactions() > 0 {
            findings.push(format!(
                "{} that look like secrets are replaced before the text is sent.",
                match file.redactions() {
                    1 => "1 value".to_owned(),
                    n => format!("{n} values"),
                }
            ));
        }
        let unsaved = self
            .editor_documents()
            .any(|d| d.path == file.path && d.is_dirty());
        let mut revision = match self.vcs_path_status(&file.path).map(|s| s.change) {
            None if self.vcs_owner(&file.path).is_none() => "Not under version control".to_owned(),
            None => "Committed".to_owned(),
            Some(Change::Untracked) => "New: version control does not have it yet".to_owned(),
            Some(_) => "Changed since the last commit".to_owned(),
        };
        if unsaved {
            revision.push_str(", with your unsaved edits");
        }
        ReviewedFile {
            path: file.path.clone(),
            name: file.name.clone(),
            kind: file.kind.clone(),
            applies_to: if file.scope.is_empty() {
                "the whole folder".into()
            } else {
                format!("{} and below", file.scope)
            },
            digest: file.digest.clone(),
            revision,
            bytes: framed.len(),
            tokens: file.tokens(),
            findings,
            // What was approved for a run before, the AI session adds.
            reviewed_before: self
                .guidance_choices()
                .iter()
                .any(|c| c.path == file.path && c.digest == file.digest),
            shown,
        }
    }

    /// The review of a run that is ready to start.
    pub(crate) fn run_review(&self, start: &AgentStartRequest) -> RunReview {
        let prepared = start.prepared();
        let destination = prepared.destination();
        let mut files: Vec<ReviewedFile> = start
            .guidance()
            .files()
            .iter()
            .map(|f| self.reviewed(f))
            .collect();
        // Which of them can be true at once is for the person to judge;
        // that several speak about the same folder is a fact.
        let instructions: Vec<(String, String)> = start
            .guidance()
            .files()
            .iter()
            .filter(|f| f.kind == kind_word(GuidanceKind::Instructions))
            .map(|f| (f.name.clone(), f.scope.clone()))
            .collect();
        for file in &mut files {
            let Some((_, scope)) = instructions.iter().find(|(name, _)| *name == file.name) else {
                continue;
            };
            let also: Vec<&str> = instructions
                .iter()
                .filter(|(name, other)| {
                    *name != file.name && Path::new(scope).starts_with(Path::new(other))
                })
                .map(|(name, _)| name.as_str())
                .collect();
            if !also.is_empty() {
                file.findings.push(format!(
                    "{} also applies here. Where they disagree, the model decides which one it follows.",
                    also.join(", ")
                ));
            }
        }
        let mut request = String::new();
        if let Some(system) = &prepared.request.system {
            let _ = write!(request, "Sorite's instructions:\n{system}\n\n");
        }
        for message in &prepared.request.messages {
            let _ = writeln!(request, "{}", message.content);
        }
        let bound = format!("{destination}\0{}", prepared.body);
        RunReview {
            approval: digest(&bound),
            destination,
            files,
            tokens: start.guidance().tokens(),
            requests: start.limits().max_iterations.saturating_add(1),
            request: reveal(&request).0,
        }
    }

    /// The text a file of a live run has now, for review before it takes
    /// the place of the one the run holds.
    pub fn review_run_file(&self, path: &Path) -> Result<ReviewedFile, String> {
        let (file, _) = self.run_file(path)?;
        let mut shown = self.reviewed(&file);
        shown.reviewed_before |= self.ai().run_file_reviewed(&file.path, &file.digest);
        Ok(shown)
    }

    /// The person reviewed `path` with `reviewed`, its digest: the file as
    /// a run takes it, refused when it changed again meanwhile.
    pub(crate) fn approved_run_file(&self, path: &Path, reviewed: &str) -> Result<RunFile, String> {
        let (file, _) = self.run_file(path)?;
        if file.digest != reviewed {
            return Err(format!(
                "{} changed again since you looked at it; review it once more",
                file.name
            ));
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_written_out_and_named() {
        for c in [
            '\u{34f}',
            '\u{17b4}',
            '\u{180b}',
            '\u{2065}',
            '\u{206a}',
            '\u{fff9}',
            '\u{1d173}',
            '\u{e0101}',
            '\u{e0fff}',
            '\u{e000}',
        ] {
            let (shown, found) = reveal(&format!("a{c}b"));
            assert_eq!(shown, format!("a[U+{:04X}]b", c as u32));
            assert_eq!(found.len(), 1, "{found:?}");
        }
        let (shown, found) = reveal("a\u{202e}b\u{200b}c\r\nplain\n\u{e0041}\u{7}");
        assert_eq!(shown, "a[U+202E]b[U+200B]c\nplain\n[U+E0041][U+0007]");
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("Line 1: U+202E changes the direction"));
        assert!(found[0].contains("1 more hidden"));
        assert!(found[1].starts_with("Line 3"), "{found:?}");
        assert!(reveal("é 日本 — ok\t").1.is_empty());
        assert!(reveal(&"x".repeat(1_001)).1[0].contains("1001 characters"));
        let many = "\u{200b}\n".repeat(30);
        let found = reveal(&many).1;
        assert_eq!(found.len(), MAX_FINDINGS + 1);
        assert_eq!(found[MAX_FINDINGS], "10 more lines like these.");
    }
}
