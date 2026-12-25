//! A dialect-aware SQL lexer. It finds tokens, statement boundaries and
//! lexical errors only. It is deliberately not a parser: it does not know
//! grammar, so it never reports a syntax error (owner decision,
//! 2026-12-16; full syntax analysis waits for the parser decision).
//!
//! Positions are UTF-8 byte offsets. The lexer is a single forward pass
//! with no recursion; nesting it tracks (block comments, parentheses,
//! `BEGIN` ... `END` blocks) is counted and capped.

use std::ops::Range;

/// The SQL dialect a document is read as (`sorite.sql.dialect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// No dialect chosen: only what every supported dialect agrees on is
    /// reported.
    Generic,
    PostgreSql,
    /// Microsoft SQL Server (Transact-SQL).
    SqlServer,
    Sqlite,
    MySql,
}

impl Dialect {
    pub fn parse(text: &str) -> Dialect {
        match text.to_ascii_lowercase().as_str() {
            "postgresql" | "postgres" | "pg" => Dialect::PostgreSql,
            "sqlserver" | "tsql" | "mssql" => Dialect::SqlServer,
            "sqlite" => Dialect::Sqlite,
            "mysql" | "mariadb" => Dialect::MySql,
            _ => Dialect::Generic,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Dialect::Generic => "generic SQL",
            Dialect::PostgreSql => "PostgreSQL",
            Dialect::SqlServer => "SQL Server",
            Dialect::Sqlite => "SQLite",
            Dialect::MySql => "MySQL",
        }
    }

    fn backtick_identifiers(self) -> bool {
        matches!(self, Dialect::MySql | Dialect::Sqlite | Dialect::Generic)
    }

    fn bracket_identifiers(self) -> bool {
        matches!(
            self,
            Dialect::SqlServer | Dialect::Sqlite | Dialect::Generic
        )
    }

    fn dollar_quotes(self) -> bool {
        matches!(self, Dialect::PostgreSql | Dialect::Generic)
    }

    /// Block comments nest (`/* a /* b */ c */` is one comment).
    fn nested_comments(self) -> bool {
        matches!(self, Dialect::PostgreSql | Dialect::SqlServer)
    }

    fn hash_comments(self) -> bool {
        self == Dialect::MySql
    }

    /// Backslash escapes in every string literal.
    fn backslash_strings(self) -> bool {
        self == Dialect::MySql
    }

    /// `GO` alone on a line separates batches.
    pub fn go_batches(self) -> bool {
        self == Dialect::SqlServer
    }

    /// `DELIMITER x` lines change the statement delimiter (client syntax).
    pub fn delimiter_command(self) -> bool {
        self == Dialect::MySql
    }

    /// psql variables `:name`, `:'name'`, `:"name"`.
    fn psql_variables(self) -> bool {
        matches!(self, Dialect::PostgreSql | Dialect::Generic)
    }

    /// Characters that continue an operator (`::`, `<>`, `->>`, `@>`,
    /// `#>>`, `?|`). PostgreSQL also builds operators from `@`, `#`, `?`.
    fn operator_char(self, c: char) -> bool {
        "<>=!|&~^*/%+-:".contains(c) || (self == Dialect::PostgreSql && "@#?".contains(c))
    }

    /// `BEGIN` ... `END` blocks hold statements of their own (procedures,
    /// triggers), so `;` inside them does not end the outer statement.
    fn compound_blocks(self) -> bool {
        !matches!(self, Dialect::PostgreSql)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A keyword or an unquoted identifier.
    Word,
    /// `"x"`, `[x]`, `` `x` ``.
    QuotedIdent,
    /// `'x'`, `N'x'`, `E'x'`, `$$x$$`, `$tag$x$tag$`, MySQL `"x"`.
    String,
    Number,
    /// `$1`, `?`, `:name`, `@name`, `$name`.
    Param,
    LineComment,
    BlockComment,
    LParen,
    RParen,
    /// The statement delimiter (`;`, or the MySQL client's `DELIMITER`).
    Delimiter,
    /// A batch separator line (`GO`) or a client command line
    /// (`DELIMITER`).
    Command,
    /// Any other character or operator run.
    Op,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub range: Range<usize>,
    pub message: String,
    pub code: &'static str,
}

/// One statement: its tokens (by index) and byte range, comments before it
/// excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementSpan {
    pub range: Range<usize>,
    pub tokens: Range<usize>,
}

#[derive(Debug, Default)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub errors: Vec<LexError>,
    pub statements: Vec<StatementSpan>,
    /// The lexer stopped at a limit.
    pub truncated: bool,
}

/// Bounds of one lex.
#[derive(Debug, Clone, Copy)]
pub struct LexLimits {
    pub max_tokens: usize,
    pub max_errors: usize,
    pub max_depth: u32,
}

impl LexLimits {
    pub const DEFAULT: LexLimits = LexLimits {
        max_tokens: 2_000_000,
        max_errors: 200,
        max_depth: 256,
    };
}

fn is_word_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

struct Cursor<'a> {
    text: &'a str,
    pos: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.text[self.pos..].chars().nth(n)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn starts_with(&self, s: &str) -> bool {
        self.text[self.pos..].starts_with(s)
    }

    fn eat_while(&mut self, f: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&f) {
            self.bump();
        }
    }

    /// Up to the end of the line (not including the newline).
    fn line_end(&self) -> usize {
        self.text[self.pos..]
            .find('\n')
            .map_or(self.text.len(), |n| self.pos + n)
    }
}

/// What is still open where a piece of text ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// A block comment, this deep.
    Comment(u32),
    /// A quoted string or name, and whether a backslash escapes in it.
    Quoted {
        kind: Kind,
        quote: char,
        backslash: bool,
    },
    /// A `[bracketed]` name.
    Bracket,
    /// A `$tag$`-quoted string, with its tag.
    Dollar(String),
}

/// What lexing the next piece of a text needs from the pieces before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carry {
    /// The statement delimiter in force.
    pub delimiter: String,
    pub open: Option<Open>,
}

impl Default for Carry {
    fn default() -> Self {
        Self {
            delimiter: ";".into(),
            open: None,
        }
    }
}

/// The tokens of one line of a longer text, after `carry` from the lines
/// before it, which becomes the carry for the next line. Line by line
/// gives the tokens of [`lex`], cut at the line breaks.
pub fn lex_line(line: &str, dialect: Dialect, carry: &mut Carry) -> Vec<Token> {
    pieces(line, dialect, LexLimits::DEFAULT, carry, || true)
        .map(|lexed| lexed.tokens)
        .unwrap_or_default()
}

/// Lex `text` as `dialect`. `check` is called every few thousand tokens and
/// stops the lex when it returns `false` (cancellation).
pub fn lex(
    text: &str,
    dialect: Dialect,
    limits: LexLimits,
    check: impl FnMut() -> bool,
) -> Option<Lexed> {
    let mut out = pieces(text, dialect, limits, &mut Carry::default(), check)?;
    statements_and_parens(text, dialect, &mut out, limits);
    Some(out)
}

/// The tokens and lexical errors of `text`, which starts where `carry`
/// left off.
fn pieces(
    text: &str,
    dialect: Dialect,
    limits: LexLimits,
    carry: &mut Carry,
    mut check: impl FnMut() -> bool,
) -> Option<Lexed> {
    let mut out = Lexed::default();
    let mut c = Cursor { text, pos: 0 };
    // Nothing but blanks since the last newline (kept as we go, so a
    // very long line costs no rescanning).
    let mut at_line_start = carry.open.is_none();
    let Carry { delimiter, open } = carry;
    if let Some(was) = open.take() {
        let kind = match &was {
            Open::Comment(_) => Kind::BlockComment,
            Open::Quoted { kind, .. } => *kind,
            Open::Bracket => Kind::QuotedIdent,
            Open::Dollar(_) => Kind::String,
        };
        *open = rest(&mut c, was, dialect, limits);
        if c.pos > 0 {
            out.tokens.push(Token {
                kind,
                range: 0..c.pos,
            });
        }
    }
    let error = |out: &mut Lexed, range: Range<usize>, message: String, code: &'static str| {
        if out.errors.len() < limits.max_errors {
            out.errors.push(LexError {
                range,
                message,
                code,
            });
        }
    };
    let mut steps: u32 = 0;
    while let Some(ch) = c.peek() {
        steps = steps.wrapping_add(1);
        if steps.is_multiple_of(4096) && !check() {
            return None;
        }
        if out.tokens.len() >= limits.max_tokens {
            out.truncated = true;
            break;
        }
        let start = c.pos;
        if ch.is_whitespace() {
            c.bump();
            if ch == '\n' {
                at_line_start = true;
            }
            continue;
        }
        let first_on_line = std::mem::replace(&mut at_line_start, false);
        // Client and batch commands: a whole line.
        if first_on_line {
            let end = c.line_end();
            let line = text[start..end].trim_end();
            let upper = line.to_ascii_uppercase();
            if dialect.go_batches()
                && (upper == "GO"
                    || upper
                        .strip_prefix("GO ")
                        .is_some_and(|n| n.trim().chars().all(|d| d.is_ascii_digit())))
            {
                out.tokens.push(Token {
                    kind: Kind::Command,
                    range: start..start + line.len(),
                });
                c.pos = end;
                continue;
            }
            if client_command(dialect, line) {
                out.tokens.push(Token {
                    kind: Kind::Command,
                    range: start..start + line.len(),
                });
                c.pos = end;
                continue;
            }
            if dialect.delimiter_command() && upper.starts_with("DELIMITER ") {
                let new = line["DELIMITER ".len()..].trim();
                if !new.is_empty() {
                    *delimiter = new.to_owned();
                }
                out.tokens.push(Token {
                    kind: Kind::Command,
                    range: start..start + line.len(),
                });
                c.pos = end;
                continue;
            }
        }
        if c.starts_with(delimiter) && *delimiter != ";" || ch == ';' && *delimiter == ";" {
            c.pos += delimiter.len();
            out.tokens.push(Token {
                kind: Kind::Delimiter,
                range: start..c.pos,
            });
            continue;
        }
        let kind = if line_comment(&c, dialect) || (ch == '#' && dialect.hash_comments()) {
            c.pos = c.line_end();
            Kind::LineComment
        } else if c.starts_with("/*") {
            c.pos += 2;
            *open = rest(&mut c, Open::Comment(1), dialect, limits);
            if open.is_some() {
                error(
                    &mut out,
                    start..start + 2,
                    "This comment is never closed".into(),
                    "unterminated-comment",
                );
            }
            Kind::BlockComment
        } else if ch == '\'' {
            let backslash = dialect.backslash_strings();
            *open = string(&mut c, &mut out, Kind::String, '\'', backslash, &error);
            Kind::String
        } else if ch == '"' {
            let backslash = dialect.backslash_strings();
            let kind = if dialect == Dialect::MySql {
                Kind::String
            } else {
                Kind::QuotedIdent
            };
            *open = string(&mut c, &mut out, kind, '"', backslash, &error);
            kind
        } else if ch == '`' && dialect.backtick_identifiers() {
            *open = string(&mut c, &mut out, Kind::QuotedIdent, '`', false, &error);
            Kind::QuotedIdent
        } else if ch == '[' && dialect.bracket_identifiers() {
            c.bump();
            *open = rest(&mut c, Open::Bracket, dialect, limits);
            if open.is_some() {
                error(
                    &mut out,
                    start..start + 1,
                    "This bracketed name is never closed".into(),
                    "unterminated-identifier",
                );
            }
            Kind::QuotedIdent
        } else if ch == '$' && dialect.dollar_quotes() && dollar_tag(&c).is_some() {
            let tag = dollar_tag(&c).expect("checked");
            c.pos += tag.len();
            *open = rest(&mut c, Open::Dollar(tag), dialect, limits);
            if let Some(Open::Dollar(tag)) = open {
                error(
                    &mut out,
                    start..start + tag.len(),
                    format!("This {tag}-quoted string is never closed"),
                    "unterminated-string",
                );
            }
            Kind::String
        } else if ch == '$' && c.peek_at(1).is_some_and(|d| d.is_ascii_digit()) {
            c.bump();
            c.eat_while(|d| d.is_ascii_digit());
            Kind::Param
        } else if ch == '$' && dialect == Dialect::SqlServer && c.peek_at(1) == Some('(') {
            // sqlcmd scripting variable `$(name)`: one token, no blanks.
            match text[c.pos..].find(')') {
                Some(n) if text[c.pos..c.pos + n].chars().skip(2).all(is_word) => c.pos += n + 1,
                _ => {
                    c.bump();
                }
            }
            Kind::Param
        } else if ch == ':'
            && dialect.psql_variables()
            && matches!(c.peek_at(1), Some('\'' | '"'))
            && !c.text[..start].ends_with(':')
        {
            // psql `:'name'` and `:"name"`: the quote must follow at once.
            let quote = c.peek_at(1).expect("checked");
            c.bump();
            *open = string(&mut c, &mut out, Kind::Param, quote, false, &error);
            Kind::Param
        } else if ch == '?' && dialect != Dialect::PostgreSql {
            c.bump();
            c.eat_while(|d| d.is_ascii_digit());
            Kind::Param
        } else if ch == '#'
            && dialect == Dialect::SqlServer
            && c.peek_at(1).is_some_and(|d| d == '#' || is_word(d))
        {
            // T-SQL temporary tables `#t` and `##t` are names.
            c.bump();
            c.eat_while(|d| d == '#');
            c.eat_while(is_word);
            Kind::Word
        } else if (ch == '$' || ch == ':' || (ch == '@' && dialect != Dialect::PostgreSql))
            && (c.peek_at(1).is_some_and(is_word_start)
                || (ch == '@'
                    && c.peek_at(1) == Some('@')
                    && c.peek_at(2).is_some_and(is_word_start)))
            && !(ch == ':' && c.text[..start].ends_with(':'))
        {
            c.bump();
            if ch == '@' && c.peek() == Some('@') {
                c.bump();
            }
            c.eat_while(is_word);
            Kind::Param
        } else if ch.is_ascii_digit()
            || (ch == '.' && c.peek_at(1).is_some_and(|d| d.is_ascii_digit()))
        {
            c.eat_while(|d| d.is_ascii_alphanumeric() || d == '.' || d == '_');
            // An exponent sign: `1e-5`.
            if text[start..c.pos].ends_with(['e', 'E'])
                && c.peek().is_some_and(|s| s == '+' || s == '-')
            {
                c.bump();
                c.eat_while(|d| d.is_ascii_digit());
            }
            Kind::Number
        } else if is_word_start(ch) {
            // A client delimiter ends a word (`END$$` with `DELIMITER $$`).
            while c.peek().is_some_and(is_word) && (*delimiter == ";" || !c.starts_with(delimiter))
            {
                c.bump();
            }
            let word = &text[start..c.pos];
            // String prefixes: N'', E'', X'', B'', U&''.
            let prefixed = c.peek() == Some('\'')
                && matches!(word.to_ascii_uppercase().as_str(), "N" | "E" | "X" | "B");
            let unicode = word.eq_ignore_ascii_case("U") && c.starts_with("&'");
            if prefixed || unicode {
                if unicode {
                    c.bump();
                }
                let escapes = word.eq_ignore_ascii_case("E") || dialect.backslash_strings();
                *open = string(&mut c, &mut out, Kind::String, '\'', escapes, &error);
                Kind::String
            } else {
                Kind::Word
            }
        } else if ch == '(' {
            c.bump();
            Kind::LParen
        } else if ch == ')' {
            c.bump();
            Kind::RParen
        } else {
            c.bump();
            // Operator runs stay together (`::`, `<>`, `->>`, `||`), up to
            // a comment.
            while c.peek().is_some_and(|o| dialect.operator_char(o))
                && !line_comment(&c, dialect)
                && !c.starts_with("/*")
            {
                c.bump();
            }
            Kind::Op
        };
        out.tokens.push(Token {
            kind,
            range: start..c.pos,
        });
    }
    Some(out)
}

/// Move past the rest of what is open: `None` once it is closed, what is
/// still open (at the end of the text) otherwise.
fn rest(c: &mut Cursor<'_>, open: Open, dialect: Dialect, limits: LexLimits) -> Option<Open> {
    match open {
        Open::Comment(mut depth) => loop {
            if c.starts_with("*/") {
                c.pos += 2;
                depth -= 1;
                if depth == 0 {
                    return None;
                }
            } else if dialect.nested_comments() && c.starts_with("/*") {
                c.pos += 2;
                depth = depth.saturating_add(1).min(limits.max_depth);
            } else if c.bump().is_none() {
                return Some(Open::Comment(depth));
            }
        },
        Open::Quoted {
            quote, backslash, ..
        } => loop {
            match c.bump() {
                Some('\\') if backslash => {
                    c.bump();
                }
                Some(q) if q == quote && c.peek() == Some(quote) => {
                    c.bump();
                }
                Some(q) if q == quote => return None,
                Some(_) => {}
                None => return Some(open),
            }
        },
        Open::Bracket => loop {
            match c.bump() {
                Some(']') if c.peek() == Some(']') => {
                    c.bump();
                }
                Some(']') => return None,
                Some(_) => {}
                None => return Some(open),
            }
        },
        Open::Dollar(ref tag) => match c.text[c.pos..].find(tag.as_str()) {
            Some(n) => {
                c.pos += n + tag.len();
                None
            }
            None => {
                c.pos = c.text.len();
                Some(open)
            }
        },
    }
}

/// A whole line that is a command of the dialect's client, not SQL:
/// psql and mysql backslash commands, sqlcmd `:setvar`-style commands and
/// `!!`, and SQLite shell dot-commands.
fn client_command(dialect: Dialect, line: &str) -> bool {
    let word = |rest: &str| rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    match dialect {
        Dialect::PostgreSql | Dialect::Generic | Dialect::MySql => line.starts_with('\\'),
        Dialect::SqlServer => {
            line.starts_with("!!")
                || line.strip_prefix(':').is_some_and(|rest| {
                    let name = rest
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    matches!(
                        name.as_str(),
                        "setvar"
                            | "r"
                            | "on"
                            | "connect"
                            | "out"
                            | "error"
                            | "exit"
                            | "quit"
                            | "reset"
                            | "list"
                            | "listvar"
                            | "serverlist"
                            | "help"
                            | "ed"
                            | "perftrace"
                            | "xml"
                    )
                })
        }
        Dialect::Sqlite => line.strip_prefix('.').is_some_and(word),
    }
}

/// `--` starts a comment; in MySQL only when a blank or the end of the
/// line follows it (`1--1` is `1 - -1` there).
fn line_comment(c: &Cursor<'_>, dialect: Dialect) -> bool {
    c.starts_with("--")
        && (dialect != Dialect::MySql
            || c.text[c.pos + 2..]
                .chars()
                .next()
                .is_none_or(|n| n.is_whitespace() || n.is_control()))
}

/// `$tag$` or `$$` at the cursor.
fn dollar_tag(c: &Cursor<'_>) -> Option<String> {
    let rest = &c.text[c.pos..];
    let body = rest.strip_prefix('$')?;
    let end = body.find('$')?;
    let tag = &body[..end];
    let valid = tag.is_empty()
        || (tag.chars().next().is_some_and(is_word_start)
            && tag.chars().all(|t| t.is_alphanumeric() || t == '_'));
    valid.then(|| format!("${tag}$"))
}

/// The quoted text whose opening quote is at the cursor; what is open
/// when it never closes, which is reported.
fn string(
    c: &mut Cursor<'_>,
    out: &mut Lexed,
    kind: Kind,
    quote: char,
    backslash: bool,
    error: &impl Fn(&mut Lexed, Range<usize>, String, &'static str),
) -> Option<Open> {
    // psql's `:'name'` starts at its colon.
    let start = c.pos - usize::from(kind == Kind::Param);
    c.bump();
    let open = rest(
        c,
        Open::Quoted {
            kind,
            quote,
            backslash,
        },
        Dialect::Generic,
        LexLimits::DEFAULT,
    )?;
    let (what, code) = match quote {
        '\'' => ("string", "unterminated-string"),
        _ => ("quoted name", "unterminated-identifier"),
    };
    error(
        out,
        start..start + 1,
        format!("This {what} is never closed"),
        code,
    );
    Some(open)
}

/// Statement boundaries and parenthesis balance, from the tokens.
fn statements_and_parens(text: &str, dialect: Dialect, out: &mut Lexed, limits: LexLimits) {
    let mut parens: Vec<usize> = Vec::new();
    let mut beyond: usize = 0;
    // `B` for BEGIN blocks, `C` for CASE.
    let mut blocks: Vec<u8> = Vec::new();
    let mut first: Option<usize> = None;
    let mut statements = Vec::new();
    // Keywords that matter here are short: compared upper-cased on the
    // stack, so no word costs an allocation.
    let tokens = &out.tokens;
    let word = |i: usize| -> Option<Upper> { Upper::of(text, &tokens[i]) };
    let next_word = |i: usize| -> Option<Upper> {
        let next = tokens[i + 1..]
            .iter()
            .position(|t| !matches!(t.kind, Kind::LineComment | Kind::BlockComment))?;
        word(i + 1 + next)
    };
    let mut errors = Vec::new();
    let end_statement =
        |first: &mut Option<usize>, last: usize, statements: &mut Vec<StatementSpan>| {
            if let Some(f) = first.take() {
                statements.push(StatementSpan {
                    range: out.tokens[f].range.start..out.tokens[last].range.end,
                    tokens: f..last + 1,
                });
            }
        };
    let mut last_code = 0;
    for (i, token) in out.tokens.iter().enumerate() {
        match token.kind {
            Kind::LineComment | Kind::BlockComment => continue,
            Kind::Command => {
                // A batch separator closes everything open.
                end_statement(&mut first, last_code, &mut statements);
                for open in parens.drain(..) {
                    errors.push(unclosed(open));
                }
                beyond = 0;
                blocks.clear();
                continue;
            }
            // Outside `BEGIN` blocks a delimiter ends the statement, and
            // whatever it left open: an unclosed `(` is reported here
            // rather than swallowing the rest of the file.
            Kind::Delimiter if blocks.iter().all(|b| *b != b'B') => {
                end_statement(&mut first, last_code, &mut statements);
                for open in parens.drain(..) {
                    errors.push(unclosed(open));
                }
                beyond = 0;
                blocks.clear();
                continue;
            }
            _ => {}
        }
        if first.is_none() && token.kind != Kind::Delimiter {
            first = Some(i);
        }
        last_code = i;
        match token.kind {
            // Past the depth cap parentheses are only counted, so deep
            // nesting costs no memory and reports nothing false.
            Kind::LParen => {
                if parens.len() < limits.max_depth as usize {
                    parens.push(token.range.start);
                } else {
                    beyond += 1;
                }
            }
            Kind::RParen => {
                if beyond > 0 {
                    beyond -= 1;
                } else if parens.pop().is_none() {
                    errors.push(LexError {
                        range: token.range.clone(),
                        message: "This `)` has no matching `(`".into(),
                        code: "unmatched-paren",
                    });
                }
            }
            Kind::Word if dialect.compound_blocks() => match word(i).as_ref().map(Upper::as_str) {
                Some("BEGIN") => {
                    let transaction = matches!(
                        next_word(i).as_ref().map(Upper::as_str),
                        Some(
                            "TRANSACTION"
                                | "TRAN"
                                | "WORK"
                                | "DEFERRED"
                                | "IMMEDIATE"
                                | "EXCLUSIVE"
                                | "DISTRIBUTED"
                                | "TRY"
                                | "CATCH"
                                | "ISOLATION"
                                | "READ"
                                | "DIALOG"
                                | "CONVERSATION"
                        )
                    ) || out.tokens[i + 1..]
                        .iter()
                        .find(|t| !matches!(t.kind, Kind::LineComment | Kind::BlockComment))
                        .is_none_or(|t| t.kind == Kind::Delimiter);
                    if !transaction && blocks.len() < limits.max_depth as usize {
                        blocks.push(b'B');
                    }
                }
                Some("CASE") if blocks.len() < limits.max_depth as usize => blocks.push(b'C'),
                Some("END") => match next_word(i).as_ref().map(Upper::as_str) {
                    Some("IF" | "LOOP" | "WHILE" | "REPEAT" | "FOR") => {}
                    Some("TRY" | "CATCH") => {}
                    _ => {
                        blocks.pop();
                    }
                },
                _ => {}
            },
            Kind::Word => {
                let w = word(i);
                let w = w.as_ref().map(Upper::as_str);
                if w == Some("CASE") && blocks.len() < limits.max_depth as usize {
                    blocks.push(b'C');
                } else if w == Some("END") {
                    blocks.pop();
                }
            }
            _ => {}
        }
    }
    if !out.tokens.is_empty() {
        end_statement(&mut first, last_code, &mut statements);
    }
    // A lex cut short at a limit ends mid-statement: what that statement
    // left open is not an error.
    if !out.truncated {
        for open in parens {
            errors.push(unclosed(open));
        }
    }
    for e in errors {
        if out.errors.len() < limits.max_errors {
            out.errors.push(e);
        }
    }
    out.errors.sort_by_key(|e| e.range.start);
    out.statements = statements;
}

/// A word of at most 16 ASCII bytes, upper-cased on the stack.
struct Upper([u8; 16], usize);

impl Upper {
    fn of(text: &str, token: &Token) -> Option<Upper> {
        let bytes = text[token.range.clone()].as_bytes();
        if token.kind != Kind::Word || bytes.len() > 16 || !bytes.is_ascii() {
            return None;
        }
        let mut buf = [0; 16];
        for (b, c) in buf.iter_mut().zip(bytes) {
            *b = c.to_ascii_uppercase();
        }
        Some(Upper(buf, bytes.len()))
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

fn unclosed(at: usize) -> LexError {
    LexError {
        range: at..at + 1,
        message: "This `(` is never closed".into(),
        code: "unclosed-paren",
    }
}
