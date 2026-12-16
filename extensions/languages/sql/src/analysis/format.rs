//! Formatting with `sqlformat`, checked before it is offered.
//!
//! `sqlformat` only moves whitespace and line breaks, but it has its own
//! tokenizer, which may disagree with the dialect. So every result is
//! lexed again and must have exactly the tokens of the input, in order:
//! the same literals, comments, parameters, names and operators. If it does
//! not, or the input has a lexical error, or the input holds something
//! whitespace changes could alter, that statement is left as it is; when
//! no statement can be formatted, formatting is refused with the reason.

use std::ops::Range;

use ide_language_api::analysis::{AnalysisError, AnalysisRequest, FormatOptions, TextEdit};

use super::lexer::{Dialect, Kind, LexLimits, Lexed, Token};
use super::{dialect, lex_request_with};

fn refuse(why: impl Into<String>) -> AnalysisError {
    AnalysisError::Failed(format!("SQL formatting refused: {}", why.into()))
}

pub(crate) fn format(
    request: &AnalysisRequest<'_>,
    range: Option<Range<usize>>,
    options: FormatOptions,
) -> Result<Vec<TextEdit>, AnalysisError> {
    format_with(request, range, options, LexLimits::DEFAULT)
}

/// [`format`] with explicit lexer limits (tests use small ones).
pub(crate) fn format_with(
    request: &AnalysisRequest<'_>,
    range: Option<Range<usize>>,
    options: FormatOptions,
    limits: LexLimits,
) -> Result<Vec<TextEdit>, AnalysisError> {
    let text = request.text;
    let dialect = dialect(request);
    let lexed = lex_request_with(request, text, dialect, limits)?;
    // Statement boundaries are only certain in a clean, complete lex.
    if lexed.truncated {
        return Err(refuse("the file is too large to check"));
    }
    if let Some(e) = lexed.errors.first() {
        return Err(refuse(format!("fix the error first ({})", e.message)));
    }
    if dialect.delimiter_command() && lexed.tokens.iter().any(|t| t.kind == Kind::Command) {
        return Err(refuse("MySQL DELIMITER commands are not formatted"));
    }
    let fmt = sqlformat_options(dialect, options);
    let mut edits = Vec::new();
    let mut refused = Vec::new();
    // Each statement on its own: what lies between statements (comments,
    // blank lines, `GO`) is left as it is, and a statement that cannot be
    // checked is left unformatted while the others are formatted.
    for statement in &lexed.statements {
        if let Some(r) = &range
            && !(statement.range.start < r.end.max(r.start + 1) && r.start < statement.range.end)
        {
            continue;
        }
        request.budget.check()?;
        let tokens: Vec<&Token> = lexed.tokens[statement.tokens.clone()].iter().collect();
        let original = &text[statement.range.clone()];
        let formatted = check_formattable(text, &tokens).and_then(|()| {
            let formatted = sqlformat::format(original, &sqlformat::QueryParams::None, &fmt);
            let formatted = formatted.trim().to_owned();
            verify(text, &tokens, &formatted, dialect, limits).map(|()| formatted)
        });
        match formatted {
            Ok(formatted) => edits.extend(minimal_edit(text, statement.range.clone(), &formatted)),
            Err(why) => refused.push(why),
        }
    }
    // Nothing could be formatted: say why rather than "already formatted".
    if edits.is_empty()
        && let Some(why) = refused.into_iter().next()
    {
        return Err(why);
    }
    // More edits than the host takes: one edit over all of them.
    if edits.len() > request.limits.max_edits
        && let (Some(first), Some(last)) = (edits.first(), edits.last())
    {
        let span = first.range.start..last.range.end;
        let mut merged = String::with_capacity(span.len());
        let mut at = span.start;
        for e in &edits {
            merged.push_str(&text[at..e.range.start]);
            merged.push_str(&e.text);
            at = e.range.end;
        }
        return Ok(vec![TextEdit {
            range: span,
            text: merged,
        }]);
    }
    Ok(edits)
}

/// Input that only looks formattable.
/// Deepest nesting (parentheses and `CASE`) formatted. sqlformat indents
/// every level,
/// so its output grows with the square of the depth (2,000 levels of a
/// 4 KB statement give 7.8 MB; 100,000 levels exhaust memory).
const MAX_DEPTH: usize = 32;
/// Largest single statement formatted, in bytes.
const MAX_STATEMENT: usize = 256 * 1024;

fn check_formattable(text: &str, tokens: &[&Token]) -> Result<(), AnalysisError> {
    if let (Some(a), Some(b)) = (tokens.first(), tokens.last())
        && b.range.end - a.range.start > MAX_STATEMENT
    {
        return Err(refuse("a statement over 256 KiB is not formatted"));
    }
    // Parentheses and CASE ... END both indent.
    let (mut depth, mut cases) = (0usize, 0usize);
    for t in tokens {
        let word = |w: &str| t.kind == Kind::Word && text[t.range.clone()].eq_ignore_ascii_case(w);
        if t.kind == Kind::LParen || word("CASE") {
            depth += 1;
            cases += usize::from(word("CASE"));
            if depth > MAX_DEPTH {
                return Err(refuse(format!(
                    "nesting deeper than {MAX_DEPTH} levels is not formatted"
                )));
            }
        } else if t.kind == Kind::RParen || (word("END") && cases > 0) {
            cases -= usize::from(word("END"));
            depth = depth.saturating_sub(1);
        }
    }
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
            // A backslash inside a statement: a client command such as
            // mysql's `\G` terminator, which works only where it stands.
            Kind::Op if s.starts_with('\\') => {
                return Err(refuse("client commands (`\\…`) are not formatted"));
            }
            // MySQL and MariaDB run the text of `/*! ... */` and
            // `/*M! ... */`; optimizer hints (`/*+ ... */`, `--+`) are read
            // by the server too. Their contents are code this lexer has not
            // checked, so the statement is left as written.
            Kind::BlockComment | Kind::LineComment if executable_comment(s) => {
                return Err(refuse(
                    "executable comments and optimizer hints are not formatted",
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

fn executable_comment(comment: &str) -> bool {
    ["/*!", "/*M!", "/*+", "--+"]
        .iter()
        .any(|p| comment.starts_with(p))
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
        lines_between_queries: 1,
        dialect: match dialect {
            Dialect::PostgreSql => sqlformat::Dialect::PostgreSql,
            Dialect::SqlServer => sqlformat::Dialect::SQLServer,
            _ => sqlformat::Dialect::Generic,
        },
        ..sqlformat::FormatOptions::default()
    }
}

/// The formatted text has exactly the tokens of the original.
///
/// Also kept: whether two neighbouring tokens touch, where a blank between
/// them would change their meaning. Those pairs are two operator tokens
/// (`@ >` is not `@>`, `. .` is not `db..t`) and a word directly before a
/// string (`_utf8mb4'x'`). Every other gap may change, and only by blanks
/// and line breaks, since the re-lex would see anything else.
pub(super) fn verify(
    text: &str,
    original: &[&Token],
    formatted: &str,
    dialect: Dialect,
    limits: LexLimits,
) -> Result<(), AnalysisError> {
    let mismatch = || refuse("the formatter would change more than whitespace");
    let relexed: Lexed =
        super::lexer::lex(formatted, dialect, limits, || true).ok_or_else(mismatch)?;
    if relexed.truncated || !relexed.errors.is_empty() || relexed.tokens.len() != original.len() {
        return Err(mismatch());
    }
    for (a, b) in original.iter().zip(&relexed.tokens) {
        let (x, y) = (&text[a.range.clone()], &formatted[b.range.clone()]);
        let same = a.kind == b.kind
            && match a.kind {
                // sqlformat may drop blanks at the end of a line comment.
                Kind::LineComment => x.trim_end() == y.trim_end(),
                _ => x == y,
            };
        if !same {
            return Err(mismatch());
        }
    }
    let touching = |left: &Range<usize>, right: &Range<usize>| left.end == right.start;
    for (i, pair) in original.windows(2).enumerate() {
        let sensitive = matches!(
            (pair[0].kind, pair[1].kind),
            (Kind::Op, Kind::Op) | (Kind::Word, Kind::String)
        );
        if sensitive
            && touching(&pair[0].range, &pair[1].range)
                != touching(&relexed.tokens[i].range, &relexed.tokens[i + 1].range)
        {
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
