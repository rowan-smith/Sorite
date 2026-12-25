//! Who answers each language feature: a language server, or an analyser
//! that is part of Sorite (P4-035).
//!
//! `[language.<id>.features]` chooses per feature. It is laid over the
//! language-wide `[language.<id>] analysis` ([`AnalysisPreference`]) and
//! decides nothing by itself when unset. [`Ide::feature_states`] says who
//! answers now, who could instead, and what the choice really saves:
//! leaving a request out does not stop a server from computing, so that is
//! never claimed.

use ide_languages::lsp::semantic::SemanticOp;
use serde::{Deserialize, Serialize};

use super::Ide;
use crate::config::AnalysisPreference;
use crate::documents::DocumentId;

/// A feature whose provider can be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LanguageFeature {
    Diagnostics,
    Completion,
    Outline,
    Folding,
    Formatting,
    InlayHints,
    SemanticColors,
    CodeLenses,
    SymbolHighlights,
}

/// Who should answer a feature that has a native and an external form.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeatureOwner {
    /// Follow the language's `analysis` setting.
    #[default]
    Auto,
    /// The language server when it offers the feature, else Sorite's own.
    External,
    /// Sorite's own analyser only. Unavailable where it has none.
    Native,
}

/// A feature nothing else depends on, so it can be left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionalFeature {
    /// Ask the language server when it offers the feature.
    #[default]
    Auto,
    /// Never ask for it.
    Off,
}

/// `[language.<id>.features]`: unset values are `auto`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LanguageFeatures {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<FeatureOwner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion: Option<FeatureOwner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<FeatureOwner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folding: Option<FeatureOwner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formatting: Option<FeatureOwner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inlay_hints: Option<OptionalFeature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_colors: Option<OptionalFeature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_lenses: Option<OptionalFeature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol_highlights: Option<OptionalFeature>,
}

impl LanguageFeatures {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Who was chosen for `feature`; `Auto` for the optional ones.
    fn owner(&self, feature: LanguageFeature) -> FeatureOwner {
        match feature {
            LanguageFeature::Diagnostics => self.diagnostics,
            LanguageFeature::Completion => self.completion,
            LanguageFeature::Outline => self.outline,
            LanguageFeature::Folding => self.folding,
            LanguageFeature::Formatting => self.formatting,
            _ => None,
        }
        .unwrap_or_default()
    }

    fn is_off(&self, feature: LanguageFeature) -> bool {
        let chosen = match feature {
            LanguageFeature::InlayHints => self.inlay_hints,
            LanguageFeature::SemanticColors => self.semantic_colors,
            LanguageFeature::CodeLenses => self.code_lenses,
            LanguageFeature::SymbolHighlights => self.symbol_highlights,
            _ => None,
        };
        chosen == Some(OptionalFeature::Off)
    }
}

impl LanguageFeature {
    pub const ALL: [LanguageFeature; 9] = [
        LanguageFeature::Diagnostics,
        LanguageFeature::Completion,
        LanguageFeature::Outline,
        LanguageFeature::Folding,
        LanguageFeature::Formatting,
        LanguageFeature::InlayHints,
        LanguageFeature::SemanticColors,
        LanguageFeature::CodeLenses,
        LanguageFeature::SymbolHighlights,
    ];

    /// The features a native analyser may answer.
    const SHARED: [LanguageFeature; 5] = [
        LanguageFeature::Diagnostics,
        LanguageFeature::Completion,
        LanguageFeature::Outline,
        LanguageFeature::Folding,
        LanguageFeature::Formatting,
    ];

    /// Its key in the settings catalogue.
    pub fn key(self) -> &'static str {
        match self {
            LanguageFeature::Diagnostics => "language.features.diagnostics",
            LanguageFeature::Completion => "language.features.completion",
            LanguageFeature::Outline => "language.features.outline",
            LanguageFeature::Folding => "language.features.folding",
            LanguageFeature::Formatting => "language.features.formatting",
            LanguageFeature::InlayHints => "language.features.inlay_hints",
            LanguageFeature::SemanticColors => "language.features.semantic_colors",
            LanguageFeature::CodeLenses => "language.features.code_lenses",
            LanguageFeature::SymbolHighlights => "language.features.symbol_highlights",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LanguageFeature::Diagnostics => "diagnostics",
            LanguageFeature::Completion => "completion",
            LanguageFeature::Outline => "the outline",
            LanguageFeature::Folding => "folding",
            LanguageFeature::Formatting => "formatting",
            LanguageFeature::InlayHints => "inlay hints",
            LanguageFeature::SemanticColors => "colours by meaning",
            LanguageFeature::CodeLenses => "code lenses",
            LanguageFeature::SymbolHighlights => "highlights of the symbol at the caret",
        }
    }

    /// The feature a server request serves, if its provider can be chosen.
    pub fn of(op: SemanticOp) -> Option<Self> {
        Some(match op {
            SemanticOp::Completion | SemanticOp::CompletionResolve => LanguageFeature::Completion,
            SemanticOp::DocumentSymbols => LanguageFeature::Outline,
            SemanticOp::FoldingRanges => LanguageFeature::Folding,
            SemanticOp::Formatting | SemanticOp::RangeFormatting => LanguageFeature::Formatting,
            SemanticOp::InlayHints => LanguageFeature::InlayHints,
            SemanticOp::SemanticTokens | SemanticOp::SemanticTokensDelta => {
                LanguageFeature::SemanticColors
            }
            SemanticOp::CodeLens | SemanticOp::CodeLensResolve => LanguageFeature::CodeLenses,
            SemanticOp::DocumentHighlight => LanguageFeature::SymbolHighlights,
            _ => return None,
        })
    }

    /// The request that says whether a server offers the feature. Servers
    /// publish diagnostics unasked, so there is none for them.
    fn op(self) -> Option<SemanticOp> {
        Some(match self {
            LanguageFeature::Diagnostics => return None,
            LanguageFeature::Completion => SemanticOp::Completion,
            LanguageFeature::Outline => SemanticOp::DocumentSymbols,
            LanguageFeature::Folding => SemanticOp::FoldingRanges,
            LanguageFeature::Formatting => SemanticOp::Formatting,
            LanguageFeature::InlayHints => SemanticOp::InlayHints,
            LanguageFeature::SemanticColors => SemanticOp::SemanticTokens,
            LanguageFeature::CodeLenses => SemanticOp::CodeLens,
            LanguageFeature::SymbolHighlights => SemanticOp::DocumentHighlight,
        })
    }
}

/// Who answers a feature now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answering {
    /// Sorite's own analyser or structured-file service, by name.
    Native(String),
    /// A running language server, by id. With `both`, Sorite's own
    /// diagnostics are shown beside it.
    Server { id: String, both: bool },
    /// Nobody, and why.
    Nobody(String),
    /// No file of the language is open, so nobody was chosen yet.
    NotDecided,
}

/// What a choice stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suppression {
    None,
    /// The server is not asked. It may still compute the data for itself.
    NotAsked,
    /// The server sends its results unasked; they are not shown.
    NotShown,
}

/// One feature of a language: what was chosen and what holds now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureState {
    pub feature: LanguageFeature,
    pub answering: Answering,
    /// Who else could answer, by name.
    pub alternative: Option<String>,
    pub suppression: Suppression,
}

impl FeatureState {
    /// The state in a sentence or two.
    pub fn text(&self) -> String {
        let mut out = match &self.answering {
            Answering::Native(name) => format!("Now: Sorite's own ({name})."),
            Answering::Server { id, both: false } => format!("Now: {id}."),
            Answering::Server { id, both: true } => format!("Now: {id} and Sorite's own, both."),
            Answering::Nobody(why) => format!("Now: nobody. {why}"),
            Answering::NotDecided => "Open a file of this language to see who answers.".into(),
        };
        if let Some(other) = &self.alternative {
            let too = if matches!(self.answering, Answering::Nobody(_)) {
                ""
            } else {
                " too"
            };
            out.push_str(&format!(" {other} could answer{too}."));
        }
        match self.suppression {
            Suppression::None => {}
            Suppression::NotAsked => {
                out.push_str(" The language server is not asked, though it may still do the work.");
            }
            Suppression::NotShown => out.push_str(
                " What the language server reports is not shown, though it still does the work.",
            ),
        }
        out
    }
}

impl Ide {
    fn language_features(&self, language: &str) -> LanguageFeatures {
        self.settings
            .language
            .get(language)
            .map(|l| l.features)
            .unwrap_or_default()
    }

    /// How a native analyser and a server share `feature` in `language`:
    /// the choice for the feature, else the language's `analysis`.
    pub(crate) fn feature_preference(
        &self,
        language: &str,
        feature: LanguageFeature,
    ) -> AnalysisPreference {
        match self.language_features(language).owner(feature) {
            FeatureOwner::External => AnalysisPreference::Auto,
            FeatureOwner::Native => AnalysisPreference::Analyser,
            FeatureOwner::Auto => self
                .settings
                .language
                .get(language)
                .and_then(|l| l.analysis)
                .unwrap_or_default(),
        }
    }

    /// Whether a native analyser may answer anything in `language`.
    pub(crate) fn native_analysis_wanted(&self, language: &str) -> bool {
        LanguageFeature::SHARED
            .iter()
            .any(|f| self.feature_preference(language, *f) != AnalysisPreference::Server)
    }

    /// Why a language server must not be asked for `op` in this document,
    /// if the person chose so.
    pub(crate) fn server_not_asked(&self, id: DocumentId, op: SemanticOp) -> Option<String> {
        let feature = LanguageFeature::of(op)?;
        let doc = self.documents.get(&id)?;
        let chosen = self.language_features(doc.language.as_str());
        if chosen.is_off(feature) {
            return Some(format!(
                "Settings turn {} off for {}",
                feature.label(),
                self.language_name(doc.language.as_str())
            ));
        }
        (chosen.owner(feature) == FeatureOwner::Native).then(|| {
            format!(
                "Settings leave {} for {} to Sorite, which has none of its own for this file",
                feature.label(),
                self.language_name(doc.language.as_str())
            )
        })
    }

    /// Whether frontends should ask for `feature` in this document.
    pub fn feature_wanted(&self, id: DocumentId, feature: LanguageFeature) -> bool {
        self.documents
            .get(&id)
            .is_none_or(|d| !self.language_features(d.language.as_str()).is_off(feature))
    }

    /// Whether what a language server reports about `language` is hidden,
    /// because Sorite's own diagnostics were chosen instead.
    pub(crate) fn server_diagnostics_hidden(&self, language: &str) -> bool {
        let feature = LanguageFeature::Diagnostics;
        self.language_features(language).owner(feature) == FeatureOwner::Native
            || (self.feature_preference(language, feature) == AnalysisPreference::Analyser
                && self.language_has_analyser(language))
    }

    /// The open documents whose server diagnostics are hidden now.
    pub(crate) fn hidden_diagnostics(&self) -> Vec<DocumentId> {
        self.documents
            .iter()
            .filter(|(_, d)| self.server_diagnostics_hidden(d.language.as_str()))
            .map(|(id, _)| *id)
            .collect()
    }

    fn language_name(&self, language: &str) -> String {
        self.languages
            .iter()
            .find(|l| l.id.as_str() == language)
            .map_or_else(|| language.to_owned(), |l| l.name.clone())
    }

    /// Who answers each feature of `language` now, for the settings page.
    /// The facts come from an open file of the language (one with a server
    /// first); without one, nobody was chosen yet.
    pub fn feature_states(&self, language: &str) -> Vec<FeatureState> {
        let doc = self
            .documents
            .iter()
            .filter(|(_, d)| d.language.as_str() == language)
            .min_by_key(|(id, d)| (d.service.is_none(), **id))
            .map(|(id, _)| *id);
        LanguageFeature::ALL
            .into_iter()
            .map(|feature| match doc {
                Some(id) => self.feature_state(id, feature),
                None => FeatureState {
                    feature,
                    answering: Answering::NotDecided,
                    alternative: None,
                    suppression: Suppression::None,
                },
            })
            .collect()
    }

    /// Who answers `feature` in one open document.
    pub fn feature_state(&self, id: DocumentId, feature: LanguageFeature) -> FeatureState {
        let state = |answering, alternative, suppression| FeatureState {
            feature,
            answering,
            alternative,
            suppression,
        };
        let Some(doc) = self.documents.get(&id) else {
            return state(Answering::NotDecided, None, Suppression::None);
        };
        let language = doc.language.as_str();
        let running = doc.service.as_ref().filter(|k| {
            matches!(
                self.services.state(k),
                Some(ide_languages::lsp::ServiceState::Running)
            )
        });
        let server = running
            .filter(|k| feature.op().is_none_or(|op| self.services.supports(k, op)))
            .map(|k| k.server_id.to_string());
        if self.language_features(language).is_off(feature) {
            let suppression = if server.is_some() {
                Suppression::NotAsked
            } else {
                Suppression::None
            };
            return state(
                Answering::Nobody("This is off for the language.".into()),
                server,
                suppression,
            );
        }
        let native = self.native_feature(id, feature);
        let preference = self.feature_preference(language, feature);
        let native_only = self.language_features(language).owner(feature) == FeatureOwner::Native;
        let analyser_first =
            native_only || (preference == AnalysisPreference::Analyser && native.is_some());
        let none = || {
            Answering::Nobody(if feature == LanguageFeature::Folding {
                "Blocks fold by their indentation.".into()
            } else if doc.service.is_some() && running.is_none() {
                "The language server is not running.".into()
            } else {
                "Neither Sorite nor a running language server offers it for this file.".into()
            })
        };
        if analyser_first {
            let hidden = if feature == LanguageFeature::Diagnostics {
                Suppression::NotShown
            } else {
                Suppression::NotAsked
            };
            let suppression = if server.is_some() {
                hidden
            } else {
                Suppression::None
            };
            let answering = native.map_or_else(
                || {
                    Answering::Nobody(if feature == LanguageFeature::Folding {
                        "Blocks fold by their indentation.".into()
                    } else {
                        "Sorite has none of its own for this file.".into()
                    })
                },
                Answering::Native,
            );
            return state(answering, server, suppression);
        }
        match (server, native) {
            (Some(id), native) => {
                let both = feature == LanguageFeature::Diagnostics
                    && preference == AnalysisPreference::Merge
                    && native.is_some();
                state(
                    Answering::Server { id, both },
                    native
                        .filter(|_| !both)
                        .map(|n| format!("Sorite's own ({n})")),
                    Suppression::None,
                )
            }
            (None, Some(_)) if preference == AnalysisPreference::Server => state(
                Answering::Nobody("Only a language server may answer, and none does.".into()),
                None,
                Suppression::None,
            ),
            (None, Some(name)) => state(Answering::Native(name), None, Suppression::None),
            (None, None) => state(none(), None, Suppression::None),
        }
    }

    /// Settings changed who answers: drop what is held or on its way for
    /// every open document and let frontends ask again, once.
    /// `hidden` is what [`Self::hidden_diagnostics`] said before.
    pub(crate) fn feature_owners_changed(&mut self, hidden: &[DocumentId]) {
        self.semantic_owners_changed();
        let now = self.hidden_diagnostics();
        let ids: Vec<DocumentId> = self
            .documents
            .keys()
            .copied()
            .filter(|id| hidden.contains(id) != now.contains(id))
            .collect();
        for id in ids {
            self.show_server_diagnostics_again(id);
        }
        self.analysis_tick(std::time::Instant::now());
    }
}
