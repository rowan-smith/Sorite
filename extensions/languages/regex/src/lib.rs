//! Regular expressions (`sorite.regex`, decision D-6): an analyser for
//! regions of other languages' strings (ADR 0096).
//!
//! Only the Rust `regex` engine is checked, with `regex-syntax`, the
//! parser that engine itself uses, so a reported error is the engine's
//! own. The dialect is the region's annotation (`dialect=rust`), or Rust
//! when the host file is Rust. Patterns for any other engine (Python
//! `re`, JavaScript, PCRE, .NET) are not checked: approximating them
//! with another engine's rules would present guesses as facts. The
//! analyser never matches or runs a pattern; only the playground
//! ([`play`]) does, when a person asks it to.

use std::sync::Arc;

pub mod highlight;
pub mod play;

use ide_language_api::analysis::{
    Analyser, AnalyserInfo, AnalysisDiagnostic, AnalysisError, AnalysisRequest, AnalysisResult,
    DiagnosticSeverity,
};
use ide_language_api::provider::{LanguageProvider, ProviderId, ProviderRole};

/// Deepest nesting the parser accepts (it refuses deeper patterns with
/// an error rather than recursing).
const NEST_LIMIT: u32 = 128;

/// The regular-expression providers, registered under `sorite.regex`.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![Arc::new(RegexAnalysisProvider::new())]
}

#[derive(Debug)]
pub struct RegexAnalysisProvider {
    id: ProviderId,
}

impl RegexAnalysisProvider {
    pub fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.regex/analysis").expect("bundled provider ids are valid"),
        }
    }
}

impl Default for RegexAnalysisProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageProvider for RegexAnalysisProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Analysis]
    }

    fn highlighter(&self) -> Option<Arc<dyn ide_contracts::decorations::ScanProvider>> {
        Some(Arc::new(highlight::RegexHighlighter))
    }

    fn analyser(&self) -> Option<Arc<dyn Analyser>> {
        Some(Arc::new(RegexAnalyser))
    }
}

/// The engine whose rules a pattern is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// The Rust `regex` crate.
    Rust,
}

/// The engine for a request: the annotation's dialect, else the host
/// language's own engine where one is checked. `None`: not checked.
pub fn engine(request: &AnalysisRequest<'_>) -> Option<Engine> {
    match request.setting("dialect") {
        Some(d) => (d.eq_ignore_ascii_case("rust")).then_some(Engine::Rust),
        None => (request.setting("host_language") == Some("rust")).then_some(Engine::Rust),
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RegexAnalyser;

impl Analyser for RegexAnalyser {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: "regex".into(),
            completion: false,
            formatting: false,
            navigation: false,
            state_bytes: 0,
        }
    }

    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError> {
        request.budget.check()?;
        let mut result = AnalysisResult::default();
        let text = request.text;
        let Some(Engine::Rust) = engine(request) else {
            // Say so, so an unchecked pattern never looks like a checked
            // one: a hint over the whole pattern, not an error.
            let named = request
                .setting("dialect")
                .map(str::to_owned)
                .or_else(|| {
                    request
                        .setting("host_language")
                        .map(|h| format!("{h} (assumed)"))
                })
                .unwrap_or_else(|| "unknown".into());
            result.diagnostics.push(AnalysisDiagnostic {
                range: 0..text.len(),
                severity: DiagnosticSeverity::Hint,
                message: format!(
                    "Not checked: the {named} regex engine is not supported. Only the Rust engine is checked."
                ),
                code: Some("unchecked-engine".into()),
                fix: None,
            });
            return Ok(result);
        };
        let mut parser = regex_syntax::ast::parse::ParserBuilder::new()
            .nest_limit(NEST_LIMIT)
            .build();
        let diagnostic = |span: &regex_syntax::ast::Span, message: String, code: &str| {
            let start = span.start.offset.min(text.len());
            let end = span.end.offset.clamp(start, text.len());
            AnalysisDiagnostic {
                range: start..end,
                severity: DiagnosticSeverity::Error,
                message: format!("Rust regex: {message}"),
                code: Some(code.into()),
                fix: None,
            }
        };
        match parser.parse(text) {
            Err(e) => result
                .diagnostics
                .push(diagnostic(e.span(), e.kind().to_string(), "syntax")),
            Ok(ast) => {
                request.budget.check()?;
                // Translation finds what parses but the engine refuses
                // (an unknown Unicode class, invalid UTF-8 in a class).
                let mut translator = regex_syntax::hir::translate::TranslatorBuilder::new().build();
                if let Err(e) = translator.translate(text, &ast) {
                    result.diagnostics.push(diagnostic(
                        e.span(),
                        e.kind().to_string(),
                        "translate",
                    ));
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::LanguageId;
    use ide_language_api::analysis::{AnalysisBudget, AnalysisLimits};
    use ide_language_api::provider::CancelToken;
    use std::time::{Duration, Instant};

    fn analyse(text: &str, settings: &[(&str, &str)]) -> Vec<AnalysisDiagnostic> {
        let settings: Vec<(String, String)> = settings
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let budget =
            AnalysisBudget::new(CancelToken::new(), Instant::now() + Duration::from_secs(5));
        let language = LanguageId::new("regex");
        let request = AnalysisRequest {
            language: &language,
            revision: 1,
            text,
            settings: &settings,
            state: None,
            budget: &budget,
            limits: &AnalysisLimits::DEFAULT,
        };
        RegexAnalyser.analyse(&request).unwrap().diagnostics
    }

    #[test]
    fn rust_patterns_are_checked_by_the_engines_own_parser() {
        let rust = [("dialect", "rust")];
        assert!(analyse(r"^\d{3}-[a-z]+$", &rust).is_empty());
        let d = analyse(r"a(b", &rust);
        assert_eq!(d.len(), 1);
        assert!(d[0].message.starts_with("Rust regex:"), "{d:?}");
        // An unknown Unicode class parses but the engine refuses it.
        let d = analyse(r"\p{NotAClass}", &rust);
        assert_eq!(d[0].code.as_deref(), Some("translate"), "{d:?}");
        assert_eq!(d[0].range, 0..13);
        // Look-around is valid elsewhere but not in Rust's engine.
        assert_eq!(analyse(r"(?=x)", &rust).len(), 1);
        // Deep nesting is refused by the parser, not recursed into.
        let deep = format!("{}a{}", "(".repeat(500), ")".repeat(500));
        assert_eq!(analyse(&deep, &rust).len(), 1);
    }

    #[test]
    fn other_engines_are_not_checked_and_say_so() {
        // Valid Python and PCRE that Rust would reject: no guesses, only
        // a hint that the pattern was not checked.
        for (text, settings, named) in [
            (r"(?=x)", vec![("dialect", "python")], "python"),
            (r"(?=x)", vec![("dialect", "pcre")], "pcre"),
            (
                r"a(b",
                vec![("host_language", "python")],
                "python (assumed)",
            ),
            (r"a(b", vec![], "unknown"),
        ] {
            let d = analyse(text, &settings);
            assert_eq!(d.len(), 1, "{d:?}");
            assert_eq!(d[0].severity, DiagnosticSeverity::Hint);
            assert_eq!(d[0].code.as_deref(), Some("unchecked-engine"));
            assert_eq!(d[0].range, 0..text.len());
            assert!(d[0].message.contains(named), "{d:?}");
        }
        // A Rust host defaults to the Rust engine; a valid pattern there
        // has no diagnostics at all, so the two cases differ.
        assert_eq!(analyse(r"a(b", &[("host_language", "rust")]).len(), 1);
        assert!(analyse(r"ab", &[("host_language", "rust")]).is_empty());
    }
}
