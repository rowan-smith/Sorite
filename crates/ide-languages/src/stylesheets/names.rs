//! Where pages and code name classes, variables and style sheets
//! (P4E-045): `class="…"`, `className={…}`, `:class`, `classList.add(…)`,
//! `clsx(…)`, `styles.card` of a CSS module, and `--x` in a string.
//!
//! It reads text, not a language: one reader for HTML, JSX, Vue, Razor,
//! templates and plain code. What it finds is a name at a place that is
//! for class names. A name that is made when the program runs is found as
//! its beginning, or not at all, and [`words`] is there so that nobody
//! takes "not found here" for "unused".

use std::ops::Range;

use super::{is_name, name_end};

/// Endings of the files that are read for names.
pub const PAGES: &[&str] = &[
    "html",
    "htm",
    "xhtml",
    "jsx",
    "tsx",
    "js",
    "mjs",
    "cjs",
    "ts",
    "mts",
    "cts",
    "vue",
    "svelte",
    "astro",
    "razor",
    "cshtml",
    "php",
    "erb",
    "twig",
    "liquid",
    "hbs",
    "handlebars",
    "ejs",
    "njk",
    "jinja",
    "jinja2",
    "j2",
    "pug",
    "haml",
    "mdx",
    "jsp",
    "ftl",
    "templ",
    "heex",
    "leex",
];

/// Most names that are kept of one file.
const MAX_KEPT: usize = 50_000;
/// Longest place for class names that is read.
const MAX_REGION: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub at: Range<usize>,
    /// The rest is known when the program runs: `btn-${size}`.
    pub begins: bool,
}

/// `--x` outside of a style sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub at: Range<usize>,
    /// It gets a value there.
    pub gives: bool,
}

/// A style sheet that is named, as `import "./x.css"` or `href="x.css"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub target: String,
    pub at: Range<usize>,
    /// `styles` of `import styles from "./x.module.css"`.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    pub classes: Vec<Named>,
    pub variables: Vec<Variable>,
    pub sheets: Vec<Loaded>,
    /// `styles.card`: index into `sheets`, and the name.
    pub members: Vec<(usize, Named)>,
}

const CALLS: &[&str] = &[
    "clsx",
    "cn",
    "cx",
    "classnames",
    "classNames",
    "classList.add",
    "classList.remove",
    "classList.toggle",
    "classList.contains",
    "classList.replace",
    "addClass",
    "removeClass",
    "toggleClass",
    "hasClass",
    "twMerge",
    "twJoin",
    "cva",
    "tv",
];
/// These take a selector.
const SELECTS: &[&str] = &["querySelector", "querySelectorAll", "closest", "matches"];

struct Reader<'a> {
    text: &'a str,
    src: &'a [u8],
    out: Names,
}

/// Read the names of one file.
pub fn read(text: &str) -> Names {
    let mut reader = Reader {
        text,
        src: text.as_bytes(),
        out: Names::default(),
    };
    reader.places();
    reader.variables();
    reader.sheets();
    reader.members();
    reader.out
}

/// Every whole word of a text that could be a class, for the question
/// whether a name is there at all.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    let rough = text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '<' | '>' | '=' | '{' | '}' | ';' | ','
            )
    });
    rough.flat_map(|part| {
        let plain = part.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_')));
        // `md:flex` is one name, and `styles.card` has two.
        let whole = part.contains([':', '/', '.', '[', '%']).then_some(part);
        whole.into_iter().chain(plain).filter(|w| !w.is_empty())
    })
}

fn is_word(b: u8) -> bool {
    is_name(b) || matches!(b, b':' | b'.' | b'[' | b']')
}

impl Reader<'_> {
    fn blank(&self, mut at: usize) -> usize {
        while self.src.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        at
    }

    fn give(&mut self, name: &str, at: Range<usize>, begins: bool) {
        let fits = !name.is_empty()
            && name.len() <= 200
            && !name.starts_with(['@', '$', '#', '(', ')', '?', '&', '|', '+', '!'])
            && name.bytes().any(|b| b.is_ascii_alphabetic() || b >= 0x80);
        if fits && self.out.classes.len() < MAX_KEPT {
            self.out.classes.push(Named {
                name: name.into(),
                at,
                begins,
            });
        }
    }

    /// Places that are for class names.
    fn places(&mut self) {
        let mut at = 0;
        while at < self.src.len() {
            if !is_word(self.src[at]) || at > 0 && is_word(self.src[at - 1]) {
                at += 1;
                continue;
            }
            let from = at;
            while at < self.src.len() && is_word(self.src[at]) {
                at += 1;
            }
            let word = &self.text[from..at];
            let next = self.blank(at);
            match self.src.get(next) {
                Some(b'(') => {
                    let end = self.closing(next);
                    if CALLS.iter().any(|c| word == *c || ends_as(word, c)) {
                        self.expression(next + 1, end);
                    } else if SELECTS.iter().any(|c| ends_as(word, c)) {
                        self.selector(next + 1, end);
                    }
                }
                Some(b'=') if self.src.get(next + 1) != Some(&b'=') => {
                    if let Some(name) = switched(word) {
                        let to = from + word.find(name).unwrap_or(0);
                        self.give(name, to..to + name.len(), false);
                    } else if is_place(word) {
                        let bound = word.starts_with([':', '[']) || word.starts_with("v-bind");
                        at = self.value(self.blank(next + 1), bound).max(at);
                    }
                }
                _ if word.ends_with(':') && is_place(word.trim_end_matches(':')) => {
                    at = self.value(next, false).max(at);
                }
                _ => {}
            }
        }
    }

    /// What stands after `class=`. Returns where it ends.
    fn value(&mut self, at: usize, bound: bool) -> usize {
        match self.src.get(at) {
            Some(q @ (b'"' | b'\'')) => {
                let end = self.quote_end(at + 1, *q);
                // `"btn-" + size`: the rest of the line belongs to it.
                if self.src.get(self.blank(end + 1)) == Some(&b'+') && !self.in_tag(at) {
                    let rest = &self.src[end..(end + 300).min(self.src.len())];
                    let more = rest.iter().position(|b| matches!(b, b'\n' | b';'));
                    let to = end + more.unwrap_or(rest.len());
                    self.expression(at, to);
                    return to;
                }
                match bound {
                    true => self.expression(at + 1, end),
                    false => self.plain(at + 1, end, false),
                }
                end + 1
            }
            Some(b'`') => {
                self.expression(at, self.template_end(at + 1) + 1);
                self.template_end(at + 1) + 1
            }
            Some(b'{') => {
                let end = self.closing(at);
                self.expression(at, end);
                end
            }
            Some(_) => {
                let rest = &self.src[at..(at + 300).min(self.src.len())];
                let end = rest.iter().position(|b| matches!(b, b'\n' | b';' | b'>'));
                let end = at + end.unwrap_or(rest.len());
                // `class=card` has no quotes; code has strings.
                let strings = self.src[at..end]
                    .iter()
                    .any(|b| matches!(b, b'"' | b'\'' | b'`'));
                let one = (at..end).find(|n| !(is_name(self.src[*n]))).unwrap_or(end);
                if strings {
                    self.expression(at, end);
                } else if matches!(self.src.get(one), Some(b'>' | b' ' | b'/')) && self.in_tag(at) {
                    let name = self.text[at..one].to_owned();
                    self.give(&name, at..one, false);
                }
                at
            }
            None => at,
        }
    }

    fn in_tag(&self, at: usize) -> bool {
        let from = at.saturating_sub(300);
        let back = self.src[from..at]
            .iter()
            .rev()
            .find(|b| matches!(b, b'<' | b'>'));
        back == Some(&b'<')
    }

    fn quote_end(&self, from: usize, quote: u8) -> usize {
        let to = (from + MAX_REGION).min(self.src.len());
        let mut at = from;
        while at < to && self.src[at] != quote {
            at += if self.src[at] == b'\\' { 2 } else { 1 };
        }
        at.min(to)
    }

    /// The end of a template whose text begins at `at`.
    fn template_end(&self, mut at: usize) -> usize {
        let to = (at + MAX_REGION).min(self.src.len());
        while at < to && self.src[at] != b'`' {
            if self.src[at..].starts_with(b"${") {
                at = self.closing(at + 1);
            }
            at += if self.src.get(at) == Some(&b'\\') {
                2
            } else {
                1
            };
        }
        at.min(to)
    }

    /// The bracket that closes the one at `from`.
    fn closing(&self, from: usize) -> usize {
        let to = (from + MAX_REGION).min(self.src.len());
        let (mut at, mut depth) = (from, 0_usize);
        while at < to {
            match self.src[at] {
                b'(' | b'{' | b'[' => depth += 1,
                b')' | b'}' | b']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return at;
                    }
                }
                q @ (b'"' | b'\'') => at = self.quote_end(at + 1, q),
                // Its holes are code again, which this does not need.
                b'`' => at = self.quote_end(at + 1, b'`'),
                _ => {}
            }
            at += 1;
        }
        to
    }

    /// Code: the strings in it and the keys of its objects.
    fn expression(&mut self, from: usize, to: usize) {
        let to = to.min(self.src.len());
        let mut at = from;
        while at < to {
            match self.src[at] {
                q @ (b'"' | b'\'') => {
                    let end = self.quote_end(at + 1, q).min(to);
                    let before = self.text[from..at].trim_end();
                    let compared = before.ends_with("==") || before.ends_with("!=");
                    // `x["key"]` is no name of a class.
                    let key = before.ends_with('[')
                        && before[..before.len() - 1].ends_with(|c: char| {
                            c.is_alphanumeric() || matches!(c, '_' | ')' | ']')
                        });
                    if !compared && !key {
                        self.plain(at + 1, end, true);
                    }
                    at = end;
                }
                b'`' => {
                    let end = self.template_end(at + 1).min(to);
                    self.plain(at + 1, end, true);
                    at = end;
                }
                b if is_name(b) && !b.is_ascii_digit() => {
                    let end = name_end(self.src, at).min(to);
                    let before = self.text[from..at].trim_end();
                    let after = self.blank(end);
                    let key = self.src.get(after) == Some(&b':')
                        && (before.ends_with(['{', ',']) || before.is_empty() && from > 0);
                    if key && before.ends_with(['{', ',']) {
                        let name = self.text[at..end].to_owned();
                        self.give(&name, at..end, false);
                    }
                    at = end - 1;
                }
                _ => {}
            }
            at += 1;
        }
    }

    /// Names with spaces between. Holes (`${…}`, `{{…}}`, `<%…%>`) are
    /// unknown, and so is the rest of a name that one of them goes on with.
    fn plain(&mut self, from: usize, to: usize, code: bool) {
        let (mut at, mut start) = (from, from);
        let mut after_hole = false;
        loop {
            let rest = &self.src[at.min(to)..to];
            let hole = [
                ("${", "}"),
                ("{{", "}}"),
                ("{%", "%}"),
                ("<%", "%>"),
                ("<?", "?>"),
                ("#{", "}"),
                ("@(", ")"),
            ]
            .iter()
            .find(|(open, _)| rest.starts_with(open.as_bytes()));
            let blank = rest.first().is_none_or(u8::is_ascii_whitespace);
            if !blank && hole.is_none() {
                at += 1;
                continue;
            }
            if start < at && !after_hole {
                let name = self.text[start..at].to_owned();
                // `"btn-" + size`
                let open = code && at == to && name.ends_with(['-', '_']);
                match name.split_once('@').filter(|(n, _)| !n.is_empty() && !code) {
                    Some((begin, _)) => self.give(begin, start..start + begin.len(), true),
                    None => self.give(&name, start..at, hole.is_some() || open),
                }
            }
            if let Some((open, close)) = hole {
                let inner = at + open.len();
                let end = match *open {
                    "${" | "#{" | "@(" => self.closing(inner - 1).min(to),
                    _ => self.text[inner..to].find(close).map_or(to, |n| inner + n),
                };
                if *open == "${" {
                    self.expression(inner, end);
                }
                at = (end + close.len()).min(to);
                start = at;
                after_hole = true;
                if at < to {
                    continue;
                }
            }
            if at >= to {
                return;
            }
            at += 1;
            start = at;
            after_hole = false;
        }
    }

    /// `.card > .title` in a string.
    fn selector(&mut self, from: usize, to: usize) {
        let Some(q @ (b'"' | b'\'' | b'`')) = self.src.get(from).copied() else {
            return;
        };
        let end = self.quote_end(from + 1, q).min(to);
        let mut at = from + 1;
        while at < end {
            if self.src[at] == b'.' {
                let stop = name_end(self.src, at + 1).min(end);
                let name = self.text[at + 1..stop].replace('\\', "");
                self.give(&name, at + 1..stop, self.src[stop..].starts_with(b"${"));
                at = stop;
            } else {
                at += 1;
            }
        }
    }

    fn variables(&mut self) {
        let mut at = 0;
        while let Some(n) = self.text[at..].find("--") {
            let from = at + n;
            let end = name_end(self.src, from);
            at = end.max(from + 2);
            let letter = self
                .src
                .get(from + 2)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_');
            let Some(before) = from.checked_sub(1).map(|n| self.src[n]) else {
                continue;
            };
            if !letter || is_name(before) {
                continue;
            }
            let after = self
                .blank(end + usize::from(matches!(self.src.get(end), Some(b'"' | b'\'' | b'`'))));
            let sign = self.src.get(after);
            let quoted = matches!(before, b'"' | b'\'' | b'`' | b'(' | b'[');
            let listed = sign == Some(&b':') && self.text[..from].trim_end().ends_with(';');
            if (quoted || listed) && self.out.variables.len() < MAX_KEPT {
                let set = self.text[..from - 1].trim_end().ends_with("setProperty(");
                self.out.variables.push(Variable {
                    name: self.text[from..end].into(),
                    at: from..end,
                    gives: sign == Some(&b':') || set,
                });
            }
        }
    }

    fn sheets(&mut self) {
        for (n, ending) in self.endings() {
            let end = n + ending;
            let line = self.text[..n].rfind('\n').map_or(0, |n| n + 1);
            let Some(open) = self.text[line..n].rfind(['"', '\'', '`', '(']) else {
                continue;
            };
            let from = line + open + 1;
            if self.text[from..end].contains([' ', '<', '>', '$', '{']) {
                continue;
            }
            let before = self.text[..from - 1].trim_end();
            let name = before.strip_suffix("from").and_then(|b| {
                let b = b.trim_end();
                let from = b.bytes().rposition(|c| !is_name(c)).map_or(0, |n| n + 1);
                let lead = b[..from].trim_end();
                (lead.ends_with("import") || lead.ends_with("as")).then(|| b[from..].to_owned())
            });
            self.out.sheets.push(Loaded {
                target: self.text[from..end].into(),
                at: from..end,
                name: name.filter(|n| !n.is_empty()),
            });
            if self.out.sheets.len() >= 1_000 {
                break;
            }
        }
    }

    /// Where `.css` and the like end a name.
    fn endings(&self) -> Vec<(usize, usize)> {
        let mut all = Vec::new();
        for ending in [".css", ".scss", ".less"] {
            for (n, _) in self.text.match_indices(ending) {
                let next = self.src.get(n + ending.len());
                if next.is_none_or(|b| matches!(b, b'"' | b'\'' | b'`' | b'?' | b')')) {
                    all.push((n, ending.len()));
                }
            }
        }
        all.sort_unstable();
        all
    }

    fn members(&mut self) {
        let names: Vec<(usize, String)> = (self.out.sheets.iter().enumerate())
            .filter_map(|(n, s)| Some((n, s.name.clone()?)))
            .collect();
        for (sheet, name) in names {
            for (at, _) in self.text.match_indices(&name) {
                let end = at + name.len();
                let free = at == 0 || !(is_name(self.src[at - 1]) || self.src[at - 1] == b'.');
                if !free || self.out.members.len() >= MAX_KEPT {
                    continue;
                }
                let end = end + usize::from(self.src.get(end) == Some(&b'?'));
                let rest = &self.text[end..];
                let (from, to) = if rest.starts_with('.') && !rest.starts_with(".[") {
                    (end + 1, name_end(self.src, end + 1))
                } else if let Some(q) = ["['", "[\"", "[`", ".['", ".[\""]
                    .iter()
                    .find(|q| rest.starts_with(**q))
                {
                    let from = end + q.len();
                    (from, self.quote_end(from, q.as_bytes()[q.len() - 1]))
                } else {
                    continue;
                };
                let whole = &self.text[from..to];
                let begin = whole.split("${").next().unwrap_or(whole);
                if !begin.is_empty() {
                    let named = Named {
                        name: begin.into(),
                        at: from..from + begin.len(),
                        begins: begin.len() < whole.len(),
                    };
                    self.out.members.push((sheet, named));
                }
            }
        }
    }
}

fn ends_as(word: &str, name: &str) -> bool {
    word.strip_suffix(name).is_some_and(|b| b.ends_with('.'))
}

/// Whether `word` names a place for classes: `class`, `:class`,
/// `activeClassName`.
fn is_place(word: &str) -> bool {
    let word = word.trim_end_matches(']').to_ascii_lowercase();
    ["class", "classname", "classnames", "classes", "class:list"]
        .iter()
        .any(|p| word.ends_with(p))
}

/// The class of `class:open={…}` and `[class.open]="…"`.
fn switched(word: &str) -> Option<&str> {
    let name = match word.strip_prefix("class:") {
        Some(name) => name,
        None => word.strip_prefix("[class.")?.strip_suffix(']')?,
    };
    (name != "list").then_some(name)
}
