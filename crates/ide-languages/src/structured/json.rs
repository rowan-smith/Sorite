//! JSON and JSON with comments. A hand-written, bounded recursive-descent
//! parser over bytes: nesting is limited by [`Limits::max_depth`], so the
//! stack stays small, and the first syntax error ends the parse (the tree
//! built so far is kept for outline and completion).

use super::{Analysis, Builder, CharOffsets, Key, Kind, Limits, Node, Severity};

pub(super) fn parse(text: &str, jsonc: bool, limits: Limits) -> Analysis {
    let offsets = CharOffsets::new(text);
    let mut p = Parser {
        s: text.as_bytes(),
        text,
        i: 0,
        jsonc,
        out: Builder::new(limits),
        offsets: &offsets,
    };
    // A leading byte order mark is not part of the value.
    if text.starts_with('\u{feff}') {
        p.i = 3;
    }
    let _ = p.document();
    let mut out = p.out;
    out.duplicate_keys(Severity::Warning, &[]);
    out.analysis
}

struct Parser<'a> {
    s: &'a [u8],
    text: &'a str,
    i: usize,
    jsonc: bool,
    out: Builder,
    offsets: &'a CharOffsets<'a>,
}

/// The parse stopped (the problem is already recorded).
struct Stop;

impl Parser<'_> {
    fn chars(&self, from: usize, to: usize) -> std::ops::Range<usize> {
        self.offsets.range(from..to)
    }

    fn error(&mut self, from: usize, to: usize, message: impl Into<String>) -> Stop {
        let range = self.chars(from, to.max(from));
        self.out
            .problem(range, Severity::Error, message.into(), "syntax");
        Stop
    }

    fn found(&self) -> String {
        match self.text[self.i.min(self.text.len())..].chars().next() {
            Some(c) => format!("`{c}`"),
            None => "the end of the file".into(),
        }
    }

    fn document(&mut self) -> Result<(), Stop> {
        self.ws()?;
        if self.i >= self.s.len() {
            // An empty file is reported by schema checks, not as a syntax
            // error, so a new file is not red while it is being written.
            return Ok(());
        }
        self.value(0, None, None)?;
        self.ws()?;
        if self.i < self.s.len() {
            let at = self.i;
            return Err(self.error(
                at,
                at + 1,
                format!("Expected the end of the file, found {}", self.found()),
            ));
        }
        Ok(())
    }

    /// Skip whitespace and (in JSONC, or reported in JSON) comments.
    fn ws(&mut self) -> Result<(), Stop> {
        loop {
            while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
                self.i += 1;
            }
            if self.i + 1 < self.s.len() && self.s[self.i] == b'/' {
                let start = self.i;
                match self.s[self.i + 1] {
                    b'/' => {
                        while self.i < self.s.len() && self.s[self.i] != b'\n' {
                            self.i += 1;
                        }
                    }
                    b'*' => {
                        self.i += 2;
                        loop {
                            if self.i + 1 >= self.s.len() {
                                self.i = self.s.len();
                                return Err(self.error(start, start + 2, "Unterminated comment"));
                            }
                            if self.s[self.i] == b'*' && self.s[self.i + 1] == b'/' {
                                self.i += 2;
                                break;
                            }
                            self.i += 1;
                        }
                    }
                    _ => return Ok(()),
                }
                if !self.jsonc {
                    let range = self.chars(start, self.i);
                    self.out.problem(
                        range,
                        Severity::Error,
                        "Comments are not allowed in JSON (use JSON with Comments for this file)"
                            .into(),
                        "comment",
                    );
                }
                continue;
            }
            return Ok(());
        }
    }

    fn value(
        &mut self,
        depth: usize,
        key: Option<Key>,
        parent: Option<usize>,
    ) -> Result<Option<usize>, Stop> {
        let start = self.i;
        let Some(&b) = self.s.get(self.i) else {
            return Err(self.error(start, start, "Expected a value, found the end of the file"));
        };
        match b {
            b'{' | b'[' => {
                if depth >= self.out.limits.max_depth {
                    let max = self.out.limits.max_depth;
                    return Err(self.error(
                        start,
                        start + 1,
                        format!("Nested more than {max} levels deep: checks stop here"),
                    ));
                }
                let kind = if b == b'{' { Kind::Object } else { Kind::Array };
                let mut node = Node::new(kind, self.chars(start, start + 1));
                node.key = key;
                let id = self.out.push(node, parent);
                self.i += 1;
                let result = if kind == Kind::Object {
                    self.object(depth, id)
                } else {
                    self.array(depth, id)
                };
                if let Some(id) = id {
                    let end = self.offsets.char(self.i);
                    self.out.analysis.nodes[id].range.end = end;
                }
                result.map(|()| id)
            }
            b'"' => {
                let value = self.string()?;
                let mut node = Node::new(Kind::String, self.chars(start, self.i));
                node.key = key;
                node.value = Some(value);
                Ok(self.out.push(node, parent))
            }
            b'-' | b'0'..=b'9' => {
                let kind = self.number()?;
                let mut node = Node::new(kind, self.chars(start, self.i));
                node.key = key;
                node.value = Some(self.text[start..self.i].to_owned());
                Ok(self.out.push(node, parent))
            }
            _ => {
                for (word, kind) in [
                    ("true", Kind::Bool),
                    ("false", Kind::Bool),
                    ("null", Kind::Null),
                ] {
                    if self.s[self.i..].starts_with(word.as_bytes()) {
                        self.i += word.len();
                        let mut node = Node::new(kind, self.chars(start, self.i));
                        node.key = key;
                        node.value = Some(word.to_owned());
                        return Ok(self.out.push(node, parent));
                    }
                }
                Err(self.error(
                    start,
                    start + 1,
                    format!("Expected a value, found {}", self.found()),
                ))
            }
        }
    }

    fn object(&mut self, depth: usize, id: Option<usize>) -> Result<(), Stop> {
        let mut first = true;
        loop {
            self.ws()?;
            match self.s.get(self.i) {
                Some(b'}') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(b'"') => {}
                _ => {
                    let at = self.i;
                    let wanted = if first { "a key or `}`" } else { "a key" };
                    return Err(self.error(
                        at,
                        at + 1,
                        format!("Expected {wanted}, found {}", self.found()),
                    ));
                }
            }
            first = false;
            let key_start = self.i;
            let name = self.string()?;
            let key = Key {
                name,
                range: self.chars(key_start, self.i),
            };
            self.ws()?;
            if self.s.get(self.i) != Some(&b':') {
                let at = self.i;
                return Err(self.error(
                    at,
                    at + 1,
                    format!("Expected `:`, found {}", self.found()),
                ));
            }
            self.i += 1;
            self.ws()?;
            self.value(depth + 1, Some(key), id)?;
            self.ws()?;
            match self.s.get(self.i) {
                Some(b',') => {
                    let comma = self.i;
                    self.i += 1;
                    self.ws()?;
                    if self.s.get(self.i) == Some(&b'}') {
                        self.trailing_comma(comma);
                    }
                }
                Some(b'}') => {}
                _ => {
                    let at = self.i;
                    return Err(self.error(
                        at,
                        at + 1,
                        format!("Expected `,` or `}}`, found {}", self.found()),
                    ));
                }
            }
        }
    }

    fn array(&mut self, depth: usize, id: Option<usize>) -> Result<(), Stop> {
        let mut first = true;
        loop {
            self.ws()?;
            if self.s.get(self.i) == Some(&b']') {
                self.i += 1;
                return Ok(());
            }
            if !first && self.s.get(self.i).is_none() {
                let at = self.i;
                return Err(self.error(at, at, "Expected `]`, found the end of the file"));
            }
            first = false;
            self.value(depth + 1, None, id)?;
            self.ws()?;
            match self.s.get(self.i) {
                Some(b',') => {
                    let comma = self.i;
                    self.i += 1;
                    self.ws()?;
                    if self.s.get(self.i) == Some(&b']') {
                        self.trailing_comma(comma);
                    }
                }
                Some(b']') => {}
                _ => {
                    let at = self.i;
                    return Err(self.error(
                        at,
                        at + 1,
                        format!("Expected `,` or `]`, found {}", self.found()),
                    ));
                }
            }
        }
    }

    fn trailing_comma(&mut self, at: usize) {
        if !self.jsonc {
            let range = self.chars(at, at + 1);
            self.out.problem(
                range,
                Severity::Error,
                "Trailing commas are not allowed in JSON".into(),
                "trailing-comma",
            );
        }
    }

    /// A string starting at `"`; returns its decoded text (bounded).
    fn string(&mut self) -> Result<String, Stop> {
        let start = self.i;
        self.i += 1;
        let max = self.out.limits.max_scalar;
        let mut out = String::new();
        let mut kept = 0usize;
        loop {
            let Some(&b) = self.s.get(self.i) else {
                return Err(self.error(start, self.i, "Unterminated string"));
            };
            match b {
                b'"' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'\n' | b'\r' => {
                    return Err(self.error(
                        start,
                        self.i,
                        "Unterminated string (line breaks must be written `\\n`)",
                    ));
                }
                0..=0x1f => {
                    let at = self.i;
                    return Err(self.error(
                        at,
                        at + 1,
                        "Control characters must be escaped in strings",
                    ));
                }
                b'\\' => {
                    let at = self.i;
                    let c = match self.s.get(self.i + 1) {
                        Some(b'"') => '"',
                        Some(b'\\') => '\\',
                        Some(b'/') => '/',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => {
                            let hex = self.text.get(self.i + 2..self.i + 6).unwrap_or("");
                            let Ok(code) = u32::from_str_radix(hex, 16)
                                .map_err(|_| ())
                                .and_then(|c| if hex.len() == 4 { Ok(c) } else { Err(()) })
                            else {
                                return Err(self.error(
                                    at,
                                    (at + 6).min(self.s.len()),
                                    "Invalid `\\u` escape",
                                ));
                            };
                            self.i += 4;
                            char::from_u32(code).unwrap_or('\u{fffd}')
                        }
                        _ => {
                            return Err(self.error(
                                at,
                                (at + 2).min(self.s.len()),
                                "Invalid escape",
                            ));
                        }
                    };
                    self.i += 2;
                    if kept < max {
                        out.push(c);
                        kept += 1;
                    }
                }
                _ => {
                    let c = self.text[self.i..].chars().next().expect("in bounds");
                    self.i += c.len_utf8();
                    if kept < max {
                        out.push(c);
                        kept += 1;
                    }
                }
            }
        }
    }

    fn number(&mut self) -> Result<Kind, Stop> {
        let start = self.i;
        let digits = |p: &mut Self| {
            let from = p.i;
            while p.s.get(p.i).is_some_and(u8::is_ascii_digit) {
                p.i += 1;
            }
            p.i - from
        };
        if self.s[self.i] == b'-' {
            self.i += 1;
        }
        let int_start = self.i;
        let n = digits(self);
        if n == 0 {
            return Err(self.error(start, self.i + 1, "Invalid number"));
        }
        if n > 1 && self.s[int_start] == b'0' {
            return Err(self.error(start, self.i, "Numbers cannot start with 0"));
        }
        let mut kind = Kind::Integer;
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            if digits(self) == 0 {
                return Err(self.error(start, self.i, "Expected digits after `.`"));
            }
            kind = Kind::Float;
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if digits(self) == 0 {
                return Err(self.error(start, self.i, "Expected digits in the exponent"));
            }
            kind = Kind::Float;
        }
        Ok(kind)
    }
}
