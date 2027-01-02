//! Reads the elements of HTML and of templates that look like it (P4E-046).
//! It builds no document as a browser does; it says what is written, and
//! what a part of a template can put there is not known.

use std::ops::Range;

use ide_language_api::markup::{
    Attribute, Content, Element, MAX_ELEMENTS, Markup, MarkupReader, Value,
};

#[derive(Debug)]
pub struct Html;

const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
const RAW: [&str; 6] = ["script", "style", "textarea", "title", "xmp", "iframe"];
const MAX_DEPTH: usize = 400;

/// What ends by itself when `next` begins.
fn ends_before(open: &str, next: &str) -> bool {
    const BLOCKS: [&str; 24] = [
        "address",
        "article",
        "aside",
        "blockquote",
        "div",
        "dl",
        "fieldset",
        "footer",
        "form",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hr",
        "main",
        "nav",
        "ol",
        "p",
        "pre",
        "section",
        "ul",
    ];
    match open {
        "li" => next == "li",
        "dt" | "dd" => matches!(next, "dt" | "dd"),
        "option" => matches!(next, "option" | "optgroup"),
        "tr" => matches!(next, "tr" | "tbody" | "tfoot"),
        "td" | "th" => matches!(next, "td" | "th" | "tr" | "tbody" | "tfoot"),
        "p" => BLOCKS.contains(&next) || matches!(next, "table" | "figure" | "details"),
        "head" => next == "body",
        _ => false,
    }
}

impl MarkupReader for Html {
    fn extensions(&self) -> &'static [&'static str] {
        &["html", "htm", "xhtml", "vue", "svelte"]
    }

    fn read(&self, rel: &str, text: &str) -> Option<Markup> {
        let ending = rel.rsplit_once('.')?.1.to_ascii_lowercase();
        let mut read = Reading {
            text,
            braces: ending == "svelte",
            open: Vec::new(),
            out: Markup {
                complete: true,
                ..Markup::default()
            },
        };
        read.all(ending == "vue");
        if ending == "vue" {
            read.passed_on();
        }
        let first = |name: &str| read.out.elements.iter().any(|e| e.name == name);
        read.out.page = ending != "vue" && ending != "svelte" && first("html");
        Some(read.out)
    }
}

struct Reading<'a> {
    text: &'a str,
    /// `{…}` is an expression, as in Svelte.
    braces: bool,
    open: Vec<usize>,
    out: Markup,
}

/// `{{ … }}`, `<% … %>` and the like: something is put there.
fn is_template(text: &str) -> bool {
    ["{{", "{%", "<%", "<?", "${"]
        .iter()
        .any(|s| text.contains(s))
}

/// The commonest names of characters. Another one stays as it is written,
/// which is enough to tell text from no text.
fn plain(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    [
        ("&nbsp;", "\u{a0}"),
        ("&#160;", "\u{a0}"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(text.to_owned(), |text, (name, c)| text.replace(name, c))
}

impl<'a> Reading<'a> {
    fn rest(&self, at: usize) -> &'a str {
        self.text.get(at..).unwrap_or("")
    }

    fn put(&mut self, content: Content) {
        if let Some(parent) = self.open.last() {
            self.out.elements[*parent].content.push(content);
        }
    }

    /// The outermost element of a component of Vue gets what is written on
    /// the component where it is used.
    fn passed_on(&mut self) {
        let outermost: Vec<usize> = (self.out.elements.iter().enumerate())
            .filter(|(_, e)| {
                e.parent
                    .is_some_and(|p| self.out.elements[p].parent.is_none())
            })
            .map(|(n, _)| n)
            .collect();
        for n in outermost {
            self.out.elements[n].outermost = true;
        }
    }

    fn all(&mut self, template_only: bool) {
        let mut at = 0;
        while at < self.text.len() {
            if self.out.elements.len() >= MAX_ELEMENTS {
                self.out.complete = false;
                return;
            }
            let rest = self.rest(at);
            let next = if let Some(inner) = rest.strip_prefix("<!--") {
                let end = inner.find("-->").unwrap_or(inner.len());
                let said = inner[..end].trim().to_owned();
                let to = (at + 4 + end + 3).min(self.text.len());
                self.out.comments.push((at..to, said));
                to
            } else if let Some(end) = ["<%", "<?"]
                .iter()
                .find(|s| rest.starts_with(**s))
                .map(|s| if *s == "<%" { "%>" } else { "?>" })
            {
                // The declaration of XML puts nothing there.
                if !rest.starts_with("<?xml") {
                    self.put(Content::Unknown);
                }
                rest.find(end).map_or(self.text.len(), |n| at + n + 2)
            } else if rest.starts_with("<!") {
                rest.find('>').map_or(self.text.len(), |n| at + n + 1)
            } else if rest.starts_with("</") {
                let end = rest.find('>').map_or(self.text.len(), |n| at + n + 1);
                let name = self.text[at + 2..end].trim_end_matches('>').trim();
                self.close(name);
                end
            } else if rest.starts_with('<')
                && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic())
            {
                self.start(at, template_only)
            } else {
                let begin = usize::from(rest.starts_with('<'));
                let end = rest[begin..].find('<').map_or(rest.len(), |n| n + begin);
                self.words(at..at + end);
                at + end
            };
            at = next.max(at + 1);
            while !self.text.is_char_boundary(at) {
                at += 1;
            }
        }
    }

    fn words(&mut self, at: Range<usize>) {
        let said = &self.text[at.clone()];
        if plain(said).trim().is_empty() {
            return;
        }
        let unknown = is_template(said) || self.braces && said.contains('{');
        // Text beside what is put there is text all the same.
        let begin = said.find(['{', '$']).unwrap_or(said.len());
        if !unknown || !said[..begin].trim().is_empty() {
            self.put(Content::Text(at));
        }
        if unknown {
            self.put(Content::Unknown);
        }
    }

    fn close(&mut self, name: &str) {
        let found = self.open.iter().rposition(|n| {
            let open = &self.out.elements[*n].name;
            open.eq_ignore_ascii_case(name)
        });
        if let Some(found) = found {
            self.open.truncate(found);
        }
    }

    /// Read a start tag, and what belongs to it without being read as
    /// elements. Returns where to go on.
    fn start(&mut self, at: usize, template_only: bool) -> usize {
        let bytes = self.text.as_bytes();
        let ends = |b: u8| b.is_ascii_whitespace() || matches!(b, b'>' | b'/');
        let mut to = at + 1;
        while to < bytes.len() && !ends(bytes[to]) {
            to += 1;
        }
        let written = &self.text[at + 1..to];
        let lower = written.to_ascii_lowercase();
        // A name with a capital letter is a component in a template.
        let component = written.contains(['-', '.', ':'])
            || self.braces && written.starts_with(|c: char| c.is_ascii_uppercase())
            || template_only && written.starts_with(|c: char| c.is_ascii_uppercase())
            || matches!(lower.as_str(), "slot" | "component");
        let mut element = Element {
            name: if component { written.into() } else { lower },
            component,
            name_at: at + 1..to,
            ..Element::default()
        };
        let mut itself = false;
        loop {
            while to < bytes.len() && (bytes[to].is_ascii_whitespace() || bytes[to] == b'/') {
                itself = bytes[to] == b'/';
                to += 1;
            }
            if to >= bytes.len() {
                break;
            }
            if bytes[to] == b'>' {
                to += 1;
                break;
            }
            itself = false;
            to = self.attribute(to, &mut element);
        }
        element.at = at..to;
        while let Some(open) = self.open.last()
            && ends_before(&self.out.elements[*open].name, &element.name)
        {
            self.open.pop();
        }
        // Of a file of Vue only the template is markup.
        if template_only && self.open.is_empty() && element.name != "template" {
            let end = format!("</{}", element.name);
            return self.find(to, &end).unwrap_or(self.text.len());
        }
        element.parent = self.open.last().copied();
        let index = self.out.elements.len();
        let name = element.name.clone();
        self.out.elements.push(element);
        self.put(Content::Element(index));
        if VOID.contains(&name.as_str()) || itself && (component || self.foreign()) {
            return to;
        }
        if RAW.contains(&name.as_str()) {
            let end = self
                .find(to, &format!("</{name}"))
                .unwrap_or(self.text.len());
            if matches!(name.as_str(), "title" | "textarea") {
                self.open.push(index);
                self.words(to..end);
                self.open.pop();
            }
            return self
                .rest(end)
                .find('>')
                .map_or(self.text.len(), |n| end + n + 1);
        }
        if self.open.len() < MAX_DEPTH {
            self.open.push(index);
        } else {
            self.out.complete = false;
        }
        to
    }

    /// Whether what was just read stands in a drawing, where `/>` ends an
    /// element.
    fn foreign(&self) -> bool {
        let inside = |n: &usize| matches!(self.out.elements[*n].name.as_str(), "svg" | "math");
        self.braces
            || self.open.iter().any(inside)
            || self.out.elements.last().is_some_and(|e| e.name == "svg")
    }

    /// Find without regard to capital letters.
    fn find(&self, from: usize, what: &str) -> Option<usize> {
        let rest = self.rest(from).as_bytes();
        (rest.windows(what.len()))
            .position(|w| w.eq_ignore_ascii_case(what.as_bytes()))
            .map(|n| from + n)
    }

    fn attribute(&self, at: usize, element: &mut Element) -> usize {
        let bytes = self.text.as_bytes();
        let rest = self.rest(at);
        // Something that a template puts there can be an attribute.
        for (begin, end) in [("{{", "}}"), ("{%", "%}"), ("<%", "%>"), ("<?", "?>")] {
            if rest.starts_with(begin) {
                element.spread = true;
                return rest.find(end).map_or(self.text.len(), |n| at + n + 2);
            }
        }
        if rest.starts_with('{') && self.braces {
            let end = self.closing(at);
            let said = self.text[at + 1..end].trim_end_matches('}').trim();
            if said.starts_with("...") {
                element.spread = true;
            } else if !said.starts_with('@') {
                element.attributes.push(Attribute {
                    name: said.to_ascii_lowercase(),
                    value: Value::Unknown,
                    at: at..end,
                    value_at: None,
                });
            }
            return end;
        }
        let mut to = at;
        while to < bytes.len()
            && !bytes[to].is_ascii_whitespace()
            && !matches!(bytes[to], b'=' | b'>')
            && !(bytes[to] == b'/' && bytes.get(to + 1) == Some(&b'>'))
        {
            to += 1;
        }
        // A sign that begins no name, such as a lone `=`.
        if to == at {
            to += 1;
        }
        while !self.text.is_char_boundary(to) {
            to += 1;
        }
        let name_at = at..to;
        let written = &self.text[name_at.clone()];
        let mut next = to;
        while next < bytes.len() && bytes[next].is_ascii_whitespace() {
            next += 1;
        }
        let mut value = Value::Bare;
        let mut value_at = None;
        if bytes.get(next) == Some(&b'=') {
            next += 1;
            while next < bytes.len() && bytes[next].is_ascii_whitespace() {
                next += 1;
            }
            let (inner, end) = match bytes.get(next) {
                Some(q @ (b'"' | b'\'')) => {
                    let inner = next + 1;
                    let end = (bytes[inner..].iter().position(|b| b == q))
                        .map_or(self.text.len(), |n| inner + n);
                    (inner..end, (end + 1).min(self.text.len()))
                }
                Some(b'{') if self.braces => {
                    let end = self.closing(next);
                    (next..end, end)
                }
                _ => {
                    let end = (bytes.get(next..).unwrap_or(&[]).iter())
                        .position(|b| b.is_ascii_whitespace() || *b == b'>')
                        .map_or(self.text.len(), |n| next + n);
                    (next..end, end)
                }
            };
            let said = &self.text[inner.clone()];
            if is_template(said) || self.braces && said.contains('{') {
                value = Value::Unknown;
            } else {
                value = Value::Text(plain(said));
                value_at = Some(inner);
            }
            to = end;
        }
        let bound = [":", "v-bind:", "[attr.", "["]
            .iter()
            .find_map(|b| written.strip_prefix(b));
        let does = ["@", "v-on:", "(", "on:"]
            .iter()
            .find_map(|b| written.strip_prefix(b));
        let name = match (bound, does) {
            _ if written == "v-bind" => {
                element.spread = true;
                return to;
            }
            _ if matches!(written, "v-html" | "v-text" | "[innerHTML]") => {
                element.content.push(Content::Unknown);
                return to;
            }
            (Some(bound), _) => {
                value = Value::Unknown;
                value_at = None;
                bound.trim_end_matches(']').to_owned()
            }
            (None, Some(does)) => {
                let bare = does.split(['.', '|', ')']).next().unwrap_or(does);
                value = Value::Unknown;
                format!("on{bare}")
            }
            (None, None) => written.to_owned(),
        };
        element.attributes.push(Attribute {
            name: name.to_ascii_lowercase(),
            value,
            at: name_at,
            value_at,
        });
        to
    }

    /// Behind the bracket that closes the one at `at`.
    fn closing(&self, at: usize) -> usize {
        let mut depth = 0usize;
        for (n, b) in self.text.as_bytes()[at..].iter().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ => continue,
            }
            if depth == 0 {
                return at + n + 1;
            }
        }
        self.text.len()
    }
}
