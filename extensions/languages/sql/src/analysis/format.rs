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

use ide_language_api::analysis::{
    AnalysisError, AnalysisLimits, AnalysisRequest, FormatOptions, FormatOutcome, Skipped,
    SkippedRegion, TextEdit,
};

use super::lexer::{Dialect, Kind, LexLimits, Lexed, Token};
use super::{dialect, lex_request_with};

pub(crate) fn format(
    request: &AnalysisRequest<'_>,
    range: Option<Range<usize>>,
    options: FormatOptions,
) -> Result<FormatOutcome, AnalysisError> {
    format_with(request, range, options, LexLimits::DEFAULT)
}

/// The whole request refused, with nothing skipped region by region.
fn refused(reason: impl Into<String>) -> FormatOutcome {
    FormatOutcome::Refused {
        reason: reason.into(),
        skipped: Skipped::default(),
    }
}

/// [`format`] with explicit lexer limits (tests use small ones).
pub(crate) fn format_with(
    request: &AnalysisRequest<'_>,
    range: Option<Range<usize>>,
    options: FormatOptions,
    limits: LexLimits,
) -> Result<FormatOutcome, AnalysisError> {
    let text = request.text;
    let dialect = dialect(request);
    let lexed = lex_request_with(request, text, dialect, limits)?;
    // Statement boundaries are only certain in a clean, complete lex.
    if lexed.truncated {
        return Ok(refused("the file is too large to check"));
    }
    if let Some(e) = lexed.errors.first() {
        return Ok(refused(format!("fix the error first ({})", e.message)));
    }
    if dialect.delimiter_command() && lexed.tokens.iter().any(|t| t.kind == Kind::Command) {
        return Ok(refused("MySQL DELIMITER commands are not formatted"));
    }
    let fmt = sqlformat_options(dialect, options);
    let mut edits = Vec::new();
    let mut skipped = Skipped::default();
    // Every skipped range, listed or not, for merging edits around them.
    let mut gaps = Vec::new();
    // Some statement was formatted or found already formatted.
    let mut checked = false;
    // Each statement on its own: what lies between statements (comments,
    // blank lines, `GO`) is left as it is, and a statement that cannot be
    // checked is left byte for byte while the others are formatted.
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
            Ok(formatted) => {
                checked = true;
                edits.extend(minimal_edit(text, statement.range.clone(), &formatted));
            }
            Err(reason) => {
                gaps.push(statement.range.clone());
                skipped.push(
                    SkippedRegion {
                        range: statement.range.clone(),
                        reason,
                    },
                    request.limits,
                );
            }
        }
    }
    let edits = within_edit_limit(text, edits, &gaps, request.limits);
    let first = skipped.regions.first().map(|r| r.reason.clone());
    Ok(FormatOutcome::from_parts(edits, skipped, checked, || {
        first.unwrap_or_else(|| "nothing could be formatted".into())
    }))
}

/// More edits than the host takes: merge each run of edits that no
/// skipped region interrupts into one edit, so skipped text stays outside
/// every edit.
fn within_edit_limit(
    text: &str,
    edits: Vec<TextEdit>,
    skipped: &[Range<usize>],
    limits: &AnalysisLimits,
) -> Vec<TextEdit> {
    if edits.len() <= limits.max_edits {
        return edits;
    }
    let blocked = |a: &TextEdit, b: &TextEdit| {
        skipped
            .iter()
            .any(|r| a.range.end <= r.start && r.end <= b.range.start)
    };
    let mut merged: Vec<TextEdit> = Vec::new();
    for edit in edits {
        match merged.last_mut() {
            Some(last) if !blocked(last, &edit) => {
                last.text.push_str(&text[last.range.end..edit.range.start]);
                last.text.push_str(&edit.text);
                last.range.end = edit.range.end;
            }
            _ => merged.push(edit),
        }
    }
    merged
}

/// Input that only looks formattable.
/// Deepest nesting (parentheses and `CASE`) formatted. sqlformat indents
/// every level,
/// so its output grows with the square of the depth (2,000 levels of a
/// 4 KB statement give 7.8 MB; 100,000 levels exhaust memory).
const MAX_DEPTH: usize = 32;
/// Largest single statement formatted, in bytes.
const MAX_STATEMENT: usize = 256 * 1024;

fn check_formattable(text: &str, tokens: &[&Token]) -> Result<(), String> {
    if let (Some(a), Some(b)) = (tokens.first(), tokens.last())
        && b.range.end - a.range.start > MAX_STATEMENT
    {
        return Err(String::from("a statement over 256 KiB is not formatted"));
    }
    // Parentheses and CASE ... END both indent.
    let (mut depth, mut cases) = (0usize, 0usize);
    for t in tokens {
        let word = |w: &str| t.kind == Kind::Word && text[t.range.clone()].eq_ignore_ascii_case(w);
        if t.kind == Kind::LParen || word("CASE") {
            depth += 1;
            cases += usize::from(word("CASE"));
            if depth > MAX_DEPTH {
                return Err(format!(
                    "nesting deeper than {MAX_DEPTH} levels is not formatted"
                ));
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
            return Err(String::from(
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
                return Err(String::from("client commands (`\\…`) are not formatted"));
            }
            // MySQL and MariaDB run the text of `/*! ... */` and
            // `/*M! ... */`; optimizer hints (`/*+ ... */`, `--+`) are read
            // by the server too. Their contents are code this lexer has not
            // checked, so the statement is left as written.
            Kind::BlockComment | Kind::LineComment if executable_comment(s) => {
                return Err(String::from(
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
) -> Result<(), String> {
    let mismatch = || "the formatter would change more than whitespace".to_owned();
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
