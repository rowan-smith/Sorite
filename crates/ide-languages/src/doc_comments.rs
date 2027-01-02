//! What is documented and what its documentation says of it (P4E-008), by
//! syntax alone: each type, function and constant with its comment, the
//! names of its parameters, and the names that the comment describes.
//!
//! Comments are those that the language's own tools read: `///` and `/** */`
//! in Rust, JSDoc, XML comments of C#, Javadoc, and docstrings of Python in
//! the three usual styles.
//!
//! Whether something is public is what the syntax around it says, without
//! what is exported elsewhere. So it is **approximate** and shown as that.

use std::ops::Range;
use std::time::Instant;

use tree_sitter::{Node, Point};

use crate::declarations::{
    DeclarationError, DeclarationKind, DeclarationLimits, declarations, parse,
};
use crate::syntax::GrammarId;

/// A type, function, method or constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documented {
    pub name: String,
    pub container: Option<String>,
    pub kind: DeclarationKind,
    /// Zero-based, of the name.
    pub line: u32,
    /// Anybody may use it, as far as this file says.
    pub public: bool,
    /// It takes the documentation of what it overrides or implements.
    pub inherits: bool,
    /// Lines of its comment.
    pub doc: Option<Range<u32>>,
    /// Lines of the name, the parameters and the result.
    pub signature: Range<u32>,
    /// The same as text, with single spaces.
    pub shape: String,
    /// Names of the parameters, without the object itself.
    pub parameters: Vec<String>,
    /// A parameter has no name of its own, so the comment may use any.
    pub nameless: bool,
    /// Parameters that the comment describes, each with its line.
    pub described: Vec<(String, u32)>,
}

impl Documented {
    /// As `Basket.total`.
    pub fn title(&self) -> String {
        match &self.container {
            Some(c) => format!("{c}.{}", self.name),
            None => self.name.clone(),
        }
    }

    pub fn is_function(&self) -> bool {
        use DeclarationKind::{Constructor, Function, Method};
        matches!(self.kind, Function | Method | Constructor)
    }

    /// Described, and not a parameter.
    pub fn unknown(&self) -> impl Iterator<Item = &(String, u32)> {
        let known = |n: &String| self.nameless || self.parameters.contains(n);
        (self.described.iter()).filter(move |(n, _)| self.is_function() && !known(n))
    }

    /// Parameters without a word, where others have some. With none
    /// described, that is how this project writes.
    pub fn silent(&self) -> impl Iterator<Item = &String> {
        let some = !self.described.is_empty();
        let said = |n: &String| self.described.iter().any(|(d, _)| d == n);
        (self.parameters.iter()).filter(move |n| some && !said(n))
    }
}

/// Languages whose comments are read.
pub fn documents(grammar: GrammarId) -> bool {
    use GrammarId::{CSharp, Java, JavaScript, Python, Rust, Tsx, TypeScript};
    matches!(
        grammar,
        Rust | TypeScript | Tsx | JavaScript | CSharp | Java | Python
    )
}

/// What can have documentation in `source`, in its order.
pub fn documented(
    grammar: GrammarId,
    source: &str,
    limits: &DeclarationLimits,
) -> Result<Vec<Documented>, DeclarationError> {
    if !documents(grammar) {
        return Err(DeclarationError::NoQuery);
    }
    let found = declarations(grammar, source, limits)?;
    let tree = parse(grammar, source, Instant::now() + limits.deadline)?;
    let reader = Reader { grammar, source };
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let mut out = Vec::new();
    for d in found.items {
        use DeclarationKind as K;
        let wanted = d.kind.is_type()
            || matches!(
                d.kind,
                K::Function | K::Method | K::Constructor | K::Constant | K::Property | K::Variable
            );
        if !wanted {
            continue;
        }
        // The declarations count columns as editors do, the tree in bytes.
        let text = lines.get(d.line as usize).copied().unwrap_or_default();
        let mut units = 0;
        let column = text
            .char_indices()
            .find(|(_, c)| {
                let here = units >= d.character as usize;
                units += c.len_utf16();
                here
            })
            .map_or(text.len(), |(at, _)| at);
        let at = Point::new(d.line as usize, column);
        let Some(name) = tree.root_node().named_descendant_for_point_range(at, at) else {
            continue;
        };
        let owner = std::iter::successors(name.parent(), Node::parent)
            .take(4)
            .find(|n| n.child_by_field_name("name") == Some(name));
        let Some(mut node) = owner else {
            continue;
        };
        let mut kind = d.kind;
        let mut whole = node;
        if node.kind() == "variable_declarator" {
            // `const total = (basket) => …` is a function to its readers.
            let value = node.child_by_field_name("value");
            let is = |v: &Node<'_>| matches!(v.kind(), "arrow_function" | "function_expression");
            let (Some(value), Some(parent)) = (value.filter(is), node.parent()) else {
                continue;
            };
            (kind, node, whole) = (K::Function, value, parent);
        } else if kind == K::Variable {
            continue;
        }
        if let Some(parent) = whole.parent()
            && matches!(parent.kind(), "export_statement" | "decorated_definition")
        {
            whole = parent;
        }
        out.push(reader.read(node, whole, (d.name, d.container, kind, d.line)));
    }
    Ok(out)
}

struct Reader<'s> {
    grammar: GrammarId,
    source: &'s str,
}

fn rows(node: Node<'_>) -> Range<u32> {
    let (start, end) = (node.start_position(), node.end_position());
    // Rust's line comments end at the start of the next line.
    let last = end.row + usize::from(end.column > 0);
    start.row as u32..last.max(start.row + 1) as u32
}

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn around(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    std::iter::successors(node.parent(), Node::parent)
}

impl<'s> Reader<'s> {
    fn text(&self, node: Node<'_>) -> &'s str {
        self.source.get(node.byte_range()).unwrap_or_default()
    }

    fn read(
        &self,
        node: Node<'_>,
        whole: Node<'_>,
        (name, container, kind, line): (String, Option<String>, DeclarationKind, u32),
    ) -> Documented {
        let comment = match self.grammar {
            GrammarId::Python => self.docstring(node),
            _ => self.above(whole),
        };
        let (parameters, nameless) = self.parameters(node);
        let body = node.child_by_field_name("body");
        let from = node
            .child_by_field_name("name")
            .unwrap_or(node)
            .start_byte();
        let to = body.map_or(node.end_byte(), |b| b.start_byte()).max(from);
        let shape = self.source.get(from..to).unwrap_or_default();
        // What only leads to the body.
        let shape = shape.trim_end();
        let shape = match self.grammar {
            GrammarId::Python => shape.strip_suffix(':'),
            _ => shape.strip_suffix("=>"),
        }
        .unwrap_or(shape);
        let shape: Vec<&str> = shape.split_whitespace().collect();
        let end = match body {
            // Up to the line on which the body begins.
            Some(b) => b.start_position().row as u32,
            None => rows(node).end,
        };
        let told = comment.as_ref().map(|(_, text)| text.as_str());
        Documented {
            public: self.is_public(node, whole, &name),
            inherits: self.inherits(node, told),
            described: (comment.as_ref())
                .map(|(rows, text)| described(self.grammar, text, rows.start))
                .unwrap_or_default(),
            doc: comment.map(|(rows, _)| rows),
            signature: line..end.max(line + 1),
            shape: shape.join(" "),
            parameters,
            nameless,
            name,
            container,
            kind,
            line,
        }
    }

    /// The documentation in the comments right above, also with attributes
    /// between them.
    fn above(&self, whole: Node<'_>) -> Option<(Range<u32>, String)> {
        let mut parts: Vec<(Range<u32>, &str)> = Vec::new();
        let mut at = whole.prev_sibling();
        while let Some(node) = at {
            let kind = node.kind();
            let text = self.text(node);
            if kind.contains("comment") {
                let block = text.starts_with("/**") && !text.starts_with("/**/");
                let line = text.starts_with("///") && !text.starts_with("////");
                let lines = matches!(self.grammar, GrammarId::Rust | GrammarId::CSharp);
                if block || (line && lines) {
                    parts.push((rows(node), text));
                    if block {
                        break;
                    }
                } else if !parts.is_empty() {
                    break;
                }
            } else if kind != "attribute_item" && kind != "decorator" {
                break;
            }
            at = node.prev_sibling();
        }
        let last = parts.first()?.0.end;
        let first = parts.last()?.0.start;
        // One line of text for each line of the source.
        let mut text = vec![""; (last - first) as usize];
        for (rows, part) in parts {
            for (n, line) in part.lines().enumerate() {
                if let Some(slot) = text.get_mut((rows.start - first) as usize + n) {
                    *slot = bare(line);
                }
            }
        }
        // `///` with nothing behind it says nothing.
        let said = text.iter().any(|l| !l.is_empty());
        said.then(|| (first..last, text.join("\n")))
    }

    fn docstring(&self, node: Node<'_>) -> Option<(Range<u32>, String)> {
        let first = node.child_by_field_name("body")?.named_child(0)?;
        let string = match first.kind() {
            "expression_statement" => first.named_child(0)?,
            _ => first,
        };
        if string.kind() != "string" {
            return None;
        }
        let text = self.text(string);
        let text = text.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let text = text.trim_matches(['"', '\'']);
        (!text.trim().is_empty()).then(|| (rows(string), text.to_owned()))
    }

    /// The names, and whether one has none.
    fn parameters(&self, node: Node<'_>) -> (Vec<String>, bool) {
        let list = (node.child_by_field_name("parameters"))
            .or_else(|| node.child_by_field_name("parameter"));
        let Some(list) = list else {
            return (Vec::new(), false);
        };
        // `basket => …`
        if list.kind() == "identifier" {
            return (vec![self.text(list).to_owned()], false);
        }
        let (mut out, mut nameless) = (Vec::new(), false);
        let none = [
            "self_parameter",
            "receiver_parameter",
            "keyword_separator",
            "positional_separator",
        ];
        for one in children(list).into_iter().filter(Node::is_named) {
            let kind = one.kind();
            if kind.contains("comment") || kind.contains("attribute") || none.contains(&kind) {
                continue;
            }
            match self.name_in(one) {
                Some("self" | "cls" | "this") => {}
                Some(name) => out.push(plain(name).to_owned()),
                None => nameless = true,
            }
        }
        (out, nameless)
    }

    fn name_in(&self, one: Node<'_>) -> Option<&'s str> {
        const INNER: [&str; 5] = [
            "identifier",
            "variable_declarator",
            "list_splat_pattern",
            "dictionary_splat_pattern",
            "rest_pattern",
        ];
        let mut node = one;
        for _ in 0..6 {
            if node.kind() == "identifier" {
                return Some(self.text(node));
            }
            let field = ["pattern", "name", "left"]
                .iter()
                .find_map(|f| node.child_by_field_name(f));
            let wraps = INNER[2..].contains(&node.kind())
                || matches!(
                    node.kind(),
                    "typed_parameter" | "mut_pattern" | "spread_parameter"
                );
            node = match field {
                Some(inner) => inner,
                None if wraps => {
                    (children(node).into_iter()).find(|c| INNER.contains(&c.kind()))?
                }
                None => return None,
            };
        }
        None
    }

    /// Whether `word` is among those before the declaration, as in
    /// `public static`.
    fn has_word(&self, node: Node<'_>, word: &str) -> bool {
        (children(node).into_iter())
            .filter(|c| {
                matches!(
                    c.kind(),
                    "modifier" | "modifiers" | "accessibility_modifier"
                )
            })
            .any(|c| self.text(c).split_whitespace().any(|w| w == word))
    }

    fn inherits(&self, node: Node<'_>, comment: Option<&str>) -> bool {
        let told = comment.is_some_and(|t| {
            let t = t.to_ascii_lowercase();
            t.contains("<inheritdoc") || t.contains("@inheritdoc")
        });
        told || match self.grammar {
            GrammarId::Java => self.has_word(node, "@Override"),
            GrammarId::CSharp => self.has_word(node, "override"),
            GrammarId::TypeScript | GrammarId::Tsx => children(node)
                .iter()
                .any(|c| c.kind() == "override_modifier"),
            GrammarId::Rust => around(node)
                .any(|n| n.kind() == "impl_item" && n.child_by_field_name("trait").is_some()),
            _ => false,
        }
    }

    fn is_public(&self, node: Node<'_>, whole: Node<'_>, name: &str) -> bool {
        match self.grammar {
            GrammarId::Rust => {
                let open = |n: Node<'_>| {
                    (children(n).into_iter())
                        .any(|c| c.kind() == "visibility_modifier" && self.text(c) == "pub")
                };
                let mut own = open(node);
                for n in around(node) {
                    match n.kind() {
                        "function_item" => return false,
                        "mod_item" if !open(n) => return false,
                        // Its functions have no word of their own.
                        "trait_item" => own = open(n),
                        _ => {}
                    }
                }
                own
            }
            GrammarId::Python => {
                let hidden = |n: Node<'_>| {
                    let name = n.child_by_field_name("name");
                    name.is_some_and(|n| self.text(n).starts_with('_'))
                };
                !name.starts_with('_')
                    && !around(node).any(|n| match n.kind() {
                        "function_definition" => true,
                        "class_definition" => hidden(n),
                        _ => false,
                    })
            }
            GrammarId::CSharp | GrammarId::Java => {
                const TYPES: [&str; 6] = [
                    "class_declaration",
                    "struct_declaration",
                    "record_declaration",
                    "interface_declaration",
                    "enum_declaration",
                    "annotation_type_declaration",
                ];
                let open = |n: Node<'_>| {
                    let outer = around(n).find(|o| TYPES.contains(&o.kind()));
                    let hidden = ["private", "internal", "protected"];
                    self.has_word(n, "public")
                        || (outer.is_some_and(|o| o.kind() == "interface_declaration")
                            && !hidden.iter().any(|w| self.has_word(n, w)))
                };
                open(node)
                    && around(node).all(|n| match n.kind() {
                        "block" => false,
                        kind if TYPES.contains(&kind) => open(n),
                        _ => true,
                    })
            }
            _ => {
                let hidden = ["private", "protected"];
                if name.starts_with('#') || hidden.iter().any(|w| self.has_word(node, w)) {
                    return false;
                }
                whole.kind() == "export_statement"
                    || around(node)
                        .take_while(|n| n.kind() != "statement_block")
                        .any(|n| n.kind() == "export_statement")
            }
        }
    }
}

/// `*rest`, `@class` and `_unused` are described without their sign.
fn plain(name: &str) -> &str {
    name.trim_start_matches(['*', '@', '_'])
}

/// A line of a comment without its signs.
fn bare(line: &str) -> &str {
    let line = line.trim();
    let line = line.strip_prefix("/**").unwrap_or(line);
    let line = line.strip_suffix("*/").unwrap_or(line);
    let line = line.strip_prefix("///").unwrap_or(line);
    let line = line.strip_prefix('*').unwrap_or(line);
    line.trim()
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The parameters that `text` describes, `first` being its first line.
fn described(grammar: GrammarId, text: &str, first: u32) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    let mut add = |name: &str, n: usize| {
        let name = plain(name);
        let is = !name.is_empty() && name.chars().all(in_name);
        if is && !out.iter().any(|(o, _)| o == name) {
            out.push((name.to_owned(), first + n as u32));
        }
    };
    if grammar == GrammarId::Python {
        python(text, &mut add);
        return out;
    }
    for (n, line) in text.lines().enumerate() {
        match grammar {
            GrammarId::CSharp => {
                for part in line.split("<param ").skip(1) {
                    let name = part.trim_start().strip_prefix("name=");
                    let name = name.and_then(|p| p.split(['"', '\'']).nth(1));
                    add(name.unwrap_or_default(), n);
                }
            }
            GrammarId::Java => {
                // `<T>` is of the type, and no parameter.
                let rest = line.strip_prefix("@param ").unwrap_or_default();
                add(rest.split_whitespace().next().unwrap_or_default(), n);
            }
            GrammarId::TypeScript | GrammarId::Tsx | GrammarId::JavaScript => {
                let tags = ["@param ", "@arg ", "@argument "];
                let Some(rest) = tags.iter().find_map(|t| line.strip_prefix(t)) else {
                    continue;
                };
                let name = after_braces(rest.trim_start()).trim_start();
                let name = name.trim_start_matches('[');
                // `options.size` describes a part of `options`.
                let end = name.find(|c| !in_name(c)).unwrap_or(name.len());
                add(&name[..end], n);
            }
            _ => {}
        }
    }
    out
}

/// What follows `{…}` at the start, with braces inside it.
fn after_braces(text: &str) -> &str {
    let mut open = 0_i32;
    for (at, c) in text.char_indices() {
        match c {
            '{' => open += 1,
            '}' => open -= 1,
            _ if open == 0 => return &text[at..],
            _ => {}
        }
    }
    ""
}

/// `:param name:`, and the sections of Google and NumPy.
fn python(text: &str, add: &mut dyn FnMut(&str, usize)) {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let ruled = |n: usize| {
        let line = lines.get(n).map_or("", |l| l.trim());
        line.len() > 2 && line.chars().all(|c| c == '-')
    };
    let mut n = 0;
    while n < lines.len() {
        let line = lines[n].trim();
        if let Some(rest) = line.strip_prefix(":param ") {
            // `:param int grams: …`
            let names = rest.split(':').next().unwrap_or_default();
            add(names.split_whitespace().last().unwrap_or_default(), n);
        }
        let numpy = line == "Parameters" && ruled(n + 1);
        let google = matches!(line, "Args:" | "Arguments:" | "Parameters:");
        if !(numpy || google) {
            n += 1;
            continue;
        }
        let base = indent(lines[n]);
        let mut own = None;
        n += if numpy { 2 } else { 1 };
        while let Some(line) = lines.get(n) {
            if line.trim().is_empty() {
                n += 1;
                continue;
            }
            let here = indent(line);
            if (google && here <= base) || (numpy && (here < base || ruled(n + 1))) {
                break;
            }
            // Deeper lines go on with what is said of the one above.
            if here <= *own.get_or_insert(here) && (numpy || line.contains(':')) {
                let names = line.split([':', '(']).next().unwrap_or_default();
                for name in names.split(',') {
                    add(name.trim(), n);
                }
            }
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(grammar: GrammarId, source: &str) -> Vec<Documented> {
        documented(grammar, source, &DeclarationLimits::default()).unwrap()
    }

    /// `name public|hidden doc-lines (parameters) [described]`
    fn said(grammar: GrammarId, source: &str) -> Vec<String> {
        let one = |d: Documented| {
            let rows = |r: &Range<u32>| format!("{}..{}", r.start, r.end);
            let doc = d.doc.as_ref().map_or("-".into(), rows);
            let named: Vec<&str> = d.described.iter().map(|(n, _)| n.as_str()).collect();
            format!(
                "{} {} {doc} ({}) [{}]{}",
                d.title(),
                if d.public { "public" } else { "hidden" },
                d.parameters.join(" "),
                named.join(" "),
                if d.inherits { " inherits" } else { "" }
            )
        };
        all(grammar, source).into_iter().map(one).collect()
    }

    const RUST: &str = r#"/// A shop.
#[derive(Debug)]
/// It sells.
pub struct Shop;

// Plain.
pub fn open(at: u8, (a, b): (u8, u8)) {}
///
pub fn shut() {}
impl Shop {
    /** Sells. */
    pub fn sell(&self, mut tea: Tea) -> u8 { 1 }
    fn hide(&self) {}
}
impl Drop for Shop { fn drop(&mut self) {} }
pub trait Sells { fn all(&self); }
mod inner { pub fn lost() {} }
pub(crate) const N: u8 = 1;
"#;

    #[test]
    fn rust() {
        assert_eq!(
            said(GrammarId::Rust, RUST),
            [
                "Shop public 0..3 () []",
                "open public - (at) []",
                "shut public - () []",
                "Shop.sell public 10..11 (tea) []",
                "Shop.hide hidden - () []",
                "Shop.drop hidden - () [] inherits",
                "Sells public - () []",
                "Sells.all public - () []",
                "inner.lost hidden - () []",
                "N hidden - () []",
            ]
        );
        let open = &all(GrammarId::Rust, RUST)[1];
        assert!(open.nameless);
        assert_eq!(open.shape, "open(at: u8, (a, b): (u8, u8))");
    }

    const SCRIPT: &str = r#"/**
 * Adds.
 * @param {{a: number}} basket - the basket
 * @param [grams=1] how much
 * @param basket.size its size
 * @param gone
 */
export function add(basket, grams = 1, ...rest) {}
/** One. */
export const one = (x: number) => x;
const two = 2;
/** A tea. */
export class Tea {
  /** @param name */
  constructor(private name: string) {}
  brew(cups: number, { hot }: Options): void {}
  private cool() {}
}
function hidden() {}
export interface Cup { fill(ml: number): void }
"#;

    #[test]
    fn script() {
        assert_eq!(
            said(GrammarId::TypeScript, SCRIPT),
            [
                "add public 0..7 (basket grams rest) [basket grams gone]",
                "one public 8..9 (x) []",
                "Tea public 11..12 () []",
                "Tea.constructor public 13..14 (name) [name]",
                "Tea.brew public - (cups) []",
                "Tea.cool hidden - () []",
                "hidden hidden - () []",
                "Cup public - () []",
                "Cup.fill public - (ml) []",
            ]
        );
        let all = all(GrammarId::TypeScript, SCRIPT);
        let unknown: Vec<_> = all[0].unknown().collect();
        assert_eq!(unknown, [&("gone".to_owned(), 5)]);
        assert_eq!(all[0].silent().collect::<Vec<_>>(), ["rest"]);
        assert!(all[4].nameless, "the second has no name of its own");
        assert_eq!(all[1].shape, "(x: number)");
    }

    const SHARP: &str = r#"namespace Shop;
/// <summary>A tea.</summary>
[Serializable]
public class Tea : Drink {
    /// <summary>Brews.</summary>
    /// <param name="cups">How many.</param>
    /// <param name="hot">Gone.</param>
    public int Brew(int cups, string @class = "") => 1;
    public override string ToString() => "";
    void Hidden() {}
    public int Price { get; }
}
internal class Cup { public void Fill() {} }
public interface ISell { void Sell(int grams); }
"#;

    const JAVA: &str = r#"package shop;
/** A tea. */
@Deprecated
public class Tea {
  /**
   * Brews.
   * @param cups how many
   * @param <T> a type
   * @param gone
   */
  public <T> int brew(final int cups, String... names) { return 1; }
  @Override
  public String toString() { return ""; }
  int near() { return 1; }
}
"#;

    #[test]
    fn c_sharp_and_java() {
        assert_eq!(
            said(GrammarId::CSharp, SHARP),
            [
                "Tea public 1..2 () []",
                "Tea.Brew public 4..7 (cups class) [cups hot]",
                "Tea.ToString public - () [] inherits",
                "Tea.Hidden hidden - () []",
                "Tea.Price public - () []",
                "Cup hidden - () []",
                "Cup.Fill hidden - () []",
                "ISell public - () []",
                "ISell.Sell public - (grams) []",
            ]
        );
        assert_eq!(
            said(GrammarId::Java, JAVA),
            [
                "Tea public 1..2 () []",
                "Tea.brew public 4..10 (cups names) [cups gone]",
                "Tea.toString public - () [] inherits",
                "Tea.near hidden - () []",
            ]
        );
    }

    const PYTHON: &str = r#"def price(tea, grams: int, *rest, hot=True, **more):
    """What it costs.

    Args:
        tea: the tea
            that is bought: fresh
        grams (int): how much
        gone: nothing

    Returns:
        number: the price
    """

class Shop:
    '''A shop.'''
    def sell(self, tea, cups):
        """Sells.

        :param tea: the tea
        :param int cups: how many
        """
    def _hide(self): pass
    @property
    def size(self):
        return 1

def numbers(a, b, c):
    r"""Adds.

    Parameters
    ----------
    a, b : int
        Two.
    c
        One.

    Returns
    -------
    total : int
    """
    def inner(): pass
"#;

    #[test]
    fn python_in_three_styles() {
        assert_eq!(
            said(GrammarId::Python, PYTHON),
            [
                "price public 1..12 (tea grams rest hot more) [tea grams gone]",
                "Shop public 14..15 () []",
                "Shop.sell public 16..21 (tea cups) [tea cups]",
                "Shop._hide hidden - () []",
                "Shop.size public - () []",
                "numbers public 27..40 (a b c) [a b c]",
                "numbers.inner hidden - () []",
            ]
        );
        assert_eq!(all(GrammarId::Python, PYTHON)[5].shape, "numbers(a, b, c)");
    }
}
