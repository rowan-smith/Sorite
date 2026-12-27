//! In-process analysers (ADR 0095): the [`crate::provider::ProviderRole::Analysis`]
//! role, contract `sorite.language.analysis` (provider contract 3.12;
//! 3.13 made formatting return a [`FormatOutcome`]).
//!
//! An analyser answers diagnostics, outline and folding (and optionally
//! completion and formatting) for a language that has no language server,
//! from a text snapshot alone. Only compiled-in providers of trusted
//! bundled extensions implement it.
//!
//! The contract is pure: a call receives one immutable [`AnalysisRequest`]
//! and returns owned, bounded data. An analyser reads no file, starts no
//! process, opens no connection and has no callback into the host.
//!
//! **Cancellation is cooperative.** Every request carries an
//! [`AnalysisBudget`]; an analyser calls [`AnalysisBudget::check`] between
//! units of work. A deadline makes the host stop waiting and discard the
//! result. It does not stop the computation: a call that ignores its budget
//! keeps its thread until it returns (ADR 0095 amendment 3).
//!
//! **Positions** are UTF-8 byte offsets into the request's text. The host
//! converts them, and drops any range that is out of bounds or not on a
//! character boundary.

use std::fmt;
use std::ops::Range;
use std::time::Instant;

use crate::language::LanguageId;
use crate::provider::CancelToken;

/// The contract a provider with the analysis role implements.
pub const ANALYSIS_CONTRACT_ID: &str = "sorite.language.analysis";

/// Host limits on what an analyser is given and may return (ADR 0095
/// amendment 2). The host cuts longer results and marks them truncated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisLimits {
    /// Largest text an analyser is given; larger documents are not
    /// analysed.
    pub max_input_bytes: usize,
    pub max_diagnostics: usize,
    pub max_outline: usize,
    pub max_folds: usize,
    pub max_completions: usize,
    pub max_edits: usize,
    /// Names, and uses of all of them together.
    pub max_names: usize,
    /// Edits of one quick fix.
    pub max_fix_edits: usize,
    /// Largest retained state the host stores per document, whatever the
    /// analyser declares.
    pub max_state_bytes: usize,
    /// Longest message, name or detail text, in bytes.
    pub max_text_bytes: usize,
    /// Most skipped regions listed in one [`FormatOutcome`]; the total is
    /// still counted.
    pub max_skipped: usize,
}

impl AnalysisLimits {
    pub const DEFAULT: AnalysisLimits = AnalysisLimits {
        max_input_bytes: 4 * 1024 * 1024,
        max_diagnostics: 1000,
        max_outline: 5000,
        max_folds: 5000,
        max_completions: 500,
        max_edits: 10_000,
        max_names: 10_000,
        max_fix_edits: 32,
        max_state_bytes: 256 * 1024,
        max_text_bytes: 1024,
        max_skipped: 100,
    };
}

impl Default for AnalysisLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a call ended without a result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnalysisError {
    #[error("cancelled")]
    Cancelled,
    #[error("the time budget ran out")]
    TimedOut,
    /// The analyser does not offer this call (completion, formatting).
    #[error("not supported")]
    Unsupported,
    #[error("{0}")]
    Failed(String),
}

/// Cancellation and deadline of one call.
#[derive(Debug, Clone)]
pub struct AnalysisBudget {
    cancel: CancelToken,
    deadline: Instant,
}

impl AnalysisBudget {
    pub fn new(cancel: CancelToken, deadline: Instant) -> Self {
        Self { cancel, deadline }
    }

    /// `Err` once the call is cancelled or past its deadline.
    pub fn check(&self) -> Result<(), AnalysisError> {
        if self.cancel.is_cancelled() {
            Err(AnalysisError::Cancelled)
        } else if Instant::now() >= self.deadline {
            Err(AnalysisError::TimedOut)
        } else {
            Ok(())
        }
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }
}

/// One call's input. Everything is borrowed from the host for the call.
#[derive(Debug, Clone)]
pub struct AnalysisRequest<'a> {
    pub language: &'a LanguageId,
    /// The document revision the text is from.
    pub revision: u64,
    pub text: &'a str,
    /// The analyser's own settings as resolved for this document
    /// (ADR 0074), `key = value` with keys without the extension prefix.
    pub settings: &'a [(String, String)],
    /// The state this analyser returned for the document last time, if
    /// the host kept it.
    pub state: Option<&'a [u8]>,
    pub budget: &'a AnalysisBudget,
    pub limits: &'a AnalysisLimits,
}

impl AnalysisRequest<'_> {
    /// The value of one of the analyser's settings.
    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisDiagnostic {
    pub range: Range<usize>,
    pub severity: DiagnosticSeverity,
    pub message: String,
    /// A stable code the user's inspection profile can match.
    pub code: Option<String>,
    /// The change that settles it, offered as a quick fix (3.48). The
    /// person reviews it like any other edit.
    pub fix: Option<AnalysisFix>,
}

/// A quick fix of one diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisFix {
    /// What it does, as a command (`Change to FROM`).
    pub title: String,
    pub edits: Vec<TextEdit>,
}

/// A name the text defines and every place that uses it (3.48).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedSymbol {
    pub definition: Range<usize>,
    /// In text order. A use can be the definition of another name.
    pub uses: Vec<Range<usize>>,
}

/// One outline entry. `kind` is an LSP `SymbolKind` number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub name: String,
    pub detail: Option<String>,
    pub kind: u32,
    pub range: Range<usize>,
    pub selection: Range<usize>,
    pub depth: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldKind {
    Comment,
    Region,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldRange {
    pub range: Range<usize>,
    pub kind: Option<FoldKind>,
}

/// What [`Analyser::analyse`] returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnalysisResult {
    pub diagnostics: Vec<AnalysisDiagnostic>,
    pub outline: Vec<OutlineItem>,
    pub folds: Vec<FoldRange>,
    /// For Go to Definition and Find References inside this file, from
    /// analysers with [`AnalyserInfo::navigation`] (3.48).
    pub names: Vec<NamedSymbol>,
    /// State to pass back on the next call for this document, kept by the
    /// host up to the analyser's declared size (amendment 5).
    pub state: Option<Vec<u8>>,
    /// The analyser stopped early (its own limits).
    pub truncated: bool,
}

/// One completion item. `kind` is an LSP `CompletionItemKind` number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub kind: u32,
    pub detail: Option<String>,
    /// Text that replaces the word before the offset.
    pub insert: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
}

/// A part of the text the formatter left exactly as written, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedRegion {
    pub range: Range<usize>,
    pub reason: String,
}

/// The regions a formatter left as written: some listed, all counted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skipped {
    /// At most [`AnalysisLimits::max_skipped`], in text order.
    pub regions: Vec<SkippedRegion>,
    /// How many there were, listed or not.
    pub total: usize,
}

impl Skipped {
    /// Add one, listing it while there is room.
    pub fn push(&mut self, region: SkippedRegion, limits: &AnalysisLimits) {
        self.total += 1;
        if self.regions.len() < limits.max_skipped {
            self.regions.push(region);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }
}

/// What a formatting call produced. Cancellation, timeouts and failures
/// are [`AnalysisError`]s, not outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatOutcome {
    /// Everything asked for was formatted. `edits` is not empty.
    Complete { edits: Vec<TextEdit> },
    /// Some regions were formatted (or were already formatted) and the
    /// others left as written. `skipped` is not empty, `edits` may be,
    /// and no edit touches a skipped region.
    Partial {
        edits: Vec<TextEdit>,
        skipped: Skipped,
    },
    /// The text is already formatted.
    Unchanged,
    /// Nothing was formatted. `skipped` lists the regions that could not
    /// be, when the refusal is per region.
    Refused { reason: String, skipped: Skipped },
}

impl FormatOutcome {
    /// The outcome for `edits` and `skipped`. `checked`: some region was
    /// formatted or found already formatted; when none was and some were
    /// skipped, the outcome is a refusal with `refusal` as the reason.
    pub fn from_parts(
        edits: Vec<TextEdit>,
        skipped: Skipped,
        checked: bool,
        refusal: impl FnOnce() -> String,
    ) -> Self {
        match (edits.is_empty(), skipped.is_empty()) {
            (true, true) => FormatOutcome::Unchanged,
            (false, true) => FormatOutcome::Complete { edits },
            (true, false) if !checked => FormatOutcome::Refused {
                reason: refusal(),
                skipped,
            },
            (_, false) => FormatOutcome::Partial { edits, skipped },
        }
    }

    /// Check and bound an outcome from an analyser:
    ///
    /// - edits as [`check_edits`] (a bad edit refuses the outcome);
    /// - skipped regions with invalid ranges dropped from the list, the
    ///   list cut to the limit, reasons clipped;
    /// - a skipped region that an edit touches refuses the outcome, since
    ///   skipped text must stay byte for byte;
    /// - `Complete` with no edits becomes `Unchanged`, and `Partial` with
    ///   no skipped region `Complete` or `Unchanged`.
    pub fn check(self, text: &str, limits: &AnalysisLimits) -> Result<FormatOutcome, String> {
        let bound = |mut skipped: Skipped| {
            skipped.regions.retain(|r| valid_range(text, &r.range));
            skipped
                .regions
                .sort_by_key(|r| (r.range.start, r.range.end));
            skipped.regions.truncate(limits.max_skipped);
            for r in &mut skipped.regions {
                clip(&mut r.reason, limits.max_text_bytes);
            }
            skipped.total = skipped.total.max(skipped.regions.len());
            skipped
        };
        let checked =
            |mut edits: Vec<TextEdit>, skipped: &Skipped| -> Result<Vec<TextEdit>, String> {
                check_edits(&mut edits, text, limits)?;
                let touches = |r: &Range<usize>| {
                    edits.iter().any(|e| {
                        e.range.start < r.end.max(r.start + 1)
                            && r.start < e.range.end.max(e.range.start + 1)
                    })
                };
                if skipped.regions.iter().any(|r| touches(&r.range)) {
                    return Err("an edit touches a region the formatter said it skipped".into());
                }
                Ok(edits)
            };
        Ok(match self {
            FormatOutcome::Unchanged => FormatOutcome::Unchanged,
            FormatOutcome::Complete { edits } => {
                let edits = checked(edits, &Skipped::default())?;
                FormatOutcome::from_parts(edits, Skipped::default(), true, String::new)
            }
            FormatOutcome::Partial { edits, skipped } => {
                let skipped = bound(skipped);
                let edits = checked(edits, &skipped)?;
                FormatOutcome::from_parts(edits, skipped, true, String::new)
            }
            FormatOutcome::Refused {
                mut reason,
                skipped,
            } => {
                clip(&mut reason, limits.max_text_bytes);
                FormatOutcome::Refused {
                    reason,
                    skipped: bound(skipped),
                }
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    pub tab_size: u32,
    pub insert_spaces: bool,
}

/// What an analyser declares about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyserInfo {
    /// Shown as the source of its diagnostics (`sql`).
    pub source: String,
    pub completion: bool,
    pub formatting: bool,
    /// [`AnalysisResult::names`] says where names are defined and used.
    pub navigation: bool,
    /// Retained state it needs per document; the host stores at most
    /// this much, capped by [`AnalysisLimits::max_state_bytes`].
    pub state_bytes: usize,
}

/// An in-process analyser. Implementations hold only immutable
/// configuration: per-document data goes through
/// [`AnalysisRequest::state`] and [`AnalysisResult::state`].
pub trait Analyser: Send + Sync + fmt::Debug {
    fn info(&self) -> AnalyserInfo;

    /// Diagnostics, outline and folding for the whole text.
    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError>;

    /// Completion at `offset`.
    fn complete(
        &self,
        _request: &AnalysisRequest<'_>,
        _offset: usize,
    ) -> Result<Vec<CompletionItem>, AnalysisError> {
        Err(AnalysisError::Unsupported)
    }

    /// Format `range` (the whole text when `None`): the edits, and what
    /// was left as written and why.
    fn format(
        &self,
        _request: &AnalysisRequest<'_>,
        _range: Option<Range<usize>>,
        _options: FormatOptions,
    ) -> Result<FormatOutcome, AnalysisError> {
        Err(AnalysisError::Unsupported)
    }
}

/// Clip `text` to at most `max` bytes on a character boundary.
fn clip(text: &mut String, max: usize) {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
}

/// A range the host can use: ordered, inside `text`, on char boundaries.
pub fn valid_range(text: &str, range: &Range<usize>) -> bool {
    range.start <= range.end
        && range.end <= text.len()
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end)
}

impl AnalysisResult {
    /// The host's check of a result: invalid ranges dropped, lists cut to
    /// the limits, texts clipped, state over `state_cap` dropped. Returns
    /// the number of entries dropped for invalid ranges.
    pub fn bound(&mut self, text: &str, limits: &AnalysisLimits, state_cap: usize) -> usize {
        let count =
            |r: &Self| r.diagnostics.len() + r.outline.len() + r.folds.len() + r.names.len();
        let before = count(self);
        self.diagnostics.retain(|d| valid_range(text, &d.range));
        self.outline
            .retain(|o| valid_range(text, &o.range) && valid_range(text, &o.selection));
        self.folds.retain(|f| valid_range(text, &f.range));
        self.names.retain(|n| {
            valid_range(text, &n.definition) && n.uses.iter().all(|u| valid_range(text, u))
        });
        let invalid = before - count(self);
        let mut room = limits.max_names;
        let names = self.names.len();
        self.names.retain(|n| {
            let fits = n.uses.len() < room;
            room = room.saturating_sub(n.uses.len() + 1);
            fits
        });
        let cut = self.names.len() < names
            || self.diagnostics.len() > limits.max_diagnostics
            || self.outline.len() > limits.max_outline
            || self.folds.len() > limits.max_folds;
        self.diagnostics.truncate(limits.max_diagnostics);
        self.outline.truncate(limits.max_outline);
        self.folds.truncate(limits.max_folds);
        for d in &mut self.diagnostics {
            clip(&mut d.message, limits.max_text_bytes);
            if let Some(code) = &mut d.code {
                clip(code, 64);
            }
            // A fix that is not whole is none.
            d.fix = d.fix.take().filter(|fix| {
                fix.edits.len() <= limits.max_fix_edits
                    && fix.title.len() <= limits.max_text_bytes
                    && check_edits(&mut fix.edits.clone(), text, limits).is_ok()
            });
        }
        for o in &mut self.outline {
            clip(&mut o.name, limits.max_text_bytes);
            if let Some(detail) = &mut o.detail {
                clip(detail, limits.max_text_bytes);
            }
        }
        if self
            .state
            .as_ref()
            .is_some_and(|s| s.len() > state_cap.min(limits.max_state_bytes))
        {
            self.state = None;
        }
        self.truncated |= cut || invalid > 0;
        invalid
    }
}

/// Bound completion items: cut to the limit, texts clipped.
pub fn bound_completions(items: &mut Vec<CompletionItem>, limits: &AnalysisLimits) -> bool {
    let cut = items.len() > limits.max_completions;
    items.truncate(limits.max_completions);
    for item in items.iter_mut() {
        clip(&mut item.label, limits.max_text_bytes);
        clip(&mut item.insert, limits.max_text_bytes);
        if let Some(detail) = &mut item.detail {
            clip(detail, limits.max_text_bytes);
        }
    }
    cut
}

/// Check formatting edits: every range valid, none overlapping, at most
/// the limit. Edits that fail any check are refused as a whole.
pub fn check_edits(
    edits: &mut [TextEdit],
    text: &str,
    limits: &AnalysisLimits,
) -> Result<(), String> {
    if edits.len() > limits.max_edits {
        return Err(format!("more than {} edits", limits.max_edits));
    }
    if let Some(bad) = edits.iter().find(|e| !valid_range(text, &e.range)) {
        return Err(format!("edit range {:?} is outside the text", bad.range));
    }
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    if edits.windows(2).any(|w| w[0].range.end > w[1].range.start) {
        return Err("edits overlap".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_bounded_and_invalid_ranges_dropped() {
        let text = "héllo";
        let mut result = AnalysisResult {
            diagnostics: vec![
                AnalysisDiagnostic {
                    range: 0..1,
                    severity: DiagnosticSeverity::Error,
                    message: "x".repeat(5000),
                    code: None,
                    fix: None,
                },
                // Inside the two bytes of `é`.
                AnalysisDiagnostic {
                    range: 2..3,
                    severity: DiagnosticSeverity::Error,
                    message: "split".into(),
                    code: None,
                    fix: None,
                },
                AnalysisDiagnostic {
                    range: 3..99,
                    severity: DiagnosticSeverity::Error,
                    message: "out".into(),
                    code: None,
                    fix: None,
                },
            ],
            names: vec![
                NamedSymbol {
                    definition: 0..1,
                    uses: std::iter::once(3..4).collect(),
                },
                NamedSymbol {
                    definition: 0..1,
                    uses: std::iter::once(2..3).collect(),
                },
            ],
            state: Some(vec![0; 100]),
            ..AnalysisResult::default()
        };
        let limits = AnalysisLimits::DEFAULT;
        assert_eq!(result.bound(text, &limits, 10), 3);
        assert_eq!(result.names.len(), 1);
        assert_eq!(result.diagnostics.len(), 1);
        assert!(result.diagnostics[0].message.len() <= limits.max_text_bytes + 3);
        assert!(result.state.is_none());
        assert!(result.truncated);
    }

    #[test]
    fn a_fix_that_is_not_whole_and_names_past_the_limit_are_left_out() {
        let limits = AnalysisLimits {
            max_names: 3,
            ..AnalysisLimits::DEFAULT
        };
        let diagnostic = |range: Range<usize>| AnalysisDiagnostic {
            range: 0..1,
            severity: DiagnosticSeverity::Warning,
            message: "m".into(),
            code: None,
            fix: Some(AnalysisFix {
                title: "Change it".into(),
                edits: vec![TextEdit {
                    range,
                    text: "x".into(),
                }],
            }),
        };
        let name = |uses: usize| NamedSymbol {
            definition: 0..1,
            uses: vec![1..2; uses],
        };
        let mut result = AnalysisResult {
            diagnostics: vec![diagnostic(0..1), diagnostic(1..9)],
            names: vec![name(2), name(1)],
            ..AnalysisResult::default()
        };
        assert_eq!(result.bound("abc", &limits, 0), 0);
        assert!(result.diagnostics[0].fix.is_some());
        assert!(result.diagnostics[1].fix.is_none());
        assert_eq!(result.names, [name(2)]);
        assert!(result.truncated);
    }

    #[test]
    fn format_outcomes_are_checked_and_normalised() {
        let limits = AnalysisLimits {
            max_skipped: 1,
            ..AnalysisLimits::DEFAULT
        };
        let text = "aaa bbb ccc";
        let edit = |r: Range<usize>| TextEdit {
            range: r,
            text: "x".into(),
        };
        let region = |r: Range<usize>| SkippedRegion {
            range: r,
            reason: "why".into(),
        };
        // Complete with no edits is Unchanged.
        assert_eq!(
            FormatOutcome::Complete { edits: vec![] }.check(text, &limits),
            Ok(FormatOutcome::Unchanged)
        );
        // Partial: the list is bounded, the total kept.
        let mut skipped = Skipped::default();
        skipped.push(region(4..7), &AnalysisLimits::DEFAULT);
        skipped.push(region(8..11), &AnalysisLimits::DEFAULT);
        let partial = FormatOutcome::Partial {
            edits: vec![edit(0..3)],
            skipped,
        }
        .check(text, &limits)
        .unwrap();
        let FormatOutcome::Partial { skipped, .. } = partial else {
            panic!("{partial:?}");
        };
        assert_eq!((skipped.regions.len(), skipped.total), (1, 2));
        // An edit inside a skipped region refuses the outcome.
        let mut skipped = Skipped::default();
        skipped.push(region(4..7), &limits);
        assert!(
            FormatOutcome::Partial {
                edits: vec![edit(5..6)],
                skipped,
            }
            .check(text, &limits)
            .is_err()
        );
        // Partial without edits stays partial (the rest was already
        // formatted); without skipped regions it is not partial.
        let mut skipped = Skipped::default();
        skipped.push(region(4..7), &limits);
        assert!(matches!(
            FormatOutcome::Partial { edits: vec![], skipped }.check(text, &limits),
            Ok(FormatOutcome::Partial { skipped, .. }) if skipped.total == 1
        ));
        assert_eq!(
            FormatOutcome::Partial {
                edits: vec![],
                skipped: Skipped::default()
            }
            .check(text, &limits),
            Ok(FormatOutcome::Unchanged)
        );
        // Nothing checked and everything skipped is a refusal.
        let mut skipped = Skipped::default();
        skipped.push(region(4..7), &limits);
        assert!(matches!(
            FormatOutcome::from_parts(vec![], skipped, false, || "no".into()),
            FormatOutcome::Refused { reason, .. } if reason == "no"
        ));
    }

    #[test]
    fn overlapping_or_outside_edits_are_refused() {
        let limits = AnalysisLimits::DEFAULT;
        let edit = |r: Range<usize>| TextEdit {
            range: r,
            text: String::new(),
        };
        assert!(check_edits(&mut [edit(0..2), edit(1..3)], "abcd", &limits).is_err());
        assert!(check_edits(&mut [edit(0..9)], "abcd", &limits).is_err());
        assert!(check_edits(&mut [edit(2..3), edit(0..1)], "abcd", &limits).is_ok());
    }
}
