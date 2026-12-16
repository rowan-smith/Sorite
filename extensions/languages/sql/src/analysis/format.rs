//! Formatting with `sqlformat`, checked before it is offered.
//!
//! `sqlformat` only moves whitespace and line breaks, but it has its own
//! tokenizer, which may disagree with the dialect. So every result is
//! lexed again and must have exactly the tokens of the input, in order:
//! the same literals, comments, parameters, names and operators. If it does
//! not, or the input has a lexical error, or the input holds something
//! whitespace changes could alter, formatting is refused with the reason.

use std::ops::Range;

use ide_language_api::analysis::{AnalysisError, AnalysisRequest, FormatOptions, TextEdit};

use super::lexer::{Dialect, Kind, Lexed, Token};
use super::{dialect, lex_request};

fn refuse(why: impl Into<String>) -> AnalysisError {
    AnalysisError::Failed(format!("SQL formatting refused: {}", why.into()))
}

pub(crate) fn format(
    request: &AnalysisRequest<'_>,
    range: Option<Range<usize>>,
    options: FormatOptions,
) -> Result<Vec<TextEdit>, AnalysisError> {
    let text = request.text;
    let dialect = dialect(request);
    let lexed = lex_request(request, text, dialect)?;
    if lexed.truncated {
        return Err(refuse("the file is too large to check"));
    }
    if let Some(e) = lexed.errors.first() {
        return Err(refuse(format!("fix the error first ({})", e.message)));
    }
    if lexed.statements.is_empty() {
        return Ok(Vec::new());
    }
    // What to format: whole statements.
    let span = match range {
        None => {
            let first = &lexed.tokens[0];
            let last = lexed.tokens.last().expect("not empty");
            first.range.start..last.range.end
        }
        Some(r) => {
            let touched: Vec<_> = lexed
                .statements
                .iter()
                .filter(|s| s.range.start < r.end.max(r.start + 1) && r.start < s.range.end)
                .collect();
            let (Some(a), Some(b)) = (touched.first(), touched.last()) else {
                return Ok(Vec::new());
            };
            // Comments just before the first statement go with it.
            let mut start = a.range.start;
            for t in lexed.tokens[..a.tokens.start].iter().rev() {
                if matches!(t.kind, Kind::LineComment | Kind::BlockComment) {
                    start = t.range.start;
                } else {
                    break;
                }
            }
            let mut end = b.range.end;
            // The statement's own delimiter is part of it.
            if let Some(t) = lexed.tokens.get(b.tokens.end)
                && t.kind == Kind::Delimiter
            {
                end = t.range.end;
            }
            start..end
        }
    };
    let tokens: Vec<&Token> = lexed
        .tokens
        .iter()
        .filter(|t| span.start <= t.range.start && t.range.end <= span.end)
        .collect();
    check_formattable(text, dialect, &tokens)?;
    let formatted = format_span(request, text, &span, &tokens, dialect, options)?;
    request.budget.check()?;
    Ok(minimal_edit(text, span, &formatted).into_iter().collect())
}

/// Input that only looks formattable.
fn check_formattable(text: &str, dialect: Dialect, tokens: &[&Token]) -> Result<(), AnalysisError> {
    for pair in tokens.windows(2) {
        // `'a'` newline `'b'` is one string in PostgreSQL and standard
        // SQL; joining the lines would change or break it.
        if pair[0].kind == Kind::String && pair[1].kind == Kind::String {
            return Err(refuse(
                "adjacent string literals depend on their line breaks",
            ));
        }
    }
    for t in tokens {
        let s = &text[t.range.clone()];
        match t.kind {
            Kind::Command if dialect.delimiter_command() => {
                return Err(refuse("MySQL DELIMITER commands are not formatted"));
            }
            // psql meta-commands (`\i file`) are whole lines.
            Kind::Op if s.starts_with('\\') => {
                return Err(refuse("client commands (`\\…`) are not formatted"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn sqlformat_options(
    dialect: Dialect,
    options: FormatOptions,
) -> sqlformat::FormatOptions<'static> {
    sqlformat::FormatOptions {
        indent: if options.insert_spaces {
            sqlformat::Indent::Spaces(options.tab_size.clamp(1, 16) as u8)
        } else {
            sqlformat::Indent::Tabs
        },
        // Never change the case of words: the token check would refuse it
        // anyway, and case can matter (MySQL names on case-sensitive file
        // systems).
        uppercase: None,
        lines_between_queries: 2,
        dialect: match dialect {
            Dialect::PostgreSql => sqlformat::Dialect::PostgreSql,
            Dialect::SqlServer => sqlformat::Dialect::SQLServer,
            _ => sqlformat::Dialect::Generic,
        },
        ..sqlformat::FormatOptions::default()
    }
}

/// Format `span` of `text`. `GO` lines (SQL Server batch separators) are
/// kept as they are; the batches between them are formatted alone.
fn format_span(
    request: &AnalysisRequest<'_>,
    text: &str,
    span: &Range<usize>,
    tokens: &[&Token],
    dialect: Dialect,
    options: FormatOptions,
) -> Result<String, AnalysisError> {
    let fmt = sqlformat_options(dialect, options);
    let mut out = String::new();
    let mut from = span.start;
    let mut batch: Vec<&Token> = Vec::new();
    let flush =
        |out: &mut String, batch: &mut Vec<&Token>, segment: &str| -> Result<(), AnalysisError> {
            request.budget.check()?;
            let segment = segment.trim();
            if segment.is_empty() {
                batch.clear();
                return Ok(());
            }
            let formatted = sqlformat::format(segment, &sqlformat::QueryParams::None, &fmt);
            let formatted = formatted.trim();
            verify(text, batch, formatted, dialect)?;
            out.push_str(formatted);
            batch.clear();
            Ok(())
        };
    for t in tokens {
        if t.kind == Kind::Command {
            flush(&mut out, &mut batch, &text[from..t.range.start])?;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&text[t.range.clone()]);
            out.push('\n');
            from = t.range.end;
        } else {
            batch.push(t);
        }
    }
    flush(&mut out, &mut batch, &text[from..span.end])?;
    // The line break pushed after a final `GO`.
    if out.ends_with('\n') {
        out.pop();
    }
    Ok(out)
}

/// The formatted text has exactly the tokens of the original.
fn verify(
    text: &str,
    original: &[&Token],
    formatted: &str,
    dialect: Dialect,
) -> Result<(), AnalysisError> {
    let mismatch = || refuse("the formatter would change more than whitespace");
    let relexed: Lexed =
        super::lexer::lex(formatted, dialect, super::lexer::LexLimits::DEFAULT, || {
            true
        })
        .ok_or_else(mismatch)?;
    if !relexed.errors.is_empty() || relexed.tokens.len() != original.len() {
        return Err(mismatch());
    }
    for (a, b) in original.iter().zip(&relexed.tokens) {
        let (x, y) = (&text[a.range.clone()], &formatted[b.range.clone()]);
        let same = a.kind == b.kind
            && match a.kind {
                Kind::LineComment | Kind::BlockComment => x.trim_end() == y.trim_end(),
                _ => x == y,
            };
        if !same {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// One edit covering only what changed.
fn minimal_edit(text: &str, span: Range<usize>, formatted: &str) -> Option<TextEdit> {
    let old = &text[span.clone()];
    if old == formatted {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(formatted.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !formatted.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let mut suffix = old[prefix..]
        .bytes()
        .rev()
        .zip(formatted[prefix..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix)
        || !formatted.is_char_boundary(formatted.len() - suffix)
    {
        suffix -= 1;
    }
    Some(TextEdit {
        range: span.start + prefix..span.end - suffix,
        text: formatted[prefix..formatted.len() - suffix].to_owned(),
    })
}
