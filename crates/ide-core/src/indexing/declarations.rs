//! The declaration index (P4-006): what each source file declares, read
//! from its syntax tree by the grammar's declaration query
//! ([`ide_languages::declarations`]), kept on the coordinator so symbol
//! search answers before any language server runs.
//!
//! Results are **approximate** ([`Confidence::Approximate`]): names are
//! not resolved, and declarations that macros or generators produce are
//! missing. A language server's answer for the same place replaces them
//! (see [`crate::symbols`]).
//!
//! Entries per file: key = ordinal (`u32`, big endian), value = one
//! encoded [`Declaration`]. A lookup streams every entry of the family
//! on a worker, so nothing but the hand-over touches the owner thread.
//!
//! [`Confidence::Approximate`]: ide_contracts::Confidence::Approximate

use std::cmp::Ordering as Order;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use ide_contracts::Confidence;
use ide_index_store::{FamilySpec, IndexStore};
use ide_languages::LanguageRegistry;
use ide_languages::declarations::{
    Declaration, DeclarationKind, DeclarationLimits, Visibility, declarations_with,
};
use ide_languages::syntax::GrammarId;
use ide_languages::syntax_service::SyntaxTrees;

use super::worker::{Indexer, IndexerSpec, root_id};

pub const DECLARATIONS_ID: &str = "sorite.declarations";
pub const DECLARATIONS_FAMILY: FamilySpec = FamilySpec {
    name: "sorite.index.declarations",
    schema: 1,
};
/// The largest source read for declarations.
pub const MAX_DECLARATION_FILE: usize = 1024 * 1024;
/// Most results of one lookup.
pub const MAX_LOOKUP_RESULTS: usize = 2_000;
/// Matches held at a time. Beyond it only the best stay ([`Best`]).
const MAX_MATCHES: usize = 20_000;

/// Reads declarations of every file whose language has a grammar with a
/// declaration query.
#[derive(Debug)]
pub struct DeclarationIndexer {
    spec: IndexerSpec,
    grammars: HashMap<String, GrammarId>,
    trees: SyntaxTrees,
}

/// `(extension, grammar)` pairs the registry maps to a grammar with a
/// declaration query, extensions lower case and sorted.
pub fn grammar_extensions(registry: &LanguageRegistry) -> Vec<(String, GrammarId)> {
    let mut out: Vec<(String, GrammarId)> = registry
        .iter()
        .filter_map(|l| {
            let grammar = l.grammar?;
            ide_languages::declarations::query_source(grammar)?;
            Some(
                l.extensions
                    .iter()
                    .map(move |e| (e.to_ascii_lowercase(), grammar)),
            )
        })
        .flatten()
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// The `'static` extension list of [`IndexerSpec`]: each distinct list is
/// made once per process and reused (a handful at most: one per set of
/// language contributions).
fn interned(extensions: Vec<String>) -> &'static [&'static str] {
    static LISTS: OnceLock<Mutex<Vec<&'static [&'static str]>>> = OnceLock::new();
    let mut lists = LISTS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(found) = lists
        .iter()
        .find(|l| l.len() == extensions.len() && l.iter().zip(&extensions).all(|(a, b)| a == b))
    {
        return found;
    }
    let leaked: Vec<&'static str> = extensions
        .into_iter()
        .map(|e| &*Box::leak(e.into_boxed_str()))
        .collect();
    let list: &'static [&'static str] = Box::leak(leaked.into_boxed_slice());
    lists.push(list);
    list
}

impl DeclarationIndexer {
    /// The indexer for the languages of `registry`; `None` when none of
    /// them has a grammar with a declaration query (an empty extension
    /// list would mean every file).
    pub fn new(registry: &LanguageRegistry) -> Option<Self> {
        let pairs = grammar_extensions(registry);
        if pairs.is_empty() {
            return None;
        }
        Some(Self {
            spec: IndexerSpec {
                id: DECLARATIONS_ID,
                family: DECLARATIONS_FAMILY,
                extensions: interned(pairs.iter().map(|(e, _)| e.clone()).collect()),
                manifests: &[],
                max_file_bytes: MAX_DECLARATION_FILE,
                postings: None,
            },
            grammars: pairs.into_iter().collect(),
            trees: SyntaxTrees::default(),
        })
    }

    /// Reads a file from the tree of the open document that has the same
    /// text, instead of parsing it once more (P4H-009).
    pub fn with_trees(self, trees: SyntaxTrees) -> Self {
        Self { trees, ..self }
    }

    fn grammar(&self, rel: &str) -> Option<GrammarId> {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let (_, ext) = name.rsplit_once('.')?;
        self.grammars.get(&ext.to_ascii_lowercase()).copied()
    }
}

impl Indexer for DeclarationIndexer {
    fn spec(&self) -> &IndexerSpec {
        &self.spec
    }

    fn index(
        &self,
        rel: &str,
        bytes: &[u8],
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<(), String> {
        let Some(grammar) = self.grammar(rel) else {
            return Ok(());
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Ok(());
        };
        let found = match declarations_with(&self.trees, grammar, text, &limits()) {
            Ok(found) => found,
            // A file that cannot be read in time has no declarations; the
            // coordinator reports slow files.
            Err(_) => return Ok(()),
        };
        for (i, d) in found.items.iter().enumerate() {
            out.push(((i as u32).to_be_bytes().to_vec(), encode(d)));
        }
        Ok(())
    }
}

pub(crate) fn limits() -> DeclarationLimits {
    DeclarationLimits {
        max_bytes: MAX_DECLARATION_FILE,
        // The coordinator keeps at most this many entries per file anyway.
        max_declarations: 10_000,
        ..DeclarationLimits::default()
    }
}

const NONE: u16 = u16::MAX;

/// `kind, visibility, line, character, name, container`.
pub fn encode(d: &Declaration) -> Vec<u8> {
    let mut v = Vec::with_capacity(14 + d.name.len());
    v.push(d.kind.code());
    v.push(d.visibility.map_or(0, Visibility::code));
    v.extend_from_slice(&d.line.to_be_bytes());
    v.extend_from_slice(&d.character.to_be_bytes());
    let text = |v: &mut Vec<u8>, s: Option<&str>| match s {
        Some(s) => {
            let s = &s.as_bytes()[..s.len().min(usize::from(NONE - 1))];
            v.extend_from_slice(&(s.len() as u16).to_be_bytes());
            v.extend_from_slice(s);
        }
        None => v.extend_from_slice(&NONE.to_be_bytes()),
    };
    text(&mut v, Some(&d.name));
    text(&mut v, d.container.as_deref());
    v
}

/// The declaration `encode` wrote; `None` for anything else.
pub fn decode(v: &[u8]) -> Option<Declaration> {
    let kind = DeclarationKind::from_code(*v.first()?)?;
    let visibility = Visibility::from_code(*v.get(1)?);
    let line = u32::from_be_bytes(v.get(2..6)?.try_into().ok()?);
    let character = u32::from_be_bytes(v.get(6..10)?.try_into().ok()?);
    let mut at = 10;
    let mut text = || -> Option<Option<String>> {
        let len = u16::from_be_bytes(v.get(at..at + 2)?.try_into().ok()?);
        at += 2;
        if len == NONE {
            return Some(None);
        }
        let s = std::str::from_utf8(v.get(at..at + usize::from(len))?).ok()?;
        at += usize::from(len);
        Some(Some(s.to_owned()))
    };
    let name = text()??;
    let container = text()?;
    Some(Declaration {
        name,
        kind,
        container,
        line,
        character,
        visibility,
    })
}

/// The name in an encoded declaration, without the rest.
fn name_of(v: &[u8]) -> Option<&str> {
    let len = u16::from_be_bytes(v.get(10..12)?.try_into().ok()?);
    if len == NONE {
        return None;
    }
    std::str::from_utf8(v.get(12..12 + usize::from(len))?).ok()
}

/// How well a name matches a query, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchRank {
    Exact,
    ExactIgnoringCase,
    Prefix,
    Substring,
    Subsequence,
}

/// The rank of `name` for `query` (case-insensitive, as workspace symbol
/// search in language servers); `None` if the characters of the query do
/// not appear in order.
pub fn rank(name: &str, query: &str) -> Option<MatchRank> {
    rank_lower(name, query, &query.to_lowercase())
}

/// [`rank`] with the query in lower case at hand: a lookup asks for every
/// declaration there is, and most of them have no such letters.
fn rank_lower(name: &str, query: &str, q: &str) -> Option<MatchRank> {
    if name == query {
        return Some(MatchRank::Exact);
    }
    if name.is_ascii() && q.is_ascii() {
        let mut letters = name.bytes();
        let within = (q.bytes()).all(|c| letters.any(|x| x.to_ascii_lowercase() == c));
        if !within {
            return None;
        }
    }
    let n = name.to_lowercase();
    if n == q {
        Some(MatchRank::ExactIgnoringCase)
    } else if n.starts_with(q) {
        Some(MatchRank::Prefix)
    } else if n.contains(q) {
        Some(MatchRank::Substring)
    } else {
        let mut chars = n.chars();
        q.chars()
            .all(|c| chars.any(|x| x == c))
            .then_some(MatchRank::Subsequence)
    }
}

/// One declaration found by a lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarationHit {
    pub path: PathBuf,
    pub declaration: Declaration,
    pub rank: MatchRank,
    /// `Approximate` from syntax; a provider export's own confidence.
    pub confidence: Confidence,
    /// [`crate::symbols::SYNTAX_SOURCE`] or the exporting provider.
    pub source: String,
}

/// A lookup's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclarationHits {
    pub items: Vec<DeclarationHit>,
    /// More matched than were kept.
    pub truncated: bool,
    /// Declarations read.
    pub scanned: usize,
    /// Provider facts left out because their generation is no longer
    /// current.
    pub stale: usize,
}

/// An open file with unsaved changes, at one revision.
#[derive(Debug)]
pub(crate) struct Overlay {
    pub(crate) id: crate::documents::DocumentId,
    pub(crate) revision: u64,
    pub(crate) path: PathBuf,
    pub(crate) grammar: GrammarId,
    pub(crate) text: ide_text::Rope,
}

/// What unsaved files declare, kept for their last revision: a lookup runs
/// for each letter of a query, and the files do not change meanwhile. Holds
/// at most the files that are unsaved.
#[derive(Debug, Default)]
pub(crate) struct UnsavedDeclarations(Mutex<HashMap<crate::documents::DocumentId, Unsaved>>);

#[derive(Debug)]
struct Unsaved {
    revision: u64,
    grammar: GrammarId,
    items: Arc<Vec<Declaration>>,
}

impl UnsavedDeclarations {
    fn all(&self) -> MutexGuard<'_, HashMap<crate::documents::DocumentId, Unsaved>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn forget_all_but(&self, overlays: &[Overlay]) {
        self.all()
            .retain(|id, _| overlays.iter().any(|o| o.id == *id));
    }

    fn of(&self, overlay: &Overlay, trees: &SyntaxTrees) -> Arc<Vec<Declaration>> {
        let known = self.all().get(&overlay.id).and_then(|u| {
            (u.revision == overlay.revision && u.grammar == overlay.grammar)
                .then(|| Arc::clone(&u.items))
        });
        if let Some(items) = known {
            return items;
        }
        let text = overlay.text.to_string();
        let Ok(found) = declarations_with(trees, overlay.grammar, &text, &limits()) else {
            // Not kept: it may only have taken too long this time.
            return Arc::default();
        };
        let items = Arc::new(found.items);
        self.all().insert(
            overlay.id,
            Unsaved {
                revision: overlay.revision,
                grammar: overlay.grammar,
                items: Arc::clone(&items),
            },
        );
        items
    }
}

/// A lookup to run on a worker: the store, the folders and the unsaved
/// buffers to read instead of their stored entries.
#[derive(Debug)]
pub struct DeclarationLookup {
    pub(crate) store: Arc<IndexStore>,
    pub(crate) roots: Vec<PathBuf>,
    /// Root ids of the folders, for provider facts' workspace paths.
    pub(crate) root_ids: Vec<(u64, PathBuf)>,
    /// Open files with unsaved changes.
    pub(crate) overlays: Vec<Overlay>,
    pub(crate) unsaved: Arc<UnsavedDeclarations>,
    pub(crate) trees: SyntaxTrees,
    pub(crate) query: String,
    pub(crate) limit: usize,
    /// Only types (the Classes category).
    pub(crate) types_only: bool,
}

/// The best matches so far. More than fit are sorted now and then and the
/// worst dropped, so a good match late in a large workspace is not lost.
struct Best {
    hits: Vec<DeclarationHit>,
    limit: usize,
    /// The last one that was kept when some were dropped: what is worse
    /// need not be looked at.
    worst: Option<(MatchRank, usize)>,
    dropped: bool,
}

impl Best {
    fn new(limit: usize) -> Self {
        Self {
            hits: Vec::new(),
            limit,
            worst: None,
            dropped: false,
        }
    }

    /// Whether a match like this can still be among the best.
    fn wants(&self, rank: MatchRank, name: &str) -> bool {
        self.worst.is_none_or(|worst| (rank, name.len()) <= worst)
    }

    fn push(&mut self, hit: DeclarationHit) {
        self.hits.push(hit);
        if self.hits.len() >= MAX_MATCHES.max(self.limit.saturating_mul(2)) {
            self.shrink();
        }
    }

    fn shrink(&mut self) {
        self.hits.sort_by(better);
        if self.hits.len() > self.limit {
            self.hits.truncate(self.limit);
            self.dropped = true;
            self.worst = (self.hits.last()).map(|h| (h.rank, h.declaration.name.len()));
        }
    }

    fn finish(mut self) -> (Vec<DeclarationHit>, bool) {
        self.shrink();
        (self.hits, self.dropped)
    }
}

fn better(a: &DeclarationHit, b: &DeclarationHit) -> Order {
    let key = |h: &DeclarationHit| (h.rank, h.declaration.name.len());
    (key(a).cmp(&key(b)))
        .then_with(|| a.declaration.name.cmp(&b.declaration.name))
        .then_with(|| a.path.cmp(&b.path))
}

/// The path of the file `rel` (its parts joined with `/`) in `root`.
fn path_of(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(root.to_path_buf(), |p, part| p.join(part))
}

impl DeclarationLookup {
    /// Run the lookup; stops early (with what it has) when `cancel` is set.
    pub fn run(&self, cancel: &AtomicBool) -> Result<DeclarationHits, String> {
        let mut hits = DeclarationHits::default();
        let query = self.query.trim();
        if query.is_empty() {
            return Ok(hits);
        }
        let snap = match self.store.read(&DECLARATIONS_FAMILY) {
            Ok(s) => Some(s),
            Err(ide_index_store::StoreError::Missing) => None,
            Err(e) => return Err(e.to_string()),
        };
        let lower = query.to_lowercase();
        let mut best = Best::new(self.limit);
        let hit = |path: PathBuf, declaration: Declaration, rank: MatchRank| DeclarationHit {
            path,
            declaration,
            rank,
            confidence: Confidence::Approximate,
            source: crate::symbols::SYNTAX_SOURCE.into(),
        };
        if let Some(snap) = &snap {
            for root in &self.roots {
                // An unsaved buffer answers for its file.
                let unsaved: HashSet<String> = (self.overlays.iter())
                    .filter_map(|o| o.path.strip_prefix(root).ok())
                    .map(|rel| {
                        let parts = rel.components().map(|c| c.as_os_str().to_string_lossy());
                        parts.collect::<Vec<_>>().join("/")
                    })
                    .collect();
                let mut prefix = root_id(root).to_vec();
                prefix.push(b'F');
                // The file at hand; `None` when its entries do not count.
                let mut current: (Vec<u8>, Option<String>) = Default::default();
                snap.visit_prefix(&prefix, &mut |k, v| {
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    let rest = &k[prefix.len()..];
                    let Some(end) = rest.iter().position(|b| *b == 0) else {
                        return true;
                    };
                    let rel = &rest[..end];
                    if current.0.as_slice() != rel {
                        let name = std::str::from_utf8(rel).ok();
                        let name = name.filter(|n| !unsaved.contains(*n));
                        current = (rel.to_vec(), name.map(str::to_owned));
                    }
                    let (Some(rel), Some(name)) = (&current.1, name_of(v)) else {
                        return true;
                    };
                    hits.scanned += 1;
                    if let Some(rank) = rank_lower(name, query, &lower)
                        && best.wants(rank, name)
                        && let Some(d) = decode(v)
                        && (!self.types_only || d.kind.is_type())
                    {
                        best.push(hit(path_of(root, rel), d, rank));
                    }
                    true
                })
                .map_err(|e| e.to_string())?;
            }
        }
        self.unsaved.forget_all_but(&self.overlays);
        for overlay in &self.overlays {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            for d in self.unsaved.of(overlay, &self.trees).iter() {
                hits.scanned += 1;
                if let Some(rank) = rank_lower(&d.name, query, &lower)
                    && (!self.types_only || d.kind.is_type())
                {
                    best.push(hit(overlay.path.clone(), d.clone(), rank));
                }
            }
        }
        // Provider exports, current generations only.
        let facts = super::provider_facts::read_current(
            &self.store,
            &mut |d| {
                (!self.types_only
                    || DeclarationKind::from_label(&d.kind).is_some_and(DeclarationKind::is_type))
                    && rank_lower(&d.name, query, &lower).is_some()
            },
            &[],
            cancel,
        )?;
        for d in facts.declarations {
            let ide_contracts::FactTarget::Location(at) = &d.fact.target else {
                continue;
            };
            let Some((_, root)) = self.root_ids.iter().find(|(id, _)| *id == at.path.root.0) else {
                continue;
            };
            let path = at
                .path
                .path
                .parts()
                .fold(root.clone(), |p, part| p.join(part));
            best.push(DeclarationHit {
                path,
                rank: rank_lower(&d.name, query, &lower).unwrap_or(MatchRank::Subsequence),
                declaration: Declaration {
                    kind: DeclarationKind::from_label(&d.kind).unwrap_or(DeclarationKind::Variable),
                    name: d.name,
                    container: d.container,
                    line: at.start.line,
                    character: at.start.character,
                    visibility: None,
                },
                confidence: d.fact.provenance.confidence,
                source: d.fact.provenance.source.provider().to_owned(),
            });
        }
        hits.stale = facts.stale;
        (hits.items, hits.truncated) = best.finish();
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_and_garbage_is_refused() {
        let d = Declaration {
            name: "Order".into(),
            kind: DeclarationKind::Struct,
            container: Some("shop".into()),
            line: 7,
            character: 11,
            visibility: Some(Visibility::Public),
        };
        assert_eq!(decode(&encode(&d)), Some(d.clone()));
        let bare = Declaration {
            container: None,
            visibility: None,
            ..d
        };
        assert_eq!(decode(&encode(&bare)), Some(bare.clone()));
        let bytes = encode(&bare);
        for cut in 0..bytes.len() {
            assert_eq!(decode(&bytes[..cut]), None, "cut at {cut}");
        }
        assert_eq!(decode(&[200, 0, 0]), None);
    }

    #[test]
    fn ranks_follow_match_quality() {
        assert_eq!(rank("Order", "Order"), Some(MatchRank::Exact));
        assert_eq!(rank("Order", "order"), Some(MatchRank::ExactIgnoringCase));
        assert_eq!(rank("OrderLine", "ord"), Some(MatchRank::Prefix));
        assert_eq!(rank("NewOrder", "order"), Some(MatchRank::Substring));
        assert_eq!(rank("open_order_line", "ool"), Some(MatchRank::Subsequence));
        assert_eq!(rank("Order", "xyz"), None);
    }

    /// A store with `count` declarations, 40 in each file.
    fn lookup(dir: &Path, count: u32, query: &str) -> DeclarationLookup {
        let root = dir.join("work");
        let store = IndexStore::open(&dir.join("store"), &Default::default());
        let words = [
            "Order", "customer", "Invoice", "parse", "render", "http", "Client",
        ];
        let mut batch = ide_index_store::Batch::new();
        for n in 0..count {
            let word = |k: u32| words[(n.wrapping_mul(2_654_435_761) >> (k * 7)) as usize % 7];
            let name = match n {
                _ if n == count - 1 => "run".into(),
                _ => format!("{}{}Runner{n}", word(0), word(2)),
            };
            let d = Declaration {
                name,
                kind: DeclarationKind::Function,
                container: Some(format!("{}Module", word(1))),
                line: n % 1000,
                character: 4,
                visibility: None,
            };
            let mut key = root_id(&root).to_vec();
            key.extend_from_slice(format!("Fsrc/d{:03}/f{:06}.rs", n / 4000, n / 40).as_bytes());
            key.push(0);
            key.extend_from_slice(&n.to_be_bytes());
            batch.put(&key, &encode(&d)).unwrap();
            if batch.len() == 20_000 || n == count - 1 {
                store
                    .write(&DECLARATIONS_FAMILY, &std::mem::take(&mut batch))
                    .unwrap();
            }
        }
        DeclarationLookup {
            store: Arc::new(store),
            roots: vec![root.clone()],
            root_ids: vec![(1, root)],
            overlays: Vec::new(),
            unsaved: Arc::default(),
            trees: SyntaxTrees::default(),
            query: query.into(),
            limit: MAX_LOOKUP_RESULTS,
            types_only: false,
        }
    }

    /// P4H-009: the first 20,000 matches were kept, whatever came later.
    #[test]
    fn the_best_match_is_found_behind_thousands_of_others() {
        let dir = tempfile::tempdir().unwrap();
        let lookup = lookup(dir.path(), 45_000, "run");
        let hits = lookup.run(&AtomicBool::new(false)).unwrap();
        assert_eq!(hits.items[0].declaration.name, "run");
        assert_eq!(hits.items[0].rank, MatchRank::Exact);
        assert_eq!(hits.items.len(), MAX_LOOKUP_RESULTS);
        assert_eq!(hits.scanned, 45_000);
        assert!(hits.truncated);
        assert!(hits.items.is_sorted_by(|a, b| better(a, b).is_le()));
        // Exactly the best: the same as when nothing is dropped.
        let mut all = lookup;
        all.limit = 45_000;
        let all = all.run(&AtomicBool::new(false)).unwrap();
        assert!(!all.truncated);
        assert_eq!(hits.items, all.items[..MAX_LOOKUP_RESULTS]);
    }

    /// Advisory: `cargo test -p ide-core --features testing --release --lib
    /// measure_lookups -- --ignored --nocapture`.
    #[test]
    #[ignore = "measurement"]
    fn measure_lookups_in_a_very_large_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut lookup = lookup(dir.path(), 500_000, "");
        for query in ["run", "r", "customerorderrunner4999", "zzqqxx"] {
            lookup.query = query.into();
            let mut times: Vec<f64> = (0..9)
                .map(|_| {
                    let started = std::time::Instant::now();
                    lookup.run(&AtomicBool::new(false)).unwrap();
                    started.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            eprintln!(
                "{query}: median {:.0} ms, slowest {:.0} ms",
                times[4], times[8]
            );
        }
    }

    #[test]
    fn extensions_come_from_the_registry_and_lists_are_shared() {
        let mut registry = LanguageRegistry::with_builtins();
        assert!(
            DeclarationIndexer::new(&registry).is_none(),
            "no code grammar among the built-ins: no indexer, not one that reads everything"
        );
        registry
            .register(ide_languages::LanguageDefinition {
                id: ide_languages::LanguageId::new("rust"),
                name: "Rust".into(),
                extensions: vec!["rs".into()],
                file_names: Vec::new(),
                grammar: Some(GrammarId::Rust),
                server: None,
                providers: Default::default(),
                source: ide_languages::DefinitionSource::Extension("test".into()),
                icon: None,
                classify: Vec::new(),
                comments: None,
            })
            .unwrap();
        let a = DeclarationIndexer::new(&registry).unwrap();
        let b = DeclarationIndexer::new(&registry).unwrap();
        assert!(std::ptr::eq(a.spec.extensions, b.spec.extensions));
        assert!(a.spec.reads("src/main.rs"));
        assert!(!a.spec.reads("Cargo.toml"));
        let mut out = Vec::new();
        a.index("src/lib.rs", b"pub fn f() {}", &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(decode(&out[0].1).unwrap().name, "f");
        out.clear();
        a.index("src/lib.rs", &[0xff, 0xfe], &mut out).unwrap();
        assert!(out.is_empty(), "not UTF-8: nothing");
    }
}
