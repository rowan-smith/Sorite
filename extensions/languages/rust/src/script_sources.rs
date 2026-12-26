//! The files a build script or procedural macro is compiled from, as far
//! as its own text names them (ADR 0118).
//!
//! The text is read as Rust tokens, so comments, line breaks and strings
//! cannot hide a `mod` or an `include!`. What cannot be followed is said:
//! the caller then takes every file of the package, or refuses the build.

use std::collections::BTreeSet;

/// Longest string literal taken for a path.
const MAX_PATH: usize = 260;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A name, a keyword or a number.
    Word(String),
    Text(String),
    Mark(char),
}

/// Where an `include!` leads.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Included {
    /// As written, from the folder of the file that has it.
    Beside(String),
    /// From the package's folder.
    InPackage(String),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Named {
    /// `mod name;`, with the inline modules around it.
    pub(crate) modules: BTreeSet<(Vec<String>, String)>,
    pub(crate) included: BTreeSet<Included>,
    /// Text that can be a path, from wherever it stands.
    pub(crate) texts: BTreeSet<String>,
    /// Inline modules a `#[path]` can lie in.
    pub(crate) inside: BTreeSet<Vec<String>>,
    /// A macro makes the name of a module or of a data file: any file of
    /// the package can be meant.
    pub(crate) any_of_package: bool,
    /// Code is included from a place that cannot be told.
    pub(crate) unknown: bool,
}

/// `text` as Rust reads it, without comments.
fn tokens(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let at = |i: usize| chars.get(i).copied();
    let mut i = 0;
    while let Some(c) = at(i) {
        if c == '/' && at(i + 1) == Some('/') {
            while at(i).is_some_and(|c| c != '\n') {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == Some('*') {
            let mut depth = 1;
            i += 2;
            while depth > 0 && i < chars.len() {
                match (at(i), at(i + 1)) {
                    (Some('/'), Some('*')) => {
                        depth += 1;
                        i += 2;
                    }
                    (Some('*'), Some('/')) => {
                        depth -= 1;
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
        } else if c == '"' {
            let (value, next) = quoted(&chars, i + 1);
            out.push(Token::Text(value));
            i = next;
        } else if c == '\'' {
            // A character, or the name of a lifetime.
            if at(i + 1) == Some('\\') {
                i += 3;
                while at(i).is_some_and(|c| c != '\'') {
                    i += 1;
                }
                i += 1;
            } else if at(i + 2) == Some('\'') {
                i += 3;
            } else {
                i += 1;
            }
        } else if c.is_alphanumeric() || c == '_' {
            let start = i;
            while at(i).is_some_and(|c| c.is_alphanumeric() || c == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if matches!(word.as_str(), "r" | "br" | "cr") && matches!(at(i), Some('"' | '#')) {
                let hashes = chars[i..].iter().take_while(|c| **c == '#').count();
                if at(i + hashes) == Some('"') {
                    let (value, next) = raw(&chars, i + hashes + 1, hashes);
                    out.push(Token::Text(value));
                    i = next;
                    continue;
                }
                if word == "r" && hashes == 1 {
                    // `r#name`: the name.
                    i += 1;
                    continue;
                }
            }
            // `b"…"` and `c"…"`: the text follows on its own.
            if !(matches!(word.as_str(), "b" | "c") && at(i) == Some('"')) {
                out.push(Token::Word(word));
            }
        } else {
            if !c.is_whitespace() {
                out.push(Token::Mark(c));
            }
            i += 1;
        }
    }
    out
}

/// The text of a literal whose content starts at `i`, and what follows it.
fn quoted(chars: &[char], mut i: usize) -> (String, usize) {
    let mut out = String::new();
    while let Some(&c) = chars.get(i) {
        i += 1;
        match c {
            '"' => break,
            '\\' => {
                let Some(&escape) = chars.get(i) else { break };
                i += 1;
                let code = |from: usize, to: usize| {
                    let digits: String = chars.get(from..to)?.iter().collect();
                    char::from_u32(u32::from_str_radix(&digits.replace('_', ""), 16).ok()?)
                };
                match escape {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    '0' => out.push('\0'),
                    'x' => {
                        out.extend(code(i, i + 2));
                        i += 2;
                    }
                    'u' => {
                        let end = (i..chars.len())
                            .find(|at| chars[*at] == '}')
                            .unwrap_or(chars.len());
                        out.extend(code(i + 1, end));
                        i = end + 1;
                    }
                    // The rest of the line's end and the next one's start.
                    '\n' | '\r' => {
                        while chars.get(i).is_some_and(|c| c.is_whitespace()) {
                            i += 1;
                        }
                    }
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    (out, i)
}

fn raw(chars: &[char], start: usize, hashes: usize) -> (String, usize) {
    let mut i = start;
    while i < chars.len() {
        if chars[i] == '"'
            && chars[i + 1..]
                .iter()
                .take(hashes)
                .filter(|c| **c == '#')
                .count()
                == hashes
        {
            return (chars[start..i].iter().collect(), i + 1 + hashes);
        }
        i += 1;
    }
    (
        chars[start.min(chars.len())..].iter().collect(),
        chars.len(),
    )
}

/// The end of the group that opens at `open`.
fn close(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Mark('(' | '[' | '{') => depth += 1,
            Token::Mark(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// A path that is worked out while the code is compiled.
enum Path {
    Known(Included),
    /// Below the folder build scripts write to.
    Made,
    Unknown,
}

const PACKAGE: char = '\u{1}';
const OUTPUT: char = '\u{2}';

/// The text `tokens` make, as `concat!` and `env!` do.
fn value(tokens: &[Token]) -> Option<String> {
    let tokens = match tokens {
        [rest @ .., Token::Mark(',')] => rest,
        all => all,
    };
    match tokens {
        [Token::Text(text)] => Some(text.clone()),
        [
            Token::Word(name),
            Token::Mark('!'),
            Token::Mark('(' | '[' | '{'),
            inner @ ..,
            Token::Mark(')' | ']' | '}'),
        ] => match name.as_str() {
            "concat" => {
                let mut out = String::new();
                let mut start = 0;
                let mut at = 0;
                while at <= inner.len() {
                    match inner.get(at) {
                        Some(Token::Mark('(' | '[' | '{')) => {
                            at = close(inner, at) + 1;
                            continue;
                        }
                        None | Some(Token::Mark(',')) => {
                            if start < at {
                                out.push_str(&value(&inner[start..at])?);
                            }
                            start = at + 1;
                        }
                        Some(_) => {}
                    }
                    at += 1;
                }
                Some(out)
            }
            "env" => match inner.first() {
                Some(Token::Text(name)) if name == "CARGO_MANIFEST_DIR" => {
                    Some(PACKAGE.to_string())
                }
                Some(Token::Text(name)) if name == "OUT_DIR" => Some(OUTPUT.to_string()),
                _ => None,
            },
            _ => None,
        },
        [Token::Mark('('), inner @ .., Token::Mark(')')] => value(inner),
        _ => None,
    }
}

fn path(tokens: &[Token]) -> Path {
    let Some(text) = value(tokens) else {
        return Path::Unknown;
    };
    if let Some(rest) = text.strip_prefix(PACKAGE) {
        return Path::Known(Included::InPackage(
            rest.trim_start_matches(['/', '\\']).to_owned(),
        ));
    }
    if text.starts_with(OUTPUT) && !text.contains("..") {
        return Path::Made;
    }
    if text.contains([PACKAGE, OUTPUT]) {
        return Path::Unknown;
    }
    Path::Known(Included::Beside(text))
}

/// What the source `text` names.
pub(crate) fn named(text: &str) -> Named {
    let tokens = tokens(text);
    let mut out = Named::default();
    // The inline modules around the current place; `None` for other braces.
    let mut around: Vec<Option<String>> = Vec::new();
    let inside = |around: &[Option<String>]| around.iter().flatten().cloned().collect::<Vec<_>>();
    out.inside.insert(Vec::new());
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        match token {
            Token::Mark('{') => around.push(None),
            Token::Mark('}') => {
                around.pop();
            }
            Token::Text(text) => {
                if !text.is_empty() && text.len() <= MAX_PATH && !text.contains(['\0', '\n']) {
                    out.texts.insert(text.clone());
                }
            }
            Token::Word(word) if word == "mod" => match (tokens.get(at + 1), tokens.get(at + 2)) {
                (Some(Token::Word(name)), Some(Token::Mark(';'))) => {
                    out.modules.insert((inside(&around), name.clone()));
                    at += 2;
                }
                (Some(Token::Word(name)), Some(Token::Mark('{'))) => {
                    around.push(Some(name.clone()));
                    out.inside.insert(inside(&around));
                    at += 2;
                }
                // `mod $name;` in a macro.
                (Some(Token::Mark('$')), _) => out.any_of_package = true,
                _ => {}
            },
            Token::Word(word)
                if matches!(word.as_str(), "include" | "include_str" | "include_bytes")
                    && tokens.get(at + 1) == Some(&Token::Mark('!')) =>
            {
                let open = at + 2;
                let end = close(&tokens, open).min(tokens.len());
                match path(tokens.get(open + 1..end).unwrap_or_default()) {
                    Path::Known(place) => {
                        out.included.insert(place);
                    }
                    Path::Made => {}
                    Path::Unknown if word == "include" => out.unknown = true,
                    Path::Unknown => out.any_of_package = true,
                }
            }
            _ => {}
        }
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modules(text: &str) -> Vec<String> {
        named(text)
            .modules
            .into_iter()
            .map(|(around, name)| {
                around
                    .into_iter()
                    .chain([name])
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .collect()
    }

    #[test]
    fn a_module_is_found_however_it_is_written() {
        for text in [
            "mod a;",
            "mod a; // helper",
            "mod b {} mod a;",
            "pub(crate) mod\n    a\n ;",
            "mod/* x */a;",
            "#[cfg(unix)] mod r#a;",
            "/* /* nested */ */ mod a;",
            "const Q: char = '\"'; mod a;",
            "const Q: char = '\\''; mod a; // '",
            "fn f<'x>(_: &'x str) {} mod a;",
            "const R: &str = r#\"\"mod b;\"\"#; mod a;",
            "const S: &[u8] = b\"\\\"\"; mod a;",
            "\u{feff}mod a;",
        ] {
            assert_eq!(modules(text), ["a"], "{text}");
        }
        for text in ["// mod a;", "/* mod a; */", "\"mod a;\"", "fn modest() {}"] {
            assert!(modules(text).is_empty(), "{text}");
        }
        assert_eq!(
            modules("mod x { mod y { mod a; } mod b; } mod c;"),
            ["c", "x/b", "x/y/a"]
        );
    }

    #[test]
    fn included_files_are_worked_out_or_said_to_be_unknown() {
        let place = |text: &str| named(text).included.into_iter().next();
        let in_package = |p: &str| Some(Included::InPackage(p.to_owned()));
        assert_eq!(
            place("include!(\"a.in\");"),
            Some(Included::Beside("a.in".into()))
        );
        for text in [
            "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/gen/a.rs\"));",
            "include! { concat ! [ env!(\"CARGO_MANIFEST_DIR\",), \"/gen\", \"/a.rs\", ] }",
            "include_str!((concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/g\\u{65}n/a.rs\")));",
        ] {
            assert_eq!(place(text), in_package("gen/a.rs"), "{text}");
        }
        let made = named("include!(concat!(env!(\"OUT_DIR\"), \"/a.rs\"));");
        assert!(made.included.is_empty() && !made.unknown && !made.any_of_package);
        for text in [
            "include!(env!(\"WHERE\"));",
            "include!($path);",
            "include!(concat!(env!(\"OUT_DIR\"), \"/../../a.rs\"));",
            "include!(concat!(\"x\", 1, \".rs\"));",
        ] {
            assert!(named(text).unknown, "{text}");
        }
        assert!(named("include_str!($path);").any_of_package);
    }

    #[test]
    fn a_module_named_by_a_macro_can_be_any_file() {
        let found = named("macro_rules! m { ($n:ident) => { mod $n; } } m!(gen_);");
        assert!(found.any_of_package && !found.unknown);
    }

    #[test]
    fn broken_text_ends() {
        for text in [
            "\"",
            "r#\"",
            "/*",
            "include!(",
            "mod",
            "'\\",
            "\"\\u{",
            "}}}",
            "r#",
        ] {
            let _ = named(text);
        }
    }
}
