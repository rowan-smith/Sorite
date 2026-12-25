//! Language results drawn in the native editor (NF-014), as the WebView
//! editor draws them (src/editor/semantics.ts): semantic colours over the
//! syntax colours, inlay hints, the occurrences of the symbol at the
//! caret, code lenses, and the outline that the Structure tool window and
//! the breadcrumbs show.
//!
//! The core keeps one answer of each kind, for the revision it was asked
//! at. [`Semantic`] asks for the current revision after a pause in typing
//! (the WebView's delays), takes each answer once it is for the current
//! revision, and carries what it holds through the edits made since, so
//! colours and hints stay on their text while the next answer is on its
//! way. An answer for another revision is never shown. Requests go out
//! only for the document a person is working in and only for what is
//! shown; everything held is bounded.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::feature_owners::LanguageFeature;
use ide_core::languages::HighlightClass;
use ide_core::semantics::SemanticRefreshes;
use ide_core::text::Document;

use crate::doc::{map_offsets, utf16_to_char};

/// Typing pause before semantic colours, code lenses and the outline are
/// asked for the new revision (WebView: `OUTLINE_DELAY_MS`).
pub const ASK_AFTER: Duration = Duration::from_millis(400);
/// Pause after scrolling or typing before inlay hints are asked for the
/// lines shown (WebView: `HINT_DELAY_MS`).
pub const HINTS_AFTER: Duration = Duration::from_millis(150);
/// Rest of the caret before the occurrences of its symbol are asked
/// (WebView: `OCCURRENCE_DELAY_MS`).
pub const OCCURRENCES_AFTER: Duration = Duration::from_millis(250);
/// Lines above and below the shown ones that hints are asked for
/// (WebView: `HINT_MARGIN_LINES`).
pub const HINT_MARGIN_LINES: usize = 60;
/// A server that is starting cannot answer yet: asked again this many
/// times, a little later each time (WebView: five retries, 2 s apart and
/// growing).
pub const RETRIES: u32 = 5;
pub const RETRY_STEP: Duration = Duration::from_secs(2);
/// A request the core took but the server never answered (a busy server
/// may drop it, as rust-analyzer does while indexing) is asked again
/// after this long, [`RETRIES`] times per revision.
pub const UNANSWERED_AFTER: Duration = Duration::from_secs(2);

/// Bounds on what is held for one document; more is left out (an
/// outline that the core cut short says so itself).
pub const MAX_TOKENS: usize = 100_000;
pub const MAX_HINTS: usize = 4_096;
pub const MAX_LENSES: usize = 2_048;
pub const MAX_OCCURRENCES: usize = 4_096;
/// Longest hint and lens text shown, in characters.
pub const MAX_LABEL_CHARS: usize = 120;
/// Lines whose drawing is cached; more and the cache starts again (a
/// view asks about the lines it shows).
const CACHE_LINES: usize = 1_024;

/// What the host shows, and so what is worth asking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wants {
    pub tokens: bool,
    pub hints: bool,
    pub lenses: bool,
    pub occurrences: bool,
    /// The Structure tool window or the breadcrumbs' symbol path.
    pub outline: bool,
}

impl Wants {
    pub const ALL: Wants = Wants {
        tokens: true,
        hints: true,
        lenses: true,
        occurrences: true,
        outline: true,
    };
}

/// Where the person is in the document this frame.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frame {
    /// Lines the editor shows.
    pub visible: Range<usize>,
    /// The main caret (a character offset) when nothing is selected:
    /// occurrences are asked for the symbol there.
    pub caret: Option<usize>,
}

/// A semantic token's style: a syntax class to colour it with (`None`:
/// the server's type has no colour of its own), and its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenStyle {
    pub class: Option<HighlightClass>,
    pub deprecated: bool,
    pub library: bool,
}

/// The syntax class the WebView gives a server token type (`TOKEN_CLASS`
/// in semantics.ts); `None` for types it does not colour.
pub fn class_of(kind: &str) -> Option<HighlightClass> {
    use HighlightClass as H;
    Some(match kind {
        "namespace" => H::Module,
        "type" | "class" | "enum" | "interface" | "struct" | "typeParameter" => H::Type,
        "parameter" | "variable" => H::Variable,
        "property" => H::Property,
        "enumMember" => H::Constant,
        "function" | "method" => H::Function,
        "macro" => H::Macro,
        "keyword" | "modifier" => H::Keyword,
        "comment" => H::Comment,
        "string" | "regexp" => H::String,
        "number" => H::Number,
        "operator" => H::Operator,
        "decorator" => H::Attribute,
        _ => return None,
    })
}

/// An inlay hint: text shown at a place without being in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub label: String,
    pub pad_left: bool,
    pub pad_right: bool,
}

/// A code lens with a title (one without a title is not shown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lens {
    /// Index for [`Ide::run_code_lens`].
    pub index: usize,
    pub title: String,
    /// Choosing it does something (a command the client allows);
    /// otherwise it is shown only.
    pub runnable: bool,
}

/// One symbol of the outline, in characters of the current text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub detail: Option<String>,
    /// LSP symbol kind (1 file ... 26 type parameter).
    pub kind: u32,
    pub range: Range<usize>,
    pub name_range: Range<usize>,
    pub depth: usize,
}

/// The outline as held: its symbols and whether it is for the current
/// revision or carried from an older one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outline {
    pub symbols: Vec<Symbol>,
    /// The core cut it short: the file has too many symbols.
    pub truncated: bool,
    /// Taken at the current revision (otherwise carried through edits
    /// until the server answers again).
    pub current: bool,
}

/// What one line shows, in bytes of that line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineSemantics {
    pub tokens: Vec<(Range<usize>, TokenStyle)>,
    pub hints: Vec<(usize, Hint)>,
    /// With whether each is a write.
    pub occurrences: Vec<(Range<usize>, bool)>,
    /// The lenses whose range starts on the line.
    pub lenses: Vec<Lens>,
}

impl LineSemantics {
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
            && self.hints.is_empty()
            && self.occurrences.is_empty()
            && self.lenses.is_empty()
    }
}

/// An outline symbol held: its range and its name's range, UTF-16.
type HeldSymbol = (Symbol, (usize, usize), (usize, usize));

/// What has been asked for, so that an answer is not asked for twice.
#[derive(Debug, Clone, Default)]
struct Asked {
    tokens: Ask,
    lenses: Ask,
    outline: Ask,
    /// Revision and character range.
    hints: Option<(u64, Range<usize>)>,
    /// Revision and caret.
    occurrences: Option<(u64, usize)>,
}

/// One kind of request: the revision it was taken for, and retries
/// while the server cannot take it yet (it starts lazily).
#[derive(Debug, Clone, Copy, Default)]
struct Ask {
    asked: Option<u64>,
    retries: u32,
    retry_at: Option<Instant>,
    /// When the last request was taken, and how many were asked again
    /// unanswered for revision `lost.0`.
    sent_at: Option<Instant>,
    lost: (u64, u32),
}

impl Ask {
    /// While the answer to this revision's request is missing: forget
    /// the request once it has gone unanswered long enough (so it is
    /// asked again), or say when to look again.
    fn unanswered(&mut self, rev: u64, now: Instant, answered: bool) -> Option<Instant> {
        if answered || self.asked != Some(rev) || self.lost.1 >= RETRIES {
            return None;
        }
        let at = self.sent_at? + UNANSWERED_AFTER;
        if now >= at {
            self.asked = None;
            self.lost.1 += 1;
            None
        } else {
            Some(at)
        }
    }

    fn due(&self, rev: u64, now: Instant) -> bool {
        self.asked != Some(rev) && self.retry_at.is_none_or(|at| now >= at)
    }

    /// Record the core's reply; a refusal is tried again a little later,
    /// [`RETRIES`] times, then left until the next revision. Returns when
    /// to try again.
    fn answered(&mut self, rev: u64, now: Instant, reply: Result<(), String>) -> Option<Instant> {
        match reply {
            Ok(()) => {
                *self = Ask {
                    asked: Some(rev),
                    sent_at: Some(now),
                    lost: if self.lost.0 == rev {
                        self.lost
                    } else {
                        (rev, 0)
                    },
                    ..Ask::default()
                };
                None
            }
            Err(_) if self.retries < RETRIES => {
                self.retries += 1;
                let at = now + RETRY_STEP * self.retries;
                self.retry_at = Some(at);
                Some(at)
            }
            Err(_) => {
                self.asked = Some(rev);
                self.retries = 0;
                self.retry_at = None;
                None
            }
        }
    }
}

/// The language results of one document's editor.
#[derive(Debug, Default)]
pub struct Semantic {
    /// Revision the held offsets are for.
    rev: u64,
    /// When the text last changed (the typing pause starts there).
    changed_at: Option<Instant>,
    /// The core's counts of the server's refresh requests for this
    /// document when last seen (NF-R14).
    refreshes: SemanticRefreshes,
    /// The core changed its answers: take them on the next update.
    stale: bool,
    asked: Asked,
    /// Held answers, UTF-16 offsets of revision `rev`, sorted by start.
    tokens: Vec<((usize, usize), TokenStyle)>,
    tokens_from: Option<u64>,
    hints: Vec<(usize, Hint)>,
    /// The character range of the hints held (at the revision taken).
    hints_from: Option<(u64, Range<usize>)>,
    /// When hints were last asked for, and how many requests went
    /// unanswered for revision `.0` (see [`UNANSWERED_AFTER`]).
    hints_sent_at: Option<Instant>,
    hints_lost: (u64, u32),
    lenses: Vec<(usize, Lens)>,
    lenses_from: Option<u64>,
    /// Lenses with a title, and whether some still wait for one.
    lenses_titled: usize,
    lenses_unresolved: bool,
    occurrences: Vec<((usize, usize), bool)>,
    occurrences_from: Option<(u64, usize)>,
    /// Outline symbols: range and name range, UTF-16.
    outline: Vec<HeldSymbol>,
    outline_from: Option<u64>,
    outline_truncated: bool,
    /// When the shown lines or the caret last moved, and to what.
    frame: Frame,
    frame_at: Option<Instant>,
    /// Bumped whenever what is drawn changes: the host reads colours
    /// again.
    version: u64,
    /// What visible lines show, by line, for (rev, version).
    lines: RefCell<(u64, u64, HashMap<usize, Rc<LineSemantics>>)>,
    /// Requests sent, by kind, for the tests and the counters.
    sent: Sent,
}

/// Requests sent so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sent {
    pub tokens: u32,
    pub hints: u32,
    pub lenses: u32,
    pub occurrences: u32,
    pub outline: u32,
}

impl Semantic {
    /// The person chose anew who answers: nothing drawn is kept, as it may
    /// be from a provider that no longer answers, and everything still
    /// wanted is asked for again.
    fn forget_answers(&mut self) {
        self.tokens.clear();
        self.hints.clear();
        self.lenses.clear();
        self.lenses_titled = 0;
        self.lenses_unresolved = false;
        self.occurrences.clear();
        self.occurrences_from = None;
        self.outline.clear();
        self.outline_from = None;
        self.outline_truncated = false;
        self.asked = Asked::default();
        self.tokens_from = None;
        self.hints_from = None;
        self.lenses_from = None;
        self.hints_lost = (0, 0);
        self.changed();
    }

    /// The core marked this document's semantic state changed.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Changes whenever what is drawn changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn sent(&self) -> Sent {
        self.sent
    }

    /// Follow the core: carry what is held through edits, take answers
    /// for the current revision, and ask for what is missing once typing
    /// (or scrolling, for hints; the caret, for occurrences) has paused.
    /// Returns when it wants to run again, for the host's next wake-up.
    pub fn update(
        &mut self,
        ide: &mut Ide,
        id: DocumentId,
        now: Instant,
        wants: Wants,
        frame: &Frame,
    ) -> Option<Instant> {
        let rev = ide.document(id)?.revision().0;
        // What the settings turn off for the language is not asked for.
        let on = |feature| ide.feature_wanted(id, feature);
        let wants = Wants {
            tokens: wants.tokens && on(LanguageFeature::SemanticColors),
            hints: wants.hints && on(LanguageFeature::InlayHints),
            lenses: wants.lenses && on(LanguageFeature::CodeLenses),
            occurrences: wants.occurrences && on(LanguageFeature::SymbolHighlights),
            ..wants
        };
        if rev != self.rev {
            self.carry(ide, id, rev);
            self.changed_at = Some(now);
            self.stale = true;
        }
        if *frame != self.frame {
            self.frame = frame.clone();
            self.frame_at = Some(now);
        }
        // The server asked for its colours, hints or lenses again (it
        // answered early, while indexing): the core dropped them, so what
        // was asked for this revision is asked again, once. What is drawn
        // stays, as carried results, until the new answers come. Each kind
        // is counted apart: a refresh of the colours does not ask again
        // for hints whose answer is on its way.
        let refreshes = ide.semantic_refreshes(id);
        if refreshes != self.refreshes {
            let seen = std::mem::replace(&mut self.refreshes, refreshes);
            if refreshes.owners != seen.owners {
                self.forget_answers();
            }
            if refreshes.tokens != seen.tokens && ide.semantic_tokens(id).is_none() {
                self.asked.tokens = Ask::default();
                self.tokens_from = None;
            }
            if refreshes.lenses != seen.lenses && ide.code_lenses(id).is_none() {
                self.asked.lenses = Ask::default();
                self.lenses_from = None;
            }
            if refreshes.hints != seen.hints && ide.inlay_hints(id).is_none() {
                self.asked.hints = None;
                self.hints_from = None;
            }
            self.stale = true;
        }
        // Answers are taken when the core says they changed, and while
        // one that was asked for this revision is missing (some arrive
        // without a mark; each check is a lookup).
        let waiting = (self.asked.tokens.asked == Some(rev) && self.tokens_from != Some(rev))
            || (self.asked.lenses.asked == Some(rev) && self.lenses_from != Some(rev))
            || (self.asked.outline.asked == Some(rev) && self.outline_from != Some(rev))
            || self.lenses_unresolved;
        if std::mem::take(&mut self.stale) || waiting {
            self.take(ide, id, rev);
        }
        let typed = self.changed_at.map_or(Duration::MAX, |t| now - t);
        let moved = self.frame_at.map_or(Duration::MAX, |t| now - t);
        let mut wake: Option<Instant> = None;
        let mut later = |at: Instant| {
            wake = Some(wake.map_or(at, |w: Instant| w.min(at)));
        };
        // What the text says about this frame, read before asking.
        let (shown, around, caret) = {
            let text = &ide.document(id)?.text;
            let lines = text.len_lines().max(1);
            let first = frame.visible.start.saturating_sub(HINT_MARGIN_LINES);
            let last = (frame.visible.end + HINT_MARGIN_LINES).min(lines);
            let caret = frame
                .caret
                .filter(|c| at_word(text, *c))
                .map(|c| (c, self.occurrence_at(text, c)));
            (
                line_chars(text, frame.visible.start..frame.visible.end.min(lines)),
                line_chars(text, first..last),
                caret,
            )
        };
        // Requests a busy server dropped are asked again (bounded).
        let lost = [
            self.asked
                .tokens
                .unanswered(rev, now, self.tokens_from == Some(rev)),
            self.asked
                .lenses
                .unanswered(rev, now, self.lenses_from == Some(rev)),
            self.asked
                .outline
                .unanswered(rev, now, self.outline_from == Some(rev)),
        ];
        for at in lost.into_iter().flatten() {
            later(at);
        }
        // Colours, lenses and the outline: after a typing pause.
        if typed < ASK_AFTER {
            if (wants.tokens && self.tokens_from != Some(rev))
                || (wants.lenses && self.lenses_from != Some(rev))
                || (wants.outline && self.outline_from != Some(rev))
            {
                later(self.changed_at.unwrap_or(now) + ASK_AFTER);
            }
        } else {
            if wants.tokens && self.tokens_from != Some(rev) && self.asked.tokens.due(rev, now) {
                self.sent.tokens += 1;
                let r = ide.request_semantic_tokens(id);
                if let Some(at) = self.asked.tokens.answered(rev, now, r) {
                    later(at);
                }
            }
            if wants.lenses && self.lenses_from != Some(rev) && self.asked.lenses.due(rev, now) {
                self.sent.lenses += 1;
                let r = ide.request_code_lenses(id);
                if let Some(at) = self.asked.lenses.answered(rev, now, r) {
                    later(at);
                }
            }
            if wants.outline && self.outline_from != Some(rev) && self.asked.outline.due(rev, now) {
                self.sent.outline += 1;
                let r = ide.request_outline(id);
                if let Some(at) = self.asked.outline.answered(rev, now, r) {
                    later(at);
                }
            }
            for ask in [&self.asked.tokens, &self.asked.lenses, &self.asked.outline] {
                if let Some(at) = ask.retry_at.filter(|at| *at > now) {
                    later(at);
                }
            }
        }
        // Hints for the lines shown and a margin, once scrolling and
        // typing pause.
        if wants.hints && !frame.visible.is_empty() {
            let rest = typed.min(moved);
            let covered = self
                .hints_from
                .as_ref()
                .is_some_and(|(r, c)| *r == rev && c.start <= shown.start && shown.end <= c.end);
            let asked =
                self.asked.hints.as_ref().is_some_and(|(r, c)| {
                    *r == rev && c.start <= shown.start && shown.end <= c.end
                });
            // A request the server dropped is asked again (bounded).
            let asked = asked && {
                let lost = if self.hints_lost.0 == rev {
                    self.hints_lost.1
                } else {
                    0
                };
                match self.hints_sent_at.map(|t| t + UNANSWERED_AFTER) {
                    Some(at) if !covered && lost < RETRIES && now >= at => {
                        self.hints_lost = (rev, lost + 1);
                        false
                    }
                    Some(at) if !covered && lost < RETRIES => {
                        later(at);
                        true
                    }
                    _ => true,
                }
            };
            if !covered && !asked {
                if rest < HINTS_AFTER {
                    later(now + (HINTS_AFTER - rest));
                } else {
                    self.asked.hints = Some((rev, around.clone()));
                    self.hints_sent_at = Some(now);
                    self.sent.hints += 1;
                    let _ = ide.request_inlay_hints(id, around.clone());
                }
            }
        }
        // Occurrences of the symbol at a resting caret.
        if wants.occurrences {
            match caret {
                Some((caret, held)) => {
                    let asked = self.asked.occurrences == Some((rev, caret));
                    if !held && !asked {
                        let rest = typed.min(moved);
                        if rest < OCCURRENCES_AFTER {
                            later(now + (OCCURRENCES_AFTER - rest));
                        } else {
                            self.asked.occurrences = Some((rev, caret));
                            self.sent.occurrences += 1;
                            let _ = ide.request_occurrences(id, caret);
                        }
                    }
                }
                None if !self.occurrences.is_empty() => {
                    self.occurrences.clear();
                    self.occurrences_from = None;
                    self.changed();
                }
                None => {}
            }
        }
        wake
    }

    /// Carry everything held to revision `rev` through the core's change
    /// feed; drop it when the feed no longer reaches back.
    fn carry(&mut self, ide: &mut Ide, id: DocumentId, rev: u64) {
        let base = self.rev;
        self.rev = rev;
        // `map_offsets` keeps a pair's first offset left of text inserted
        // at it and moves its second one right. Colours and occurrences
        // do not grow with text typed at their edges (as CodeMirror's
        // marks), so they go in end first; a hint stays after text typed
        // at it (WebView: `map(at, 1)`), a lens before (`map(at, -1)`),
        // an outline symbol takes text typed at its end.
        let mut offsets: Vec<(usize, usize)> = Vec::new();
        offsets.extend(self.tokens.iter().map(|t| (t.0.1, t.0.0)));
        offsets.extend(self.hints.iter().map(|h| (h.0, h.0)));
        offsets.extend(self.lenses.iter().map(|l| (l.0, l.0)));
        offsets.extend(self.occurrences.iter().map(|o| (o.0.1, o.0.0)));
        for (_, r, n) in &self.outline {
            offsets.push(*r);
            offsets.push(*n);
        }
        if offsets.is_empty() {
            return;
        }
        if !map_offsets(ide, id, base, &mut offsets) {
            self.tokens.clear();
            self.hints.clear();
            self.lenses.clear();
            self.occurrences.clear();
            self.outline.clear();
            self.changed();
            return;
        }
        let mut it = offsets.into_iter();
        for t in &mut self.tokens {
            t.0 = it.next().map_or(t.0, |(e, s)| (s, e));
        }
        // A token whose text was replaced collapses: it colours nothing.
        self.tokens.retain(|t| t.0.0 < t.0.1);
        for h in &mut self.hints {
            h.0 = it.next().map_or(h.0, |o| o.1);
        }
        for l in &mut self.lenses {
            l.0 = it.next().map_or(l.0, |o| o.0);
        }
        for o in &mut self.occurrences {
            o.0 = it.next().map_or(o.0, |(e, s)| (s, e));
        }
        self.occurrences.retain(|o| o.0.0 < o.0.1);
        for s in &mut self.outline {
            s.1 = it.next().unwrap_or(s.1);
            s.2 = it.next().unwrap_or(s.2);
        }
        self.changed();
    }

    /// Take the core's answers that are for the current revision and
    /// were not taken yet.
    fn take(&mut self, ide: &Ide, id: DocumentId, rev: u64) {
        let Some(text) = ide.document(id).map(|d| &d.text) else {
            return;
        };
        let at16 = |c: usize| text.char_to_utf16_offset(c.min(text.len_chars()));
        let mut changed = false;
        if self.tokens_from != Some(rev)
            && let Some(t) = ide.semantic_tokens(id)
        {
            self.tokens = decode_tokens(text, &t.data, &t.types, &t.modifiers);
            self.tokens_from = Some(rev);
            changed = true;
        }
        if let Some(h) = ide.inlay_hints(id) {
            let key = Some((rev, h.range.clone()));
            if self.hints_from != key {
                self.hints = h
                    .hints
                    .iter()
                    .take(MAX_HINTS)
                    .map(|h| {
                        (
                            at16(h.offset),
                            Hint {
                                label: bounded(&h.label),
                                pad_left: h.pad_left,
                                pad_right: h.pad_right,
                            },
                        )
                    })
                    .collect();
                self.hints.sort_by_key(|h| h.0);
                self.hints_from = key;
                changed = true;
            }
        }
        let titled =
            |l: &[ide_core::semantics::LensItem]| l.iter().filter(|l| l.title.is_some()).count();
        if let Some(lenses) = ide.code_lenses(id)
            && (self.lenses_from != Some(rev) || titled(lenses) != self.lenses_titled)
        {
            // Titles come as the server resolves each lens.
            self.lenses_titled = titled(lenses);
            self.lenses_unresolved = self.lenses_titled < lenses.len();
            self.lenses = lenses
                .iter()
                .enumerate()
                .filter_map(|(index, l)| {
                    let title = l.title.as_deref()?;
                    Some((
                        at16(l.range.start),
                        Lens {
                            index,
                            title: bounded(title),
                            runnable: l.runnable,
                        },
                    ))
                })
                .take(MAX_LENSES)
                .collect();
            self.lenses.sort_by_key(|l| l.0);
            self.lenses_from = Some(rev);
            changed = true;
        }
        if let Some(o) = ide.occurrences(id) {
            let key = Some((rev, o.offset));
            if self.occurrences_from != key {
                self.occurrences = o
                    .ranges
                    .iter()
                    .take(MAX_OCCURRENCES)
                    .map(|(r, write)| ((at16(r.start), at16(r.end)), *write))
                    .collect();
                self.occurrences.sort_by_key(|o| o.0);
                self.occurrences_from = key;
                changed = true;
            }
        }
        if self.outline_from != Some(rev)
            && let Some(o) = ide.outline(id)
        {
            self.outline = o
                .entries
                .iter()
                .map(|e| {
                    (
                        Symbol {
                            name: bounded(&e.name),
                            detail: e.detail.as_deref().map(bounded),
                            kind: e.kind,
                            range: e.range.clone(),
                            name_range: e.selection.clone(),
                            depth: e.depth,
                        },
                        (at16(e.range.start), at16(e.range.end)),
                        (at16(e.selection.start), at16(e.selection.end)),
                    )
                })
                .collect();
            self.outline_truncated = o.truncated;
            self.outline_from = Some(rev);
            changed = true;
        }
        if changed {
            self.changed();
        }
    }

    fn changed(&mut self) {
        self.version += 1;
    }

    /// Whether the occurrences held are for the symbol at `caret`.
    fn occurrence_at(&self, text: &Document, caret: usize) -> bool {
        let c = text.char_to_utf16_offset(caret.min(text.len_chars()));
        self.occurrences.iter().any(|o| o.0.0 <= c && c <= o.0.1)
    }

    /// The outline held, in characters of the current text (`None`:
    /// nothing has come yet).
    pub fn outline(&self, ide: &Ide, id: DocumentId) -> Option<Outline> {
        self.outline_from?;
        let text = &ide.document(id)?.text;
        let chars = |r: (usize, usize)| utf16_to_char(text, r.0)..utf16_to_char(text, r.1);
        Some(Outline {
            symbols: self
                .outline
                .iter()
                .map(|(s, r, n)| Symbol {
                    range: chars(*r),
                    name_range: chars(*n),
                    ..s.clone()
                })
                .collect(),
            truncated: self.outline_truncated,
            current: self.outline_from == ide.document(id).map(|d| d.revision().0),
        })
    }

    /// What `line` shows, in bytes of the line. Cached per revision and
    /// version; bounded by [`CACHE_LINES`].
    pub fn line(&self, text: &Document, line: usize) -> Rc<LineSemantics> {
        let mut cache = self.lines.borrow_mut();
        if cache.0 != self.rev || cache.1 != self.version || cache.2.len() > CACHE_LINES {
            *cache = (self.rev, self.version, HashMap::new());
        }
        if let Some(l) = cache.2.get(&line) {
            return l.clone();
        }
        let out = Rc::new(self.build_line(text, line));
        cache.2.insert(line, out.clone());
        out
    }

    fn build_line(&self, text: &Document, line: usize) -> LineSemantics {
        let mut out = LineSemantics::default();
        let rope = text.rope();
        if line >= rope.len_lines() {
            return out;
        }
        let first_char = rope.line_to_char(line);
        let lb = rope.line_to_byte(line);
        let len = text.line_len_chars(line);
        let start16 = text.char_to_utf16_offset(first_char);
        let end16 = text.char_to_utf16_offset(first_char + len);
        let byte = |o: usize| rope.char_to_byte(utf16_to_char(text, o)) - lb;
        let from = self.tokens.partition_point(|t| t.0.1 <= start16);
        for (r, style) in self.tokens[from..]
            .iter()
            .take_while(|t| t.0.0 < end16.max(start16 + 1))
        {
            let (a, b) = (r.0.max(start16), r.1.min(end16));
            if a < b {
                out.tokens.push((byte(a)..byte(b), *style));
            }
        }
        let from = self.hints.partition_point(|h| h.0 < start16);
        for (at, hint) in self.hints[from..].iter().take_while(|h| h.0 <= end16) {
            out.hints.push((byte(*at), hint.clone()));
        }
        let from = self.occurrences.partition_point(|o| o.0.1 <= start16);
        for (r, write) in self.occurrences[from..]
            .iter()
            .take_while(|o| o.0.0 < end16.max(start16 + 1))
        {
            let (a, b) = (r.0.max(start16), r.1.min(end16));
            if a < b {
                out.occurrences.push((byte(a)..byte(b), *write));
            }
        }
        let from = self.lenses.partition_point(|l| l.0 < start16);
        for (_, lens) in self.lenses[from..].iter().take_while(|l| l.0 <= end16) {
            out.lenses.push(lens.clone());
        }
        out
    }
}

/// The outline with the symbols of embedded regions (SQL in a string)
/// placed under the innermost host symbol that holds them, their detail
/// naming the region's language. A host symbol list that is not current
/// gets none (its ranges are carried from an older text).
pub fn with_embedded(
    mut outline: Outline,
    embedded: &[ide_core::analysis::EmbeddedSymbol],
) -> Outline {
    if !outline.current || embedded.is_empty() {
        return outline;
    }
    // Insert from the last, so earlier insertion points stay valid.
    let mut placed: Vec<(usize, Symbol)> = embedded
        .iter()
        .map(|e| {
            let start = e.entry.range.start;
            // The last symbol (preorder) starting at or before it, and the
            // innermost symbol holding it.
            let at = outline
                .symbols
                .iter()
                .rposition(|s| s.range.start <= start)
                .map_or(0, |i| i + 1);
            let depth = outline.symbols[..at]
                .iter()
                .filter(|s| s.range.start <= start && start < s.range.end)
                .map(|s| s.depth + 1)
                .max()
                .unwrap_or(0);
            let detail = match &e.entry.detail {
                Some(d) => format!("{} · {d}", e.language),
                None => e.language.clone(),
            };
            (
                at,
                Symbol {
                    name: e.entry.name.clone(),
                    detail: Some(detail),
                    kind: e.entry.kind,
                    range: e.entry.range.clone(),
                    name_range: e.entry.selection.clone(),
                    depth: depth + e.entry.depth,
                },
            )
        })
        .collect();
    // Stable: symbols at one point keep their order.
    placed.sort_by_key(|(at, _)| *at);
    for (at, symbol) in placed.drain(..).rev() {
        outline.symbols.insert(at, symbol);
    }
    outline
}

/// The symbols that contain `at` (a character offset), outermost first:
/// the breadcrumbs' symbol path.
pub fn symbols_at(outline: &Outline, at: usize) -> Vec<&Symbol> {
    let mut out: Vec<&Symbol> = Vec::new();
    for s in &outline.symbols {
        if s.range.start <= at && at < s.range.end.max(s.range.start + 1) {
            while out.last().is_some_and(|l| l.depth >= s.depth) {
                out.pop();
            }
            out.push(s);
        }
    }
    out
}

/// The symbol nearest the caret: the innermost one containing it (the
/// Structure tool window selects it when it follows the caret).
pub fn current_symbol(outline: &Outline, at: usize) -> Option<usize> {
    let path = symbols_at(outline, at);
    let last = *path.last()?;
    outline.symbols.iter().position(|s| std::ptr::eq(s, last))
}

/// Decode a server's token data (line delta, start delta, length, type,
/// modifier bits; UTF-16 within a line) to absolute UTF-16 ranges with
/// their style. Tokens past the end of their line, of no known type and
/// no shown modifier, and beyond [`MAX_TOKENS`] are left out.
pub fn decode_tokens(
    text: &Document,
    data: &[u32],
    types: &[String],
    modifiers: &[String],
) -> Vec<((usize, usize), TokenStyle)> {
    let bit = |name: &str| {
        modifiers
            .iter()
            .position(|m| m == name)
            .filter(|i| *i < 32)
            .map_or(0, |i| 1u32 << i)
    };
    let (deprecated, library) = (bit("deprecated"), bit("defaultLibrary"));
    let classes: Vec<Option<HighlightClass>> = types.iter().map(|t| class_of(t)).collect();
    let rope = text.rope();
    let lines = rope.len_lines();
    let mut out = Vec::new();
    let (mut line, mut col) = (0usize, 0usize);
    let mut line_start = 0usize;
    let mut line_end = 0usize;
    let mut line_known = usize::MAX;
    for t in data.chunks_exact(5) {
        if t[0] > 0 {
            line += t[0] as usize;
            col = t[1] as usize;
        } else {
            col += t[1] as usize;
        }
        if line >= lines || out.len() >= MAX_TOKENS {
            break;
        }
        if line != line_known {
            line_known = line;
            let first = rope.line_to_char(line);
            let len = text.line_len_chars(line);
            line_start = text.char_to_utf16_offset(first);
            line_end = text.char_to_utf16_offset(first + len);
        }
        let style = TokenStyle {
            class: classes.get(t[3] as usize).copied().flatten(),
            deprecated: t[4] & deprecated != 0,
            library: t[4] & library != 0,
        };
        if style.class.is_none() && !style.deprecated {
            continue;
        }
        let (from, to) = (line_start + col, line_start + col + t[2] as usize);
        if to > line_end || from >= to {
            continue; // multi-line or out of range: not drawn
        }
        out.push(((from, to), style));
    }
    out
}

/// Character range of whole lines `lines` (end exclusive, clamped).
fn line_chars(text: &Document, lines: Range<usize>) -> Range<usize> {
    let rope = text.rope();
    let n = rope.len_lines();
    let start = rope.line_to_char(lines.start.min(n.saturating_sub(1)));
    let end = if lines.end >= n {
        rope.len_chars()
    } else {
        rope.line_to_char(lines.end)
    };
    start..end.max(start)
}

/// Whether a word character touches `caret` (the WebView asks for
/// occurrences only there).
fn at_word(text: &Document, caret: usize) -> bool {
    let rope = text.rope();
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let len = rope.len_chars();
    (caret > 0 && caret <= len && word(rope.char(caret - 1)))
        || (caret < len && word(rope.char(caret)))
}

fn bounded(s: &str) -> String {
    let mut out: String = s.chars().take(MAX_LABEL_CHARS).collect();
    if s.chars().count() > MAX_LABEL_CHARS {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_symbols_nest_under_the_host_symbol_that_holds_them() {
        use super::*;
        use ide_core::analysis::EmbeddedSymbol;
        let sym = |name: &str, range: Range<usize>, depth| Symbol {
            name: name.into(),
            detail: None,
            kind: 12,
            name_range: range.start..range.start + 1,
            range,
            depth,
        };
        let outline = Outline {
            symbols: vec![
                sym("Repo", 0..100, 0),
                sym("load", 10..50, 1),
                sym("save", 60..90, 1),
            ],
            truncated: false,
            current: true,
        };
        let emb = |name: &str, range: Range<usize>| EmbeddedSymbol {
            language: "sql".into(),
            region: 0,
            entry: ide_core::semantics::OutlineEntry {
                name: name.into(),
                detail: None,
                kind: 24,
                selection: range.clone(),
                range,
                depth: 0,
            },
        };
        let merged = with_embedded(
            outline.clone(),
            &[
                emb("SELECT users", 20..40),
                emb("UPDATE users", 70..80),
                emb("tail", 120..130),
            ],
        );
        let shape: Vec<(&str, usize)> = merged
            .symbols
            .iter()
            .map(|s| (s.name.as_str(), s.depth))
            .collect();
        assert_eq!(
            shape,
            [
                ("Repo", 0),
                ("load", 1),
                ("SELECT users", 2),
                ("save", 1),
                ("UPDATE users", 2),
                ("tail", 0)
            ]
        );
        assert_eq!(merged.symbols[2].detail.as_deref(), Some("sql"));
        let stale = Outline {
            current: false,
            ..outline
        };
        assert_eq!(with_embedded(stale.clone(), &[emb("x", 20..30)]), stale);
    }

    use super::*;

    #[test]
    fn an_unanswered_request_is_asked_again_a_bounded_number_of_times() {
        let t0 = Instant::now();
        let mut ask = Ask::default();
        let mut now = t0;
        let mut sent = 0;
        for _ in 0..20 {
            if ask.due(7, now) {
                sent += 1;
                assert_eq!(ask.answered(7, now, Ok(())), None);
            }
            // Never answered: looked at again once the wait is over.
            if let Some(at) = ask.unanswered(7, now, false) {
                assert_eq!(at, ask.sent_at.unwrap() + UNANSWERED_AFTER);
            }
            now += UNANSWERED_AFTER;
        }
        assert_eq!(sent, 1 + RETRIES, "asked once, then {RETRIES} more times");
        // An answer stops it; a new revision starts the count again.
        let mut ask = Ask::default();
        ask.answered(8, t0, Ok(()));
        assert_eq!(ask.unanswered(8, t0 + UNANSWERED_AFTER, true), None);
        assert!(!ask.due(8, t0 + UNANSWERED_AFTER));
        ask.lost = (8, RETRIES);
        ask.answered(9, t0, Ok(()));
        assert_eq!(ask.lost, (9, 0));
    }

    fn doc(text: &str) -> Document {
        Document::from_text(text)
    }

    #[test]
    fn tokens_decode_to_classes_with_modifiers_and_skip_unknown_types() {
        // The WebView's case (semantics.test.ts "decode to theme
        // classes"): types function, variable, weird; modifiers
        // declaration, deprecated, defaultLibrary.
        let text = doc("ab cdefg hij klmnop\nxx\n");
        let types = ["function", "variable", "weird"].map(String::from);
        let mods = ["declaration", "deprecated", "defaultLibrary"].map(String::from);
        #[rustfmt::skip]
        let data = [
            0, 0, 2, 0, 0, // "ab": function
            0, 3, 3, 1, 4, // "cde": variable, library
            0, 6, 3, 2, 6, // "hij": weird, deprecated + library
            0, 4, 2, 2, 0, // "kl": weird, nothing shown: skipped
            1, 0, 9, 0, 0, // past the end of line 1: skipped
        ];
        let out = decode_tokens(&text, &data, &types, &mods);
        assert_eq!(
            out,
            vec![
                (
                    (0, 2),
                    TokenStyle {
                        class: Some(HighlightClass::Function),
                        deprecated: false,
                        library: false
                    }
                ),
                (
                    (3, 6),
                    TokenStyle {
                        class: Some(HighlightClass::Variable),
                        deprecated: false,
                        library: true
                    }
                ),
                (
                    (9, 12),
                    TokenStyle {
                        class: None,
                        deprecated: true,
                        library: true
                    }
                ),
            ]
        );
    }

    #[test]
    fn tokens_count_utf16_within_their_line() {
        // "é" is one UTF-16 unit, "😀" two: positions are UTF-16.
        let text = doc("é😀 fn\n");
        let types = ["keyword".to_string()];
        let out = decode_tokens(&text, &[0, 4, 2, 0, 0], &types, &[]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, (4, 6));
    }

    #[test]
    fn symbols_at_a_place_are_the_path_from_the_outermost() {
        // The WebView's case: m (0..21) holds a (10..19); b (22..34).
        let sym = |name: &str, range: Range<usize>, depth| Symbol {
            name: name.into(),
            detail: None,
            kind: 12,
            name_range: range.start..range.start + 1,
            range,
            depth,
        };
        let outline = Outline {
            symbols: vec![sym("m", 0..21, 0), sym("a", 10..19, 1), sym("b", 22..34, 0)],
            truncated: false,
            current: true,
        };
        let names = |at| {
            symbols_at(&outline, at)
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(14), ["m", "a"]);
        assert_eq!(names(30), ["b"]);
        assert_eq!(names(20), ["m"]);
        assert_eq!(names(21), Vec::<String>::new());
        assert_eq!(current_symbol(&outline, 14), Some(1));
        assert_eq!(current_symbol(&outline, 21), None);
    }

    #[test]
    fn whole_lines_are_character_ranges() {
        let text = doc("ab\nc\nd");
        assert_eq!(text.line_len_chars(0), 2);
        assert_eq!(line_chars(&text, 1..2), 3..5);
        assert_eq!(line_chars(&text, 1..9), 3..6);
    }

    #[test]
    fn occurrences_are_asked_only_beside_a_word() {
        let text = doc("let x = 1;\n");
        assert!(at_word(&text, 0));
        assert!(at_word(&text, 5)); // after "x"
        assert!(!at_word(&text, 7)); // between "=" and " "
    }
}
