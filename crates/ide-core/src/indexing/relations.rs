//! The cross-language relation index (P4-015): the anchors every relation
//! provider reports for each file ([`ide_languages::relations`]), kept on
//! the coordinator with their provider as provenance, and joined into
//! edges on a worker when someone asks.
//!
//! - **Indexing** runs the providers that read a file on its bytes, with
//!   the file's declarations from its syntax tree when a provider asks
//!   for them (computed once per file). Heuristic providers are left out
//!   unless turned on.
//! - **A lookup** streams every stored anchor (bounded by
//!   [`MAX_ANCHORS`]), reads the file being asked about from its unsaved
//!   buffer when it has one, and joins anchors of the same kind and key
//!   at opposite ends. Build references and configuration keys join only
//!   within one folder; contract links may cross folders. A source whose key has several
//!   targets is **ambiguous**: every target is shown, approximate.
//!
//! Entries per file: key = ordinal (`u32`, big endian), value = one
//! JSON-encoded [`StoredAnchor`].

use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_index_store::{FamilySpec, IndexStore};
use ide_languages::LanguageRegistry;
use ide_languages::declarations::declarations_with;
use ide_languages::relations::{
    Anchor, DeclaredName, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider,
};
use ide_languages::syntax::GrammarId;
use ide_languages::syntax_service::SyntaxTrees;
use serde::{Deserialize, Serialize};

use super::declarations::{grammar_extensions, limits};
use super::worker::{Indexer, IndexerSpec, root_id};

pub const RELATIONS_ID: &str = "sorite.relations";
pub const RELATIONS_FAMILY: FamilySpec = FamilySpec {
    name: "sorite.index.relations",
    // 2: configuration keys (P4-035).
    schema: 2,
};
/// The largest file read for relations.
pub const MAX_RELATION_FILE: usize = 2 * 1024 * 1024;
/// Most anchors one lookup reads; past it the answer says it is cut.
pub const MAX_ANCHORS: usize = 500_000;
/// Most edges one lookup returns.
pub const MAX_EDGES: usize = 2_000;

/// An anchor as stored, with the provider that reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAnchor {
    #[serde(rename = "p")]
    pub provider: String,
    #[serde(rename = "k")]
    pub kind: String,
    #[serde(rename = "s")]
    pub source: bool,
    pub key: String,
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "l")]
    pub line: u32,
    #[serde(rename = "c")]
    pub character: u32,
    #[serde(rename = "e")]
    pub evidence: String,
    #[serde(rename = "f", default)]
    pub file_level: bool,
}

impl StoredAnchor {
    fn from_anchor(provider: &str, a: &Anchor) -> Self {
        Self {
            provider: provider.to_owned(),
            kind: a.kind.key().to_owned(),
            source: a.end == End::Source,
            key: a.key.clone(),
            name: a.name.clone(),
            line: a.line,
            character: a.character,
            evidence: a.evidence.clone(),
            file_level: a.file_level,
        }
    }

    pub fn kind(&self) -> Option<RelationKind> {
        RelationKind::from_key(&self.kind)
    }

    /// Whether the UTF-16 position is on its name.
    fn covers(&self, line: u32, character: u32) -> bool {
        let len = self.name.chars().map(char::len_utf16).sum::<usize>() as u32;
        !self.file_level
            && self.line == line
            && character >= self.character
            && character <= self.character + len
    }
}

/// Runs the relation providers over each file they read.
pub struct RelationIndexer {
    spec: IndexerSpec,
    providers: Vec<Arc<dyn RelationProvider>>,
    grammars: HashMap<String, GrammarId>,
    trees: SyntaxTrees,
}

impl std::fmt::Debug for RelationIndexer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelationIndexer")
            .field("providers", &self.providers.len())
            .finish()
    }
}

/// The `'static` extension list for a set of providers (made once per
/// distinct list, as for the declaration index).
fn interned(mut extensions: Vec<String>) -> &'static [&'static str] {
    use std::sync::{Mutex, OnceLock};
    static LISTS: OnceLock<Mutex<Vec<&'static [&'static str]>>> = OnceLock::new();
    extensions.sort();
    extensions.dedup();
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

impl RelationIndexer {
    /// The indexer for `providers` (heuristic ones only when `heuristics`
    /// is on); `None` when there is none.
    pub fn new(
        registry: &LanguageRegistry,
        providers: Vec<Arc<dyn RelationProvider>>,
        heuristics: bool,
    ) -> Option<Self> {
        let providers: Vec<_> = providers
            .into_iter()
            .filter(|p| heuristics || !p.spec().heuristic)
            .collect();
        if providers.is_empty() {
            return None;
        }
        let mut extensions: Vec<String> = Vec::new();
        for p in &providers {
            let spec = p.spec();
            extensions.extend(spec.extensions.iter().map(|e| e.to_ascii_lowercase()));
            extensions.extend(
                spec.file_names
                    .iter()
                    .filter_map(|n| n.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())),
            );
        }
        Some(Self {
            spec: IndexerSpec {
                id: RELATIONS_ID,
                family: RELATIONS_FAMILY,
                extensions: interned(extensions),
                manifests: &[],
                max_file_bytes: MAX_RELATION_FILE,
                postings: None,
            },
            providers,
            grammars: grammar_extensions(registry).into_iter().collect(),
            trees: SyntaxTrees::default(),
        })
    }

    /// As [`super::declarations::DeclarationIndexer::with_trees`].
    pub fn with_trees(self, trees: SyntaxTrees) -> Self {
        Self { trees, ..self }
    }

    pub fn providers(&self) -> &[Arc<dyn RelationProvider>] {
        &self.providers
    }

    fn grammar(&self, rel: &str) -> Option<GrammarId> {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let (_, ext) = name.rsplit_once('.')?;
        self.grammars.get(&ext.to_ascii_lowercase()).copied()
    }

    /// Every anchor of one file, with its provider.
    pub fn anchors_of(&self, rel: &str, text: &str) -> Vec<StoredAnchor> {
        let cached: OnceCell<Vec<DeclaredName>> = OnceCell::new();
        let declared = || {
            cached
                .get_or_init(|| {
                    self.grammar(rel)
                        .and_then(|g| declarations_with(&self.trees, g, text, &limits()).ok())
                        .map(|found| {
                            found
                                .items
                                .into_iter()
                                .map(|d| DeclaredName {
                                    is_type: d.kind.is_type(),
                                    name: d.name,
                                    line: d.line,
                                    character: d.character,
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .clone()
        };
        let input = FileInput {
            rel,
            text,
            declarations: &declared,
        };
        let mut out = Vec::new();
        let mut found = Vec::new();
        for p in &self.providers {
            if !p.spec().reads(rel) {
                continue;
            }
            found.clear();
            p.anchors(&input, &mut found);
            found.truncate(MAX_ANCHORS_PER_FILE);
            out.extend(
                found
                    .iter()
                    .map(|a| StoredAnchor::from_anchor(p.spec().id, a)),
            );
            if out.len() >= MAX_ANCHORS_PER_FILE {
                out.truncate(MAX_ANCHORS_PER_FILE);
                break;
            }
        }
        out
    }
}

impl Indexer for RelationIndexer {
    fn spec(&self) -> &IndexerSpec {
        &self.spec
    }

    fn wants(&self, rel: &str) -> bool {
        self.providers.iter().any(|p| p.spec().reads(rel))
    }

    fn index(
        &self,
        rel: &str,
        bytes: &[u8],
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<(), String> {
        if !self.wants(rel) {
            return Ok(());
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Ok(());
        };
        for (i, a) in self.anchors_of(rel, text).iter().enumerate() {
            let value = serde_json::to_vec(a).map_err(|e| e.to_string())?;
            out.push(((i as u32).to_be_bytes().to_vec(), value));
        }
        Ok(())
    }
}

/// One end of an edge, located.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationEnd {
    pub path: PathBuf,
    pub line: u32,
    pub character: u32,
    pub name: String,
    pub file_level: bool,
}

/// An edge from the place asked about to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationEdge {
    pub kind: RelationKind,
    /// The provider of the far end (provenance).
    pub provider: String,
    /// The anchor at the place asked about.
    pub here: RelationEnd,
    pub there: RelationEnd,
    /// Whether `there` is the target (the contract, the project) or the
    /// source (generated code, a build file referring here).
    pub there_is_target: bool,
    /// The source's evidence, and the target's.
    pub evidence: String,
    /// The source's key has more than one target.
    pub ambiguous: bool,
}

/// What a lookup asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupMode {
    /// Edges of the anchor at the position, or of the whole file when
    /// there is none there.
    At,
    /// Only edges of a named anchor at the position (for usages).
    Usages,
    /// Edges of every anchor of the file.
    File,
}

/// A lookup's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelationHits {
    pub edges: Vec<RelationEdge>,
    /// More anchors or edges than were kept.
    pub truncated: bool,
    /// Anchors read.
    pub scanned: usize,
}

/// A lookup to run on a worker.
#[derive(Debug)]
pub struct RelationLookup {
    pub(crate) store: Option<Arc<IndexStore>>,
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) indexer: Arc<RelationIndexer>,
    /// The file asked about, its folder and relative path, and its text
    /// when it has unsaved changes (otherwise read from the store).
    pub(crate) path: PathBuf,
    pub(crate) root: PathBuf,
    pub(crate) rel: String,
    pub(crate) overlay: Option<String>,
    pub(crate) line: u32,
    pub(crate) character: u32,
    pub(crate) mode: LookupMode,
}

struct Located {
    root: usize,
    path: PathBuf,
    anchor: StoredAnchor,
}

impl RelationLookup {
    pub fn run(&self, cancel: &AtomicBool) -> Result<RelationHits, String> {
        let mut hits = RelationHits::default();
        let all = self.load(cancel, &mut hits.truncated)?;
        self.join(all, hits)
    }

    /// Every stored anchor of the open folders (the asked file's from its
    /// unsaved text when it has some).
    fn load(&self, cancel: &AtomicBool, truncated: &mut bool) -> Result<Vec<Located>, String> {
        let mut all: Vec<Located> = Vec::new();
        let snap = match &self.store {
            Some(store) => match store.read(&RELATIONS_FAMILY) {
                Ok(s) => Some(s),
                Err(ide_index_store::StoreError::Missing) => None,
                Err(e) => return Err(e.to_string()),
            },
            None => None,
        };
        let here_root = self.roots.iter().position(|r| *r == self.root);
        if let Some(snap) = &snap {
            for (ri, root) in self.roots.iter().enumerate() {
                let mut prefix = root_id(root).to_vec();
                prefix.push(b'F');
                let mut current: Option<(Vec<u8>, Option<PathBuf>)> = None;
                snap.visit_prefix(&prefix, &mut |k, v| {
                    if cancel.load(Ordering::Relaxed) {
                        return false;
                    }
                    if all.len() >= MAX_ANCHORS {
                        *truncated = true;
                        return false;
                    }
                    let rest = &k[prefix.len()..];
                    let Some(end) = rest.iter().position(|b| *b == 0) else {
                        return true;
                    };
                    let rel = &rest[..end];
                    if current.as_ref().is_none_or(|(r, _)| r.as_slice() != rel) {
                        let path = std::str::from_utf8(rel)
                            .ok()
                            .map(|rel| rel.split('/').fold(root.clone(), |p, part| p.join(part)));
                        // The unsaved buffer answers for the file asked about.
                        let path = path.filter(|p| !(self.overlay.is_some() && *p == self.path));
                        current = Some((rel.to_vec(), path));
                    }
                    if let Some((_, Some(path))) = &current
                        && let Ok(anchor) = serde_json::from_slice::<StoredAnchor>(v)
                    {
                        all.push(Located {
                            root: ri,
                            path: path.clone(),
                            anchor,
                        });
                    }
                    true
                })
                .map_err(|e| e.to_string())?;
            }
        }
        if let (Some(text), Some(ri)) = (&self.overlay, here_root) {
            for anchor in self.indexer.anchors_of(&self.rel, text) {
                all.push(Located {
                    root: ri,
                    path: self.path.clone(),
                    anchor,
                });
            }
        }
        Ok(all)
    }

    fn join(&self, all: Vec<Located>, mut hits: RelationHits) -> Result<RelationHits, String> {
        hits.scanned = all.len();
        let mine: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, l)| l.path == self.path)
            .map(|(i, _)| i)
            .collect();
        let mut selected: Vec<usize> = mine
            .iter()
            .copied()
            .filter(|i| all[*i].anchor.covers(self.line, self.character))
            .collect();
        match self.mode {
            LookupMode::At if selected.is_empty() => {
                selected = mine
                    .iter()
                    .copied()
                    .filter(|i| all[*i].anchor.file_level)
                    .collect();
            }
            LookupMode::File => selected = mine,
            _ => {}
        }
        if selected.is_empty() {
            return Ok(hits);
        }
        let mut by_key: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
        for (i, l) in all.iter().enumerate() {
            by_key
                .entry((l.anchor.kind.as_str(), l.anchor.key.as_str()))
                .or_default()
                .push(i);
        }
        // The targets each source links to.
        let mut seen: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in selected {
            let a = &all[i];
            let Some(kind) = a.anchor.kind() else {
                continue;
            };
            let Some(partners) = by_key.get(&(a.anchor.kind.as_str(), a.anchor.key.as_str()))
            else {
                continue;
            };
            for j in partners {
                let b = &all[*j];
                if b.anchor.source == a.anchor.source {
                    continue;
                }
                let (from, to) = if a.anchor.source { (i, *j) } else { (*j, i) };
                let targets = seen
                    .entry(from)
                    .or_insert_with(|| targets_of(&all, kind, from, partners));
                if targets.binary_search(&to).is_err() {
                    continue;
                }
                if hits.edges.len() >= MAX_EDGES {
                    hits.truncated = true;
                    break;
                }
                let (source, target) = if a.anchor.source { (a, b) } else { (b, a) };
                let ambiguous = targets.len() > 1;
                let end = |l: &Located| RelationEnd {
                    path: l.path.clone(),
                    line: l.anchor.line,
                    character: l.anchor.character,
                    name: l.anchor.name.clone(),
                    file_level: l.anchor.file_level,
                };
                hits.edges.push(RelationEdge {
                    kind,
                    provider: b.anchor.provider.clone(),
                    here: end(a),
                    there: end(b),
                    there_is_target: !b.anchor.source,
                    evidence: format!("{}; {}", source.anchor.evidence, target.anchor.evidence),
                    ambiguous,
                });
            }
        }
        // Among an ambiguous key's targets the nearest folder comes first
        // (a workspace's own package before a same-named one elsewhere);
        // all stay listed and approximate.
        hits.edges.sort_by(|x, y| {
            let dx = folder_distance(&x.here.path, &x.there.path);
            let dy = folder_distance(&y.here.path, &y.there.path);
            (x.ambiguous, x.kind, dx, &x.there.path, x.there.line).cmp(&(
                y.ambiguous,
                y.kind,
                dy,
                &y.there.path,
                y.there.line,
            ))
        });
        hits.edges.dedup();
        Ok(hits)
    }
}

/// A key the configuration files set, to offer where one is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigKeyHit {
    /// The whole key as written.
    pub key: String,
    /// The files that set it, nearest first, relative to the folder.
    pub files: Vec<String>,
}

impl RelationLookup {
    /// The configuration keys whose anchor key starts with `scope`, those
    /// set nearest to the asked file first; bounded by [`MAX_EDGES`].
    pub fn config_keys(
        &self,
        scope: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<ConfigKeyHit>, String> {
        let mut cut = false;
        let mut found: Vec<(usize, Located)> = self
            .load(cancel, &mut cut)?
            .into_iter()
            .filter(|l| {
                !l.anchor.source
                    && l.anchor.kind() == Some(RelationKind::ConfigBinding)
                    && self.roots.get(l.root) == Some(&self.root)
                    && l.anchor.key.len() > scope.len()
                    && l.anchor.key.starts_with(scope)
            })
            .map(|l| (folder_distance(&self.path, &l.path), l))
            .collect();
        found.sort_by(|(x, a), (y, b)| {
            (x, &a.path, a.anchor.line, a.anchor.character).cmp(&(
                y,
                &b.path,
                b.anchor.line,
                b.anchor.character,
            ))
        });
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut out: Vec<ConfigKeyHit> = Vec::new();
        for (_, l) in found {
            let file = l
                .path
                .strip_prefix(&self.root)
                .unwrap_or(&l.path)
                .to_string_lossy()
                .replace('\\', "/");
            match at.get(&l.anchor.key) {
                Some(i) => {
                    if !out[*i].files.contains(&file) {
                        out[*i].files.push(file);
                    }
                }
                None if out.len() < MAX_EDGES => {
                    at.insert(l.anchor.key, out.len());
                    out.push(ConfigKeyHit {
                        key: l.anchor.evidence,
                        files: vec![file],
                    });
                }
                None => {}
            }
        }
        Ok(out)
    }
}

/// The build-reference providers whose edges were measured on the
/// dogfooding corpus and found precise enough to rewrite on a move
/// (ledger, P4-015: every reviewed edge correct). A provider not listed
/// here is shown for review, never rewritten.
pub const AUTOMATED_PROVIDERS: &[&str] = &[
    "sorite.relations.cargo",
    "sorite.relations.cmake",
    "sorite.relations.maven",
    "sorite.relations.msbuild",
];

/// A build reference that names something a move takes along (P4-015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedReference {
    pub provider: String,
    /// The build file that refers; `name` is the reference as written.
    pub source: RelationEnd,
    /// The file carrying the target anchor (a manifest, a project file).
    pub target: PathBuf,
    /// The open folder both are in.
    pub root: PathBuf,
    pub evidence: String,
    /// The reference's key has more than one target in its folder.
    pub ambiguous: bool,
}

impl RelationLookup {
    /// The build references (from anywhere in the open folders) whose
    /// target file is the moved path or lies under it; the moved path is
    /// the lookup's `path`. `true` when more anchors exist than were read.
    pub fn references_into(
        &self,
        cancel: &AtomicBool,
    ) -> Result<(Vec<MovedReference>, bool), String> {
        let mut truncated = false;
        let all = self.load(cancel, &mut truncated)?;
        let build = RelationKind::BuildReference.key();
        let mut targets: HashMap<(usize, &str), Vec<usize>> = HashMap::new();
        for (i, l) in all.iter().enumerate() {
            if l.anchor.kind == build && !l.anchor.source {
                targets
                    .entry((l.root, l.anchor.key.as_str()))
                    .or_default()
                    .push(i);
            }
        }
        let mut out = Vec::new();
        for s in all
            .iter()
            .filter(|l| l.anchor.kind == build && l.anchor.source)
        {
            let Some(found) = targets.get(&(s.root, s.anchor.key.as_str())) else {
                continue;
            };
            for t in found.iter().map(|t| &all[*t]) {
                if !t.path.starts_with(&self.path) {
                    continue;
                }
                out.push(MovedReference {
                    provider: s.anchor.provider.clone(),
                    source: RelationEnd {
                        path: s.path.clone(),
                        line: s.anchor.line,
                        character: s.anchor.character,
                        name: s.anchor.name.clone(),
                        file_level: s.anchor.file_level,
                    },
                    target: t.path.clone(),
                    root: self.roots[s.root].clone(),
                    evidence: s.anchor.evidence.clone(),
                    ambiguous: found.len() > 1,
                });
                if out.len() >= MAX_EDGES {
                    return Ok((out, true));
                }
            }
        }
        out.sort_by(|a, b| (&a.source.path, a.source.line).cmp(&(&b.source.path, b.source.line)));
        out.dedup();
        Ok((out, truncated))
    }
}

/// What a move does to one written reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rewrite {
    /// The reference names no path (`workspace:*`, a package name): a move
    /// does not change it.
    NotAPath,
    /// It still names the same thing after the move.
    Unchanged,
    /// The text to write in place of the written reference.
    Write(String),
    /// It names the moved thing but cannot be rewritten safely: why.
    Refused(String),
}

/// How the reference `written` in the build file `source` (which names
/// the target file `target` or that file's folder) must read after `from`
/// moves to `to`. All paths are relative to the same open folder,
/// `/`-separated. The separator style, a leading `./`, a trailing
/// separator and a `file:`-style scheme are kept; text with escapes or
/// markup entities is refused rather than guessed at.
pub fn rewrite_reference(
    source: &str,
    written: &str,
    target: &str,
    from: &str,
    to: &str,
) -> Rewrite {
    let (scheme, path) = match written.split_once(':') {
        Some((scheme, rest))
            if scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphabetic()) =>
        {
            (&written[..scheme.len() + 1], rest)
        }
        _ => ("", written),
    };
    let parent = |p: &str| {
        p.rsplit_once('/')
            .map_or(String::new(), |(d, _)| d.to_owned())
    };
    let source_dir = parent(source);
    let Some(resolved) = ide_languages::relations::resolve(&source_dir, path) else {
        return Rewrite::NotAPath;
    };
    let named = if resolved == target {
        target.to_owned()
    } else if resolved == parent(target) {
        parent(target)
    } else {
        return Rewrite::NotAPath;
    };
    let moved = |p: &str| -> String {
        if p == from {
            to.to_owned()
        } else if from.is_empty() {
            format!("{to}/{p}")
        } else if let Some(rest) = p.strip_prefix(from).filter(|r| r.starts_with('/')) {
            format!("{to}{rest}")
        } else {
            p.to_owned()
        }
    };
    let before = relative(&source_dir, &named);
    let after = relative(&parent(&moved(source)), &moved(&named));
    if before == after {
        return Rewrite::Unchanged;
    }
    if path.contains(['"', '\'', '&', '<', '>']) || path.contains("\\\\") {
        return Rewrite::Refused(format!(
            "{written} is written with quotes, escapes or entities; update it by hand"
        ));
    }
    let backslash = path.contains('\\') && !path.contains('/');
    let mut text = after;
    if (path.starts_with("./") || path.starts_with(".\\")) && !text.starts_with("..") && text != "."
    {
        text = format!("./{text}");
    }
    if (path.ends_with('/') || path.ends_with('\\')) && !text.ends_with('/') {
        text.push('/');
    }
    if backslash {
        text = text.replace('/', "\\");
    }
    Rewrite::Write(format!("{scheme}{text}"))
}

/// `to` relative to the folder `from` (both `/`-separated, relative to
/// the same root); `.` for the folder itself.
fn relative(from: &str, to: &str) -> String {
    let a: Vec<&str> = from.split('/').filter(|p| !p.is_empty()).collect();
    let b: Vec<&str> = to.split('/').filter(|p| !p.is_empty()).collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<&str> = std::iter::repeat_n("..", a.len() - common).collect();
    parts.extend(&b[common..]);
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// The targets among `partners` (ascending, one key) that `source` links
/// to. A build reference stays in its workspace folder. A reader of a
/// configuration key also sees its own project's settings files when they
/// set the key ([`home_depth`]), and every one that sets it when none does
/// (a library several programs use).
fn targets_of(
    all: &[Located],
    kind: RelationKind,
    source: usize,
    partners: &[usize],
) -> Vec<usize> {
    let source = &all[source];
    let mut out: Vec<usize> = partners
        .iter()
        .copied()
        .filter(|j| !all[*j].anchor.source)
        .collect();
    if matches!(
        kind,
        RelationKind::BuildReference | RelationKind::ConfigBinding
    ) {
        out.retain(|j| all[*j].root == source.root);
    }
    if kind == RelationKind::ConfigBinding {
        let depth = |j: &usize| home_depth(&source.path, &all[*j].path);
        if let Some(nearest) = out.iter().filter_map(depth).max() {
            out.retain(|j| depth(j) == Some(nearest));
        }
    }
    out
}

/// How deep the project of the settings file `settings` is, when `reader`
/// belongs to it: the settings file's own folder, or for the Maven and
/// Gradle layout (`shop/src/main/resources`) the folder around `src`.
fn home_depth(reader: &Path, settings: &Path) -> Option<usize> {
    let folder = settings.parent()?;
    let home = folder
        .ancestors()
        .find(|a| {
            a.file_name().is_some_and(|n| n == "main" || n == "test")
                && a.parent().is_some_and(|p| p.ends_with("src"))
        })
        .and_then(|a| a.parent()?.parent())
        .unwrap_or(folder);
    reader.starts_with(home).then(|| home.components().count())
}

/// How many folders apart two files are: the folders of each below
/// their deepest common folder, summed.
fn folder_distance(a: &Path, b: &Path) -> usize {
    let a: Vec<_> = a
        .parent()
        .map(|p| p.components().collect())
        .unwrap_or_default();
    let b: Vec<_> = b
        .parent()
        .map(|p| p.components().collect())
        .unwrap_or_default();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    a.len() + b.len() - 2 * common
}

/// Every edge between the files under `root`, read straight from disk
/// with `indexer` (no store): for measuring precision on a corpus and in
/// tests. Bounded by `max_files`; files over [`MAX_RELATION_FILE`] are
/// skipped.
pub fn scan_edges(
    indexer: &RelationIndexer,
    root: &Path,
    files: &[String],
    max_files: usize,
) -> Vec<(RelationEdge, String)> {
    let mut all: Vec<Located> = Vec::new();
    for rel in files.iter().take(max_files) {
        if !indexer.spec.reads(rel) {
            continue;
        }
        let path = rel
            .split('/')
            .fold(root.to_path_buf(), |p, part| p.join(part));
        let Some(text) = ide_languages::support::read_small_file(&path, MAX_RELATION_FILE as u64)
        else {
            continue;
        };
        for anchor in indexer.anchors_of(rel, &text) {
            all.push(Located {
                root: 0,
                path: path.clone(),
                anchor,
            });
        }
    }
    let mut targets: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (i, l) in all.iter().enumerate() {
        if !l.anchor.source {
            targets
                .entry((l.anchor.kind.as_str(), l.anchor.key.as_str()))
                .or_default()
                .push(i);
        }
    }
    let mut out = Vec::new();
    for (i, s) in all.iter().enumerate().filter(|(_, l)| l.anchor.source) {
        let Some(kind) = s.anchor.kind() else {
            continue;
        };
        let Some(found) = targets.get(&(s.anchor.kind.as_str(), s.anchor.key.as_str())) else {
            continue;
        };
        let found = targets_of(&all, kind, i, found);
        for t in &found {
            let t = &all[*t];
            let end = |l: &Located| RelationEnd {
                path: l.path.clone(),
                line: l.anchor.line,
                character: l.anchor.character,
                name: l.anchor.name.clone(),
                file_level: l.anchor.file_level,
            };
            out.push((
                RelationEdge {
                    kind,
                    provider: s.anchor.provider.clone(),
                    here: end(s),
                    there: end(t),
                    there_is_target: true,
                    evidence: format!("{}; {}", s.anchor.evidence, t.anchor.evidence),
                    ambiguous: found.len() > 1,
                },
                s.anchor.key.clone(),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_project_gets_its_references_rewritten_in_their_style() {
        use Rewrite::*;
        // Cargo: a path dependency on a crate folder that moves.
        let r = rewrite_reference(
            "app/Cargo.toml",
            "../core",
            "core/Cargo.toml",
            "core",
            "libs/core",
        );
        assert_eq!(r, Write("../libs/core".into()));
        // The referring project moves instead.
        let r = rewrite_reference(
            "app/Cargo.toml",
            "../core",
            "core/Cargo.toml",
            "app",
            "bin/app",
        );
        assert_eq!(r, Write("../../core".into()));
        // Both move together: nothing changes.
        let r = rewrite_reference(
            "w/app/Cargo.toml",
            "../core",
            "w/core/Cargo.toml",
            "w",
            "x/w",
        );
        assert_eq!(r, Unchanged);
        // A workspace member list in the root manifest.
        let r = rewrite_reference(
            "Cargo.toml",
            "crates/core",
            "crates/core/Cargo.toml",
            "crates",
            "libs",
        );
        assert_eq!(r, Write("libs/core".into()));
        // MSBuild: a file reference with backslashes, the file renamed.
        let r = rewrite_reference(
            "src/App/App.csproj",
            "..\\Core\\Core.csproj",
            "src/Core/Core.csproj",
            "src/Core/Core.csproj",
            "src/Core/Domain.csproj",
        );
        assert_eq!(r, Write("..\\Core\\Domain.csproj".into()));
        // npm: the scheme and a leading ./ stay.
        let r = rewrite_reference(
            "package.json",
            "file:./packages/util",
            "packages/util/package.json",
            "packages/util",
            "packages/shared",
        );
        assert_eq!(r, Write("file:./packages/shared".into()));
        // Names, not paths, are left alone.
        let r = rewrite_reference(
            "package.json",
            "workspace:*",
            "packages/util/package.json",
            "packages/util",
            "x",
        );
        assert_eq!(r, NotAPath);
        // Something else entirely.
        let r = rewrite_reference("Cargo.toml", "other", "core/Cargo.toml", "core", "x");
        assert_eq!(r, NotAPath);
        // Entities are refused, not guessed at.
        let r = rewrite_reference(
            "a/A.csproj",
            "../B&amp;C/B.csproj",
            "B&amp;C/B.csproj",
            "B&amp;C",
            "D",
        );
        assert!(matches!(r, Refused(_)));
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative("a/b", "a/c"), "../c");
        assert_eq!(relative("", "a"), "a");
        assert_eq!(relative("a", "a"), ".");
        assert_eq!(relative("a/b/c", ""), "../../..");
    }

    #[test]
    fn the_nearest_folder_is_nearest() {
        let d = |a: &str, b: &str| folder_distance(Path::new(a), Path::new(b));
        assert_eq!(
            d("/w/pnpm/package.json", "/w/pnpm/packages/util/package.json"),
            2
        );
        assert_eq!(
            d("/w/pnpm/package.json", "/w/yarn/packages/util/package.json"),
            4
        );
        assert_eq!(d("/w/a/x.rs", "/w/a/y.rs"), 0);
    }

    #[test]
    fn anchors_round_trip_and_cover_their_name() {
        let a = StoredAnchor {
            provider: "p".into(),
            kind: "build".into(),
            source: true,
            key: "cargo:core".into(),
            name: "../cöre".into(),
            line: 3,
            character: 10,
            evidence: "path dependency".into(),
            file_level: false,
        };
        let v = serde_json::to_vec(&a).unwrap();
        assert_eq!(serde_json::from_slice::<StoredAnchor>(&v).unwrap(), a);
        assert!(a.covers(3, 10) && a.covers(3, 17) && !a.covers(3, 18) && !a.covers(2, 10));
        assert_eq!(a.kind(), Some(RelationKind::BuildReference));
    }
}
