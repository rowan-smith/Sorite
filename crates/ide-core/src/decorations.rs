//! Editor decorations: ordered, bounded layers over the text.
//!
//! Providers compute decorations for the visible lines only and are capped
//! at [`MAX_DECORATIONS_PER_PROVIDER`]. Providers never draw: the UI owns
//! rendering and paints layers in ascending [`DecorationLayer`] order, so a
//! later layer (diagnostics) stays visible over an earlier one (extension
//! highlights). Syntax colouring is not a decoration; it is the base text
//! style.

use std::ops::Range;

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
    Extension = 10,
    Diagnostics = 20,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationKind {
    /// Tinted background behind the range.
    Background(DecorationStyle),
    /// Wavy underline (diagnostics).
    Underline(DecorationStyle),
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

/// Diagnostics for visible lines as underlines.
pub(crate) fn diagnostic_decorations(
    document: &Document,
    diagnostics: &[DocumentDiagnostic],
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
        }];
        let mut out = Vec::new();
        diagnostic_decorations(&doc, &diagnostics, 1..2, &mut out);
        assert_eq!(out[0].range, 2..3);
        assert_eq!(
            out[0].kind,
            DecorationKind::Underline(DecorationStyle::Warning)
        );
        assert_eq!(out[0].tooltip.as_deref(), Some("m (s)"));
        assert!(DecorationLayer::Diagnostics > DecorationLayer::Extension);
    }
}
