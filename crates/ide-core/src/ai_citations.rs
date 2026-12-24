//! Citation checks for AI answers (P4-034).
//!
//! An answer's citations are the files it names (`src/cart.rs`,
//! `src/cart.rs:12`) and the names it writes in backticks. Once an answer
//! is complete, the core checks each one against what it knows:
//!
//! - **A file** is *verified* when it exists in an open folder, may be
//!   shared, and the cited line is inside it. It is *flagged* when it does
//!   not exist, may not be shown, the line is past its end, or it changed
//!   since it was shared with this request (the answer may describe the
//!   old text).
//! - **A name** is *in the context* when the shared context contains it as
//!   a word, *verified* when the symbol index finds its declaration in a
//!   folder that may be shared, and *flagged* otherwise: neither shown to
//!   the model nor declared in the open folders, so possibly invented (or
//!   a library name the folders do not declare).
//!
//! Nothing is sent and no language server is asked; the symbol lookup
//! runs on a worker through the same lookup as answer links. A check says
//! what was found, never that an answer is right: a verified citation
//! exists, it does not prove the claim made about it. Bounds: 32 files
//! and 32 names per answer, 20,000 distinct context words.

use crate::ai_host::MAX_FILE_BYTES;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::Ide;
use crate::ai_links::{AnswerLink, SymbolLinkLookup, SymbolLinks, backticked, symbol_name};

/// Files checked per answer, at most.
pub const MAX_FILE_CITATIONS: usize = 32;
/// Names checked per answer, at most.
pub const MAX_NAME_CITATIONS: usize = 32;
/// Distinct words kept from the shared context.
const MAX_CONTEXT_WORDS: usize = 20_000;
/// Bytes of closed files one check may read to count lines. A file is
/// read only when a line is cited; past this budget its lines are reported
/// as not checked rather than read.
pub const MAX_READ_BYTES: u64 = 1024 * 1024;
/// Times the names are looked up when the index or the documents change
/// during the check.
const MAX_LOOKUPS: u32 = 3;

/// Words that are never citations.
const NOT_NAMES: &[&str] = &[
    "true",
    "false",
    "null",
    "nil",
    "None",
    "self",
    "Self",
    "this",
    "none",
    "undefined",
];

/// What a citation names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CitationKind {
    File,
    Name,
}

/// What the core found for one citation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Exists where cited: the detail says where ("declared at
    /// src/cart.rs:7", "src/cart.rs, 14 lines").
    Verified(String),
    /// The name is a word of the shared context.
    InContext,
    /// Looking it up.
    Checking,
    /// Not found or not current; the reason says which.
    Flagged(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    /// As written in the answer.
    pub text: String,
    pub kind: CitationKind,
    pub verdict: Verdict,
}

/// The citations of one answer, held by the caller (the chat); dropping it
/// cancels the symbol lookup.
#[derive(Debug)]
pub struct CitationCheck {
    pub citations: Vec<Citation>,
    lookup: Option<SymbolLinkLookup>,
    /// The names looked up, quoted, to ask again when the folders changed
    /// meanwhile, and how often they were asked.
    unknown: String,
    asked: u32,
    /// Closed files are checked on a worker: the citation's index and its
    /// verdict.
    files: Option<Receiver<Vec<(usize, Verdict)>>>,
}

impl CitationCheck {
    /// Still looking up names or reading files.
    pub fn pending(&self) -> bool {
        self.lookup.is_some() || self.files.is_some()
    }

    pub fn flagged(&self) -> usize {
        self.citations
            .iter()
            .filter(|c| matches!(c.verdict, Verdict::Flagged(_)))
            .count()
    }
}

/// The identifier words of shared context, for telling a name the model
/// was shown from one it was not.
pub fn context_words(text: &str) -> Arc<BTreeSet<String>> {
    let mut words = BTreeSet::new();
    for w in text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')) {
        if words.len() >= MAX_CONTEXT_WORDS {
            break;
        }
        if !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()) {
            words.insert(w.to_owned());
        }
    }
    Arc::new(words)
}

/// Tokens of `text` that look like file citations: a relative path with
/// a known source extension or a folder, and an optional `:line` or
/// `:line-line`.
/// A cited file: the text as written, its path, and the lines it names.
type FileToken = (String, String, Option<(u32, u32)>);

fn file_tokens(text: &str) -> Vec<FileToken> {
    let mut out: Vec<FileToken> = Vec::new();
    for raw in text.split(|c: char| c.is_whitespace() || "`'\"()[]<>,;".contains(c)) {
        if out.len() >= MAX_FILE_CITATIONS {
            break;
        }
        let token = raw.trim_end_matches(['.', ':']);
        if token.is_empty() || token.len() > 400 || token.contains("://") {
            continue;
        }
        let (path, lines) = match token.split_once(':') {
            Some((p, l)) if !l.is_empty() => {
                let range = match l.split_once('-') {
                    Some((a, b)) => a.parse().ok().zip(b.parse().ok()),
                    None => l.parse().ok().map(|n| (n, n)),
                };
                match range {
                    Some(r) => (p, Some(r)),
                    None => continue,
                }
            }
            _ => (token, None),
        };
        let extension = Path::new(path).extension().and_then(|e| e.to_str());
        let looks_like_file = extension.is_some_and(|e| {
            !e.is_empty()
                && e.len() <= 8
                && e.chars().all(|c| c.is_ascii_alphanumeric())
                && e.chars().any(|c| c.is_ascii_alphabetic())
        });
        if !looks_like_file
            || ide_ai::edit::check_relative(path).is_err()
            || out.iter().any(|(t, _, _)| t == token)
        {
            continue;
        }
        out.push((token.to_owned(), path.to_owned(), lines));
    }
    out
}

impl Ide {
    /// Check the citations of a complete answer: files at once, names in
    /// the context at once, other names through the symbol index on a
    /// worker ([`Ide::poll_citations`]). `shared` holds the files shared
    /// with the request and their revisions.
    pub fn check_citations(
        &self,
        answer: &str,
        context: &BTreeSet<String>,
        shared: &[(PathBuf, u64)],
    ) -> CitationCheck {
        let mut citations = Vec::new();
        let mut jobs = Vec::new();
        for (token, path, lines) in file_tokens(answer) {
            // A bare name is a file only with an extension a language
            // claims (`lib.rs`, `README.md`), so "e.g" stays a word.
            let p = Path::new(&path);
            if !path.contains('/')
                && self.languages().detect(p).id.is_plain_text()
                && p.extension().is_none_or(|e| e != "txt")
            {
                continue;
            }
            let verdict = match self.file_verdict(&path, lines, shared) {
                Some(Ok(verdict)) => verdict,
                Some(Err(mut job)) => {
                    job.index = citations.len();
                    jobs.push(job);
                    Verdict::Checking
                }
                None => continue,
            };
            citations.push(Citation {
                text: token,
                kind: CitationKind::File,
                verdict,
            });
        }
        let mut unknown = Vec::new();
        for name in backticked(answer) {
            if citations.len() >= MAX_FILE_CITATIONS + MAX_NAME_CITATIONS {
                break;
            }
            let Some(last) = symbol_name(name) else {
                continue;
            };
            if NOT_NAMES.contains(&last)
                || last.chars().all(|c| c.is_ascii_digit())
                || citations.iter().any(|c: &Citation| c.text == name)
                || citations
                    .iter()
                    .any(|c| c.kind == CitationKind::File && c.text.contains(name))
            {
                continue;
            }
            let verdict = if context.contains(last) {
                Verdict::InContext
            } else {
                unknown.push(name.to_owned());
                Verdict::Checking
            };
            citations.push(Citation {
                text: name.to_owned(),
                kind: CitationKind::Name,
                verdict,
            });
        }
        let unknown: String = unknown.iter().map(|n| format!("`{n}` ")).collect();
        let lookup = self.request_answer_symbol_links(&unknown);
        let files = (!jobs.is_empty()).then(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let waker = self.waker_handle();
            let spawned = std::thread::Builder::new()
                .name("citations".into())
                .spawn(move || {
                    let _ = tx.send(read_files(jobs));
                    waker();
                });
            spawned.is_ok().then_some(rx)
        });
        let mut check = CitationCheck {
            citations,
            lookup,
            unknown,
            asked: 1,
            files: files.flatten(),
        };
        if check.files.is_none() {
            for c in &mut check.citations {
                if c.kind == CitationKind::File && c.verdict == Verdict::Checking {
                    c.verdict = Verdict::Flagged("the check could not start".into());
                }
            }
        }
        if check.lookup.is_none() {
            // The symbol index is off or not open yet: say so rather than guess.
            for c in &mut check.citations {
                if c.kind == CitationKind::Name && c.verdict == Verdict::Checking {
                    c.verdict = Verdict::Flagged(
                        "not in the shared context; the symbol index is off or not ready, so it was not looked up"
                            .into(),
                    );
                }
            }
        }
        check
    }

    /// Take the symbol lookup's answer once it has one. Returns whether
    /// anything changed.
    pub fn poll_citations(&self, check: &mut CitationCheck) -> bool {
        let mut changed = false;
        if let Some(rx) = &check.files {
            match rx.try_recv() {
                Ok(verdicts) => {
                    for (i, verdict) in verdicts {
                        if let Some(c) = check.citations.get_mut(i) {
                            c.verdict = verdict;
                        }
                    }
                    check.files = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    check.files = None;
                    for c in &mut check.citations {
                        if c.kind == CitationKind::File && c.verdict == Verdict::Checking {
                            c.verdict = Verdict::Flagged("the check stopped".into());
                        }
                    }
                    changed = true;
                }
            }
        }
        let Some(lookup) = &check.lookup else {
            return changed;
        };
        let links = match self.answer_symbol_links(lookup) {
            SymbolLinks::Pending => return changed,
            SymbolLinks::Ready(links) => Some(links),
            // Out of date, not unanswered: asked again once the files
            // being indexed are in, so a declared name is not flagged.
            SymbolLinks::Stale if check.asked < MAX_LOOKUPS => {
                let working = self
                    .indexing_status()
                    .is_some_and(|s| s.phase == crate::indexing::Phase::Working);
                if working {
                    return changed;
                }
                check.asked += 1;
                if let Some(again) = self.request_answer_symbol_links(&check.unknown) {
                    check.lookup = Some(again);
                    return changed;
                }
                None
            }
            SymbolLinks::Stale | SymbolLinks::Failed(_) => None,
        };
        check.lookup = None;
        for c in &mut check.citations {
            if c.kind != CitationKind::Name || c.verdict != Verdict::Checking {
                continue;
            }
            let found = links.as_ref().and_then(|links| {
                links.iter().find_map(|l| match l {
                    AnswerLink::Symbol { text, path, line } if *text == c.text => {
                        Some(format!("declared at {}:{line}", self.shown(path)))
                    }
                    AnswerLink::Choice { text, places, .. } if *text == c.text => {
                        Some(format!("declared in {} places", places.len()))
                    }
                    _ => None,
                })
            });
            c.verdict = match (found, &links) {
                (Some(detail), _) => Verdict::Verified(detail),
                (None, Some(_)) => Verdict::Flagged(
                    "not in the shared context and not declared in the open folders".into(),
                ),
                (None, None) => {
                    Verdict::Flagged("the folders changed during the check; not looked up".into())
                }
            };
        }
        true
    }

    fn shown(&self, path: &Path) -> String {
        self.relative_display(path)
            .unwrap_or_else(|| path.display().to_string())
    }

    /// A file citation decided here from memory (outside the folders, not
    /// shareable, an open document), or the job for the worker that reads
    /// a closed file. Nothing here touches the file.
    fn file_verdict(
        &self,
        path: &str,
        lines: Option<(u32, u32)>,
        shared: &[(PathBuf, u64)],
    ) -> Option<Result<Verdict, FileJob>> {
        let roots = self.roots();
        let (root, inner) = match path.split_once('/') {
            Some((label, rest)) if roots.len() > 1 => match self.root_by_label(label) {
                Some(r) => (r.root().to_path_buf(), rest),
                None => (roots.first()?.root().to_path_buf(), path),
            },
            _ => (roots.first()?.root().to_path_buf(), path),
        };
        let full = root.join(inner);
        if self.share_path(&full).is_err() {
            return Some(Ok(Verdict::Flagged(
                "a file Sorite does not share (excluded, ignored or secret)".into(),
            )));
        }
        let shown = self.shown(&full);
        let Some(doc) = self.documents().find(|d| d.path == full) else {
            return Some(Err(FileJob {
                index: 0,
                root,
                inner: inner.to_owned(),
                lines,
                shown,
            }));
        };
        // Lines as a file reader counts them: a final newline ends the
        // last line rather than starting another.
        let n = doc.text.len_chars();
        let trailing = n > 0 && doc.text.char_at(n - 1) == Some('\n');
        let count = (doc.text.len_lines() - usize::from(trailing)) as u32;
        let revision = doc.revision().0;
        if let Some(flag) = outside_lines(lines, count) {
            return Some(Ok(flag));
        }
        if shared
            .iter()
            .find(|(p, _)| *p == full)
            .is_some_and(|(_, then)| *then != revision)
        {
            return Some(Ok(Verdict::Flagged(
                "the file changed since it was shared; the answer may describe the old text".into(),
            )));
        }
        Some(Ok(Verdict::Verified(format!("{shown}, {}", size(count)))))
    }
}

/// A closed file to check on the worker.
#[derive(Debug)]
struct FileJob {
    index: usize,
    root: PathBuf,
    inner: String,
    lines: Option<(u32, u32)>,
    shown: String,
}

fn size(count: u32) -> String {
    if count == 1 {
        "1 line".to_string()
    } else {
        format!("{count} lines")
    }
}

fn outside_lines(lines: Option<(u32, u32)>, count: u32) -> Option<Verdict> {
    let (start, end) = lines?;
    (start == 0 || end < start || end > count).then(|| {
        Verdict::Flagged(format!(
            "line {} is outside the file ({})",
            if start == 0 || end < start {
                start
            } else {
                end
            },
            size(count)
        ))
    })
}

/// On the worker: whether each closed file exists inside its folder, and
/// its lines where cited, reading at most [`MAX_FILE_BYTES`] per file and
/// [`MAX_READ_BYTES`] in all.
fn read_files(jobs: Vec<FileJob>) -> Vec<(usize, Verdict)> {
    let mut budget = MAX_READ_BYTES;
    jobs.into_iter()
        .map(|job| (job.index, read_file(&job, &mut budget)))
        .collect()
}

fn read_file(job: &FileJob, budget: &mut u64) -> Verdict {
    let Ok(files) = crate::workspace_fs::WorkspaceFs::open(&job.root) else {
        return Verdict::Flagged("the folder could not be read".into());
    };
    let Ok(rel) = files.relative(Path::new(&job.inner)) else {
        return Verdict::Flagged("not a path inside the open folders".into());
    };
    if !matches!(files.check_file(&rel), Ok(true)) {
        return Verdict::Flagged("no such file in the open folders".into());
    }
    if job.lines.is_none() {
        return Verdict::Verified(format!("{} exists", job.shown));
    }
    let Ok(meta) = std::fs::metadata(files.join(&rel)) else {
        return Verdict::Flagged("the file could not be read".into());
    };
    if meta.len() > MAX_FILE_BYTES {
        return Verdict::Flagged(format!(
            "the file exists; its lines were not checked (over {} KiB)",
            MAX_FILE_BYTES / 1024
        ));
    }
    if meta.len() > *budget {
        return Verdict::Flagged(
            "the file exists; its lines were not checked (read limit for one answer)".into(),
        );
    }
    *budget -= meta.len();
    let Ok(bytes) = files.read(&rel, MAX_FILE_BYTES as usize, &|| false) else {
        return Verdict::Flagged("the file could not be read".into());
    };
    let count = String::from_utf8_lossy(&bytes).lines().count() as u32;
    outside_lines(job.lines, count)
        .unwrap_or_else(|| Verdict::Verified(format!("{}, {}", job.shown, size(count))))
}

#[cfg(test)]
mod tests {
    use super::{context_words, file_tokens};

    #[test]
    fn file_tokens_need_a_source_like_extension_and_take_lines() {
        let found = file_tokens(
            "See src/cart.rs:12, `lib.rs` and docs/guide.md:3-9; not e.g. or 1.2 or https://x.io/a.rs",
        );
        assert_eq!(
            found,
            vec![
                (
                    "src/cart.rs:12".into(),
                    "src/cart.rs".into(),
                    Some((12, 12))
                ),
                ("lib.rs".into(), "lib.rs".into(), None),
                (
                    "docs/guide.md:3-9".into(),
                    "docs/guide.md".into(),
                    Some((3, 9))
                ),
                ("e.g".into(), "e.g".into(), None),
            ]
        );
    }

    #[test]
    fn context_words_skip_numbers_and_are_bounded() {
        let words = context_words("fn total(a: u32) -> u32 { a + 1200 }");
        assert!(words.contains("total") && words.contains("u32"));
        assert!(!words.contains("1200"));
        let many: String = (0..30_000).map(|i| format!("w{i} ")).collect();
        assert_eq!(context_words(&many).len(), super::MAX_CONTEXT_WORDS);
    }
}
