//! Colour Preview (`sorite.colour-preview/colours`, P4E-027): where a file
//! writes a colour that is fixed, and which. Style sheets, the style and
//! colour attributes of markup, and text in code that stands for a colour.
//!
//! It decides from the text alone. What depends on something else
//! (`var(…)`, `calc(…)`, a class of Tailwind) is left out, and so is a
//! word that could mean something else (`tan` outside a colour's place).

use ide_contracts::colour::{self, Notation, Read};
use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider, ScanState, SwatchPlace,
    Unresolved,
};

use crate::lexical::{self, Event, Reading};

pub const ID: &str = "sorite.colour-preview/colours";

const SAMPLE: &str = ":root {\n  --brand: #3b82f6;\n}\n\n.button {\n  color: white;\n  background: oklch(0.55 0.2 262);\n  border: 1px solid rgb(0 0 0 / 20%);\n}\n";

#[derive(Debug, Default)]
pub struct Colours;

enum Kind {
    /// With `//` comments or without.
    Style(bool),
    Markup,
    Code(&'static lexical::Rules),
}

fn kind(language: &str) -> Option<Kind> {
    Some(match language {
        "css" => Kind::Style(false),
        "scss" | "less" => Kind::Style(true),
        "html" | "svg" | "xml" | "vue" => Kind::Markup,
        // The text of elements is read as code here: at worst a colour in
        // it is missed, or one written like an attribute is shown.
        "javascriptreact" => Kind::Code(lexical::rules("javascript")?),
        "typescriptreact" => Kind::Code(lexical::rules("typescript")?),
        "javascript" | "typescript" | "json" | "jsonc" => Kind::Code(lexical::rules(language)?),
        _ => return None,
    })
}

/// A colour and its bytes in the line.
type Found = Vec<(usize, Read)>;

impl ScanProvider for Colours {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, language: &str) -> bool {
        kind(language).is_some()
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("css", SAMPLE))
    }

    fn initial(&self, cx: &ScanContext) -> ScanState {
        match kind(cx.language) {
            Some(Kind::Code(_)) => lexical::encode(&[Reading::start()])
                .and_then(|bytes| ScanState::new(bytes).ok())
                .unwrap_or_default(),
            _ => ScanState::default(),
        }
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let mut found = Found::new();
        match kind(cx.language).ok_or(Unresolved)? {
            Kind::Style(slashes) => {
                let mut css = Css::decode(state.bytes());
                css.scan(line.text, 0, slashes, &mut found);
                *state = ScanState::new(css.encode().to_vec())?;
            }
            Kind::Markup => {
                let mut markup = Markup::decode(state.bytes());
                markup.scan(line.text, &mut found);
                *state = ScanState::new(markup.encode().to_vec())?;
            }
            Kind::Code(rules) => {
                let readings = lexical::decode(state.bytes()).ok_or(Unresolved)?;
                let chars: Vec<char> = line.text.chars().collect();
                let (next, events) =
                    lexical::line(rules, &chars, &readings, [false; 3]).ok_or(Unresolved)?;
                *state = ScanState::new(lexical::encode(&next).ok_or(Unresolved)?)?;
                if out.is_some() {
                    code(line.text, &events, &mut found);
                }
            }
        }
        if let Some(out) = out {
            let shown = |r: &Read| match r.notation {
                Notation::Named => cx.bool("names", true),
                _ => true,
            };
            let place = match cx.text("place").as_deref() {
                Some("gutter") => SwatchPlace::Gutter,
                Some("both") => SwatchPlace::Both,
                _ => SwatchPlace::Text,
            };
            // Bytes to characters, once along the line.
            let (mut byte, mut chars) = (0, line.start);
            for (at, read) in found.iter().filter(|(_, r)| shown(r)) {
                chars += line.text[byte..*at].chars().count();
                byte = *at;
                let len = line.text[*at..*at + read.len].chars().count();
                out.push(ComputedDecoration {
                    range: chars..chars + len,
                    kind: ComputedKind::Swatch {
                        colour: read.colour.bytes(),
                        notation: read.notation,
                        clipped: read.clipped,
                        place,
                    },
                });
            }
        }
        Ok(())
    }
}

/// What may stand in the value being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Value {
    /// Not in a value: a selector, a name.
    #[default]
    None,
    /// `#…` and functions: nothing else looks like them.
    Codes,
    /// Names as well: the property is about a colour.
    Names,
}

/// Parts of the names of properties, variables and attributes whose value
/// is or holds a colour.
const ABOUT_COLOUR: &[&str] = &[
    "color",
    "colour",
    "background",
    "border",
    "outline",
    "shadow",
    "fill",
    "stroke",
    "gradient",
    "filter",
    "text-decoration",
    "textdecoration",
    "text-emphasis",
    "column-rule",
    "accent",
    "caret",
    "foreground",
];

fn about_colour(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ABOUT_COLOUR.iter().any(|part| name.contains(part))
        || name
            .split(['-', '_', '$', '@'])
            .any(|part| matches!(part, "bg" | "fg"))
}

fn word_len(text: &str) -> usize {
    text.find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '$' | '@')))
        .unwrap_or(text.len())
}

fn blank_len(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

/// Where a line of a style sheet begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Css {
    comment: bool,
    value: Value,
}

impl Css {
    fn encode(self) -> [u8; 2] {
        [u8::from(self.comment), self.value as u8]
    }

    fn decode(bytes: &[u8]) -> Self {
        Self {
            comment: bytes.first() == Some(&1),
            value: match bytes.get(1) {
                Some(1) => Value::Codes,
                Some(2) => Value::Names,
                _ => Value::None,
            },
        }
    }

    /// Read `text`, which is at byte `base` of the line.
    fn scan(&mut self, text: &str, base: usize, slashes: bool, out: &mut Found) {
        let mut i = 0;
        while let Some(c) = text[i..].chars().next() {
            let rest = &text[i..];
            if self.comment {
                let Some(end) = rest.find("*/") else { return };
                self.comment = false;
                i += end + 2;
            } else if rest.starts_with("/*") {
                self.comment = true;
                i += 2;
            } else if slashes && rest.starts_with("//") {
                return;
            } else if matches!(c, '"' | '\'') {
                i += quoted_len(rest);
            } else if matches!(c, ';' | '{' | '}') {
                self.value = Value::None;
                i += 1;
            } else if c == '#' {
                if rest.starts_with("#{") {
                    // An expression inside a name or value of SCSS.
                    i += rest.find('}').map_or(rest.len(), |end| end + 1);
                } else if self.value != Value::None
                    && let Some(read) = colour::read(rest)
                {
                    out.push((base + i, read));
                    i += read.len;
                } else {
                    i += 1 + word_len(&rest[1..]);
                }
            } else if word_len(rest) > 0 {
                i += self.word(rest, base + i, out);
            } else {
                i += c.len_utf8();
            }
        }
    }

    /// The word that `rest` begins with: how much of it is read.
    fn word(&mut self, rest: &str, at: usize, out: &mut Found) -> usize {
        let len = word_len(rest);
        let (word, after) = rest.split_at(len);
        if let Some(inside) = after.strip_prefix('(') {
            if self.value != Value::None
                && let Some(read) = colour::read(rest)
            {
                out.push((at, read));
                return read.len;
            }
            if word.eq_ignore_ascii_case("url") {
                let skip = blank_len(inside);
                if !inside[skip..].starts_with(['"', '\'']) {
                    return len + 1 + inside.find(')').unwrap_or(inside.len());
                }
            }
            return len + 1;
        }
        if self.value == Value::None {
            let blank = blank_len(after);
            if after[blank..].starts_with(':') {
                let own = word.starts_with("--") || word.starts_with(['$', '@']);
                self.value = if about_colour(word) {
                    Value::Names
                } else if own {
                    Value::Codes
                } else {
                    Value::None
                };
                return len + blank + 1;
            }
        } else if self.value == Value::Names
            && let Some(read) = colour::read(rest)
            && read.len == len
        {
            out.push((at, read));
        }
        len
    }
}

/// A quoted text from its opening quote: up to its end or the line's.
fn quoted_len(rest: &str) -> usize {
    let quote = rest.as_bytes()[0];
    let mut escaped = false;
    for (i, b) in rest.bytes().enumerate().skip(1) {
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == quote {
            return i + 1;
        }
    }
    rest.len()
}

/// What a tag's content is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Inside {
    #[default]
    Elements,
    /// `<style>`: a style sheet.
    Style,
    /// `<script>`: skipped.
    Script,
}

/// What an attribute's value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Attribute {
    #[default]
    Other,
    Colour,
    /// `style`: declarations.
    Style,
}

/// Where a line of markup begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Markup {
    comment: bool,
    /// Inside a tag, before its `>`.
    tag: bool,
    /// The content that follows this tag, or that is being read.
    inside: Inside,
    /// The quote of the attribute's value being read, or 0.
    quote: u8,
    attribute: Attribute,
    css: Css,
}

impl Markup {
    fn encode(self) -> [u8; 7] {
        let [comment, value] = self.css.encode();
        [
            u8::from(self.comment),
            u8::from(self.tag),
            self.inside as u8,
            self.quote,
            self.attribute as u8,
            comment,
            value,
        ]
    }

    fn decode(bytes: &[u8]) -> Self {
        let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
        Self {
            comment: at(0) == 1,
            tag: at(1) == 1,
            inside: match at(2) {
                1 => Inside::Style,
                2 => Inside::Script,
                _ => Inside::Elements,
            },
            quote: at(3),
            attribute: match at(4) {
                1 => Attribute::Colour,
                2 => Attribute::Style,
                _ => Attribute::Other,
            },
            css: Css::decode(&[at(5), at(6)]),
        }
    }

    fn scan(&mut self, text: &str, out: &mut Found) {
        let mut i = 0;
        while i < text.len() {
            let rest = &text[i..];
            i += if self.comment {
                let Some(end) = rest.find("-->") else { return };
                self.comment = false;
                end + 3
            } else if self.quote != 0 {
                self.attribute(rest, i, out)
            } else if self.tag {
                self.tag(rest)
            } else if self.inside == Inside::Elements {
                let Some(open) = rest.find('<') else { return };
                let tag = &rest[open + 1..];
                if tag.starts_with("!--") {
                    self.comment = true;
                    open + 4
                } else {
                    let name = word_len(tag);
                    self.tag = name > 0 || tag.starts_with('/');
                    self.inside = match tag[..name].to_ascii_lowercase().as_str() {
                        "style" => Inside::Style,
                        "script" => Inside::Script,
                        _ => Inside::Elements,
                    };
                    open + 1 + name
                }
            } else {
                // Up to the closing tag, whatever it holds.
                let name = if self.inside == Inside::Style {
                    "</style"
                } else {
                    "</script"
                };
                let end = find_ignoring_case(rest, name);
                let content = &rest[..end.unwrap_or(rest.len())];
                if self.inside == Inside::Style {
                    self.css.scan(content, i, false, out);
                }
                if end.is_some() {
                    self.inside = Inside::Elements;
                    self.css = Css::default();
                }
                content.len()
            };
        }
    }

    /// Inside a tag: an attribute's name, its opening quote or the end.
    fn tag(&mut self, rest: &str) -> usize {
        let len = word_len(rest);
        if len > 0 {
            self.attribute = match rest[..len].to_ascii_lowercase().as_str() {
                "style" => Attribute::Style,
                "fill" | "stroke" | "color" | "bgcolor" | "stop-color" | "flood-color"
                | "lighting-color" => Attribute::Colour,
                _ => Attribute::Other,
            };
            return len;
        }
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '>' => self.tag = false,
            '/' if rest.starts_with("/>") => {
                self.tag = false;
                self.inside = Inside::Elements;
                return 2;
            }
            '"' | '\'' => {
                self.quote = if c == '"' { b'"' } else { b'\'' };
                self.css = Css::default();
            }
            _ => {}
        }
        c.len_utf8()
    }

    /// Inside an attribute's value.
    fn attribute(&mut self, rest: &str, at: usize, out: &mut Found) -> usize {
        let end = rest.find(char::from(self.quote));
        let value = &rest[..end.unwrap_or(rest.len())];
        match self.attribute {
            Attribute::Style => self.css.scan(value, at, false, out),
            Attribute::Colour => whole(value, at, out),
            Attribute::Other => {}
        }
        if end.is_none() {
            return rest.len();
        }
        self.quote = 0;
        self.attribute = Attribute::Other;
        self.css = Css::default();
        value.len() + 1
    }
}

fn find_ignoring_case(text: &str, name: &str) -> Option<usize> {
    let (text, name) = (text.as_bytes(), name.as_bytes());
    text.windows(name.len())
        .position(|w| w.eq_ignore_ascii_case(name))
}

/// A text that is a colour from end to end.
fn whole(text: &str, at: usize, out: &mut Found) {
    let blank = blank_len(text);
    let inner = text.trim();
    if let Some(read) = colour::read(inner).filter(|r| r.len == inner.len()) {
        out.push((at + blank, read));
    }
}

/// The quoted texts of a line of code: what stands beside a name about
/// colours is read like a style, others only if they can be nothing else.
fn code(text: &str, events: &[Event], out: &mut Found) {
    let mut ends = text.char_indices().map(|(i, _)| i).chain([text.len()]);
    // Byte of a character, going forward only.
    let (mut at, mut byte) = (0, ends.next().unwrap_or(0));
    let mut to_byte = |char: usize| {
        while at < char {
            at += 1;
            byte = ends.next().unwrap_or(text.len());
        }
        byte
    };
    let mut texts: Vec<(usize, usize)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Text { from, to } => Some((*from, *to)),
            _ => None,
        })
        .collect();
    texts.sort_unstable();
    for (from, to) in texts {
        let (from, to) = (to_byte(from), to_byte(to));
        let value = &text[from..to];
        // The quote before the text is one byte.
        if about_colour(name_before(&text[..from - 1])) {
            let mut css = Css {
                comment: false,
                value: Value::Names,
            };
            css.scan(value, from, false, out);
        } else if value.len() >= 7 && !value.as_bytes()[0].is_ascii_whitespace() {
            let before = out.len();
            whole(value, from, out);
            // `tomato` in a list may be a vegetable.
            if out
                .get(before)
                .is_some_and(|(_, r)| r.notation == Notation::Named)
            {
                out.truncate(before);
            }
        }
    }
}

/// The name that the text after `before` is given to: `name:`, `name =`,
/// `"name":`, `name={`.
fn name_before(before: &str) -> &str {
    let before = before.trim_end();
    let before = before.strip_suffix('{').unwrap_or(before);
    let Some(before) = before.strip_suffix([':', '=']) else {
        return "";
    };
    let before = before
        .trim_end()
        .trim_end_matches('?')
        .trim_end_matches(['"', '\'']);
    let start = before
        .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '$')))
        .map_or(0, |i| {
            i + before[i..].chars().next().map_or(1, char::len_utf8)
        });
    &before[start..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    fn found(language: &str, text: &str) -> Vec<String> {
        found_with(language, text, true)
    }

    fn found_with(language: &str, text: &str, names: bool) -> Vec<String> {
        let settings = |key: &str| (key == "names").then_some(SettingValue::Bool(names));
        let cx = ScanContext {
            language,
            tab_size: 4,
            comments: Default::default(),
            settings: &settings,
        };
        let all: Vec<char> = text.chars().collect();
        let (mut state, mut out, mut start) = (Colours.initial(&cx), Vec::new(), 0);
        for (number, text) in text.split('\n').enumerate() {
            let line = Line {
                number,
                text,
                start,
            };
            // The state must not depend on whether decorations are wanted.
            let mut silent = state.clone();
            Colours.scan(&cx, line, &mut silent, None).unwrap();
            Colours.scan(&cx, line, &mut state, Some(&mut out)).unwrap();
            assert_eq!(silent, state);
            start += text.chars().count() + 1;
        }
        out.iter()
            .map(|d| all[d.range.clone()].iter().collect())
            .collect()
    }

    #[test]
    fn style_sheets() {
        let css = "/* red #fff */ a:hover #fade, #add { color: red; background: url(#abc) #123;\n\
            border: 1px solid\n  rgb(1 2 3 / 50%) }\n\
            .tan, tan:hover { content: \"#fff\"; animation: tan 1s; width: 10px }\n\
            :root { --pet: salmon; --shade: #ABCDEF; --card-bg: linen; /* é */ fill: hsl(1, 2%, 3%) }\n\
            .x { box-shadow: 0 0 2px black, 0 0 4px var(--red) ; color: darkred-ish; color: rgb(var(--a)) }\n\
            @media (prefers-color-scheme: dark) { b { background: linear-gradient(red, 50% #00F8) } }";
        assert_eq!(
            found("css", css),
            [
                "red",
                "#123",
                "rgb(1 2 3 / 50%)",
                "#ABCDEF",
                "linen",
                "hsl(1, 2%, 3%)",
                "black",
                "red",
                "#00F8"
            ]
        );
        assert_eq!(
            found(
                "scss",
                "// color: red;\n$brand-color: teal; $n: #{#fff};\n$map: (main: #fff,\n  other: #000);\na { &:hover { color: $red; color: navy } }"
            ),
            ["teal", "#fff", "#000", "navy"]
        );
        assert_eq!(found("less", "@accent: gold; @size: 10px;"), ["gold"]);
        assert_eq!(found("css", "a { color: red // blue\n }"), ["red", "blue"]);
    }

    #[test]
    fn markup() {
        let html = "<p style=\"color: red; margin: 0\" title=\"#fff\">color: blue #fff</p>\n\
            <!-- <i fill=\"red\"> \n fill=\"red\" -->\n\
            <svg><path fill=\"none\" stroke='#123456'\n  color=\" teal \" d=\"#fff\"/></svg>\n\
            <style>\n.a { color: #abc }\n</style><b class=\"color: red\">red</b>\n\
            <script>const a = '#ffffff';</script><div style='background:\n gold'></div>";
        let expected = ["red", "#123456", "teal", "#abc", "gold"];
        assert_eq!(found("html", html), expected);
        assert_eq!(found("svg", "<stop stop-color=\"#fff8\"/>"), ["#fff8"]);
    }

    #[test]
    fn code_and_data() {
        let jsx = "const a = { color: 'red', name: 'tan', background: \"1px #fff\", x: '#abcdef' };\n\
            // color: 'red'\n\
            <Box stroke=\"#123\" fill={'navy'} id=\"#123\" className=\"bg-[#fff] text-red-500\" />\n\
            const list = ['tomato', 'rgb(1, 2, 3)', `#ffffff`]; /* '#ffffff' */ issue('#1234');";
        let expected = ["red", "#fff", "#abcdef", "#123", "navy", "rgb(1, 2, 3)"];
        assert_eq!(found("javascript", jsx), expected);
        assert_eq!(found("typescriptreact", jsx), expected);
        assert_eq!(
            found(
                "json",
                "{ \"colorOfÉ\": \"red\", \"é\": \"#00000080\", \"n\": \"red\" }"
            ),
            ["red", "#00000080"]
        );
        assert!(!Colours.applies_to("rust"));
        assert_eq!(
            found_with("css", "a { color: red; fill: #fff }", false),
            ["#fff"]
        );
    }

    #[test]
    fn any_text_is_read_without_failing() {
        // Pieces that open and close things, in every order of three.
        let parts = [
            "#", "{", "}", ":", ";", "\"", "'", "/*", "*/", "//", "<!--", "-->", "<style", ">",
            "</style>", "style=", "é", "👍", "rgb(", ")", "url(", "\\", "`", "${", "color", "red",
            "#fff", " ", "\n", "/",
        ];
        for a in parts {
            for b in parts {
                for c in parts {
                    for language in ["scss", "html", "typescript", "json"] {
                        found(language, &format!("{a}{b}{c}{a}{c}{b}"));
                    }
                }
            }
        }
    }
}
