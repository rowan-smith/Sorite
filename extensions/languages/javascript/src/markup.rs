//! The elements that JSX writes (P4E-046), from its syntax.

use ide_language_api::markup::{
    Attribute, Content, Element, MAX_ELEMENTS, Markup, MarkupReader, Value,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{pairs, parse, string_value, text};

#[derive(Debug)]
pub struct Jsx;

/// How deep elements are followed.
const MAX_DEPTH: usize = 400;

impl MarkupReader for Jsx {
    fn extensions(&self) -> &'static [&'static str] {
        &["jsx", "tsx", "js", "mjs", "cjs"]
    }

    fn read(&self, rel: &str, source: &str) -> Option<Markup> {
        let out = Markup {
            complete: true,
            ..Markup::default()
        };
        // Every element ends with one of these, and most programs have none.
        if !source.contains("</") && !source.contains("/>") {
            return Some(out);
        }
        let tree = parse(rel, source)?;
        let mut read = Reading { source, out };
        read.inside(tree.root_node(), None, 0);
        Some(read.out)
    }

    /// In the start tag: before an element there can be text or code.
    fn comment(&self, _: &str, element: &Element, said: &str) -> (usize, String) {
        (element.name_at.end, format!(" /* {said} */"))
    }
}

struct Reading<'a> {
    source: &'a str,
    out: Markup,
}

fn children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

/// What HTML calls an attribute of React.
fn html_name(name: &str) -> String {
    match name {
        "htmlFor" => "for".into(),
        "className" => "class".into(),
        "httpEquiv" => "http-equiv".into(),
        _ => name.to_ascii_lowercase(),
    }
}

fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

impl Reading<'_> {
    /// Find elements below a node that is none itself.
    fn inside(&mut self, node: Node<'_>, parent: Option<usize>, depth: usize) {
        // Programs nest deeper than elements do: no recursion for them.
        let mut stack = children(node);
        stack.reverse();
        while let Some(node) = stack.pop() {
            match node.kind() {
                "jsx_element" | "jsx_self_closing_element" | "jsx_fragment" => {
                    self.element(node, parent, false, depth + 1);
                }
                "comment" => self.comment(node),
                _ => stack.extend(children(node).into_iter().rev()),
            }
        }
    }

    fn comment(&mut self, node: Node<'_>) {
        let said = text(node, self.source);
        let bare = match said.strip_prefix("//") {
            Some(line) => line,
            None => said.trim_start_matches("/*").trim_end_matches("*/"),
        };
        let bare = bare.trim_matches(|c: char| c.is_whitespace() || c == '*');
        (self.out.comments).push((node.byte_range(), bare.to_owned()));
    }

    /// `shown`: it is always there as content of `parent`, and not only on
    /// a condition.
    fn element(&mut self, node: Node<'_>, parent: Option<usize>, shown: bool, depth: usize) {
        if self.out.elements.len() >= MAX_ELEMENTS || depth > MAX_DEPTH {
            self.out.complete = false;
            return;
        }
        let start = match node.kind() {
            "jsx_self_closing_element" => node,
            _ => (node.child_by_field_name("open_tag"))
                .or_else(|| {
                    let all = children(node);
                    all.into_iter().find(|c| c.kind() == "jsx_opening_element")
                })
                .unwrap_or(node),
        };
        let Some(name) = start.child_by_field_name("name") else {
            // A fragment is not there in the page: what is in it belongs to
            // what is around it.
            self.contents(node, parent, shown, depth);
            return;
        };
        let written = text(name, self.source);
        let html = (written.chars().next()).is_some_and(|c| c.is_ascii_lowercase())
            && !written.contains(['-', '.']);
        let index = self.out.elements.len();
        self.out.elements.push(Element {
            name: written.to_owned(),
            component: !html,
            at: start.byte_range(),
            name_at: name.byte_range(),
            parent,
            ..Element::default()
        });
        if shown && let Some(parent) = parent {
            (self.out.elements[parent].content).push(Content::Element(index));
        }
        for given in children(start) {
            match given.kind() {
                "jsx_attribute" => self.attribute(given, index, depth),
                // `{...props}`
                "jsx_expression" => self.out.elements[index].spread = true,
                "comment" => self.comment(given),
                _ => {}
            }
        }
        if node.kind() != "jsx_self_closing_element" {
            self.contents(node, Some(index), true, depth);
        }
    }

    fn contents(&mut self, node: Node<'_>, parent: Option<usize>, shown: bool, depth: usize) {
        for child in children(node) {
            let content = match child.kind() {
                "jsx_opening_element" | "jsx_closing_element" => continue,
                "jsx_element" | "jsx_self_closing_element" | "jsx_fragment" => {
                    self.element(child, parent, shown, depth + 1);
                    continue;
                }
                "jsx_expression" => {
                    let inner = children(child);
                    let all_comments = inner.iter().all(|n| n.kind() == "comment");
                    self.inside(child, parent, depth);
                    if all_comments {
                        continue;
                    }
                    match &inner[..] {
                        [one] if matches!(one.kind(), "string" | "number") => {
                            let said = string_value(*one, self.source);
                            if said.is_some_and(|s| s.trim().is_empty()) {
                                continue;
                            }
                            let at = one.byte_range();
                            let quote = usize::from(one.kind() == "string");
                            Content::Text(at.start + quote..at.end - quote)
                        }
                        _ => Content::Unknown,
                    }
                }
                _ if text(child, self.source).trim().is_empty() => continue,
                _ => Content::Text(child.byte_range()),
            };
            if let Some(parent) = parent {
                self.out.elements[parent].content.push(content);
            }
        }
    }

    fn attribute(&mut self, node: Node<'_>, element: usize, depth: usize) {
        let parts = children(node);
        let Some(name) = parts.first() else {
            return;
        };
        let html = html_name(text(*name, self.source));
        let (value, value_at) = match parts.get(1) {
            None => (Value::Bare, None),
            Some(v) if v.kind() == "string" => {
                let at = v.byte_range();
                let inner = at.start + 1..at.end.saturating_sub(1).max(at.start + 1);
                let said = self.source.get(inner.clone()).unwrap_or("");
                (Value::Text(said.to_owned()), Some(inner))
            }
            Some(v) => {
                // An element that is given stands below this one.
                self.inside(*v, Some(element), depth);
                let inner = children(*v);
                let one = inner.iter().find(|n| n.kind() != "comment");
                match one.map(|n| (n.kind(), *n)) {
                    Some(("null" | "undefined" | "false", _)) if !html.starts_with("aria-") => {
                        return;
                    }
                    Some(("null" | "undefined", _)) => return,
                    Some(("number" | "true" | "false", n)) => {
                        let said = text(n, self.source).to_owned();
                        (Value::Text(said), Some(n.byte_range()))
                    }
                    Some(("unary_expression", n))
                        if text(n, self.source).trim().parse::<f64>().is_ok() =>
                    {
                        let said = text(n, self.source).to_owned();
                        (Value::Text(said), Some(n.byte_range()))
                    }
                    Some(("string" | "template_string", n)) => match string_value(n, self.source) {
                        Some(said) => {
                            let at = n.start_byte() + 1..n.end_byte() - 1;
                            (Value::Text(said), Some(at))
                        }
                        None => (Value::Unknown, None),
                    },
                    Some(("object", n)) if html == "style" => (self.style(n), None),
                    _ => (Value::Unknown, None),
                }
            }
        };
        let of = &mut self.out.elements[element];
        if matches!(html.as_str(), "dangerouslysetinnerhtml" | "children") {
            of.content.push(Content::Unknown);
        }
        of.attributes.push(Attribute {
            name: html,
            value,
            at: name.byte_range(),
            value_at,
        });
    }

    /// `style={{ … }}` as a style is written in HTML. A value that is not
    /// known stands as `unknown()`.
    fn style(&self, object: Node<'_>) -> Value {
        if children(object)
            .iter()
            .any(|n| n.kind() == "spread_element")
        {
            return Value::Unknown;
        }
        let all = pairs(object, self.source).into_iter().map(|(name, value)| {
            let said = match value.kind() {
                "number" => Some(text(value, self.source).to_owned()),
                _ => string_value(value, self.source),
            };
            let said = said.unwrap_or_else(|| "unknown()".into());
            format!("{}: {said}", kebab(&name))
        });
        Value::Text(all.collect::<Vec<_>>().join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(source: &str) -> Vec<String> {
        let read = Jsx.read("a.jsx", source).unwrap();
        let all = read.elements.iter().map(|e| {
            let given = e.attributes.iter().map(|a| match &a.value {
                Value::Bare => a.name.clone(),
                Value::Text(t) => format!("{}={t}", a.name),
                Value::Unknown => format!("{}=?", a.name),
            });
            let content = e.content.iter().map(|c| match c {
                Content::Element(n) => read.elements[*n].name.clone(),
                Content::Text(at) => format!("'{}'", source[at.clone()].trim()),
                Content::Unknown => "?".into(),
            });
            format!(
                "{}{}{} [{}] {}{}",
                e.parent
                    .map_or(String::new(), |p| format!("{}>", read.elements[p].name)),
                e.name,
                if e.component { "*" } else { "" },
                given.collect::<Vec<_>>().join(" "),
                content.collect::<Vec<_>>().join(" "),
                if e.spread { " ..." } else { "" }
            )
        });
        all.collect()
    }

    #[test]
    fn elements_attributes_and_contents_are_read() {
        let all = said(
            "const A = ({ name, ...rest }) => (\n  <div {...rest} tabIndex={-1}>\n    {/* said */}\n    <><label htmlFor='x'>Name</label></>\n    {name && <img alt={name} src=\"a.png\" />}\n    <Icon.Big icon={<svg />} />\n    <button aria-hidden={false} disabled={false} title={null}>{'Go'}</button>\n  </div>\n);\n",
        );
        assert_eq!(
            all,
            [
                "div [tabindex=-1] label ? Icon.Big button ...",
                "div>label [for=x] 'Name'",
                "div>img [alt=? src=a.png] ",
                "div>Icon.Big* [icon=?] ",
                "Icon.Big>svg [] ",
                "div>button [aria-hidden=false] 'Go'",
            ]
        );
    }

    #[test]
    fn styles_read_as_html_writes_them() {
        let all = said("<p style={{ backgroundColor: '#fff', color: c, zIndex: 2 }} />;\n");
        assert_eq!(
            all,
            ["p [style=background-color: #fff; color: unknown(); z-index: 2] "]
        );
        assert_eq!(said("<p style={{ ...s }} />;"), ["p [style=?] "]);
        assert!(said("a < b; f<T>(x);").is_empty());
    }

    #[test]
    fn comments_are_kept() {
        let read = Jsx
            .read("a.tsx", "// one\nconst a = <p>{/* two */}</p>;\n")
            .unwrap();
        let said: Vec<&str> = read.comments.iter().map(|c| c.1.as_str()).collect();
        assert_eq!(said, ["one", "two"]);
        assert!(read.elements[0].content.is_empty());
    }

    #[test]
    fn a_comment_goes_into_the_start_tag() {
        let source = "const A = () => ok && <img src={a} />;";
        let read = Jsx.read("a.jsx", source).unwrap();
        let (at, comment) = Jsx.comment(source, &read.elements[0], "said");
        let mut now = source.to_owned();
        now.insert_str(at, &comment);
        assert_eq!(now, "const A = () => ok && <img /* said */ src={a} />;");
        let again = Jsx.read("a.jsx", &now).unwrap();
        assert!(again.complete);
        assert_eq!(again.comments[0].1, "said");
        assert_eq!(again.elements[0].attributes, {
            let mut all = read.elements[0].attributes.clone();
            for a in &mut all {
                a.at = a.at.start + comment.len()..a.at.end + comment.len();
                let moved =
                    |at: std::ops::Range<usize>| at.start + comment.len()..at.end + comment.len();
                a.value_at = a.value_at.take().map(moved);
            }
            all
        });
    }
}
