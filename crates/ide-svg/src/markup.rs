//! An `<svg>` as web pages and components write it, as a document that
//! [`crate::Icon::parse`] can check.
//!
//! Pages leave the namespace out; JSX writes `strokeWidth={2}`, `className`
//! and `{...props}`. Nothing is computed: what a program decides is left
//! out where it does not change the drawing, and refuses it elsewhere.

use crate::{MAX_BYTES, Refusal};

const NAMESPACE: &str = " xmlns=\"http://www.w3.org/2000/svg\"";

/// Names that JSX writes another way.
const NAMES: &[(&str, &str)] = &[
    ("clipPath", "clip-path"),
    ("clipRule", "clip-rule"),
    ("fillOpacity", "fill-opacity"),
    ("fillRule", "fill-rule"),
    ("shapeRendering", "shape-rendering"),
    ("stopColor", "stop-color"),
    ("stopOpacity", "stop-opacity"),
    ("strokeDasharray", "stroke-dasharray"),
    ("strokeDashoffset", "stroke-dashoffset"),
    ("strokeLinecap", "stroke-linecap"),
    ("strokeLinejoin", "stroke-linejoin"),
    ("strokeMiterlimit", "stroke-miterlimit"),
    ("strokeOpacity", "stroke-opacity"),
    ("strokeWidth", "stroke-width"),
    ("vectorEffect", "vector-effect"),
    ("xlinkHref", "href"),
    ("xlink:href", "href"),
];

/// The element that `text` begins with, `<svg …>` to its `</svg>`, and how
/// many bytes of `text` it takes.
pub fn element(text: &str) -> Result<(String, usize), Refusal> {
    let mut r = Reader { text, at: 0 };
    let mut out = String::new();
    let mut open: Vec<&str> = Vec::new();
    loop {
        if r.at > MAX_BYTES || out.len() > MAX_BYTES {
            return Err(Refusal::new(format!(
                "larger than {} KiB",
                MAX_BYTES / 1024
            )));
        }
        let rest = r.rest();
        if let Some(comment) = rest.strip_prefix("<!--") {
            let end = comment.find("-->").ok_or_else(unfinished)?;
            r.at += 4 + end + 3;
        } else if let Some(comment) = rest.strip_prefix("{/*") {
            let end = comment.find("*/}").ok_or_else(unfinished)?;
            r.at += 3 + end + 3;
        } else if let Some(close) = rest.strip_prefix("</") {
            let end = close.find('>').ok_or_else(unfinished)?;
            let name = close[..end].trim();
            if open.pop() != Some(name) {
                return Err(Refusal::new("has elements that do not fit together"));
            }
            out.push_str(&rest[..2 + end + 1]);
            r.at += 2 + end + 1;
        } else if rest.starts_with('<') {
            let name = r.start(&mut out, open.is_empty())?;
            if let Some(name) = name {
                open.push(name);
            }
        } else {
            let end = rest.find(['<', '{']).ok_or_else(unfinished)?;
            if rest[end..].starts_with('{') && !rest[end..].starts_with("{/*") {
                return Err(Refusal::new("has parts that a program decides"));
            }
            out.push_str(&rest[..end]);
            r.at += end;
            if end == 0 {
                continue;
            }
        }
        if open.is_empty() {
            return Ok((out, r.at));
        }
    }
}

fn unfinished() -> Refusal {
    Refusal::new("is not finished")
}

/// The value of an attribute.
enum Value<'a> {
    Text(&'a str),
    /// What a program decides.
    Computed,
    /// None is written.
    Bare,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn blanks(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }

    /// One start tag; its name when it stays open.
    fn start(&mut self, out: &mut String, root: bool) -> Result<Option<&'a str>, Refusal> {
        self.at += 1;
        let rest = self.rest();
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))
            .ok_or_else(unfinished)?;
        let name = &rest[..end];
        if name.is_empty() {
            return Err(Refusal::new("has an element without a name"));
        }
        self.at += end;
        out.push('<');
        out.push_str(name);
        let mut namespace = false;
        loop {
            self.blanks();
            let rest = self.rest();
            if rest.starts_with("/>") || rest.starts_with('>') {
                if root && !namespace {
                    out.push_str(NAMESPACE);
                }
                let closed = rest.starts_with('/');
                let end = if closed { "/>" } else { ">" };
                out.push_str(end);
                self.at += end.len();
                return Ok((!closed).then_some(name));
            }
            if rest.starts_with('{') {
                // `{...props}`: what it adds is unknown, and comes from
                // whoever uses the component.
                self.braces()?;
                if !root {
                    return Err(Refusal::new("has parts that a program decides"));
                }
                continue;
            }
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '{' | '<'))
                .ok_or_else(unfinished)?;
            if end == 0 {
                return Err(Refusal::new("is not well-formed"));
            }
            let key = &rest[..end];
            self.at += end;
            let value = self.value()?;
            namespace |= key == "xmlns";
            write(out, root, key, &value)?;
        }
    }

    fn value(&mut self) -> Result<Value<'a>, Refusal> {
        let before = self.at;
        self.blanks();
        if !self.rest().starts_with('=') {
            self.at = before;
            return Ok(Value::Bare);
        }
        self.at += 1;
        self.blanks();
        let rest = self.rest();
        match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let end = rest[1..].find(quote).ok_or_else(unfinished)?;
                self.at += end + 2;
                Ok(Value::Text(&rest[1..=end]))
            }
            Some('{') => {
                let inner = self.braces()?.trim();
                let plain = |s: &str| !s.contains(['"', '\'', '`', '\\', '$']);
                let quoted = ['"', '\'', '`'].iter().find_map(|q| {
                    let s = inner.strip_prefix(*q)?.strip_suffix(*q)?;
                    plain(s).then_some(s)
                });
                Ok(match quoted {
                    Some(text) => Value::Text(text),
                    None if inner.parse::<f64>().is_ok_and(f64::is_finite) => Value::Text(inner),
                    None => Value::Computed,
                })
            }
            _ => {
                let end = rest
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .ok_or_else(unfinished)?;
                self.at += end;
                Ok(Value::Text(&rest[..end]))
            }
        }
    }

    /// What stands between `{` and its `}`.
    fn braces(&mut self) -> Result<&'a str, Refusal> {
        let rest = self.rest();
        let (mut depth, mut quote) = (0_usize, None);
        for (i, c) in rest.char_indices() {
            match (quote, c) {
                (Some(q), _) if q == c => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'' | '`') => quote = Some(c),
                (None, '{') => depth += 1,
                (None, '}') => {
                    depth -= 1;
                    if depth == 0 {
                        self.at += i + 1;
                        return Ok(&rest[1..i]);
                    }
                }
                _ => {}
            }
        }
        Err(unfinished())
    }
}

/// Whether an attribute says nothing about how the drawing looks.
fn silent(root: bool, key: &str) -> bool {
    matches!(key, "className" | "class" | "key" | "ref" | "tabIndex" | "tabindex" | "xmlSpace")
        // Listeners, in every way pages and components write them.
        || key.starts_with("on")
        || key.starts_with(['@', ':', '#', '['])
            && matches!(key.trim_start_matches(':'), "class" | "key" | "ref")
        || key.starts_with('@')
        || key.starts_with("on:")
        || key.starts_with("aria")
        || key.starts_with("data-")
        || key == "xmlnsXlink"
        // The size in the page; the drawing keeps its box.
        || root && matches!(key, "style" | ":width" | ":height" | ":style" | ":size" | "size")
}

fn write(out: &mut String, root: bool, key: &str, value: &Value<'_>) -> Result<(), Refusal> {
    if silent(root, key) {
        return Ok(());
    }
    let name = NAMES
        .iter()
        .find(|(jsx, _)| *jsx == key)
        .map_or(key, |(_, name)| *name);
    let value = match value {
        Value::Text(text) => text,
        Value::Bare => return Ok(()),
        // Its size, and the colour it takes from around it.
        Value::Computed if root && matches!(name, "width" | "height" | "id" | "role") => {
            return Ok(());
        }
        Value::Computed if matches!(name, "fill" | "stroke" | "color") => "currentColor",
        Value::Computed => return Err(Refusal::new("has parts that a program decides")),
    };
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(())
}
