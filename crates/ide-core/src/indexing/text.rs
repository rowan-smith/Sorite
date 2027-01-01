//! The text index (P4-005): trigrams of every text file, kept as an
//! inverted index on the coordinator, so Find in Files reads only the
//! files that can match.
//!
//! The index never decides a result. A query is reduced to trigrams that
//! every match must contain; files the index covers *and* that are
//! unchanged on disk *and* lack one of those trigrams are not read. Every
//! other file (not indexed yet, changed since, too large, open with unsaved
//! changes) is searched as before, by the same matcher. So results equal
//! the scan's, and an index that lags only costs speed.
//!
//! - Trigrams are taken over the file's bytes with ASCII letters folded to
//!   lower case; other bytes are kept as they are.
//! - Query trigrams come from the literal runs every match must contain,
//!   read from the compiled pattern's syntax tree. A character that can
//!   match more than its ASCII case pair (case-insensitive `k` also matches
//!   the Kelvin sign) ends a run, so folding never drops a true match.
//! - A file made to hold secrets (`.env`, keys) matches every query: its
//!   trigrams would tell what is in it.
//! - Files with NUL bytes in the first 8 KiB get no trigrams, as Find in
//!   Files skips them too. A file that is not UTF-8, or has more than
//!   [`MAX_TRIGRAMS`] distinct trigrams, matches every query.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_ai::context::holds_secrets;
use ide_index_store::{FamilySpec, IndexStore, Snapshot, StoreError};
use regex_syntax::hir::{Class, Hir, HirKind};

use super::postings;
use super::worker::{FILES_FAMILY, Indexer, IndexerSpec};
use crate::workspace_fs::TEXT_HEAD;

pub const TEXT_ID: &str = "sorite.text";
pub const TEXT_FAMILY: FamilySpec = FamilySpec {
    name: "sorite.index.text",
    // 2: files made to hold secrets are not in it. 3: text that is not
    // UTF-8 matches every query, so that a search can say it was left out.
    schema: 3,
};
pub const TEXT_POSTINGS: FamilySpec = FamilySpec {
    name: "sorite.index.text.postings",
    schema: 2,
};
/// The largest file indexed: the same as Find in Files reads.
pub const MAX_TEXT_FILE: usize = 2 * 1024 * 1024;
/// More distinct trigrams than this and the file matches every query.
pub const MAX_TRIGRAMS: usize = 40_000;
/// Query trigrams used at most (the rarest are not known in advance, so
/// the first ones of the longest runs).
const MAX_QUERY_TRIGRAMS: usize = 24;

/// Trigram text index.
#[derive(Debug)]
pub struct TextIndexer {
    spec: IndexerSpec,
    /// The store has reached its size limit: further files are only noted.
    full: AtomicBool,
}

impl Default for TextIndexer {
    fn default() -> Self {
        Self {
            spec: IndexerSpec {
                id: TEXT_ID,
                family: TEXT_FAMILY,
                extensions: &[],
                manifests: &[],
                max_file_bytes: MAX_TEXT_FILE,
                postings: Some(TEXT_POSTINGS),
            },
            full: AtomicBool::new(false),
        }
    }
}

fn fold(b: u8) -> u8 {
    b.to_ascii_lowercase()
}

/// The two characters outside ASCII that Unicode simple case folding
/// maps to ASCII letters: KELVIN SIGN (to `k`) and LATIN SMALL LETTER
/// LONG S (to `s`). Files and patterns both read them as the letter, so
/// a case-insensitive `k` or `s` keeps its trigrams.
const KELVIN: &[u8] = "\u{212a}".as_bytes();
const LONG_S: &[u8] = "\u{17f}".as_bytes();

/// `bytes` with [`KELVIN`] and [`LONG_S`] read as `k` and `s`.
fn normalise(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if !bytes.iter().any(|b| *b == KELVIN[0] || *b == LONG_S[0]) {
        return std::borrow::Cow::Borrowed(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(KELVIN) {
            out.push(b'k');
            i += KELVIN.len();
        } else if bytes[i..].starts_with(LONG_S) {
            out.push(b's');
            i += LONG_S.len();
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    std::borrow::Cow::Owned(out)
}

/// The distinct trigrams of `bytes`, folded, or `None` past `max`.
pub fn trigrams(bytes: &[u8], max: usize) -> Option<Vec<[u8; 3]>> {
    let bytes = normalise(bytes);
    let mut all: Vec<u32> = bytes
        .windows(3)
        .map(|w| u32::from_be_bytes([0, fold(w[0]), fold(w[1]), fold(w[2])]))
        .collect();
    all.sort_unstable();
    all.dedup();
    if all.len() > max {
        return None;
    }
    Some(
        all.into_iter()
            .map(|t| {
                let b = t.to_be_bytes();
                [b[1], b[2], b[3]]
            })
            .collect(),
    )
}

/// Why the store that holds the text index is trimmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trim {
    /// The text index was turned off here: it goes.
    TurnedOff,
    /// The person wants the unused space back; every index stays.
    Asked,
    /// The disk is full: the text index makes room.
    NoRoom,
    /// The store refused a write; it is opened again and everything stays.
    Reopen,
}

impl Indexer for TextIndexer {
    fn spec(&self) -> &IndexerSpec {
        &self.spec
    }

    fn set_full(&self, full: bool) {
        self.full.store(full, Ordering::Relaxed);
    }

    fn full(&self) -> bool {
        self.full.load(Ordering::Relaxed)
    }

    fn index(
        &self,
        rel: &str,
        bytes: &[u8],
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<(), String> {
        // The trigrams of a short text can be put together again, and the
        // index lies in the cache folder: such a file is read by each
        // search instead.
        // The same past the size limit: found by every search, never missed.
        if holds_secrets(rel.rsplit('/').next().unwrap_or(rel)) || self.full() {
            out.push((postings::ALL.to_vec(), Vec::new()));
            return Ok(());
        }
        // As Find in Files: binary files are not searched.
        if bytes.iter().take(TEXT_HEAD).any(|b| *b == 0) {
            return Ok(());
        }
        // Nor are these, but a search says so and has to meet them.
        if std::str::from_utf8(bytes).is_err() {
            out.push((postings::ALL.to_vec(), Vec::new()));
            return Ok(());
        }
        match trigrams(bytes, MAX_TRIGRAMS) {
            Some(ts) => out.extend(ts.into_iter().map(|t| (t.to_vec(), Vec::new()))),
            None => out.push((postings::ALL.to_vec(), Vec::new())),
        }
        Ok(())
    }
}

/// Take the text index out of `store` and leave the others as they are;
/// whether there was one. The stamps lose its name first: a session that
/// ends in between leaves nothing that looks covered, and no file has to be
/// read again for the other indexes.
pub(crate) fn remove(store: &IndexStore) -> Result<bool, StoreError> {
    let families = [TEXT_FAMILY, TEXT_POSTINGS];
    let there = |f: &FamilySpec| {
        let all = store.size().families;
        all.iter().any(|(name, n)| name == f.name && *n > 0)
    };
    if !families.iter().any(there) {
        return Ok(false);
    }
    super::worker::outdate(store, None, &[TEXT_ID.to_owned()].into())?;
    for family in &families {
        store.reset(family)?;
    }
    Ok(true)
}

/// The folded byte a class stands for, when it is one character or one
/// ASCII letter in both cases.
fn class_byte(class: &Class) -> Option<Vec<u8>> {
    match class {
        Class::Unicode(c) => {
            let chars: Vec<char> = c
                .ranges()
                .iter()
                .flat_map(|r| r.start()..=r.end())
                .take(4)
                .collect();
            match chars.as_slice() {
                [one] => Some(
                    normalise(one.to_string().as_bytes())
                        .iter()
                        .map(|b| fold(*b))
                        .collect(),
                ),
                [a, b] if a.is_ascii_alphabetic() && a.eq_ignore_ascii_case(b) => {
                    Some(vec![fold(*a as u8)])
                }
                // `k` and `s` with the character that folds to them.
                ['K', 'k', '\u{212a}'] => Some(vec![b'k']),
                ['S', 's', '\u{17f}'] => Some(vec![b's']),
                _ => None,
            }
        }
        Class::Bytes(c) => {
            let bytes: Vec<u8> = c
                .ranges()
                .iter()
                .flat_map(|r| r.start()..=r.end())
                .take(3)
                .collect();
            match bytes.as_slice() {
                [one] => Some(vec![fold(*one)]),
                [a, b] if a.is_ascii_alphabetic() && a.eq_ignore_ascii_case(b) => {
                    Some(vec![fold(*a)])
                }
                _ => None,
            }
        }
    }
}

/// Literal runs every match of `hir` must contain.
fn runs(hir: &Hir, out: &mut Vec<Vec<u8>>) {
    let mut current = Vec::new();
    walk(hir, &mut current, out);
    if !current.is_empty() {
        out.push(current);
    }
}

fn end(current: &mut Vec<u8>, out: &mut Vec<Vec<u8>>) {
    if !current.is_empty() {
        out.push(std::mem::take(current));
    }
}

fn walk(hir: &Hir, current: &mut Vec<u8>, out: &mut Vec<Vec<u8>>) {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => {}
        HirKind::Literal(lit) => current.extend(lit.0.iter().map(|b| fold(*b))),
        HirKind::Class(class) => match class_byte(class) {
            Some(bytes) => current.extend(bytes.iter().map(|b| fold(*b))),
            None => end(current, out),
        },
        HirKind::Capture(cap) => walk(&cap.sub, current, out),
        HirKind::Concat(items) => {
            for item in items {
                walk(item, current, out);
            }
        }
        HirKind::Repetition(rep) => {
            end(current, out);
            if rep.min >= 1 {
                let mut inner = Vec::new();
                walk(&rep.sub, &mut inner, out);
                end(&mut inner, out);
            }
        }
        // A match takes one branch: nothing is required of all of them.
        HirKind::Alternation(_) => end(current, out),
    }
}

/// Folded trigrams every match of the search pattern must contain, or
/// empty when nothing can be required (then no file is skipped).
#[cfg(test)]
pub fn query_trigrams(pattern: &str, regex: bool, case_sensitive: bool) -> Vec<[u8; 3]> {
    parse(pattern, regex, case_sensitive).map_or_else(Vec::new, |hir| required(&hir))
}

/// Most branches of one choice the index is asked for.
const MAX_BRANCHES: usize = 64;

/// What each branch of a pattern such as `TODO|FIXME` requires: every match
/// contains all trigrams of one of them. Empty when a branch requires
/// nothing (then no file is skipped). A pattern without a choice is one
/// branch.
pub fn query_branches(pattern: &str, regex: bool, case_sensitive: bool) -> Vec<Vec<[u8; 3]>> {
    let Some(hir) = parse(pattern, regex, case_sensitive) else {
        return Vec::new();
    };
    let whole = required(&hir);
    if !whole.is_empty() {
        return vec![whole];
    }
    let mut hir = &hir;
    while let HirKind::Capture(cap) = hir.kind() {
        hir = &cap.sub;
    }
    let one = std::slice::from_ref(hir);
    let items = match hir.kind() {
        HirKind::Concat(items) => items.as_slice(),
        _ => one,
    };
    let Some(choices) = items.iter().find_map(|item| {
        let mut item = item;
        while let HirKind::Capture(cap) = item.kind() {
            item = &cap.sub;
        }
        match item.kind() {
            HirKind::Alternation(choices) => Some(choices),
            _ => None,
        }
    }) else {
        return Vec::new();
    };
    if choices.len() > MAX_BRANCHES {
        return Vec::new();
    }
    let branches: Vec<_> = choices.iter().map(required).collect();
    if branches.iter().any(Vec::is_empty) {
        return Vec::new();
    }
    branches
}

fn parse(pattern: &str, regex: bool, case_sensitive: bool) -> Option<Hir> {
    let body = if regex {
        pattern.to_owned()
    } else {
        regex_syntax::escape(pattern)
    };
    regex_syntax::ParserBuilder::new()
        .case_insensitive(!case_sensitive)
        .multi_line(true)
        .nest_limit(64)
        .build()
        .parse(&body)
        .ok()
}

fn required(hir: &Hir) -> Vec<[u8; 3]> {
    let mut found = Vec::new();
    runs(hir, &mut found);
    found.sort_by_key(|r| std::cmp::Reverse(r.len()));
    let mut out: Vec<[u8; 3]> = Vec::new();
    for run in found {
        let run = normalise(&run);
        for w in run.windows(3) {
            let t = [w[0], w[1], w[2]];
            if !out.contains(&t) {
                out.push(t);
            }
            if out.len() >= MAX_QUERY_TRIGRAMS {
                return out;
            }
        }
    }
    out
}

/// Which files a search may skip, from the text index.
pub struct TextPrefilter {
    files: Snapshot,
    forward: Snapshot,
    posts: Snapshot,
    /// Per root path: its id and the workspace-relative paths that may
    /// match (`None`: the root is not in the index).
    candidates: HashMap<PathBuf, ([u8; 8], HashSet<String>)>,
}

impl std::fmt::Debug for TextPrefilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextPrefilter")
            .field("roots", &self.candidates.len())
            .finish_non_exhaustive()
    }
}

impl TextPrefilter {
    /// Read the postings of each branch's trigrams for each root. `None`
    /// when the index is not usable (no store, no trigrams).
    pub fn build(store: &IndexStore, roots: &[PathBuf], branches: &[Vec<[u8; 3]>]) -> Option<Self> {
        if branches.is_empty() || branches.iter().any(Vec::is_empty) {
            return None;
        }
        let files = store.read(&FILES_FAMILY).ok()?;
        let forward = store.read(&TEXT_FAMILY).ok()?;
        let posts = store.read(&TEXT_POSTINGS).ok()?;
        let mut candidates = HashMap::new();
        for root in roots {
            let id = super::worker::root_id(root);
            let mut slots = std::collections::BTreeSet::new();
            for trigrams in branches {
                let mut all: Option<std::collections::BTreeSet<u32>> = None;
                for t in trigrams {
                    let with = postings::slots_with(&posts, t, &id);
                    all = Some(match all {
                        None => with,
                        Some(s) => s.intersection(&with).copied().collect(),
                    });
                    if all.as_ref().is_some_and(|s| s.is_empty()) {
                        break;
                    }
                }
                slots.extend(all.unwrap_or_default());
            }
            slots.extend(postings::slots_with(&posts, postings::ALL, &id));
            let paths: HashSet<String> = slots
                .into_iter()
                .filter_map(|s| postings::slot_path(&posts, &id, s))
                .collect();
            candidates.insert(root.clone(), (id, paths));
        }
        Some(Self {
            files,
            forward,
            posts,
            candidates,
        })
    }

    /// Whether the file at `rel` in `root` cannot match: the index covers
    /// it, it is unchanged since, and it lacks a required trigram.
    ///
    /// Covered means three records agree: the file's stamp names the text
    /// indexer at its schema, its forward entry exists, and that entry's
    /// slot maps back to `rel` in the postings. A family discarded or
    /// rebuilt apart from the others (a schema change, a reset, a crash
    /// between writes) breaks the agreement, and the file is read.
    pub fn skips(&self, root: &Path, rel: &str, abs: &Path) -> bool {
        let Some((id, paths)) = self.candidates.get(root) else {
            return false;
        };
        if paths.contains(rel) {
            return false;
        }
        let mut key = id.to_vec();
        key.push(b'F');
        key.extend_from_slice(rel.as_bytes());
        key.push(0);
        let slot = self
            .forward
            .get(&key)
            .ok()
            .flatten()
            .and_then(|v| postings::Forward::slot_of(&v));
        let Some(slot) = slot else {
            return false;
        };
        if postings::slot_path(&self.posts, id, slot).as_deref() != Some(rel) {
            return false;
        }
        super::worker::covered_and_unchanged(&self.files, id, rel, abs, TEXT_ID, TEXT_FAMILY.schema)
    }
}

/// The prefilter for a search, built on the search's own thread.
#[derive(Debug, Clone)]
pub struct TextQuery {
    pub store: Arc<IndexStore>,
    pub roots: Vec<PathBuf>,
    /// A file that matches contains all trigrams of one of these.
    pub branches: Vec<Vec<[u8; 3]>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_asks_for_each_of_its_branches() {
        let of = |pattern: &str, cased: bool| {
            let branches = query_branches(pattern, true, cased);
            let text = |t: &[u8; 3]| String::from_utf8_lossy(t).into_owned();
            let text = |b: &Vec<[u8; 3]>| b.iter().map(text).collect::<Vec<_>>().join(" ");
            branches.iter().map(text).collect::<Vec<_>>()
        };
        assert_eq!(of("TODO", true), ["tod odo"]);
        let both = ["tod odo", "fix ixm xme"];
        assert_eq!(of("TODO|FIXME", true), both);
        assert_eq!(of(r"(?:\bTODO\b|\bFIXME\b)", false), both);
        assert_eq!(of(r"\b(TODO|FIXME)\b", true), both);
        // What all matches share is enough, and one branch without any
        // trigram may be anywhere.
        assert_eq!(of("(a|b)note", true).len(), 1);
        assert!(of("TODO|ab", true).is_empty());
        assert!(of("TODO|.*", true).is_empty());
    }

    /// The pieces of a short text are the text: what is in a file made to
    /// hold secrets is not kept, and every search reads the file.
    #[test]
    fn a_file_of_secrets_leaves_nothing_in_the_index() {
        let entries = |rel: &str| {
            let mut out = Vec::new();
            let text = b"KEY=correct horse battery";
            TextIndexer::default().index(rel, text, &mut out).unwrap();
            out.into_iter().map(|(key, _)| key).collect::<Vec<_>>()
        };
        for rel in [
            ".env",
            "deploy/.env.production",
            "keys/id_ed25519",
            "a/server.PEM",
        ] {
            assert_eq!(entries(rel), [postings::ALL.to_vec()], "{rel}");
        }
        assert!(entries("src/main.rs").contains(&b"hor".to_vec()));
    }

    /// Past the size limit a file is found by every search, not missed.
    #[test]
    fn a_full_index_only_notes_further_files() {
        let ix = TextIndexer::default();
        ix.set_full(true);
        let mut out = Vec::new();
        ix.index("a.rs", b"fn main() {}", &mut out).unwrap();
        assert_eq!(out, [(postings::ALL.to_vec(), Vec::new())]);
    }

    fn t(s: &str) -> [u8; 3] {
        s.as_bytes().try_into().unwrap()
    }

    #[test]
    fn literals_give_their_folded_trigrams() {
        assert_eq!(
            query_trigrams("Foo_bar", false, true),
            vec![t("foo"), t("oo_"), t("o_b"), t("_ba"), t("bar")]
        );
        // Too short: nothing required.
        assert!(query_trigrams("ab", false, true).is_empty());
        // Regex metacharacters in a literal search are literal.
        assert_eq!(query_trigrams("a.b", false, true), vec![t("a.b")]);
    }

    #[test]
    fn regexes_require_only_what_every_match_contains() {
        assert_eq!(
            query_trigrams("foo.*bar", true, true),
            vec![t("foo"), t("bar")]
        );
        assert!(query_trigrams("foo|bar", true, true).is_empty());
        assert_eq!(query_trigrams("(abc)+x", true, true), vec![t("abc")]);
        assert!(query_trigrams("(abc)*", true, true).is_empty());
        assert_eq!(query_trigrams(r"\bnew\b", true, true), vec![t("new")]);
        assert!(
            query_trigrams("[", true, true).is_empty(),
            "invalid: no filter"
        );
    }

    #[test]
    fn case_folding_never_drops_a_true_match() {
        // Case-insensitive: ASCII pairs fold.
        assert_eq!(query_trigrams("ABC", false, false), vec![t("abc")]);
        // `k` also matches the Kelvin sign and `s` the long s: files and
        // patterns read those as `k` and `s`, so the run holds.
        assert_eq!(query_trigrams("kab", false, false), vec![t("kab")]);
        assert_eq!(
            trigrams("\u{212a}ab \u{17f}tu".as_bytes(), 100).unwrap(),
            trigrams(b"kab stu", 100).unwrap()
        );
        assert_eq!(query_trigrams("\u{212a}ab", false, true), vec![t("kab")]);
        // A class with other characters still ends a run.
        assert_eq!(
            query_trigrams("abc[x\u{e9}]def", true, true),
            vec![t("abc"), t("def")]
        );
        // A one-character class folds like a literal.
        assert_eq!(query_trigrams("[N]ee", true, true), vec![t("nee")]);
    }

    #[test]
    fn files_give_folded_trigrams_and_binaries_none() {
        let ix = TextIndexer::default();
        let mut out = Vec::new();
        ix.index("a", b"AbCd", &mut out).unwrap();
        let got: Vec<Vec<u8>> = out.into_iter().map(|(k, _)| k).collect();
        assert_eq!(got, vec![b"abc".to_vec(), b"bcd".to_vec()]);
        let mut out = Vec::new();
        ix.index("b", b"abc\0def", &mut out).unwrap();
        assert!(out.is_empty());
        let mut out = Vec::new();
        // Not UTF-8: every search meets it, to say that it was left out.
        ix.index("c", &[0xff, 0xfe, b'a'], &mut out).unwrap();
        assert_eq!(out, vec![(postings::ALL.to_vec(), Vec::new())]);
        assert!(trigrams(b"abcdef", 2).is_none());
    }
}
