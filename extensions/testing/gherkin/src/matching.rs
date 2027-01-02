//! Which step definition a step means.
//!
//! Every kind of pattern is turned into one regular expression and tried
//! with the engine of Rust. What that engine cannot do is not guessed: the
//! pattern is then one that nobody here can check.

use std::collections::HashMap;
use std::ops::Range;

use regex::{Regex, RegexBuilder};

use super::api::{Dialect, Extent, Parameter, Pattern};

/// Largest expression that is built, in bytes of its program.
const MAX_BUILT: usize = 1 << 20;
/// Longest pattern that is tried.
const MAX_PATTERN: usize = 4_096;

/// A pattern that is ready to be tried.
#[derive(Debug)]
pub struct Matcher {
    regex: Regex,
    /// Groups that are parameters.
    values: Vec<String>,
    /// Kinds of parameters in it that nobody told about.
    pub unknown: Vec<String>,
}

/// Why a pattern cannot be tried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It is wrong by the rules of Cucumber expressions.
    Wrong(String),
    /// It can be right, and is not understood here.
    NotRead(String),
}

impl Matcher {
    /// The places of the parameters, if the step is meant.
    pub fn matches(&self, step: &str) -> Option<Vec<Range<usize>>> {
        let found = self.regex.captures(step)?;
        let mut all: Vec<Range<usize>> = if self.values.is_empty() {
            let groups = found.iter().skip(1).flatten();
            groups.map(|g| g.range()).collect()
        } else {
            let named = self.values.iter().filter_map(|n| found.name(n));
            named.map(|g| g.range()).collect()
        };
        // A group in a group is no parameter of its own in what is shown.
        all.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut end = 0;
        all.retain(|r| {
            let out = r.start >= end && !r.is_empty();
            if out {
                end = r.end;
            }
            out
        });
        Some(all)
    }
}

fn build(source: &str, ignore_case: bool) -> Result<Regex, Why> {
    RegexBuilder::new(source)
        .case_insensitive(ignore_case)
        .size_limit(MAX_BUILT)
        .dfa_size_limit(MAX_BUILT)
        .build()
        .map_err(|_| Why::NotRead("this regular expression uses what Sorite cannot try".into()))
}

/// Get a pattern ready. `parameters` are those that the program adds.
///
/// # Errors
///
/// Why it cannot be tried.
pub fn compile(pattern: &Pattern, parameters: &[&Parameter]) -> Result<Matcher, Why> {
    let simple = |source: &str, ignore_case| {
        Ok(Matcher {
            regex: build(source, ignore_case)?,
            values: Vec::new(),
            unknown: Vec::new(),
        })
    };
    let long = |s: &str| s.len() > MAX_PATTERN;
    match pattern {
        Pattern::Words(s)
        | Pattern::Expression(s)
        | Pattern::Parse { source: s, .. }
        | Pattern::Regex { source: s, .. }
        | Pattern::Unread(s)
            if long(s) =>
        {
            Err(Why::NotRead("this pattern is too long".into()))
        }
        Pattern::Words(words) => simple(&format!("^{}$", regex::escape(words)), false),
        Pattern::Regex {
            source,
            dialect,
            extent,
            ignore_case,
        } => {
            let source = translated(source, *dialect);
            let source = match extent {
                Extent::Anywhere => source,
                Extent::Start => format!("^(?:{source})"),
                Extent::Whole => format!("^(?:{source})$"),
            };
            simple(&source, *ignore_case)
        }
        Pattern::Expression(source) => expression(source, parameters),
        Pattern::Parse {
            source,
            ignore_case,
        } => parse(source, *ignore_case, parameters),
        Pattern::Unread(_) => Err(Why::NotRead("its words are not written there".into())),
    }
}

/// The same expression for the engine of Rust.
///
/// `\d` and `\w` are ASCII in Java and JavaScript and not in Rust, and a
/// `[` or a doubled `&` in a class means something else here.
fn translated(source: &str, dialect: Dialect) -> String {
    let ascii = matches!(dialect, Dialect::Java | Dialect::JavaScript);
    let mut out = String::with_capacity(source.len() + 16);
    let mut chars = source.chars().peekable();
    let mut class = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let Some(next) = chars.next() else {
                    out.push(c);
                    break;
                };
                match next {
                    'd' if ascii => out.push_str("[0-9]"),
                    'D' if ascii => out.push_str("[^0-9]"),
                    'w' if ascii => out.push_str("[0-9A-Za-z_]"),
                    'W' if ascii => out.push_str("[^0-9A-Za-z_]"),
                    // Rust only takes the escapes that it knows.
                    c if c.is_ascii_alphanumeric() || !c.is_ascii() => {
                        out.push('\\');
                        out.push(c);
                    }
                    c => out.push_str(&regex::escape(&c.to_string())),
                }
            }
            '[' if class && dialect != Dialect::Java => out.push_str("\\["),
            '[' => {
                class = true;
                out.push(c);
            }
            ']' => {
                class = false;
                out.push(c);
            }
            '&' | '~' if class && dialect != Dialect::Java => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// What the kinds of parameters stand for that every Cucumber has.
const KINDS: [(&str, &str); 11] = [
    ("int", r"-?[0-9]+"),
    ("byte", r"-?[0-9]+"),
    ("short", r"-?[0-9]+"),
    ("long", r"-?[0-9]+"),
    ("biginteger", r"-?[0-9]+"),
    ("float", FLOAT),
    ("double", FLOAT),
    ("bigdecimal", FLOAT),
    ("word", r"[^\s]+"),
    ("string", r#""(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'"#),
    ("", r".*"),
];
const FLOAT: &str = r"[-+]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:E[-+]?[0-9]+)?";

/// The kinds of parameters that every Cucumber has, but the nameless one.
pub fn kinds() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|(k, _)| *k).filter(|k| !k.is_empty())
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Space(String),
    Text(String),
    Slash,
    Open,
    Close,
    /// `{name}`.
    Value(String),
}

/// The parts of a Cucumber expression.
fn tokens(source: &str) -> Result<Vec<Token>, Why> {
    let wrong = |said: &str| Err(Why::Wrong(said.to_owned()));
    let mut all: Vec<Token> = Vec::new();
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        let (c, plain) = match c {
            '\\' => match chars.next() {
                Some(c) if "(){}/\\".contains(c) || c.is_whitespace() => (c, true),
                Some(_) => return wrong("only ( { / \\ and a space can follow \\"),
                None => return wrong("the end cannot follow \\"),
            },
            c => (c, false),
        };
        if !plain {
            let token = match c {
                '/' => Some(Token::Slash),
                '(' => Some(Token::Open),
                ')' => Some(Token::Close),
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some('{' | '(' | '/' | ')') | None => {
                                return wrong("a { without its }");
                            }
                            Some('\\') => name.extend(chars.next()),
                            Some(c) => name.push(c),
                        }
                    }
                    Some(Token::Value(name))
                }
                _ => None,
            };
            if let Some(token) = token {
                all.push(token);
                continue;
            }
        }
        match (all.last_mut(), !plain && c.is_whitespace()) {
            (Some(Token::Space(s)), true) | (Some(Token::Text(s)), false) => s.push(c),
            (_, true) => all.push(Token::Space(c.into())),
            (_, false) => all.push(Token::Text(c.into())),
        }
    }
    Ok(all)
}

/// Words with optional parts, and what can stand instead of them.
fn run(tokens: &[Token]) -> Result<String, Why> {
    let wrong = |said: &str| Err(Why::Wrong(said.to_owned()));
    let mut ways = vec![(String::new(), false)];
    let mut optional: Option<String> = None;
    for token in tokens {
        let way = ways.last_mut().expect("one from the beginning");
        match (token, &mut optional) {
            (Token::Open, None) => optional = Some(String::new()),
            (Token::Open, Some(_)) => return wrong("an optional part in an optional part"),
            (Token::Close, Some(said)) => {
                if said.is_empty() {
                    return wrong("an optional part is empty");
                }
                way.0 += &format!("(?:{})?", regex::escape(said));
                optional = None;
            }
            // A bracket that closes nothing is text.
            (Token::Close, None) => way.0 += "\\)",
            (Token::Slash, Some(said)) => said.push('/'),
            (Token::Slash, None) => ways.push((String::new(), false)),
            (Token::Text(s) | Token::Space(s), Some(said)) => said.push_str(s),
            (Token::Text(s) | Token::Space(s), None) => {
                way.0 += &regex::escape(s);
                way.1 = true;
            }
            (Token::Value(_), _) => return wrong("a parameter in an optional part"),
        }
    }
    if optional.is_some() {
        return wrong("a ( without its )");
    }
    if let [(only, _)] = ways.as_slice() {
        return Ok(only.clone());
    }
    if ways.iter().any(|(_, text)| !text) {
        return wrong("one of the words around / is empty");
    }
    let ways: Vec<String> = ways.into_iter().map(|(way, _)| way).collect();
    Ok(format!("(?:{})", ways.join("|")))
}

/// What a kind of parameter stands for.
fn stands_for(name: &str, parameters: &[&Parameter]) -> Option<String> {
    if let Some((_, source)) = KINDS.iter().find(|(k, _)| *k == name) {
        return Some((*source).to_owned());
    }
    let own = parameters.iter().find(|p| p.name == name)?;
    let all: Option<Vec<String>> = (own.expressions.as_ref()?.iter())
        .map(|e| {
            let e = translated(e, own.dialect);
            build(&e, false).is_ok().then(|| format!("(?:{e})"))
        })
        .collect();
    all.filter(|a| !a.is_empty()).map(|a| a.join("|"))
}

fn expression(source: &str, parameters: &[&Parameter]) -> Result<Matcher, Why> {
    let all = tokens(source)?;
    let mut out = String::from("^");
    let (mut values, mut unknown) = (Vec::new(), Vec::new());
    let mut from = 0;
    let mut in_optional = false;
    for (n, token) in all.iter().enumerate() {
        in_optional = match token {
            Token::Open => true,
            Token::Close => false,
            _ => in_optional,
        };
        // Words end at a space or a parameter, but not in brackets.
        if in_optional || !matches!(token, Token::Space(_) | Token::Value(_)) {
            continue;
        }
        out += &run(&all[from..n])?;
        from = n + 1;
        match token {
            Token::Space(s) => out += &regex::escape(s),
            Token::Value(name) => {
                let stands = stands_for(name, parameters).unwrap_or_else(|| {
                    unknown.push(name.clone());
                    ".*".to_owned()
                });
                let group = format!("p{}", values.len());
                out += &format!("(?P<{group}>{stands})");
                values.push(group);
            }
            _ => {}
        }
    }
    out += &run(&all[from..])?;
    out.push('$');
    Ok(Matcher {
        regex: build(&out, false)?,
        values,
        unknown,
    })
}

/// An expression of the `parse` library of Python.
fn parse(source: &str, ignore_case: bool, parameters: &[&Parameter]) -> Result<Matcher, Why> {
    let not_read = || Why::NotRead("this pattern uses what Sorite cannot try".into());
    let mut out = String::from("^");
    let (mut values, mut unknown) = (Vec::new(), Vec::new());
    let mut seen: HashMap<String, String> = HashMap::new();
    let mut rest = source;
    while let Some(n) = rest.find(['{', '}']) {
        out += &regex::escape(&rest[..n]);
        let brace = &rest[n..];
        if let Some(after) = brace
            .strip_prefix("{{")
            .or_else(|| brace.strip_prefix("}}"))
        {
            out += &regex::escape(&brace[..1]);
            rest = after;
            continue;
        }
        let end = brace.find('}').filter(|_| brace.starts_with('{'));
        let end = end.ok_or_else(not_read)?;
        let field = &brace[1..end];
        rest = &brace[end + 1..];
        let (name, kind) = field.split_once(':').unwrap_or((field, ""));
        // The same name again is the same text, which no engine here checks.
        if !name.is_empty() && seen.insert(name.into(), kind.into()).is_some() {
            return Err(not_read());
        }
        // How often, as behave writes it after the kind.
        let many = kind.ends_with(['+', '*', '?']) && kind.len() > 1;
        let stands = match kind {
            "" => ".+?".to_owned(),
            "d" => r"[-+ ]?\d+".to_owned(),
            "w" => r"\w+".to_owned(),
            "W" => r"\W+".to_owned(),
            "S" => r"\S+".to_owned(),
            "l" => "[A-Za-z]+".to_owned(),
            "n" => r"[-+ ]?\d{1,3}(?:[,.]\d{3})*".to_owned(),
            "f" => r"[-+ ]?\d*\.\d+".to_owned(),
            "g" => r"[-+ ]?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?|nan|NAN|[-+]?inf|[-+]?INF".to_owned(),
            _ if many => return Err(not_read()),
            _ => stands_for_own(kind, parameters).unwrap_or_else(|| {
                unknown.push(kind.to_owned());
                ".+?".to_owned()
            }),
        };
        let group = format!("p{}", values.len());
        out += &format!("(?P<{group}>{stands})");
        values.push(group);
    }
    out += &regex::escape(rest);
    out.push('$');
    Ok(Matcher {
        regex: build(&out, ignore_case)?,
        values,
        unknown,
    })
}

/// Only what the program adds: `{n:int}` is none of `parse`'s own kinds.
fn stands_for_own(kind: &str, parameters: &[&Parameter]) -> Option<String> {
    let own = parameters.iter().filter(|p| p.name == kind);
    let own: Vec<&Parameter> = own.copied().collect();
    (!own.is_empty()).then(|| stands_for(kind, &own)).flatten()
}

/// A Cucumber expression for a step that no definition fits, and the kinds
/// of its parameters: numbers and quoted words become parameters.
pub fn expression_for(step: &str) -> (String, Vec<String>) {
    static VALUES: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let values = VALUES.get_or_init(|| {
        let source = r#""[^"]*"|'[^']*'|-?[0-9]+\.[0-9]+|-?[0-9]+"#;
        Regex::new(source).expect("a fixed expression")
    });
    let (mut out, mut kinds) = (String::new(), Vec::new());
    let escape = |text: &str, out: &mut String| {
        for c in text.chars() {
            if "(){/\\".contains(c) && c != ')' {
                out.push('\\');
            }
            out.push(c);
        }
    };
    let mut from = 0;
    for found in values.find_iter(step) {
        let (before, after) = (&step[..found.start()], &step[found.end()..]);
        // A number or a quote that is a part of a word stays.
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if before.ends_with(word) || after.starts_with(word) {
            continue;
        }
        let kind = match found.as_str() {
            s if s.starts_with(['"', '\'']) => "string",
            s if s.contains('.') => "float",
            _ => "int",
        };
        escape(&step[from..found.start()], &mut out);
        out += &format!("{{{kind}}}");
        kinds.push(kind.to_owned());
        from = found.end();
    }
    escape(&step[from..], &mut out);
    (out, kinds)
}

/// A step that a definition fits, with a value for each of its parameters,
/// to begin with. `None` for a regular expression.
pub fn example(pattern: &Pattern) -> Option<String> {
    let value = |kind: &str| match kind {
        "int" | "byte" | "short" | "long" | "biginteger" | "d" | "n" | "g" => "1".to_owned(),
        "float" | "double" | "bigdecimal" | "f" => "1.5".to_owned(),
        "string" => "\"text\"".to_owned(),
        "" => "text".to_owned(),
        other => other.to_owned(),
    };
    match pattern {
        Pattern::Words(words) => Some(words.clone()),
        Pattern::Parse { source, .. } => {
            let (mut out, mut rest) = (String::new(), source.as_str());
            while let Some(n) = rest.find(['{', '}']) {
                out += &rest[..n];
                rest = &rest[n..];
                if let Some(after) = rest.strip_prefix("{{").or_else(|| rest.strip_prefix("}}")) {
                    out += &rest[..1];
                    rest = after;
                    continue;
                }
                let end = rest.find('}')?;
                let field = rest[..end].strip_prefix('{')?;
                out += &match field.split_once(':') {
                    Some((_, kind)) => value(kind),
                    None if field.is_empty() => value(""),
                    None => field.to_owned(),
                };
                rest = &rest[end + 1..];
            }
            Some(out + rest)
        }
        Pattern::Expression(source) => {
            let mut out = String::new();
            let mut chars = source.chars();
            // Of `a/b` the first counts, and what is in brackets is left out.
            let mut other = false;
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        let c = chars.next()?;
                        out.extend((!other).then_some(c));
                    }
                    '(' => while chars.next()? != ')' {},
                    '{' => {
                        let mut kind = String::new();
                        loop {
                            match chars.next()? {
                                '}' => break,
                                c => kind.push(c),
                            }
                        }
                        out += &value(&kind);
                    }
                    '/' => other = true,
                    c if c.is_whitespace() => {
                        other = false;
                        out.push(c);
                    }
                    c => out.extend((!other).then_some(c)),
                }
            }
            Some(out)
        }
        Pattern::Regex { .. } | Pattern::Unread(_) => None,
    }
}

/// What every step that a definition fits begins with, so that it need not
/// be tried with the others. Empty when that is not known.
pub fn beginning(pattern: &Pattern) -> String {
    match pattern {
        Pattern::Words(words) => words.clone(),
        Pattern::Expression(source) => {
            let end = source.find(['{', '(', '\\', '/']).unwrap_or(source.len());
            let sure = &source[..end];
            // The whole word is one of several.
            let word = |s: &str| s.rfind(char::is_whitespace).map_or(0, |n| n + 1);
            match source[end..].starts_with(['/', '\\']) {
                true => sure[..word(sure)].to_owned(),
                false => {
                    let rest = &source[end..];
                    let more = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    match rest[..more].contains('/') {
                        true => sure[..word(sure)].to_owned(),
                        false => sure.to_owned(),
                    }
                }
            }
        }
        Pattern::Parse {
            source,
            ignore_case: false,
        } => source[..source.find(['{', '}']).unwrap_or(source.len())].to_owned(),
        Pattern::Regex {
            source,
            extent,
            ignore_case: false,
            ..
        } => {
            let inner = source.strip_prefix('^');
            if inner.is_none() && *extent == Extent::Anywhere || several(source) {
                return String::new();
            }
            let inner = inner.unwrap_or(source);
            let special = |c: char| r"\.+*?()|[]{}^$".contains(c);
            let end = inner.find(special).unwrap_or(inner.len());
            let mut sure = inner[..end].to_owned();
            if inner[end..].starts_with(['*', '?', '{', '+']) {
                sure.pop();
            }
            sure
        }
        _ => String::new(),
    }
}

/// Whether a regular expression has a `|` that is in no group.
fn several(source: &str) -> bool {
    let (mut depth, mut class) = (0_usize, false);
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => class = true,
            ']' => class = false,
            '(' if !class => depth += 1,
            ')' if !class => depth = depth.saturating_sub(1),
            '|' if !class && depth == 0 => return true,
            _ => {}
        }
    }
    false
}
