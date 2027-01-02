//! `.resx` of .NET and the `strings.xml` of Android.

use std::ops::Range;

use roxmltree::{Document, Node};

use crate::{Edit, Entry, New, Texts, indent, line_end};

/// More is not looked at.
const MAX_NODES: u32 = 400_000;

fn document<'a>(text: &'a str, root: &str) -> Result<Document<'a>, (Range<usize>, String)> {
    let options = roxmltree::ParsingOptions {
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let doc = Document::parse_with_options(text, options).map_err(|e| {
        let pos = e.pos();
        let line = usize::try_from(pos.row).unwrap_or(1).saturating_sub(1);
        let begun: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        let begun = begun.min(text.len());
        let end = text[begun..].find('\n').map_or(text.len(), |n| begun + n);
        (begun..end, e.to_string())
    })?;
    if doc.root_element().tag_name().name() != root {
        let at = doc.root_element().range();
        return Err((
            at.start..at.start,
            format!("The file does not begin with <{root}>."),
        ));
    }
    Ok(doc)
}

/// The bytes between the tags, or all of an element without an inside.
fn inside(node: Node<'_, '_>, text: &str) -> Range<usize> {
    let whole = node.range();
    match (node.first_child(), node.last_child()) {
        (Some(first), Some(last)) => first.range().start..last.range().end,
        _ if text[whole.clone()].ends_with("/>") => whole,
        _ => {
            let close = text[whole.clone()]
                .rfind("</")
                .map_or(whole.end, |n| whole.start + n);
            close..close
        }
    }
}

fn all_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect()
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

/// More than text: a tag, or a part that is not to be read as XML.
fn is_rich(node: Node<'_, '_>, text: &str) -> bool {
    node.children().any(|c| !c.is_text()) || text[inside(node, text)].contains("<![CDATA[")
}

pub(crate) fn read_resx(text: &str) -> Texts {
    let mut out = Texts::default();
    let doc = match document(text, "root") {
        Ok(doc) => doc,
        Err(fault) => {
            out.faults.push(fault);
            return out;
        }
    };
    for node in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("data"))
    {
        let Some(name) = node.attribute_node("name") else {
            out.faults
                .push((node.range(), "This entry has no name.".into()));
            continue;
        };
        // Pictures, sizes and what the designer of forms notes for itself.
        let other = node.has_attribute("type") || node.has_attribute("mimetype");
        if other || name.value().starts_with(">>") {
            continue;
        }
        let Some(value) = child(node, "value") else {
            out.faults
                .push((node.range(), "This entry has no <value>.".into()));
            continue;
        };
        out.entries.push(Entry {
            key: name.value().to_owned(),
            form: None,
            text: all_text(value),
            note: child(node, "comment")
                .map(all_text)
                .filter(|n| !n.trim().is_empty()),
            plural: None,
            unsure: false,
            fixed: false,
            rich: is_rich(value, text),
            syntax: None,
            key_at: name.range_value(),
            text_at: inside(value, text),
            at: node.range(),
        });
    }
    out
}

pub(crate) fn read_android(text: &str) -> Texts {
    let mut out = Texts::default();
    let doc = match document(text, "resources") {
        Ok(doc) => doc,
        Err(fault) => {
            out.faults.push(fault);
            return out;
        }
    };
    for node in doc.root_element().children().filter(Node::is_element) {
        let forms = match node.tag_name().name() {
            "string" => None,
            "plurals" => Some(true),
            "string-array" => Some(false),
            _ => continue,
        };
        let Some(name) = node.attribute_node("name") else {
            out.faults
                .push((node.range(), "This entry has no name.".into()));
            continue;
        };
        // Texts for tablets and others stand beside the usual one.
        if node.attribute("product").is_some_and(|p| p != "default") {
            continue;
        }
        let before = node.prev_siblings().skip(1).find(|n| !n.is_text());
        let note = before.filter(Node::is_comment).and_then(|n| n.text());
        let note = note.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        let mut push = |from: Node<'_, '_>, form: Option<String>| {
            out.entries.push(Entry {
                key: name.value().to_owned(),
                form,
                text: android_said(&all_text(from)),
                note: note.clone(),
                plural: None,
                unsure: false,
                fixed: node.attribute("translatable") == Some("false"),
                rich: is_rich(from, text),
                syntax: None,
                key_at: name.range_value(),
                text_at: inside(from, text),
                at: node.range(),
            });
        };
        let items = node.children().filter(|n| n.has_tag_name("item"));
        match forms {
            None => push(node, None),
            Some(true) => items.for_each(|i| push(i, i.attribute("quantity").map(str::to_owned))),
            Some(false) => items
                .enumerate()
                .for_each(|(n, i)| push(i, Some(n.to_string()))),
        }
    }
    out
}

/// What Android shows for what is written.
fn android_said(written: &str) -> String {
    let (mut out, mut quoted, mut blank) = (String::new(), false, false);
    let mut chars = written.trim().chars();
    while let Some(c) = chars.next() {
        if c.is_whitespace() && !quoted {
            blank = true;
            continue;
        }
        if std::mem::take(&mut blank) {
            out.push(' ');
        }
        match c {
            '"' => quoted = !quoted,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let code: String = chars.clone().take(4).collect();
                    let c = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32);
                    match c.filter(|_| code.len() == 4) {
                        Some(c) => {
                            out.push(c);
                            chars.nth(3);
                        }
                        None => out.push_str("\\u"),
                    }
                }
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn escaped(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\'' if attribute => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn resx_text(text: &str, entry: &Entry, value: &str) -> String {
    let value = escaped(value, false).replace('\n', line_end(text));
    if text[entry.text_at.clone()].starts_with("<value") {
        return format!("<value>{value}</value>");
    }
    value
}

pub(crate) fn android_text(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '@' | '?' if out.is_empty() => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    let out = escaped(&out, false);
    // Blanks at the ends and beside each other are only kept in quotes.
    if value.starts_with(' ') || value.ends_with(' ') || value.contains("  ") {
        return format!("\"{out}\"");
    }
    out
}

/// Where a new element goes: after another, or after the last.
fn spot(text: &str, root: &str, after: Option<&Entry>) -> Result<(usize, String), String> {
    let doc = document(text, root).map_err(|(_, why)| why)?;
    let element = doc.root_element();
    let last = element.children().rfind(Node::is_element);
    let at = after
        .map(|e| e.at.clone())
        .or_else(|| last.map(|n| n.range()));
    if let Some(at) = at {
        return Ok((at.end, indent(text, at.start).to_owned()));
    }
    let whole = element.range();
    if text[whole.clone()].ends_with("/>") {
        return Err(format!(
            "The file has nothing in <{root}>. Write the first text by hand."
        ));
    }
    let open = text[whole.clone()]
        .find('>')
        .map_or(whole.start, |n| whole.start + n + 1);
    Ok((open, "  ".into()))
}

pub(crate) fn add_resx(
    text: &str,
    _: &Texts,
    new: &New,
    after: Option<&Entry>,
) -> Result<Vec<Edit>, String> {
    let [(None, value)] = new.texts.as_slice() else {
        return Err("This format has one text for a key.".into());
    };
    let (at, indent) = spot(text, "root", after)?;
    let end = line_end(text);
    let value = escaped(value, false).replace('\n', end);
    let mut with = format!(
        "{end}{indent}<data name=\"{}\" xml:space=\"preserve\">{end}{indent}{indent}<value>{value}</value>",
        escaped(&new.key, true)
    );
    if let Some(note) = &new.note {
        with += &format!(
            "{end}{indent}{indent}<comment>{}</comment>",
            escaped(note, false)
        );
    }
    with += &format!("{end}{indent}</data>");
    Ok(vec![Edit { at: at..at, with }])
}

pub(crate) fn add_android(
    text: &str,
    _: &Texts,
    new: &New,
    after: Option<&Entry>,
) -> Result<Vec<Edit>, String> {
    let (at, indent) = spot(text, "resources", after)?;
    let end = line_end(text);
    let name = escaped(&new.key, true);
    let with = match new.texts.as_slice() {
        [(None, value)] => {
            format!(
                "{end}{indent}<string name=\"{name}\">{}</string>",
                android_text(value)
            )
        }
        forms => {
            let array = forms
                .iter()
                .all(|(f, _)| f.as_ref().is_some_and(|f| is_number(f)));
            let tag = if array { "string-array" } else { "plurals" };
            let mut with = format!("{end}{indent}<{tag} name=\"{name}\">");
            for (form, value) in forms {
                let form = form.as_deref().ok_or("Each form has to have its name.")?;
                let form = match array {
                    true => String::new(),
                    false => format!(" quantity=\"{}\"", escaped(form, true)),
                };
                let value = android_text(value);
                with += &format!("{end}{indent}{indent}<item{form}>{value}</item>");
            }
            with + &format!("{end}{indent}</{tag}>")
        }
    };
    Ok(vec![Edit { at: at..at, with }])
}

pub(crate) fn is_number(form: &str) -> bool {
    !form.is_empty() && form.chars().all(|c| c.is_ascii_digit())
}

/// The head of a `.resx` without its texts.
pub(crate) fn blank_resx(like: &str) -> String {
    let doc = document(like, "root").ok();
    let first = doc.as_ref().and_then(|d| {
        let mut all = d.root_element().children();
        all.find(|n| {
            ["data", "metadata", "assembly"]
                .iter()
                .any(|t| n.has_tag_name(*t))
        })
    });
    let end = line_end(like);
    match first {
        Some(first) => {
            let head = like[..first.range().start].trim_end();
            format!("{head}{end}</root>{end}")
        }
        None => like.to_owned(),
    }
}
