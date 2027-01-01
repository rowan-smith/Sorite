//! Languages coloured by a lexer instead of a grammar (P4-035): regions
//! of other languages (ADR 0096) and Markdown fences in them. A file of
//! such a language is coloured by the host's decorations (ADR 0073); a
//! snippet inside another file is scanned here, on the syntax worker,
//! from its first line.

use std::sync::Arc;

use ide_contracts::decorations::{
    ComputedKind, Line, MAX_PER_LINE, ScanContext, ScanProvider, SettingValue, SyntaxClass,
};

use crate::{HighlightClass, HighlightSpan, LanguageId};

/// A language, the highlighter bound for it and the settings that decide
/// how it reads ([`ScanProvider::state_settings`]).
#[derive(Debug, Clone)]
pub struct LexicalLanguage {
    pub language: LanguageId,
    pub highlighter: Arc<dyn ScanProvider>,
    pub settings: Vec<(String, SettingValue)>,
}

impl PartialEq for LexicalLanguage {
    fn eq(&self, other: &Self) -> bool {
        self.language == other.language
            && self.highlighter.id() == other.highlighter.id()
            && self.settings == other.settings
    }
}

impl LexicalLanguage {
    /// The `dialect` a snippet is read in: its annotation's, else the
    /// setting.
    pub(crate) fn dialect<'a>(&'a self, annotated: Option<&'a str>) -> Option<&'a str> {
        annotated.or_else(|| {
            self.settings.iter().find_map(|(k, v)| match v {
                SettingValue::Text(t) if k == "dialect" => Some(t.as_str()),
                _ => None,
            })
        })
    }

    /// The classified spans of a whole snippet, in bytes of it. Stops at
    /// a line the lexer cannot resolve.
    pub(crate) fn spans(&self, text: &str, dialect: Option<&str>) -> Vec<HighlightSpan> {
        let settings = |key: &str| match (key, dialect) {
            ("dialect", Some(d)) => Some(SettingValue::Text(d.to_owned())),
            _ => self
                .settings
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone()),
        };
        let cx = ScanContext {
            language: self.language.as_str(),
            tab_size: 4,
            comments: Default::default(),
            settings: &settings,
        };
        let mut state = self.highlighter.initial(&cx);
        let mut spans = Vec::new();
        let mut found = Vec::new();
        let mut start = 0;
        for (number, raw) in text.split_inclusive('\n').enumerate() {
            let line = Line {
                number,
                text: raw.trim_end_matches(['\n', '\r']),
                start: 0,
            };
            found.clear();
            if self
                .highlighter
                .scan(&cx, line, &mut state, Some(&mut found))
                .is_err()
            {
                break;
            }
            // Decorations count chars and come in order; spans are bytes.
            let mut at = line.text.char_indices().map(|(b, _)| b).enumerate();
            let mut byte = |char: usize| {
                at.find(|(n, _)| *n >= char)
                    .map_or(line.text.len(), |(_, b)| b)
            };
            let mut last = (0, 0);
            for d in found.iter().take(MAX_PER_LINE) {
                let ComputedKind::Syntax(class) = d.kind else {
                    continue;
                };
                if d.range.start < last.0 || d.range.start >= d.range.end {
                    continue;
                }
                let from = if d.range.start == last.0 {
                    last.1
                } else {
                    byte(d.range.start)
                };
                let to = byte(d.range.end);
                last = (d.range.end, to);
                spans.push(HighlightSpan {
                    bytes: start + from..start + to,
                    class: class.into(),
                });
            }
            start += raw.len();
        }
        spans
    }
}

impl From<SyntaxClass> for HighlightClass {
    fn from(class: SyntaxClass) -> Self {
        match class {
            SyntaxClass::Comment => HighlightClass::Comment,
            SyntaxClass::Keyword => HighlightClass::Keyword,
            SyntaxClass::Type => HighlightClass::Type,
            SyntaxClass::String => HighlightClass::String,
            SyntaxClass::Escape => HighlightClass::Escape,
            SyntaxClass::Number => HighlightClass::Number,
            SyntaxClass::Operator => HighlightClass::Operator,
            SyntaxClass::Punctuation => HighlightClass::Punctuation,
            SyntaxClass::Name => HighlightClass::Variable,
            SyntaxClass::Parameter => HighlightClass::VariableBuiltin,
            SyntaxClass::Directive => HighlightClass::Macro,
        }
    }
}
