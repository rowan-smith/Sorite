//! Editor decorations: ordered, bounded layers over the text.
//!
//! Two kinds of provider feed them (`sorite.decorations`):
//!
//! - **Version 1, pattern decorations**: a manifest regular expression
//!   painted as a background ([`PatternDecorationProvider`]).
//! - **Version 2, computed decorations** (ADR 0073): a compiled-in
//!   [`ScanProvider`] bound by an extension through
//!   `contributes.capabilities`. The [`Decorations`] subsystem keeps each
//!   provider's scan state at checkpoints every [`CHECKPOINT_LINES`]
//!   lines per document, so decorating the visible lines resumes from the
//!   nearest valid checkpoint. An edit drops only the checkpoints after
//!   it. Where no valid checkpoint is near the visible lines, the
//!   provider's decorations are omitted for that request, and later turns
//!   fill the checkpoints in bounded steps ([`FILL_LINES_PER_TURN`]) and
//!   mark `Invalidation::Decorations` when they can be drawn. Nothing is
//!   guessed.
//!
//! - **Version 3, line decorations**: a compiled-in [`LineProvider`] that
//!   turns facts of the session (problems) into a note after a line, a tint
//!   or a mark ([`crate::Ide::line_decorations`]). Nothing is cached: the
//!   facts change more often than they are drawn.
//!
//! Providers compute decorations for the visible lines only and are capped
//! at [`MAX_DECORATIONS_PER_PROVIDER`]. Providers never draw: the UI owns
//! rendering and paints layers in ascending [`DecorationLayer`] order, so a
//! later layer (diagnostics) stays visible over an earlier one (extension
//! highlights). Syntax colouring is not a decoration; it is the base text
//! style.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use ide_contracts::decorations::{
    ACTIVE_REACH, ComputedDecoration, ComputedKind, Facts, Line, LineDecoration, LineForm,
    LineProvider, MAX_NOTE_CHARS, MAX_PER_LINE, Problem, ScanContext, ScanProvider, ScanState,
    Tone,
};
use ide_extensions::{Contributed, DecorationContribution, DecorationStyle};
use ide_languages::LanguageId;
use ide_text::Document;
use regex::{Regex, RegexBuilder};

use crate::documents::{DocumentDiagnostic, Severity};

pub const MAX_DECORATIONS_PER_PROVIDER: usize = 2_000;
/// Lines longer than this are skipped by pattern providers.
pub const MAX_DECORATED_LINE_CHARS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecorationLayer {
    /// Code the build does not compile, under everything else.
    Inactive = 5,
    Extension = 10,
    Diagnostics = 20,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationKind {
    /// Tinted background behind the range.
    Background(DecorationStyle),
    /// Wavy underline (diagnostics).
    Underline(DecorationStyle),
    /// A computed decoration (`sorite.decorations` 2): a foreground role
    /// or an indentation guide. Colours are theme roles
    /// ([`crate::Ide::colour_role`]).
    Computed(ComputedKind),
    /// Code the active build configuration does not compile (a disabled
    /// `cfg` or feature, a skipped preprocessor branch) or that the
    /// server tagged unnecessary: text drawn faded.
    Inactive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoration {
    pub layer: DecorationLayer,
    /// Char range in the document.
    pub range: Range<usize>,
    pub kind: DecorationKind,
    /// Hover text, if any.
    pub tooltip: Option<String>,
}

/// Computes decorations for a range of lines.
pub trait DecorationProvider: std::fmt::Debug {
    fn id(&self) -> &str;
    fn layer(&self) -> DecorationLayer;
    fn applies_to(&self, language: &LanguageId) -> bool;
    fn decorate(&self, document: &Document, lines: Range<usize>, out: &mut Vec<Decoration>);
}

/// Pattern decorations contributed declaratively by extensions.
#[derive(Debug)]
pub struct PatternDecorationProvider {
    id: String,
    regex: Regex,
    style: DecorationStyle,
    languages: Vec<String>,
}

impl PatternDecorationProvider {
    pub fn from_contribution(
        contributed: &Contributed<DecorationContribution>,
    ) -> Result<Self, regex::Error> {
        let item = &contributed.item;
        let regex = RegexBuilder::new(&item.pattern)
            .size_limit(256 * 1024)
            .build()?;
        Ok(Self {
            id: contributed.qualified_id(&item.id),
            regex,
            style: item.style,
            languages: item.languages.clone(),
        })
    }
}

impl DecorationProvider for PatternDecorationProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn layer(&self) -> DecorationLayer {
        DecorationLayer::Extension
    }

    fn applies_to(&self, language: &LanguageId) -> bool {
        self.languages
            .iter()
            .any(|l| l == "*" || l == language.as_str())
    }

    fn decorate(&self, document: &Document, lines: Range<usize>, out: &mut Vec<Decoration>) {
        let budget_end = out.len() + MAX_DECORATIONS_PER_PROVIDER;
        let mut text = String::new();
        for line in lines.start..lines.end.min(document.len_lines()) {
            let Some(slice) = document.line(line) else {
                break;
            };
            if slice.len_chars() > MAX_DECORATED_LINE_CHARS {
                continue;
            }
            text.clear();
            text.extend(slice.chunks());
            let line_start = document.line_to_char(line);
            for found in self.regex.find_iter(&text) {
                if out.len() >= budget_end {
                    return;
                }
                let start = line_start + text[..found.start()].chars().count();
                let end = start + found.as_str().chars().count();
                out.push(Decoration {
                    layer: DecorationLayer::Extension,
                    range: start..end,
                    kind: DecorationKind::Background(self.style),
                    tooltip: None,
                });
            }
        }
    }
}

/// The contract id of decorations.
pub(crate) const CONTRACT: &str = "sorite.decorations";

/// Lines between checkpoints of a provider's scan state.
pub const CHECKPOINT_LINES: usize = 256;
/// Checkpoints kept per document and provider (about a million lines);
/// past the last one decorations are omitted.
pub const MAX_CHECKPOINTS: usize = 4_096;
/// Lines one request may scan beyond the visible ones to reach them from
/// a checkpoint (the gap to the next checkpoint, at most).
pub const MAX_REQUEST_SCAN: usize = CHECKPOINT_LINES + 2_048;
/// Lines filled per owner turn while a request waits for checkpoints.
pub const FILL_LINES_PER_TURN: usize = 8_192;
/// Owner-thread time one turn may spend filling; checked after each
/// checkpoint gap, so a turn ends at most one gap past it.
pub const FILL_TIME_PER_TURN: std::time::Duration = std::time::Duration::from_millis(2);
/// Document and provider pairs with cached checkpoints; the least
/// recently used is dropped past this.
pub const MAX_CACHES: usize = 128;
/// Lines longer than this end a computed scan: decorations after it are
/// omitted rather than scanning an unbounded line.
pub const MAX_SCANNED_LINE_CHARS: usize = 65_536;

/// The text a computed scan reads, with what the context needs.
/// What a pointer on mixed indentation is told.
const MIXED_INDENTATION: &str =
    "Tabs and spaces are mixed here: how deep this line stands depends on the tab size";

pub(crate) struct ScanInput<'a> {
    pub(crate) document: &'a Document,
    pub(crate) revision: u64,
    pub(crate) language: &'a str,
    pub(crate) tab_size: u32,
    /// The language's comment marks.
    pub(crate) comments: ide_contracts::decorations::Comments<'a>,
    /// The primary caret's line, for the active guide run.
    pub(crate) caret_line: Option<usize>,
    /// The block the syntax tree knows around that line.
    pub(crate) block: Option<&'a ide_languages::Block>,
}

/// The settings of one extension, as a provider reads them.
pub(crate) type SettingsOf<'a> =
    &'a dyn Fn(&str, &str) -> Option<ide_contracts::decorations::SettingValue>;

#[derive(Debug, Default)]
struct Cache {
    /// The revision the checkpoints are valid for.
    revision: u64,
    /// The state at the start of line `k * CHECKPOINT_LINES`, contiguous
    /// from the start of the document.
    checkpoints: Vec<ScanState>,
    /// The scan stopped at this line: nothing after it is resolved.
    unresolved_at: Option<usize>,
    last_used: u64,
}

#[derive(Debug, Default)]
struct Caches {
    entries: BTreeMap<(u64, String), Cache>,
    /// Requests that found no checkpoint near enough: (document, provider)
    /// and the line they wait for.
    pending: BTreeMap<(u64, String), usize>,
    clock: u64,
}

/// The decorations subsystem (ADR 0054): pattern providers, bound
/// computed providers and their checkpoint caches. Built from the active
/// extensions; a provider exists only while its extension is active.
#[derive(Debug, Default)]
pub(crate) struct Decorations {
    patterns: Vec<PatternDecorationProvider>,
    /// Computed providers compiled into this build, by id.
    available: BTreeMap<String, Arc<dyn ScanProvider>>,
    /// Bound by active extensions, in binding order.
    bound: Vec<Arc<dyn ScanProvider>>,
    /// Line providers compiled into this build, by id, and those bound.
    available_lines: BTreeMap<String, Arc<dyn LineProvider>>,
    bound_lines: Vec<Arc<dyn LineProvider>>,
    /// The lexical highlighters of languages without a grammar (P4-035),
    /// from the languages' analysis providers. They draw first, under the
    /// bound providers' decorations.
    highlighters: Vec<Arc<dyn ScanProvider>>,
    /// Interior: requests take `&self` and fill caches as they go.
    caches: Mutex<Caches>,
}

impl crate::subsystem::Subsystem for Decorations {}

impl Decorations {
    pub(crate) fn new(
        available: Vec<Arc<dyn ScanProvider>>,
        lines: Vec<Arc<dyn LineProvider>>,
    ) -> Self {
        Self {
            available_lines: lines.into_iter().map(|p| (p.id().to_owned(), p)).collect(),
            available: available
                .into_iter()
                .map(|p| (p.id().to_owned(), p))
                .collect(),
            ..Self::default()
        }
    }

    /// Whether a provider with this id is compiled in, for a binding of
    /// `version` of the contract.
    pub(crate) fn is_available(&self, id: &str, version: u32) -> bool {
        if version >= 3 {
            self.available_lines.contains_key(id)
        } else {
            self.available.contains_key(id)
        }
    }

    /// Whether a line provider is bound: without one there is nothing to
    /// compute for a line.
    pub(crate) fn has_lines(&self) -> bool {
        !self.bound_lines.is_empty()
    }

    /// Whether an extension that is on shows who changed a line last.
    pub(crate) fn reads_changes(&self) -> bool {
        self.bound_lines.iter().any(|p| p.reads_changes())
    }

    /// Whether an extension that is on shows what the tests ran.
    pub(crate) fn reads_coverage(&self) -> bool {
        self.bound_lines.iter().any(|p| p.reads_coverage())
    }

    /// Whether an extension that is on shows what is known of packages.
    pub(crate) fn reads_pictures(&self) -> bool {
        self.bound.iter().any(|p| p.reads_pictures())
    }

    pub(crate) fn reads_requirements(&self) -> bool {
        self.bound_lines.iter().any(|p| p.reads_requirements())
    }

    /// The line decorations of `facts` on `lines`, by line, at most one of
    /// each form for a line and provider.
    pub(crate) fn of_lines(
        &self,
        language: &str,
        tab_size: u32,
        facts: &Facts,
        settings: SettingsOf,
        lines: &Range<usize>,
    ) -> Vec<LineDecoration> {
        let mut all = Vec::new();
        for provider in &self.bound_lines {
            let extension = provider.id().split_once('/').map_or("", |(e, _)| e);
            let memo = Memo::default();
            let lookup = |key: &str| memo.get(key, || settings(extension, key));
            let cx = ScanContext {
                language,
                tab_size,
                comments: Default::default(),
                settings: &lookup,
            };
            let mut out = Vec::new();
            provider.decorate(&cx, facts, &mut out);
            let mut seen = BTreeSet::new();
            for mut d in out {
                let form = match &mut d.form {
                    LineForm::Note { text, .. } => {
                        *text = plain(text);
                        if text.is_empty() {
                            continue;
                        }
                        0
                    }
                    LineForm::Tint(_) => 1,
                    LineForm::Mark(_) => 2,
                };
                if lines.contains(&d.line) && seen.insert((d.line, form)) {
                    all.push(d);
                }
            }
        }
        all.sort_by_key(|d| d.line);
        all
    }

    pub(crate) fn set_patterns(&mut self, patterns: Vec<PatternDecorationProvider>) {
        self.patterns = patterns;
    }

    /// Bind the computed providers active extensions name. Caches of
    /// providers no longer bound are dropped. Whether the set changed.
    pub(crate) fn bind(&mut self, ids: &[String]) -> bool {
        let bound: Vec<Arc<dyn ScanProvider>> = ids
            .iter()
            .filter_map(|id| self.available.get(id).cloned())
            .collect();
        let lines: Vec<Arc<dyn LineProvider>> = ids
            .iter()
            .filter_map(|id| self.available_lines.get(id).cloned())
            .collect();
        let same = self
            .bound
            .iter()
            .map(|p| p.id())
            .eq(bound.iter().map(|p| p.id()))
            && self
                .bound_lines
                .iter()
                .map(|p| p.id())
                .eq(lines.iter().map(|p| p.id()));
        if same {
            return false;
        }
        self.bound = bound;
        self.bound_lines = lines;
        self.drop_unbound();
        true
    }

    /// Use these highlighters. Whether the set changed.
    pub(crate) fn set_highlighters(&mut self, highlighters: Vec<Arc<dyn ScanProvider>>) -> bool {
        let same = self
            .highlighters
            .iter()
            .map(|p| p.id())
            .eq(highlighters.iter().map(|p| p.id()));
        if same {
            return false;
        }
        self.highlighters = highlighters;
        self.drop_unbound();
        true
    }

    /// The providers that scan documents, in drawing order.
    fn scanning(&self) -> impl Iterator<Item = &Arc<dyn ScanProvider>> {
        self.highlighters.iter().chain(&self.bound)
    }

    /// Forget the caches of providers that no longer scan.
    fn drop_unbound(&mut self) {
        let keep: BTreeSet<String> = self.scanning().map(|p| p.id().to_owned()).collect();
        let caches = self.caches.get_mut().unwrap_or_else(|e| e.into_inner());
        caches.entries.retain(|(_, p), _| keep.contains(p));
        caches.pending.retain(|(_, p), _| keep.contains(p));
    }

    /// Whether a bound provider marks an active guide run for a document
    /// of `language` with its current settings, so caret moves change
    /// decorations.
    pub(crate) fn follows_caret(&self, language: &str, settings: SettingsOf) -> bool {
        self.scanning().filter(|p| p.applies_to(language)).any(|p| {
            let extension = p.id().split_once('/').map_or("", |(e, _)| e);
            let lookup = |key: &str| settings(extension, key);
            p.marks_active(&ScanContext {
                language,
                tab_size: 4,
                comments: Default::default(),
                settings: &lookup,
            })
        })
    }

    /// A compiled-in provider of `extension` with a preview sample, bound
    /// or not (previews never activate an extension).
    pub(crate) fn preview_provider(&self, extension: &str) -> Option<Arc<dyn ScanProvider>> {
        let prefix = format!("{extension}/");
        self.available
            .iter()
            .find(|(id, p)| id.starts_with(&prefix) && p.preview().is_some())
            .map(|(_, p)| Arc::clone(p))
    }

    /// The bound computed provider with this id.
    pub(crate) fn bound(&self, id: &str) -> Option<Arc<dyn ScanProvider>> {
        self.bound.iter().find(|p| p.id() == id).cloned()
    }

    /// The bound computed providers' ids.
    pub(crate) fn bound_ids(&self) -> Vec<String> {
        let scans = self.bound.iter().map(|p| p.id().to_owned());
        scans
            .chain(self.bound_lines.iter().map(|p| p.id().to_owned()))
            .collect()
    }

    /// Lines of `document` changed from `line` on: drop the checkpoints
    /// after it and move the rest to `revision`.
    pub(crate) fn edited(&mut self, document: u64, line: usize, revision: u64) {
        let caches = self.caches.get_mut().unwrap_or_else(|e| e.into_inner());
        for ((doc, _), cache) in caches.entries.iter_mut() {
            if *doc != document {
                continue;
            }
            // Checkpoint k holds the state before line k * CHECKPOINT_LINES,
            // which depends only on the lines before it.
            let keep = line / CHECKPOINT_LINES + 1;
            cache.checkpoints.truncate(keep);
            if cache.unresolved_at.is_some_and(|u| u >= line) {
                cache.unresolved_at = None;
            }
            cache.revision = revision;
        }
    }

    pub(crate) fn document_closed(&mut self, document: u64) {
        let caches = self.caches.get_mut().unwrap_or_else(|e| e.into_inner());
        caches.entries.retain(|(d, _), _| *d != document);
        caches.pending.retain(|(d, _), _| *d != document);
    }

    /// Settings of `extension` changed: drop the caches of its providers
    /// whose scan state depends on one of `keys` (empty: every key).
    pub(crate) fn settings_changed(&mut self, extension: &str, keys: &[String]) {
        let prefix = format!("{extension}/");
        let affected: BTreeSet<String> = self
            .scanning()
            .filter(|p| p.id().starts_with(&prefix))
            .filter(|p| {
                keys.is_empty()
                    || p.state_settings()
                        .iter()
                        .any(|k| keys.iter().any(|c| c == k))
            })
            .map(|p| p.id().to_owned())
            .collect();
        let caches = self.caches.get_mut().unwrap_or_else(|e| e.into_inner());
        caches.entries.retain(|(_, p), _| !affected.contains(p));
    }

    /// Computed decorations of the visible `lines`, appended to `out`.
    pub(crate) fn computed(
        &self,
        document: u64,
        input: &ScanInput,
        settings: SettingsOf,
        lines: Range<usize>,
        out: &mut Vec<Decoration>,
    ) {
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        for provider in self.scanning().filter(|p| p.applies_to(input.language)) {
            let extension = provider.id().split_once('/').map_or("", |(e, _)| e);
            let memo = Memo::default();
            let lookup = |key: &str| memo.get(key, || settings(extension, key));
            let cx = ScanContext {
                language: input.language,
                tab_size: input.tab_size,
                comments: input.comments,
                settings: &lookup,
            };
            caches.clock += 1;
            let clock = caches.clock;
            let key = (document, provider.id().to_owned());
            let cache = caches.entries.entry(key.clone()).or_default();
            prepare(cache, provider.as_ref(), &cx, input.revision);
            cache.last_used = clock;
            // The active run is followed from the caret's line, so a caret
            // near the window joins the scan.
            let caret = input
                .caret_line
                .filter(|_| provider.marks_active(&cx))
                .filter(|c| {
                    c + ACTIVE_REACH >= lines.start && *c < lines.end.saturating_add(ACTIVE_REACH)
                });
            let scanned = match caret {
                Some(c) => lines.start.min(c)..lines.end.max(c + 1),
                None => lines.clone(),
            };
            let wanted = scanned.start / CHECKPOINT_LINES;
            let start = (cache.checkpoints.len() - 1).min(wanted) * CHECKPOINT_LINES;
            if scanned.start - start > MAX_REQUEST_SCAN {
                // Too far from a valid checkpoint: omit now, fill later.
                if cache.unresolved_at.is_none() {
                    caches.pending.insert(key, scanned.start);
                }
                continue;
            }
            let mut state = cache.checkpoints[start / CHECKPOINT_LINES].clone();
            let mut found = Vec::new();
            let end = scanned.end.min(input.document.len_lines());
            let resolved = scan(
                provider.as_ref(),
                &cx,
                input.document,
                start..end,
                &mut state,
                cache,
                Some((scanned.start, &mut found)),
            );
            // After an unresolved line nothing is drawn; before it the
            // decorations are correct.
            let stop = match resolved {
                Ok(()) => usize::MAX,
                Err(()) => cache
                    .unresolved_at
                    .map_or(0, |u| input.document.line_to_char(u)),
            };
            found.retain(|d| d.range.end <= stop);
            if let Some(caret) = caret {
                match input.block {
                    Some(block) => mark_block(input.document, block, &mut found),
                    None => mark_active_run(input.document, caret, &mut found),
                }
            }
            let window = input
                .document
                .line_to_char(lines.start.min(input.document.len_lines()))
                ..if lines.end >= input.document.len_lines() {
                    usize::MAX
                } else {
                    input.document.line_to_char(lines.end)
                };
            out.extend(
                found
                    .into_iter()
                    .filter(|d| window.contains(&d.range.start))
                    .map(|d| Decoration {
                        layer: DecorationLayer::Extension,
                        range: d.range,
                        kind: DecorationKind::Computed(d.kind),
                        tooltip: match d.kind {
                            ComputedKind::MixedIndentation => Some(MIXED_INDENTATION.into()),
                            ComputedKind::Marker { sure: false, .. } => {
                                Some(crate::markers::A_GUESS.into())
                            }
                            _ => None,
                        },
                    }),
            );
        }
        evict(&mut caches);
    }

    /// Documents with requests waiting for checkpoints.
    pub(crate) fn pending_documents(&self) -> Vec<u64> {
        let caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        let mut docs: Vec<u64> = caches.pending.keys().map(|(d, _)| *d).collect();
        docs.dedup();
        docs
    }

    /// Fill checkpoints for waiting requests, at most
    /// [`FILL_LINES_PER_TURN`] lines this turn. Returns the documents
    /// whose waiting request can now be served (to mark), and whether
    /// work remains.
    pub(crate) fn fill(
        &self,
        inputs: &BTreeMap<u64, ScanInput>,
        settings: &dyn Fn(u64, &str, &str) -> Option<ide_contracts::decorations::SettingValue>,
    ) -> (Vec<u64>, bool) {
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        let mut budget = FILL_LINES_PER_TURN;
        let started = std::time::Instant::now();
        let mut ready = Vec::new();
        let pending: Vec<((u64, String), usize)> = caches
            .pending
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        for (key, line) in pending {
            if budget == 0 {
                break;
            }
            let (document, id) = (key.0, key.1.as_str());
            let provider = self.scanning().find(|p| p.id() == id);
            let (Some(provider), Some(input)) = (provider, inputs.get(&document)) else {
                caches.pending.remove(&key);
                continue;
            };
            let extension = id.split_once('/').map_or("", |(e, _)| e);
            let memo = Memo::default();
            let lookup = |k: &str| memo.get(k, || settings(document, extension, k));
            let cx = ScanContext {
                language: input.language,
                tab_size: input.tab_size,
                comments: input.comments,
                settings: &lookup,
            };
            let cache = caches.entries.entry(key.clone()).or_default();
            prepare(cache, provider.as_ref(), &cx, input.revision);
            let target = line.min(input.document.len_lines());
            let mut from = (cache.checkpoints.len() - 1) * CHECKPOINT_LINES;
            let mut state = cache.checkpoints[from / CHECKPOINT_LINES].clone();
            let mut result = Ok(());
            // A checkpoint gap at a time, within the line and time budgets.
            while from < target && budget > 0 {
                let to = target.min(from + CHECKPOINT_LINES).min(from + budget);
                result = scan(
                    provider.as_ref(),
                    &cx,
                    input.document,
                    from..to,
                    &mut state,
                    cache,
                    None,
                );
                budget = budget.saturating_sub(to - from);
                from = to;
                if result.is_err() {
                    break;
                }
                // Keep the state at the gap's end now: the turn may stop here.
                let k = to / CHECKPOINT_LINES;
                if to % CHECKPOINT_LINES == 0 && k == cache.checkpoints.len() && k < MAX_CHECKPOINTS
                {
                    cache.checkpoints.push(state.clone());
                }
                if started.elapsed() >= FILL_TIME_PER_TURN {
                    budget = 0;
                }
            }
            let reached = (cache.checkpoints.len() - 1) * CHECKPOINT_LINES;
            if result.is_err()
                || cache.checkpoints.len() >= MAX_CHECKPOINTS
                || target.saturating_sub(reached) <= MAX_REQUEST_SCAN
            {
                caches.pending.remove(&key);
                ready.push(document);
            }
        }
        ready.sort_unstable();
        ready.dedup();
        (ready, !caches.pending.is_empty())
    }

    /// Pattern decorations of the visible `lines`.
    pub(crate) fn patterns(
        &self,
        document: &Document,
        language: &LanguageId,
        lines: Range<usize>,
        out: &mut Vec<Decoration>,
    ) {
        for provider in self.patterns.iter().filter(|p| p.applies_to(language)) {
            provider.decorate(document, lines.clone(), out);
        }
    }

    /// Cached checkpoints, for resource reports.
    pub(crate) fn cached(&self) -> Vec<(u64, String, usize)> {
        let caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        caches
            .entries
            .iter()
            .map(|((d, p), c)| (*d, p.clone(), c.checkpoints.len()))
            .collect()
    }
}

/// Make `cache` valid for `revision`, starting from the provider's
/// initial state when it has no checkpoint.
fn prepare(cache: &mut Cache, provider: &dyn ScanProvider, cx: &ScanContext, revision: u64) {
    if cache.revision != revision {
        // Not told of the edit: nothing cached can be trusted.
        cache.checkpoints.clear();
        cache.unresolved_at = None;
        cache.revision = revision;
    }
    if cache.checkpoints.is_empty() {
        cache.checkpoints.push(provider.initial(cx));
    }
}

/// Scan `lines` from `state` (the state at `lines.start`), recording each
/// checkpoint the scan passes that extends the contiguous run, and
/// collecting decorations of lines from `collect.0` on. Stops at the
/// first unresolved line.
fn scan(
    provider: &dyn ScanProvider,
    cx: &ScanContext,
    document: &Document,
    lines: Range<usize>,
    state: &mut ScanState,
    cache: &mut Cache,
    mut collect: Option<(usize, &mut Vec<ComputedDecoration>)>,
) -> Result<(), ()> {
    let mut text = String::new();
    for number in lines {
        if number % CHECKPOINT_LINES == 0 && number > 0 {
            let k = number / CHECKPOINT_LINES;
            if k == cache.checkpoints.len() && k < MAX_CHECKPOINTS {
                cache.checkpoints.push(state.clone());
            }
        }
        let Some(slice) = document.line(number) else {
            break;
        };
        if slice.len_chars() > MAX_SCANNED_LINE_CHARS {
            cache.unresolved_at = Some(number);
            return Err(());
        }
        text.clear();
        text.extend(slice.chunks());
        let trimmed = text.trim_end_matches(['\n', '\r']);
        let line = Line {
            number,
            text: trimmed,
            start: document.line_to_char(number),
        };
        let out = match &mut collect {
            Some((from, out)) if number >= *from => Some(&mut **out),
            _ => None,
        };
        let before = out.as_ref().map_or(0, |o| o.len());
        let result = match out {
            Some(out) => {
                let r = provider.scan(cx, line, state, Some(out));
                out.truncate(before + MAX_PER_LINE);
                r
            }
            None => provider.scan(cx, line, state, None),
        };
        if result.is_err() {
            cache.unresolved_at = Some(number);
            return Err(());
        }
    }
    Ok(())
}

fn evict(caches: &mut Caches) {
    while caches.entries.len() > MAX_CACHES {
        let Some(oldest) = caches
            .entries
            .iter()
            .min_by_key(|(_, c)| c.last_used)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        caches.entries.remove(&oldest);
        caches.pending.remove(&oldest);
    }
}

/// Setting values read once per request: a provider asks per line, and
/// resolving an extension setting walks its layers.
#[derive(Default)]
struct Memo(std::cell::RefCell<Vec<(String, Option<ide_contracts::decorations::SettingValue>)>>);

impl Memo {
    fn get(
        &self,
        key: &str,
        read: impl FnOnce() -> Option<ide_contracts::decorations::SettingValue>,
    ) -> Option<ide_contracts::decorations::SettingValue> {
        if let Some((_, v)) = self.0.borrow().iter().find(|(k, _)| k == key) {
            return v.clone();
        }
        let value = read();
        self.0.borrow_mut().push((key.to_owned(), value.clone()));
        value
    }
}

/// Decorate a fixed sample from the start, without caches (settings
/// previews). Stops at the first unresolved line.
pub(crate) fn preview(
    provider: &dyn ScanProvider,
    language: &str,
    text: &str,
    tab_size: u32,
    settings: &dyn Fn(&str) -> Option<ide_contracts::decorations::SettingValue>,
) -> Vec<ComputedDecoration> {
    let memo = Memo::default();
    let lookup = |key: &str| memo.get(key, || settings(key));
    let cx = ScanContext {
        language,
        tab_size,
        comments: Default::default(),
        settings: &lookup,
    };
    let mut state = provider.initial(&cx);
    let mut out = Vec::new();
    let mut start = 0;
    for (number, line) in text.split('\n').enumerate() {
        let before = out.len();
        let line_text = Line {
            number,
            text: line,
            start,
        };
        if provider
            .scan(&cx, line_text, &mut state, Some(&mut out))
            .is_err()
        {
            out.truncate(before);
            break;
        }
        out.truncate(before + MAX_PER_LINE);
        start += line.chars().count() + 1;
    }
    out
}

/// Mark the guides of `block` as active: its own column on its lines.
fn mark_block(document: &Document, block: &ide_languages::Block, found: &mut [ComputedDecoration]) {
    for d in found {
        if let ComputedKind::Guide { column, active, .. } = &mut d.kind
            && *column == block.column
            && block.lines.contains(&document.char_to_line(d.range.start))
        {
            *active = true;
        }
    }
}

/// Mark the innermost guide run through `caret`'s line as active: the
/// guides at that line's deepest column on the contiguous lines around it
/// that have a guide at the same column. Only the scanned lines are
/// followed, so the run never extends past what was computed.
fn mark_active_run(document: &Document, caret: usize, found: &mut [ComputedDecoration]) {
    let mut by_line: BTreeMap<usize, Vec<(u32, usize)>> = BTreeMap::new();
    for (index, d) in found.iter().enumerate() {
        if let ComputedKind::Guide { column, .. } = d.kind {
            by_line
                .entry(document.char_to_line(d.range.start))
                .or_default()
                .push((column, index));
        }
    }
    let Some(column) = by_line
        .get(&caret)
        .and_then(|g| g.iter().map(|(c, _)| *c).max())
    else {
        return;
    };
    let at = |line: usize| {
        by_line
            .get(&line)
            .and_then(|g| g.iter().find(|(c, _)| *c == column).map(|(_, i)| *i))
    };
    let mut run = Vec::new();
    let mut line = caret;
    while let Some(index) = at(line) {
        run.push(index);
        let Some(previous) = line.checked_sub(1) else {
            break;
        };
        line = previous;
    }
    let mut line = caret + 1;
    while let Some(index) = at(line) {
        run.push(index);
        line += 1;
    }
    for index in run {
        if let ComputedKind::Guide { active, .. } = &mut found[index].kind {
            *active = true;
        }
    }
}

/// Text for one line of the editor: without control characters and without
/// the marks that reorder text, cut to [`MAX_NOTE_CHARS`].
fn plain(text: &str) -> String {
    let shown = text.chars().filter(|c| !ide_contracts::reorders_text(*c));
    let shown = shown.map(|c| if c.is_control() { ' ' } else { c });
    let text: String = shown.take(MAX_NOTE_CHARS).collect();
    text.trim_end().to_owned()
}

/// The problems of `diagnostics` that start on `lines`, by place.
pub(crate) fn problems_on<'a>(
    document: &Document,
    diagnostics: &'a [DocumentDiagnostic],
    lines: &Range<usize>,
) -> Vec<Problem<'a>> {
    // Compared by place: a file can have thousands of problems, and only
    // those on the screen are worth finding the line of.
    let count = document.len_lines();
    let end = document.len_chars();
    if lines.start >= count {
        return Vec::new();
    }
    let from = document.line_to_char(lines.start);
    let to = if lines.end < count {
        document.line_to_char(lines.end)
    } else {
        end + 1
    };
    let mut found: Vec<Problem> = diagnostics
        .iter()
        .filter_map(|d| {
            let at = d.range.start.min(end);
            (from..to).contains(&at).then(|| Problem {
                line: document.char_to_line(at),
                at,
                tone: match d.severity {
                    Severity::Error => Tone::Error,
                    Severity::Warning => Tone::Warning,
                    Severity::Information => Tone::Information,
                    Severity::Hint => Tone::Hint,
                },
                message: &d.message,
                source: d.source.as_deref(),
                code: d.code.as_deref(),
            })
        })
        .take(MAX_DECORATIONS_PER_PROVIDER)
        .collect();
    found.sort_by_key(|p| p.at);
    found
}

/// Diagnostics for visible lines as underlines; unnecessary ones (and
/// the document's inactive regions) as faded text. A hint tagged
/// unnecessary (rust-analyzer's inactive code) is only faded, as editors
/// conventionally draw it.
pub(crate) fn diagnostic_decorations(
    document: &Document,
    diagnostics: &[DocumentDiagnostic],
    inactive: &[Range<usize>],
    lines: Range<usize>,
    out: &mut Vec<Decoration>,
) {
    let start = document.line_to_char(lines.start);
    let end = if lines.end >= document.len_lines() {
        document.len_chars()
    } else {
        document.line_to_char(lines.end)
    };
    for diagnostic in diagnostics
        .iter()
        .filter(|d| d.range.start <= end && d.range.end >= start)
        .take(MAX_DECORATIONS_PER_PROVIDER)
    {
        if diagnostic.unnecessary && !diagnostic.range.is_empty() {
            out.push(Decoration {
                layer: DecorationLayer::Inactive,
                range: diagnostic.range.clone(),
                kind: DecorationKind::Inactive,
                tooltip: Some(diagnostic.message.clone()),
            });
            if diagnostic.severity == Severity::Hint {
                continue;
            }
        }
        let style = match diagnostic.severity {
            Severity::Error => DecorationStyle::Error,
            Severity::Warning => DecorationStyle::Warning,
            Severity::Information | Severity::Hint => DecorationStyle::Info,
        };
        // Zero-width diagnostics still need a visible mark.
        let range = if diagnostic.range.is_empty() {
            diagnostic.range.start..(diagnostic.range.start + 1).min(document.len_chars())
        } else {
            diagnostic.range.clone()
        };
        out.push(Decoration {
            layer: DecorationLayer::Diagnostics,
            range,
            kind: DecorationKind::Underline(style),
            tooltip: Some(match &diagnostic.source {
                Some(source) => format!("{} ({source})", diagnostic.message),
                None => diagnostic.message.clone(),
            }),
        });
    }
    for range in inactive
        .iter()
        .filter(|r| r.start <= end && r.end >= start && !r.is_empty())
        .take(MAX_DECORATIONS_PER_PROVIDER)
    {
        out.push(Decoration {
            layer: DecorationLayer::Inactive,
            range: range.clone(),
            kind: DecorationKind::Inactive,
            tooltip: Some("Not compiled in the active configuration".into()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_least_recently_used_goes_first() {
        let mut caches = Caches::default();
        for i in 0..MAX_CACHES as u64 + 3 {
            // The first document is used all the time.
            let used = if i == 0 { u64::MAX } else { i };
            let cache = Cache {
                last_used: used,
                ..Cache::default()
            };
            caches.entries.insert((i, "scan".into()), cache);
            evict(&mut caches);
            assert!(caches.entries.len() <= MAX_CACHES);
        }
        let first: Vec<u64> = caches.entries.keys().take(2).map(|(d, _)| *d).collect();
        assert_eq!(first, [0, 4]);
    }

    fn provider(pattern: &str, languages: &[&str]) -> PatternDecorationProvider {
        PatternDecorationProvider::from_contribution(&Contributed {
            extension_id: "ex.todo".into(),
            item: DecorationContribution {
                id: "todo".into(),
                pattern: pattern.into(),
                style: DecorationStyle::Warning,
                languages: languages.iter().map(|l| (*l).to_owned()).collect(),
            },
        })
        .unwrap()
    }

    #[test]
    fn pattern_provider_decorates_visible_lines_in_char_offsets() {
        let doc = Document::from_text("// TODO a\nlet é = 1; // TODO b\n// TODO c\n");
        let p = provider(r"\bTODO\b", &["*"]);
        let mut out = Vec::new();
        p.decorate(&doc, 1..2, &mut out);
        assert_eq!(out.len(), 1, "only the requested line");
        let range = out[0].range.clone();
        assert_eq!(doc.slice_to_string(range), "TODO");
        assert_eq!(p.id(), "ex.todo/todo");
    }

    #[test]
    fn language_filter_and_budget() {
        let p = provider("x", &["rust"]);
        assert!(p.applies_to(&LanguageId::new("rust")));
        assert!(!p.applies_to(&LanguageId::new("typescript")));
        let doc = Document::from_text(&"x".repeat(3000));
        let mut out = Vec::new();
        p.decorate(&doc, 0..1, &mut out);
        assert_eq!(out.len(), 2000);
    }

    #[test]
    fn diagnostics_become_ordered_underlines() {
        let doc = Document::from_text("a\nb\nc\n");
        let diagnostics = vec![DocumentDiagnostic {
            range: 2..2,
            severity: Severity::Warning,
            message: "m".into(),
            source: Some("s".into()),
            code: None,
            unnecessary: false,
        }];
        let mut out = Vec::new();
        diagnostic_decorations(&doc, &diagnostics, &[], 1..2, &mut out);
        assert_eq!(out[0].range, 2..3);
        assert_eq!(
            out[0].kind,
            DecorationKind::Underline(DecorationStyle::Warning)
        );
        assert_eq!(out[0].tooltip.as_deref(), Some("m (s)"));
        assert!(DecorationLayer::Diagnostics > DecorationLayer::Extension);
    }
}
