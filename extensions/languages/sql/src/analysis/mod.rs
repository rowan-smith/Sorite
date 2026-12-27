//! The SQL analyser (ADR 0095, first slice): lexical diagnostics,
//! statement outline, folding, keyword completion and formatting.
//!
//! Deliberately limited (owner decision, 2026-12-16): the lexer knows
//! tokens and statement boundaries, not grammar. It never reports a syntax
//! error, so a clean result means "no lexical problem found", not "valid
//! SQL". Full syntax analysis waits for the parser decision recorded in
//! `docs/docs/roadmap/language-extensions-inspectors.md`.
//!
//! The dialect comes from the `sorite.sql.dialect` setting (generic SQL
//! when unset). Nothing here contacts a database.

use std::ops::Range;
use std::sync::Arc;

use ide_language_api::analysis::{
    Analyser, AnalyserInfo, AnalysisDiagnostic, AnalysisError, AnalysisRequest, AnalysisResult,
    CompletionItem, DiagnosticSeverity, FoldKind, FoldRange, FormatOptions, FormatOutcome,
    OutlineItem,
};
use ide_language_api::provider::LanguageProvider;
use ide_language_api::provider::{ProviderId, ProviderRole};

pub mod format;
pub mod highlight;
pub mod keywords;
pub mod lexer;

use lexer::{Dialect, Kind, LexLimits, Lexed, StatementSpan, Token};

/// The diagnostic source shown beside every result.
pub const SOURCE: &str = "sql";

/// LSP symbol kinds used by the outline.
mod symbol {
    pub const NAMESPACE: u32 = 3;
    pub const FUNCTION: u32 = 12;
    pub const OBJECT: u32 = 19;
    pub const KEY: u32 = 20;
    pub const STRUCT: u32 = 23;
    pub const EVENT: u32 = 24;
    pub const OPERATOR: u32 = 25;
    /// LSP `CompletionItemKind::Keyword`.
    pub const KEYWORD: u32 = 14;
}

/// The analysis provider `sorite.sql/analysis`.
#[derive(Debug)]
pub struct SqlAnalysisProvider {
    id: ProviderId,
}

impl SqlAnalysisProvider {
    pub fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.sql/analysis").expect("bundled provider ids are valid"),
        }
    }
}

impl Default for SqlAnalysisProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageProvider for SqlAnalysisProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Analysis]
    }

    fn highlighter(&self) -> Option<Arc<dyn ide_contracts::decorations::ScanProvider>> {
        Some(Arc::new(highlight::SqlHighlighter))
    }

    fn analyser(&self) -> Option<Arc<dyn Analyser>> {
        Some(Arc::new(SqlAnalyser))
    }
}

/// The analyser itself. It keeps no state between calls.
#[derive(Debug, Default, Clone, Copy)]
pub struct SqlAnalyser;

pub(crate) fn dialect(request: &AnalysisRequest<'_>) -> Dialect {
    request
        .setting("dialect")
        .map_or(Dialect::Generic, Dialect::parse)
}

/// Lex the request's text, stopping when its budget runs out.
pub(crate) fn lex_request(
    request: &AnalysisRequest<'_>,
    text: &str,
    dialect: Dialect,
) -> Result<Lexed, AnalysisError> {
    lex_request_with(request, text, dialect, LexLimits::DEFAULT)
}

pub(crate) fn lex_request_with(
    request: &AnalysisRequest<'_>,
    text: &str,
    dialect: Dialect,
    limits: LexLimits,
) -> Result<Lexed, AnalysisError> {
    let mut stopped = None;
    let lexed = lexer::lex(text, dialect, limits, || match request.budget.check() {
        Ok(()) => true,
        Err(why) => {
            stopped = Some(why);
            false
        }
    });
    lexed.ok_or_else(|| stopped.unwrap_or(AnalysisError::Cancelled))
}

impl Analyser for SqlAnalyser {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: SOURCE.into(),
            completion: true,
            formatting: true,
            navigation: false,
            state_bytes: 0,
        }
    }

    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError> {
        let text = request.text;
        let lexed = lex_request(request, text, dialect(request))?;
        let diagnostics = lexed
            .errors
            .iter()
            .map(|e| AnalysisDiagnostic {
                range: e.range.clone(),
                severity: DiagnosticSeverity::Error,
                // Lexical only: never a claim that the SQL is valid.
                message: format!("Lexical: {}", e.message),
                code: Some(e.code.into()),
                fix: None,
            })
            .collect();
        request.budget.check()?;
        let outline = lexed
            .statements
            .iter()
            .map(|s| outline_item(text, &lexed.tokens, s))
            .collect();
        let folds = folds(text, &lexed);
        Ok(AnalysisResult {
            diagnostics,
            outline,
            folds,
            names: Vec::new(),
            state: None,
            truncated: lexed.truncated,
        })
    }

    fn complete(
        &self,
        request: &AnalysisRequest<'_>,
        offset: usize,
    ) -> Result<Vec<CompletionItem>, AnalysisError> {
        let text = request.text;
        if offset > text.len() || !text.is_char_boundary(offset) {
            return Ok(Vec::new());
        }
        let dialect = dialect(request);
        let lexed = lex_request(request, text, dialect)?;
        if inside_literal(&lexed, offset) {
            return Ok(Vec::new());
        }
        // The word being typed: what the host replaces.
        let prefix_start = text[..offset]
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
            .last()
            .map_or(offset, |(i, _)| i);
        let prefix = &text[prefix_start..offset];
        // After `.` a name of an object is wanted, and `@x`, `:x`, `$x`
        // are parameters: no keyword fits.
        if text[..prefix_start]
            .chars()
            .next_back()
            .is_some_and(|c| matches!(c, '.' | '@' | ':' | '$'))
            || prefix.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return Ok(Vec::new());
        }
        let lower = !prefix.is_empty() && !prefix.chars().any(|c| c.is_uppercase());
        let upper_prefix = prefix.to_uppercase();
        // The kind already says "keyword"; the detail names the dialect.
        let detail = dialect.label().to_owned();
        Ok(keywords::keywords(dialect)
            .into_iter()
            .filter(|k| k.starts_with(&upper_prefix) && *k != upper_prefix)
            .map(|k| {
                let word = if lower {
                    k.to_lowercase()
                } else {
                    k.to_owned()
                };
                CompletionItem {
                    label: word.clone(),
                    kind: symbol::KEYWORD,
                    detail: Some(detail.clone()),
                    insert: word,
                }
            })
            .collect())
    }

    fn format(
        &self,
        request: &AnalysisRequest<'_>,
        range: Option<Range<usize>>,
        options: FormatOptions,
    ) -> Result<FormatOutcome, AnalysisError> {
        format::format(request, range, options)
    }
}

/// The caret at `offset` is inside a string, a comment or a quoted name.
fn inside_literal(lexed: &Lexed, offset: usize) -> bool {
    let at = lexed.tokens.partition_point(|t| t.range.end < offset);
    let Some(token) = lexed.tokens.get(at) else {
        return false;
    };
    if !(token.range.start < offset && offset <= token.range.end) {
        return false;
    }
    match token.kind {
        Kind::LineComment => true,
        Kind::String | Kind::BlockComment | Kind::QuotedIdent => {
            offset < token.range.end
                || lexed
                    .errors
                    .iter()
                    .any(|e| e.range.start == token.range.start)
        }
        _ => false,
    }
}

/// Code tokens of a statement (comments left out).
fn code<'a>(tokens: &'a [Token], span: &StatementSpan) -> impl Iterator<Item = &'a Token> {
    tokens[span.tokens.clone()]
        .iter()
        .filter(|t| !matches!(t.kind, Kind::LineComment | Kind::BlockComment))
}

const OBJECT_TYPES: &[&str] = &[
    "TABLE",
    "VIEW",
    "INDEX",
    "FUNCTION",
    "PROCEDURE",
    "PROC",
    "TRIGGER",
    "SCHEMA",
    "DATABASE",
    "SEQUENCE",
    "TYPE",
    "EXTENSION",
    "DOMAIN",
    "ROLE",
    "USER",
    "EVENT",
];

/// Longest outline name, in bytes.
const NAME_MAX: usize = 120;

fn clip(text: &str) -> String {
    if text.len() <= NAME_MAX {
        return text.to_owned();
    }
    let mut end = NAME_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// One outline entry per statement: `CREATE TABLE app.users`,
/// `INSERT INTO orders`, or the statement's first word.
fn outline_item(text: &str, tokens: &[Token], span: &StatementSpan) -> OutlineItem {
    let code: Vec<&Token> = code(tokens, span).take(24).collect();
    let word = |i: usize| -> Option<String> {
        code.get(i)
            .filter(|t| t.kind == Kind::Word)
            .map(|t| text[t.range.clone()].to_ascii_uppercase())
    };
    let first = code
        .first()
        .map(|t| t.range.clone())
        .unwrap_or(span.range.clone());
    let verb = word(0);
    let fallback = || OutlineItem {
        name: clip(&text[first.clone()]),
        detail: None,
        kind: symbol::OPERATOR,
        range: span.range.clone(),
        selection: first.clone(),
        depth: 0,
    };
    let Some(verb) = verb else {
        return fallback();
    };
    // Where the object's name starts, and what to call the statement.
    let (at, detail, kind) = match verb.as_str() {
        "CREATE" | "ALTER" | "DROP" => {
            let Some(t) = (1..code.len().min(10))
                .find(|&i| word(i).is_some_and(|w| OBJECT_TYPES.contains(&w.as_str())))
            else {
                return fallback();
            };
            let object = word(t).expect("found above");
            let mut at = t + 1;
            while word(at)
                .is_some_and(|w| matches!(w.as_str(), "IF" | "NOT" | "EXISTS" | "CONCURRENTLY"))
            {
                at += 1;
            }
            let kind = match object.as_str() {
                "TABLE" | "VIEW" | "TYPE" | "DOMAIN" => symbol::STRUCT,
                "FUNCTION" | "PROCEDURE" | "PROC" => symbol::FUNCTION,
                "INDEX" => symbol::KEY,
                "TRIGGER" | "EVENT" => symbol::EVENT,
                "SCHEMA" | "DATABASE" | "EXTENSION" => symbol::NAMESPACE,
                _ => symbol::OBJECT,
            };
            let object = if object == "PROC" {
                "PROCEDURE".into()
            } else {
                object
            };
            (at, format!("{verb} {object}"), kind)
        }
        "INSERT" | "MERGE" | "REPLACE" => {
            let at = if word(1).as_deref() == Some("INTO") {
                2
            } else {
                1
            };
            (at, verb.clone(), symbol::OPERATOR)
        }
        "DELETE" => {
            let at = if word(1).as_deref() == Some("FROM") {
                2
            } else {
                1
            };
            (at, verb.clone(), symbol::OPERATOR)
        }
        "UPDATE" | "TRUNCATE" => {
            let at = if word(1).as_deref() == Some("TABLE") {
                2
            } else {
                1
            };
            (at, verb.clone(), symbol::OPERATOR)
        }
        _ => {
            return OutlineItem {
                name: verb,
                ..fallback()
            };
        }
    };
    match qualified_name(text, &code, at) {
        Some(name) => OutlineItem {
            name: clip(&text[name.clone()]),
            detail: Some(detail),
            kind,
            range: span.range.clone(),
            selection: name,
            depth: 0,
        },
        None => OutlineItem {
            name: detail,
            ..fallback()
        },
    }
}

/// `a`, `a.b`, `[a].[b]`, `"a"."b"` starting at code token `at`.
fn qualified_name(text: &str, code: &[&Token], at: usize) -> Option<Range<usize>> {
    let is_name = |t: &Token| {
        t.kind == Kind::QuotedIdent
            || (t.kind == Kind::Word
                && !matches!(
                    text[t.range.clone()].to_ascii_uppercase().as_str(),
                    "ON" | "AS" | "SET" | "FROM" | "WHERE" | "VALUES" | "SELECT"
                ))
    };
    let first = code.get(at).filter(|t| is_name(t))?;
    let mut end = first.range.end;
    let mut i = at + 1;
    while let (Some(dot), Some(next)) = (code.get(i), code.get(i + 1)) {
        if dot.kind == Kind::Op && &text[dot.range.clone()] == "." && is_name(next) {
            end = next.range.end;
            i += 2;
        } else {
            break;
        }
    }
    Some(first.range.start..end)
}

/// Statements over more than one line fold as regions; multi-line block
/// comments and runs of two or more line comments fold as comments.
fn folds(text: &str, lexed: &Lexed) -> Vec<FoldRange> {
    let multiline = |r: &Range<usize>| text[r.clone()].contains('\n');
    let mut folds: Vec<FoldRange> = lexed
        .statements
        .iter()
        .filter(|s| multiline(&s.range))
        .map(|s| FoldRange {
            range: s.range.clone(),
            kind: Some(FoldKind::Region),
        })
        .collect();
    let mut run: Option<Range<usize>> = None;
    let mut run_len = 0;
    let close =
        |run: &mut Option<Range<usize>>, run_len: &mut usize, folds: &mut Vec<FoldRange>| {
            if let Some(r) = run.take()
                && *run_len >= 2
            {
                folds.push(FoldRange {
                    range: r,
                    kind: Some(FoldKind::Comment),
                });
            }
            *run_len = 0;
        };
    for token in &lexed.tokens {
        match token.kind {
            Kind::LineComment => {
                // Joins the run when only a line break and blanks separate
                // it from the previous comment.
                let joins = run.as_ref().is_some_and(|r| {
                    let gap = &text[r.end..token.range.start];
                    gap.chars().all(char::is_whitespace) && gap.matches('\n').count() == 1
                });
                if joins {
                    if let Some(r) = run.as_mut() {
                        r.end = token.range.end;
                    }
                } else {
                    close(&mut run, &mut run_len, &mut folds);
                    run = Some(token.range.clone());
                }
                run_len += 1;
            }
            Kind::BlockComment => {
                close(&mut run, &mut run_len, &mut folds);
                if multiline(&token.range) {
                    folds.push(FoldRange {
                        range: token.range.clone(),
                        kind: Some(FoldKind::Comment),
                    });
                }
            }
            _ => close(&mut run, &mut run_len, &mut folds),
        }
    }
    close(&mut run, &mut run_len, &mut folds);
    folds.sort_by_key(|f| (f.range.start, std::cmp::Reverse(f.range.end)));
    folds
}

#[cfg(test)]
mod tests;
