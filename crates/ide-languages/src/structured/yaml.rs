//! YAML through the `saphyr-parser` event stream: no objects are built and
//! aliases are never expanded (an alias is a node naming its anchor), so
//! "billion laughs" documents cost one node per alias. Nesting, nodes and
//! aliases are bounded; the first scan error ends the parse.

use saphyr_parser::{Event, Parser, ScalarStyle};

use super::{Analysis, Builder, CharOffsets, Key, Kind, Limits, Node, Severity};

enum Frame {
    Mapping {
        id: Option<usize>,
        /// The key read and waiting for its value.
        key: Option<Key>,
    },
    Sequence {
        id: Option<usize>,
    },
    /// A collection used as a mapping key: skipped, its text is the key.
    ComplexKey {
        start: usize,
        depth: usize,
    },
}

pub(super) fn parse(text: &str, limits: Limits) -> Analysis {
    let offsets = CharOffsets::new(text);
    let mut out = Builder::new(limits);
    let mut stack: Vec<Frame> = Vec::new();
    let mut aliases = 0usize;
    let mut doc_start = 0usize;
    let slice = |range: std::ops::Range<usize>| -> &str {
        let (a, b) = (offsets.byte(range.start), offsets.byte(range.end));
        text.get(a..b.max(a)).unwrap_or("")
    };
    for item in Parser::new_from_str(text) {
        let (event, span) = match item {
            Ok(ok) => ok,
            Err(err) => {
                let at = err.marker().index();
                out.problem(
                    at..at + 1,
                    Severity::Error,
                    capitalise(err.info()),
                    "syntax",
                );
                break;
            }
        };
        let range = span.start.index()..span.end.index();
        // Inside a complex key: only track nesting.
        if let Some(Frame::ComplexKey { start, depth }) = stack.last_mut() {
            match event {
                Event::MappingStart(..) | Event::SequenceStart(..) => *depth += 1,
                Event::MappingEnd | Event::SequenceEnd => {
                    *depth -= 1;
                    if *depth == 0 {
                        let start = *start;
                        stack.pop();
                        let mut name: String = slice(start..range.end).chars().take(80).collect();
                        name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                        if let Some(Frame::Mapping { key, .. }) = stack.last_mut() {
                            *key = Some(Key {
                                name,
                                range: start..range.end,
                            });
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let expecting_key = matches!(stack.last(), Some(Frame::Mapping { key: None, .. }));
        let parent = match stack.last() {
            Some(Frame::Mapping { id, .. } | Frame::Sequence { id }) => *id,
            _ => None,
        };
        let mapping = matches!(event, Event::MappingStart(..));
        match event {
            Event::DocumentStart(_) => doc_start = range.start,
            Event::DocumentEnd => {}
            Event::StreamStart | Event::StreamEnd | Event::Nothing => {}
            Event::Scalar(value, style, anchor, tag) => {
                if expecting_key {
                    if let Some(Frame::Mapping { key, .. }) = stack.last_mut() {
                        *key = Some(Key {
                            name: value.chars().take(limits.max_scalar).collect(),
                            range,
                        });
                    }
                    continue;
                }
                let tag = tag.map(|t| format!("{}{}", t.handle, t.suffix));
                let kind = scalar_kind(&value, style, tag.as_deref());
                let (name, skip) = properties(slice(range.clone()));
                let mut node =
                    Node::new(kind, range.start + skip..range.end.max(range.start + skip));
                node.value = Some(value.into_owned());
                node.tag = tag;
                if anchor != 0 {
                    node.anchor = name.or_else(|| anchor_before(slice(doc_start..range.start)));
                }
                attach(&mut out, &mut stack, node, parent);
            }
            Event::Alias(_) => {
                aliases += 1;
                if aliases > limits.max_aliases {
                    out.problem(
                        range,
                        Severity::Warning,
                        format!("More than {} aliases: checks stop here", limits.max_aliases),
                        "too-many-aliases",
                    );
                    out.analysis.truncated = true;
                    break;
                }
                let name = slice(range.clone())
                    .trim_start_matches('*')
                    .trim()
                    .to_owned();
                if expecting_key {
                    if let Some(Frame::Mapping { key, .. }) = stack.last_mut() {
                        *key = Some(Key {
                            name: format!("*{name}"),
                            range,
                        });
                    }
                    continue;
                }
                let mut node = Node::new(Kind::Alias, range);
                node.alias = Some(name);
                attach(&mut out, &mut stack, node, parent);
            }
            Event::MappingStart(anchor, tag) | Event::SequenceStart(anchor, tag) => {
                if expecting_key {
                    stack.push(Frame::ComplexKey {
                        start: range.start,
                        depth: 1,
                    });
                    continue;
                }
                let depth = stack.len();
                if depth >= limits.max_depth {
                    out.problem(
                        range,
                        Severity::Warning,
                        format!(
                            "Nested more than {} levels deep: checks stop here",
                            limits.max_depth
                        ),
                        "too-deep",
                    );
                    out.analysis.truncated = true;
                    break;
                }
                let (name, skip) = properties(slice(range.clone()));
                let start = (range.start + skip).min(range.end.max(range.start));
                let mut node = Node::new(
                    if mapping { Kind::Object } else { Kind::Array },
                    start..range.end.max(start),
                );
                node.tag = tag.map(|t| format!("{}{}", t.handle, t.suffix));
                if anchor != 0 {
                    node.anchor = name.or_else(|| anchor_before(slice(doc_start..range.start)));
                }
                let id = attach(&mut out, &mut stack, node, parent);
                stack.push(if mapping {
                    Frame::Mapping { id, key: None }
                } else {
                    Frame::Sequence { id }
                });
            }
            Event::MappingEnd | Event::SequenceEnd => {
                if let Some(Frame::Mapping { id, .. } | Frame::Sequence { id }) = stack.pop()
                    && let Some(id) = id
                {
                    let node = &mut out.analysis.nodes[id];
                    node.range.end = node.range.end.max(range.end);
                    if let Some(&last) = node.children.last() {
                        let end = out.analysis.nodes[last].range.end;
                        out.analysis.nodes[id].range.end =
                            out.analysis.nodes[id].range.end.max(end);
                    }
                }
            }
        }
    }
    out.duplicate_keys(Severity::Error, &["<<"]);
    out.analysis
}

/// Add a value node: as the value of the pending key, or an element.
fn attach(
    out: &mut Builder,
    stack: &mut [Frame],
    mut node: Node,
    parent: Option<usize>,
) -> Option<usize> {
    if let Some(Frame::Mapping { key, .. }) = stack.last_mut() {
        node.key = key.take();
    }
    out.push(node, parent)
}

/// Node properties (`&anchor`, `!tag`) at the start of a node's text:
/// the anchor name and the chars they take, up to the value itself.
fn properties(text: &str) -> (Option<String>, usize) {
    let mut anchor = None;
    let mut chars = 0usize;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if first != '&' && first != '!' {
            break;
        }
        let token: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
        if first == '&' {
            anchor = Some(token[1..].to_owned()).filter(|a| !a.is_empty());
        }
        let ws = rest[token.len()..]
            .chars()
            .take_while(|c| c.is_whitespace())
            .count();
        if ws == 0 {
            // Properties end at the end of the node text.
            chars += token.chars().count();
            break;
        }
        chars += token.chars().count() + ws;
        rest = &rest[token.len()..];
        rest = &rest[rest.len() - rest.trim_start().len()..];
    }
    (anchor, chars)
}

/// The `&name` written just before a node (the parser gives ids only).
fn anchor_before(before: &str) -> Option<String> {
    let tail = before.trim_end();
    let tail = &tail[tail.len().saturating_sub(1024)..];
    let at = tail.rfind('&')?;
    let name: String = tail[at + 1..]
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, ',' | '[' | ']' | '{' | '}'))
        .collect();
    (!name.is_empty()).then_some(name)
}

/// YAML 1.2 core schema resolution of a scalar.
fn scalar_kind(value: &str, style: ScalarStyle, tag: Option<&str>) -> Kind {
    match tag {
        Some("tag:yaml.org,2002:str" | "!!str") => return Kind::String,
        Some("tag:yaml.org,2002:int" | "!!int") => return Kind::Integer,
        Some("tag:yaml.org,2002:float" | "!!float") => return Kind::Float,
        Some("tag:yaml.org,2002:bool" | "!!bool") => return Kind::Bool,
        Some("tag:yaml.org,2002:null" | "!!null") => return Kind::Null,
        _ => {}
    }
    if style != ScalarStyle::Plain {
        return Kind::String;
    }
    match value {
        "" | "~" | "null" | "Null" | "NULL" => Kind::Null,
        "true" | "True" | "TRUE" | "false" | "False" | "FALSE" => Kind::Bool,
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" | "-.inf" | "-.Inf" | "-.INF"
        | ".nan" | ".NaN" | ".NAN" => Kind::Float,
        v if is_int(v) => Kind::Integer,
        v if is_float(v) => Kind::Float,
        _ => Kind::String,
    }
}

fn is_int(v: &str) -> bool {
    if let Some(h) = v.strip_prefix("0x") {
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    if let Some(o) = v.strip_prefix("0o") {
        return !o.is_empty() && o.chars().all(|c| ('0'..='7').contains(&c));
    }
    let d = v.strip_prefix(['-', '+']).unwrap_or(v);
    !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())
}

fn is_float(v: &str) -> bool {
    let d = v.strip_prefix(['-', '+']).unwrap_or(v);
    let (mantissa, exponent) = match d.find(['e', 'E']) {
        Some(i) => (&d[..i], Some(&d[i + 1..])),
        None => (d, None),
    };
    let mantissa_ok = {
        let (a, b) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        (!a.is_empty() || !b.is_empty())
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
            && mantissa != "."
    };
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['-', '+']).unwrap_or(e);
        !e.is_empty() && e.chars().all(|c| c.is_ascii_digit())
    });
    mantissa_ok && exponent_ok && (mantissa.contains('.') || exponent.is_some())
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
