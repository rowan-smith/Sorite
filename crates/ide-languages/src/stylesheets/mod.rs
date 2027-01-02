//! What a style sheet says (P4E-045): variables with where they hold, the
//! classes of its selectors, what it imports, its layers and conditions.
//! CSS, SCSS and Less by the same reader, from the text alone. Nothing is
//! compiled: what a preprocessor works out (`#{…}`, mixins, loops) is not
//! known, and a name that is made that way is marked so.
//!
//! [`names`] reads the other side: where pages and code name a class.

use std::collections::BTreeSet;
use std::ops::Range;

pub mod names;

/// Blocks within blocks that are followed.
const MAX_DEPTH: usize = 64;
/// Things of each kind that are kept of one file.
const MAX_KEPT: usize = 50_000;
/// Selectors that one rule stands for, when nested lists multiply.
const MAX_SELECTORS: usize = 64;
/// Longest text that is kept of a value, a selector or a condition.
const MAX_TEXT: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Css,
    Scss,
    Less,
}

impl Dialect {
    /// By the ending of a file, or the `lang` of a `<style>`.
    pub fn of(ending: &str) -> Option<Self> {
        Some(match ending.to_ascii_lowercase().as_str() {
            "css" | "pcss" | "postcss" => Self::Css,
            "scss" => Self::Scss,
            "less" => Self::Less,
            _ => return None,
        })
    }

    fn slashes(self) -> bool {
        self != Self::Css
    }
}

/// Where something holds: the selector of its rule, and what has to be so.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    /// Empty outside of every rule.
    pub selector: String,
    /// `@media (width > 40em)`, `@layer base`, outermost first.
    pub conditions: Vec<String>,
}

/// How a variable comes to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    Declared,
    /// `!default`: only when nobody gave it a value before.
    Default,
    /// `@property`: its type and first value.
    Registered,
    /// In Tailwind's `@theme`: also gives classes.
    Theme,
}

/// A custom property, a `$variable` or an `@variable` gets a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defined {
    /// With its `--`, `$` or `@`.
    pub name: String,
    pub at: Range<usize>,
    pub value: String,
    /// Index into [`Sheet::scopes`].
    pub scope: usize,
    pub made: Made,
}

/// A variable is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub name: String,
    pub at: Range<usize>,
    /// `palette` of `palette.$brand`.
    pub module: Option<String>,
    /// What `var(--x, …)` has when it has no value.
    pub fallback: Option<String>,
    pub scope: usize,
    /// The property or variable whose value reads it.
    pub within: String,
    /// Index into [`Sheet::defined`] when the value of a variable reads it.
    pub defines: Option<usize>,
}

/// A class in a selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    /// Without the dot and without escapes.
    pub name: String,
    pub at: Range<usize>,
    pub scope: usize,
    /// Only the beginning is known: `.m-#{$n}`.
    pub begins: bool,
    /// Made of the parent and `&-…`, so the text at `at` is not its name.
    pub joined: bool,
}

/// A rule takes what a class has: `@extend .x`, `composes: x`, `@apply x`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    pub name: String,
    pub at: Range<usize>,
    pub by: &'static str,
}

/// Another sheet is brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// As written, without quotes.
    pub target: String,
    pub at: Range<usize>,
    /// `import`, `use` or `forward`.
    pub kind: &'static str,
    /// `layer(base)`, `screen`, `as p`.
    pub with: String,
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// The first one is the sheet itself.
    pub scopes: Vec<Scope>,
    pub defined: Vec<Defined>,
    pub reads: Vec<Read>,
    pub classes: Vec<Class>,
    pub taken: Vec<Taken>,
    pub imports: Vec<Import>,
    /// Layers in the order in which the sheet names them, again when a
    /// block names one again.
    pub layers: Vec<(String, Range<usize>)>,
    /// `@media`, `@supports` and `@container` with what they ask.
    pub conditions: Vec<(String, Range<usize>)>,
    /// Arguments of mixins and functions, and what loops count with: names
    /// of `$` and `@` that hold in a part of the sheet only.
    pub arguments: BTreeSet<String>,
    /// Why not all of it was read.
    pub broken: Option<(&'static str, usize)>,
    pub rules: usize,
}

struct Reader<'a> {
    text: &'a str,
    src: &'a [u8],
    at: usize,
    dialect: Dialect,
    out: Sheet,
}

/// What surrounds a block.
#[derive(Clone)]
struct Around {
    scope: usize,
    selectors: Vec<String>,
    conditions: Vec<String>,
    theme: bool,
}

fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}

/// The end of the name that begins at `at`, escapes included.
fn name_end(src: &[u8], mut at: usize) -> usize {
    while at < src.len() {
        if is_name(src[at]) {
            at += 1;
        } else if src[at] == b'\\' && at + 1 < src.len() && src[at + 1] != b'\n' {
            at += 2;
            while at < src.len() && !src[at].is_ascii() && src[at] & 0xC0 == 0x80 {
                at += 1;
            }
        } else {
            break;
        }
    }
    at.min(src.len())
}

fn unescaped(name: &str) -> String {
    name.replace('\\', "")
}

fn short(text: &str) -> String {
    let mut out = String::new();
    for (n, word) in text.split_whitespace().enumerate() {
        if n > 0 {
            out.push(' ');
        }
        out.push_str(word);
        if out.len() > MAX_TEXT {
            let end = (0..=MAX_TEXT).rev().find(|n| out.is_char_boundary(*n));
            out.truncate(end.unwrap_or(0));
            out.push('…');
            break;
        }
    }
    out
}

/// Comments as spaces, so that places stay where they are.
fn without_comments(text: &str, slashes: bool) -> String {
    let src = text.as_bytes();
    let mut out = text.as_bytes().to_vec();
    let mut at = 0;
    while at < src.len() {
        let end = skip(src, at, slashes);
        match end {
            Some((end, true)) => {
                out[at..end].fill(b' ');
                at = end;
            }
            Some((end, false)) => at = end,
            None => at += 1,
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// The end of a comment (`true`) or of a string or address (`false`) that
/// begins at `at`.
fn skip(src: &[u8], at: usize, slashes: bool) -> Option<(usize, bool)> {
    let rest = &src[at..];
    if rest.starts_with(b"/*") {
        let end = (at + 2..src.len()).find(|n| src[*n..].starts_with(b"*/"));
        return Some((end.map_or(src.len(), |e| e + 2), true));
    }
    if slashes && rest.starts_with(b"//") {
        let end = (at..src.len()).find(|n| src[*n] == b'\n');
        return Some((end.unwrap_or(src.len()), true));
    }
    if matches!(rest.first(), Some(b'"' | b'\'')) {
        let quote = src[at];
        let mut n = at + 1;
        while n < src.len() && src[n] != quote && src[n] != b'\n' {
            n += if src[n] == b'\\' { 2 } else { 1 };
        }
        return Some(((n + 1).min(src.len()), false));
    }
    let before = at.checked_sub(1).map(|n| src[n]);
    if rest.len() > 4
        && rest[..4].eq_ignore_ascii_case(b"url(")
        && !before.is_some_and(is_name)
        && !matches!(rest[4], b'"' | b'\'' | b' ' | b'#' | b'@' | b'$')
    {
        let end = (at..src.len()).find(|n| matches!(src[*n], b')' | b'\n'));
        return Some((end.map_or(src.len(), |e| e + 1), false));
    }
    None
}

/// Read one sheet.
pub fn read(text: &str, dialect: Dialect) -> Sheet {
    let mut reader = Reader {
        text,
        src: text.as_bytes(),
        at: 0,
        dialect,
        out: Sheet {
            scopes: vec![Scope::default()],
            ..Sheet::default()
        },
    };
    let around = Around {
        scope: 0,
        selectors: Vec::new(),
        conditions: Vec::new(),
        theme: false,
    };
    reader.block(&around, 0);
    while reader.at < reader.src.len() {
        // A `}` that closes nothing.
        reader.stop("has a } too many", reader.at.saturating_sub(1));
        reader.block(&around, 0);
    }
    reader.out
}

impl Reader<'_> {
    fn stop(&mut self, why: &'static str, at: usize) {
        self.out.broken.get_or_insert((why, at));
    }

    /// To the end of a head: its text goes to `{`, `;`, `}` or the end.
    /// Brackets, strings, comments and `#{…}` are stepped over.
    fn head(&mut self) -> (usize, Option<u8>) {
        let mut depth = 0_usize;
        let (mut inner, mut variable) = (0_usize, false);
        let begin = self.at;
        while self.at < self.src.len() {
            if let Some((end, _)) = skip(self.src, self.at, self.dialect.slashes()) {
                self.at = end;
                continue;
            }
            let b = self.src[self.at];
            match b {
                b'\\' => self.at += 1,
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'{' if self.at > begin && matches!(self.src[self.at - 1], b'#' | b'@' | b'$') => {
                    inner += 1;
                }
                b'}' if inner > 0 => inner -= 1,
                b'{' if inner > 0 || variable => inner += 1,
                // What lacks its `)` ends with the line that it breaks.
                b'{' | b'}' | b';' if inner == 0 && (depth == 0 || b != b';') => {
                    self.at += 1;
                    return (self.at - 1, Some(b));
                }
                // The value of a custom property can hold braces.
                b':' if depth == 0 && !variable => {
                    variable = self.src[begin..self.at].trim_ascii().starts_with(b"--");
                }
                _ => {}
            }
            self.at += 1;
        }
        self.at = self.src.len();
        (self.at, None)
    }

    fn block(&mut self, around: &Around, depth: usize) {
        loop {
            while self.at < self.src.len() {
                match skip(self.src, self.at, self.dialect.slashes()) {
                    Some((end, true)) => self.at = end,
                    _ if self.src[self.at].is_ascii_whitespace() => self.at += 1,
                    _ => break,
                }
            }
            let begin = self.at;
            let (end, sign) = self.head();
            let text = &self.text[begin..end];
            let clean = without_comments(text, self.dialect.slashes());
            match sign {
                Some(b'{') => {
                    let inner = self.opened(begin, &clean, around);
                    if depth >= MAX_DEPTH {
                        self.stop("is nested too deep", begin);
                        self.at = self.src.len();
                        return;
                    }
                    self.block(&inner, depth + 1);
                }
                Some(b';') => self.statement(begin, &clean, around),
                Some(_) => {
                    self.statement(begin, &clean, around);
                    return;
                }
                None => {
                    self.statement(begin, &clean, around);
                    if depth > 0 {
                        self.stop("ends inside a block", begin);
                    }
                    return;
                }
            }
        }
    }

    fn scope(&mut self, selector: String, conditions: &[String]) -> usize {
        let scope = Scope {
            selector,
            conditions: conditions.to_vec(),
        };
        if self.out.scopes.last() != Some(&scope) && self.out.scopes.len() < MAX_KEPT {
            self.out.scopes.push(scope);
        }
        self.out.scopes.len() - 1
    }

    /// The head of a block.
    fn opened(&mut self, begin: usize, head: &str, around: &Around) -> Around {
        let trimmed = head.trim();
        let mut inner = around.clone();
        if let Some(rest) = trimmed.strip_prefix('@') {
            let word = &rest[..name_end(rest.as_bytes(), 0)];
            let asks = short(&rest[word.len()..]);
            let at = begin..begin + head.trim_end().len();
            let lower = word.to_ascii_lowercase();
            match lower.as_str() {
                "media" | "supports" | "container" => {
                    let condition = short(trimmed);
                    self.kept_condition(condition.clone(), at.clone());
                    inner.conditions.push(condition);
                    self.reads_in(begin, head, around.scope, &format!("@{lower}"), None);
                }
                "layer" => {
                    self.layers(begin, head);
                    inner.conditions.push(short(trimmed));
                }
                "theme" => inner.theme = true,
                "property" => {
                    self.registered(begin, head, around);
                }
                "scope" | "starting-style" => inner.conditions.push(short(trimmed)),
                // Steps of an animation are no selectors of elements.
                "keyframes" | "-webkit-keyframes" | "font-face" | "page" | "counter-style" => {
                    inner
                        .conditions
                        .push(format!("@{lower} {asks}").trim().into());
                }
                "mixin" | "function" => self.arguments(head, '$', head.len()),
                "each" | "for" => {
                    let to = [" in ", " from "].iter().filter_map(|w| head.find(w)).min();
                    self.arguments(head, '$', to.unwrap_or(head.len()));
                    self.reads_in(begin, head, around.scope, &format!("@{word}"), None);
                }
                _ => self.reads_in(begin, head, around.scope, &format!("@{word}"), None),
            }
            if lower == "nest" {
                return self.rule(begin + head.find("nest").map_or(0, |n| n + 4), &asks, inner);
            }
            inner.scope = self.scope(around.selectors.join(", "), &inner.conditions);
            return inner;
        }
        // `font: { family: x }` of SCSS.
        if self.dialect == Dialect::Scss && trimmed.ends_with(':') {
            return inner;
        }
        if inner
            .conditions
            .last()
            .is_some_and(|c| c.contains("keyframes"))
        {
            return inner;
        }
        self.rule(begin, head, inner)
    }

    /// The names that a head gives to its block.
    fn arguments(&mut self, head: &str, sign: char, to: usize) {
        for (at, _) in head[..to].match_indices(sign) {
            let end = name_end(head.as_bytes(), at + 1);
            let before = head[..at].trim_end();
            // `$b: $a` reads `$a`.
            if end > at + 1 && !before.ends_with(':') && self.out.arguments.len() < MAX_KEPT {
                self.out.arguments.insert(head[at..end].into());
            }
        }
    }

    fn kept_condition(&mut self, text: String, at: Range<usize>) {
        if self.out.conditions.len() < MAX_KEPT {
            self.out.conditions.push((text, at));
        }
    }

    /// `@property --x { … initial-value: … }`
    fn registered(&mut self, begin: usize, head: &str, around: &Around) {
        let Some(from) = head.find("--") else { return };
        let to = name_end(head.as_bytes(), from);
        let end = (self.at..self.src.len()).find(|n| self.src[*n] == b'}');
        let body = &self.text[self.at..end.unwrap_or(self.src.len())];
        let first = body.split(';').find_map(|d| {
            let (name, value) = d.split_once(':')?;
            (name.trim() == "initial-value").then(|| short(value))
        });
        self.define(Defined {
            name: head[from..to].into(),
            at: begin + from..begin + to,
            value: first.unwrap_or_default(),
            scope: around.scope,
            made: Made::Registered,
        });
    }

    fn define(&mut self, defined: Defined) -> Option<usize> {
        if self.out.defined.len() >= MAX_KEPT {
            self.stop("has too many variables", defined.at.start);
            return None;
        }
        self.out.defined.push(defined);
        Some(self.out.defined.len() - 1)
    }

    fn layers(&mut self, begin: usize, head: &str) {
        let Some(from) = head.find("layer").map(|n| n + 5) else {
            return;
        };
        let mut at = from;
        for part in head[from..].split(',') {
            let name = part.trim();
            let lead = part.len() - part.trim_start().len();
            if !name.is_empty() && self.out.layers.len() < MAX_KEPT {
                let start = begin + at + lead;
                self.out
                    .layers
                    .push((short(name), start..start + name.len()));
            }
            at += part.len() + 1;
        }
    }

    /// A rule with its selectors.
    fn rule(&mut self, begin: usize, head: &str, mut inner: Around) -> Around {
        self.out.rules += 1;
        if self.dialect == Dialect::Less && head.contains("(@") {
            self.arguments(head, '@', head.len());
        }
        let parents = std::mem::take(&mut inner.selectors);
        let mut all: Vec<String> = Vec::new();
        let mut found: Vec<Class> = Vec::new();
        let mut at = 0;
        for part in split(head) {
            let lead = part.len() - part.trim_start().len();
            self.classes(begin + at + lead, part.trim(), &parents, &mut found);
            at += part.len() + 1;
            let part = short(part);
            if part.is_empty() {
                continue;
            }
            match &parents[..] {
                [] => all.push(part),
                parents => {
                    for parent in parents {
                        if all.len() >= MAX_SELECTORS {
                            break;
                        }
                        all.push(match part.contains('&') {
                            true => short(&part.replace('&', parent)),
                            false => short(&format!("{parent} {part}")),
                        });
                    }
                }
            }
        }
        all.truncate(MAX_SELECTORS);
        inner.scope = self.scope(short(&all.join(", ")), &inner.conditions);
        for mut class in found {
            class.scope = inner.scope;
            if self.out.classes.len() < MAX_KEPT {
                self.out.classes.push(class);
            }
        }
        inner.selectors = all;
        inner
    }

    /// The classes of one selector.
    fn classes(&self, begin: usize, part: &str, parents: &[String], out: &mut Vec<Class>) {
        let src = part.as_bytes();
        let mut at = 0;
        while at < src.len() {
            if let Some((end, _)) = skip(src, at, false) {
                at = end;
                continue;
            }
            match src[at] {
                b'\\' => at += 2,
                b'[' => {
                    while at < src.len() && src[at] != b']' {
                        at = skip(src, at, false).map_or(at + 1, |(end, _)| end);
                    }
                }
                b'.' => {
                    let end = name_end(src, at + 1);
                    let made = matches!(src.get(end), Some(b'#' | b'@'))
                        && src.get(end + 1) == Some(&b'{');
                    let digit = src.get(at + 1).is_some_and(u8::is_ascii_digit);
                    if (end > at + 1 || made) && !digit {
                        out.push(Class {
                            name: unescaped(&part[at + 1..end]),
                            at: begin + at..begin + end,
                            scope: 0,
                            begins: made,
                            joined: false,
                        });
                    }
                    at = end.max(at + 1);
                }
                // `&-title` of SCSS and Less goes on with the name.
                b'&' if self.dialect != Dialect::Css
                    && src.get(at + 1).is_some_and(|b| is_name(*b) || *b == b'#') =>
                {
                    let end = name_end(src, at + 1);
                    let made = src.get(end) == Some(&b'#') || src.get(end) == Some(&b'@');
                    for parent in parents {
                        let Some(dot) = parent.rfind('.') else {
                            continue;
                        };
                        let stem = &parent[dot + 1..];
                        if name_end(stem.as_bytes(), 0) != stem.len() {
                            continue;
                        }
                        let name = unescaped(&format!("{stem}{}", &part[at + 1..end]));
                        if !out.iter().any(|c| c.name == name) {
                            out.push(Class {
                                name,
                                at: begin + at..begin + end,
                                scope: 0,
                                begins: made,
                                joined: true,
                            });
                        }
                    }
                    at = end.max(at + 1);
                }
                _ => at += 1,
            }
        }
    }

    /// What ends with `;`, or with the end of its block.
    fn statement(&mut self, begin: usize, text: &str, around: &Around) {
        let lead = text.len() - text.trim_start().len();
        let (begin, text) = (begin + lead, text.trim());
        if text.is_empty() {
            return;
        }
        if let Some(rest) = text.strip_prefix('@') {
            let end = name_end(rest.as_bytes(), 0);
            let word = rest[..end].to_ascii_lowercase();
            let after = rest[end..].trim_start();
            if self.dialect == Dialect::Less && end > 0 && after.starts_with(':') {
                return self.declaration(begin, text, around);
            }
            let (offset, tail) = (begin + 1 + end, &rest[end..]);
            match word.as_str() {
                "import" | "use" | "forward" | "reference" | "plugin" | "config" => {
                    let kind = match word.as_str() {
                        "use" => "use",
                        "forward" => "forward",
                        _ => "import",
                    };
                    if !matches!(word.as_str(), "plugin" | "config") {
                        self.imports(offset, tail, kind);
                    }
                }
                "layer" => self.layers(begin, text),
                "extend" => self.taken(offset, tail, "@extend", true),
                "apply" => self.taken(offset, tail, "@apply", false),
                _ => self.reads_in(offset, tail, around.scope, &format!("@{word}"), None),
            }
            return;
        }
        // `.mixin();` of Less.
        if self.dialect == Dialect::Less && text.starts_with(['.', '#']) && !text.contains(':') {
            self.taken(begin, text, "a mixin call", true);
            return self.reads_in(begin, text, around.scope, "a mixin call", None);
        }
        self.declaration(begin, text, around);
    }

    fn declaration(&mut self, begin: usize, text: &str, around: &Around) {
        let Some(colon) = text.find(':') else { return };
        let name = text[..colon].trim_end();
        let value = &text[colon + 1..];
        let variable = match self.dialect {
            _ if name.starts_with("--") => true,
            Dialect::Scss => name.starts_with('$'),
            Dialect::Less => name.starts_with('@') && !name.starts_with("@{"),
            Dialect::Css => false,
        };
        let sign = if name.starts_with("--") { 2 } else { 1 };
        let whole = name.len() > sign && name_end(name.as_bytes(), sign) == name.len();
        let mut defines = None;
        if variable && whole {
            let default = value.contains("!default");
            defines = self.define(Defined {
                name: name.into(),
                at: begin..begin + name.len(),
                value: short(value.split("!default").next().unwrap_or(value)),
                scope: around.scope,
                made: match around.theme {
                    true => Made::Theme,
                    false if default => Made::Default,
                    false => Made::Declared,
                },
            });
        }
        if name.eq_ignore_ascii_case("composes") {
            let own = value.split(" from ").next().unwrap_or(value);
            if !value.contains(" from ") {
                self.taken(begin + colon + 1, own, "composes", false);
            }
            return;
        }
        self.reads_in(begin + colon + 1, value, around.scope, name, defines);
    }

    fn taken(&mut self, begin: usize, text: &str, by: &'static str, dotted: bool) {
        let mut at = 0;
        for word in text.split([' ', '\t', '\n', '\r', ',', '(', ')']) {
            let start = begin + at;
            at += word.len() + 1;
            let name = match word.strip_prefix('.') {
                Some(name) => name,
                None if dotted => continue,
                None => word,
            };
            if name.is_empty() || name.starts_with(['!', '#', '%', '-']) {
                continue;
            }
            if self.out.taken.len() < MAX_KEPT {
                self.out.taken.push(Taken {
                    name: unescaped(name),
                    at: start..start + word.len(),
                    by,
                });
            }
        }
    }

    fn imports(&mut self, begin: usize, text: &str, kind: &'static str) {
        let src = text.as_bytes();
        let mut at = 0;
        let mut first = self.out.imports.len();
        while at < src.len() && self.out.imports.len() < MAX_KEPT {
            let quoted = matches!(src[at], b'"' | b'\'');
            let plain = text[at..]
                .get(..4)
                .is_some_and(|u| u.eq_ignore_ascii_case("url("));
            if let Some((end, false)) = skip(src, at, false) {
                let (from, to) = match quoted {
                    true => (at + 1, end.saturating_sub(1)),
                    false => (at + 4, end.saturating_sub(1)),
                };
                if from <= to {
                    self.out.imports.push(Import {
                        target: text[from..to].trim().into(),
                        at: begin + from..begin + to,
                        kind,
                        with: String::new(),
                    });
                }
                at = end;
                // `@use "x" with ($y: "z")`: only the first one is a sheet.
                if kind != "import" {
                    break;
                }
                continue;
            }
            if plain {
                at += 4;
                continue;
            }
            if src[at] != b',' && !src[at].is_ascii_whitespace() && self.out.imports.len() > first {
                let end = text[at..].find(',').map_or(text.len(), |n| at + n);
                let with = short(text[at..end].trim_start_matches(')'));
                if let Some(last) = self.out.imports.last_mut() {
                    last.with = with;
                }
                at = end;
                first = self.out.imports.len();
                continue;
            }
            at += 1;
        }
        if kind != "import"
            && let Some(last) = self.out.imports.last_mut()
        {
            last.with = short(&text[at..]);
        }
    }

    /// The variables that a value reads.
    fn reads_in(
        &mut self,
        begin: usize,
        text: &str,
        scope: usize,
        within: &str,
        defines: Option<usize>,
    ) {
        let src = text.as_bytes();
        // Names of properties to animate are written as they are.
        let named = matches!(within, "transition" | "transition-property" | "will-change");
        let mut at = 0;
        while at < src.len() {
            let interpolated = src[at..].starts_with(b"#{") || src[at..].starts_with(b"@{");
            if !interpolated && let Some((end, _)) = skip(src, at, self.dialect.slashes()) {
                // Less and SCSS put variables into strings.
                if self.dialect != Dialect::Css {
                    self.inside_string(begin + at, &text[at..end], scope, within, defines);
                }
                at = end;
                continue;
            }
            let before = at.checked_sub(1).map(|n| src[n]);
            let fresh = !before.is_some_and(|b| is_name(b) || b == b'\\');
            let mut name = None;
            if src[at..].starts_with(b"--") && fresh {
                let end = name_end(src, at);
                let asked = ["var(", "style(", "theme("]
                    .iter()
                    .any(|f| text[..at].trim_end().to_ascii_lowercase().ends_with(f));
                name = ((asked || named) && end > at + 2).then_some((at, end, None));
            } else if self.dialect == Dialect::Scss && src[at] == b'$' {
                let end = name_end(src, at + 1);
                let module = (before == Some(b'.')).then(|| {
                    let all = &text[..at - 1];
                    let from = all.bytes().rposition(|b| !is_name(b)).map_or(0, |n| n + 1);
                    all[from..].to_owned()
                });
                // `mixin($name: value)` gives a value to its own.
                let gives = text[end..].trim_start().starts_with(':') && within.starts_with('@');
                name = (end > at + 1 && !gives).then_some((at, end, module));
            } else if self.dialect == Dialect::Less
                && src[at] == b'@'
                && !(within.starts_with('@') && at == 0)
            {
                let from = at + 1 + usize::from(src.get(at + 1) == Some(&b'{'));
                let end = name_end(src, from);
                if end > from {
                    self.push_read(
                        begin + from - 1,
                        begin + end,
                        format!("@{}", &text[from..end]),
                        None,
                        None,
                        scope,
                        within,
                        defines,
                    );
                }
                at = end.max(at + 1);
                continue;
            }
            let Some((from, end, module)) = name else {
                at += 1;
                continue;
            };
            let fallback = text[end..].trim_start().strip_prefix(',').map(|rest| {
                let mut depth = 0_usize;
                let to = rest.bytes().position(|b| match b {
                    b'(' => {
                        depth += 1;
                        false
                    }
                    b')' if depth == 0 => true,
                    b')' => {
                        depth -= 1;
                        false
                    }
                    _ => false,
                });
                short(&rest[..to.unwrap_or(rest.len())])
            });
            let fallback = fallback.filter(|_| text[from..end].starts_with("--") && !named);
            self.push_read(
                begin + from,
                begin + end,
                text[from..end].into(),
                module,
                fallback,
                scope,
                within,
                defines,
            );
            at = end;
        }
    }

    fn inside_string(
        &mut self,
        begin: usize,
        text: &str,
        scope: usize,
        within: &str,
        defines: Option<usize>,
    ) {
        let open = match self.dialect {
            Dialect::Less => "@{",
            _ => "#{",
        };
        let mut at = 0;
        while let Some(n) = text[at..].find(open) {
            let from = at + n + 2;
            let to = text[from..].find('}').map_or(text.len(), |e| from + e);
            if self.dialect == Dialect::Less {
                let end = name_end(text.as_bytes(), from);
                if end > from {
                    self.push_read(
                        begin + from - 1,
                        begin + end,
                        format!("@{}", &text[from..end]),
                        None,
                        None,
                        scope,
                        within,
                        defines,
                    );
                }
            } else if !text[from..to].contains(['"', '\'']) {
                self.reads_in(begin + from, &text[from..to], scope, within, defines);
            }
            at = to;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_read(
        &mut self,
        from: usize,
        to: usize,
        name: String,
        module: Option<String>,
        fallback: Option<String>,
        scope: usize,
        within: &str,
        defines: Option<usize>,
    ) {
        if self.out.reads.len() >= MAX_KEPT {
            return self.stop("reads too many variables", from);
        }
        self.out.reads.push(Read {
            name,
            at: from..to,
            module,
            fallback,
            scope,
            within: short(within),
            defines,
        });
    }
}

/// The selectors of a list: split at commas outside of brackets and strings.
fn split(head: &str) -> Vec<&str> {
    let src = head.as_bytes();
    let (mut out, mut from, mut at, mut depth) = (Vec::new(), 0, 0, 0_usize);
    while at < src.len() {
        if let Some((end, _)) = skip(src, at, false) {
            at = end;
            continue;
        }
        match src[at] {
            b'\\' => at += 1,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(&head[from..at]);
                from = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    out.push(&head[from..]);
    out
}

/// The `<style>` blocks of a page or a component: where the text of each
/// is, its dialect, and whether it holds for this component only.
pub fn blocks(text: &str) -> Vec<(Range<usize>, Dialect, bool)> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(n) = lower[at..].find("<style") {
        let from = at + n + 6;
        let Some(end) = lower[from..].find('>').map(|e| from + e) else {
            break;
        };
        at = end + 1;
        let tag = &lower[from..end];
        if !tag.is_empty() && !tag.starts_with([' ', '\n', '\t', '\r']) {
            continue;
        }
        let Some(close) = lower[at..].find("</style").map(|e| at + e) else {
            break;
        };
        let lang = tag.split_once("lang=").map(|(_, l)| {
            l.trim_start_matches(['"', '\''])
                .split(['"', '\'', ' '])
                .next()
                .unwrap_or("")
        });
        let dialect = lang.map_or(Some(Dialect::Css), Dialect::of);
        if let Some(dialect) = dialect {
            let scoped = tag.contains("scoped") || tag.contains("module");
            out.push((at..close, dialect, scoped));
        }
        at = close;
    }
    out
}

#[cfg(test)]
mod tests;
