//! Where the caret is in a structured document, for completion: typing a
//! key of some object, or a value of some member, with the path from the
//! document root. Decided from the text before the caret (which may not
//! parse while it is being typed) and, for JSON, the analysis.

use super::schema::{SchemaCompletion, SchemaSet, property_completions, value_completions};
use super::{Analysis, Format, Kind, Segment};

/// Lines looked at above the caret (YAML parents, TOML tables).
const MAX_LINES_UP: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// Chars before the caret that the completion replaces.
    pub typed: usize,
    /// Path of the object whose keys may be completed.
    pub keys: Option<Vec<Segment>>,
    /// Path of the value that may be completed.
    pub value: Option<Vec<Segment>>,
    /// The caret is inside a JSON string (`"na|`): proposals close it.
    pub in_quotes: bool,
    /// TOML `[table]` header: keys only, no ` = `.
    pub header: bool,
}

/// One proposal, with the text to insert in this format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub label: String,
    pub insert: String,
    pub property: bool,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub deprecated: bool,
    pub required: bool,
}

fn is_token(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$' | '@' | '/')
}

/// The context at the end of `before` (the document text up to the caret).
pub fn context(format: Format, before: &str, analysis: Option<&Analysis>) -> Option<Context> {
    let line = before.rsplit('\n').next().unwrap_or(before);
    let mut typed = line.chars().rev().take_while(|&c| is_token(c)).count();
    // A reference (`"#/components/…`). Elsewhere `#` begins a comment.
    let mut back = line.chars().rev().skip(typed);
    if back.next() == Some('#') && matches!(back.next(), Some('"' | '\'')) {
        typed += 1;
    }
    let line_head: String = {
        let n = line.chars().count() - typed;
        line.chars().take(n).collect()
    };
    match format {
        Format::Json | Format::Jsonc => json(before, typed, analysis),
        Format::Yaml => yaml(before, &line_head, typed),
        Format::Toml => toml(before, &line_head, typed),
        // Callers pass the front matter's own format.
        Format::Markdown | Format::Lines(_) => None,
    }
}

fn json(before: &str, typed: usize, analysis: Option<&Analysis>) -> Option<Context> {
    let chars: Vec<char> = before.chars().rev().skip(typed).take(256).collect();
    let mut i = 0;
    let in_quotes = chars.first() == Some(&'"');
    if in_quotes {
        i += 1;
    }
    while chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    let caret = before.chars().count();
    let analysis = analysis?;
    let container = innermost_container(
        analysis,
        caret.saturating_sub(typed + usize::from(in_quotes)),
    );
    let container_path = container.map(|c| analysis.path_of(c)).unwrap_or_default();
    let container_kind = container.map(|c| analysis.nodes[c].kind);
    match chars.get(i) {
        Some('{') | Some(',') if container_kind == Some(Kind::Object) => Some(Context {
            typed,
            keys: Some(container_path),
            value: None,
            in_quotes,
            header: false,
        }),
        Some('[') | Some(',') if container_kind == Some(Kind::Array) => {
            let index = container.map_or(0, |c| analysis.nodes[c].children.len());
            let mut path = container_path;
            path.push(Segment::Index(index));
            Some(Context {
                typed,
                keys: None,
                value: Some(path),
                in_quotes,
                header: false,
            })
        }
        Some(':') => {
            // The key before the colon.
            let rest: String = chars[i + 1..].iter().rev().collect();
            let rest = rest.trim_end();
            let key = rest.strip_suffix('"')?;
            let start = key.rfind('"')?;
            let mut path = container_path;
            path.push(Segment::Key(key[start + 1..].to_owned()));
            Some(Context {
                typed,
                keys: None,
                value: Some(path),
                in_quotes,
                header: false,
            })
        }
        _ => None,
    }
}

fn innermost_container(analysis: &Analysis, offset: usize) -> Option<usize> {
    analysis
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.kind.is_container()
                && n.range.start < offset
                && offset <= n.range.end.max(n.range.start + 1)
        })
        .max_by_key(|(_, n)| n.range.start)
        .map(|(i, _)| i)
}

/// Indent of a YAML line: (column of a leading `- `, column of content).
fn yaml_line(line: &str) -> (Option<usize>, usize, &str) {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = &line[indent..];
    if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| (rest == "-").then_some(""))
    {
        let more = after.len() - after.trim_start_matches(' ').len();
        (
            Some(indent),
            indent + 2 + more,
            after.trim_start_matches(' '),
        )
    } else {
        (None, indent, rest)
    }
}

fn yaml_key(content: &str) -> Option<&str> {
    if content.starts_with('#') {
        return None;
    }
    let (key, _) = content.split_once(':')?;
    let key = key.trim().trim_matches(['"', '\'']);
    (!key.is_empty()).then_some(key)
}

/// The path of the mapping or sequence that holds content at `want`.
fn yaml_parents(lines: &[&str], mut want: usize) -> Vec<Segment> {
    let mut path = Vec::new();
    for line in lines.iter().rev().take(MAX_LINES_UP) {
        if want == 0 {
            break;
        }
        if line.trim_start().starts_with("---") && line.trim() == "---" {
            break;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let (dash, content_col, content) = yaml_line(line);
        match dash {
            Some(d) if d < want => {
                path.push(Segment::Index(0));
                want = d;
            }
            _ if content_col < want => {
                if let Some(key) = yaml_key(content) {
                    path.push(Segment::Key(key.to_owned()));
                }
                want = content_col;
            }
            _ => {}
        }
    }
    path.reverse();
    path
}

fn yaml(before: &str, line_head: &str, typed: usize) -> Option<Context> {
    let lines: Vec<&str> = before.split('\n').collect();
    let above = &lines[..lines.len() - 1];
    let (dash, content_col, content) = yaml_line(line_head);
    if content.trim().is_empty() {
        // Typing a key (or a scalar item after `- `).
        let mut path = yaml_parents(above, dash.unwrap_or(content_col));
        let value = dash.map(|_| {
            let mut p = path.clone();
            p.push(Segment::Index(0));
            p
        });
        if dash.is_some() {
            path.push(Segment::Index(0));
        }
        return Some(Context {
            typed,
            keys: Some(path),
            value,
            in_quotes: false,
            header: false,
        });
    }
    // `key: value`
    let key = yaml_key(content)?;
    if !content.trim_end().ends_with(':') && !content.contains(": ") {
        return None;
    }
    let mut path = yaml_parents(above, dash.map_or(content_col, |_| content_col));
    if dash.is_some() {
        path.push(Segment::Index(0));
    }
    path.push(Segment::Key(key.to_owned()));
    Some(Context {
        typed,
        keys: None,
        value: Some(path),
        in_quotes: false,
        header: false,
    })
}

fn toml_key_parts(text: &str) -> Vec<Segment> {
    text.split('.')
        .map(|p| p.trim().trim_matches(['"', '\'']))
        .filter(|p| !p.is_empty())
        .map(|p| Segment::Key(p.to_owned()))
        .collect()
}

fn toml(before: &str, line_head: &str, typed: usize) -> Option<Context> {
    let lines: Vec<&str> = before.split('\n').collect();
    let current = lines.last().copied().unwrap_or("");
    let head = line_head.trim_start();
    if let Some(name) = head.strip_prefix("[[").or_else(|| head.strip_prefix('[')) {
        // A table header: complete its last part.
        let typed_text: String = current
            .chars()
            .rev()
            .take(typed)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let mut path = toml_key_parts(name);
        let parts = toml_key_parts(&typed_text);
        if parts.len() > 1 {
            path.extend(parts[..parts.len() - 1].iter().cloned());
        }
        let typed = typed_text
            .rsplit('.')
            .next()
            .map_or(0, |t| t.chars().count());
        return Some(Context {
            typed,
            keys: Some(path),
            value: None,
            in_quotes: false,
            header: true,
        });
    }
    // The table this line is in.
    let mut table = Vec::new();
    for line in lines[..lines.len() - 1].iter().rev().take(MAX_LINES_UP) {
        let t = line.trim();
        if let Some(name) = t.strip_prefix("[[").and_then(|r| r.split("]]").next()) {
            table = toml_key_parts(name);
            table.push(Segment::Index(0));
            break;
        }
        if let Some(name) = t.strip_prefix('[').and_then(|r| r.split(']').next()) {
            table = toml_key_parts(name);
            break;
        }
    }
    if head.is_empty() {
        let typed_text: String = current
            .chars()
            .rev()
            .take(typed)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let parts = toml_key_parts(&typed_text);
        if parts.len() > 1 {
            table.extend(parts[..parts.len() - 1].iter().cloned());
        }
        let typed = typed_text
            .rsplit('.')
            .next()
            .map_or(0, |t| t.chars().count());
        return Some(Context {
            typed,
            keys: Some(table),
            value: None,
            in_quotes: false,
            header: false,
        });
    }
    let (key, value) = head.split_once('=')?;
    if !value.trim().is_empty() && !value.trim().starts_with('"') {
        return None;
    }
    let in_quotes = value.trim() == "\"";
    table.extend(toml_key_parts(key));
    Some(Context {
        typed,
        keys: None,
        value: Some(table),
        in_quotes,
        header: false,
    })
}

/// Proposals for a context, with insert text for the format.
pub fn proposals(
    format: Format,
    set: &SchemaSet,
    ctx: &Context,
    analysis: Option<&Analysis>,
) -> Vec<Proposal> {
    let mut out = Vec::new();
    if let Some(path) = &ctx.keys {
        let existing: Vec<String> = analysis
            .and_then(|a| node_at_path(a, path))
            .map(|(a, n)| {
                a.nodes[n]
                    .children
                    .iter()
                    .filter_map(|&c| a.nodes[c].key.as_ref().map(|k| k.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let existing: Vec<&str> = existing.iter().map(String::as_str).collect();
        for c in property_completions(set, path, &existing) {
            let insert = match (format, ctx.header) {
                (_, true) => c.label.clone(),
                (Format::Json | Format::Jsonc, _) if ctx.in_quotes => format!("{}\": ", c.label),
                (Format::Json | Format::Jsonc, _) => format!("\"{}\": ", c.label),
                (Format::Yaml | Format::Markdown | Format::Lines(_), _) => {
                    format!("{}: ", yaml_scalar(&c.label))
                }
                (Format::Toml, _) => format!("{} = ", toml_key(&c.label)),
            };
            out.push(proposal(c, insert, true));
        }
    }
    if let Some(path) = &ctx.value {
        for c in value_completions(set, path) {
            let insert = match format {
                Format::Yaml => match serde_json::from_str::<serde_json::Value>(&c.label) {
                    Ok(serde_json::Value::String(s)) => yaml_scalar(&s),
                    _ => c.label.clone(),
                },
                _ if ctx.in_quotes => c.label.strip_prefix('"').unwrap_or(&c.label).to_owned(),
                _ => c.label.clone(),
            };
            out.push(proposal(c, insert, false));
        }
    }
    out
}

fn proposal(c: SchemaCompletion, insert: String, property: bool) -> Proposal {
    Proposal {
        label: c.label,
        insert,
        property,
        detail: c.detail,
        documentation: c.documentation,
        deprecated: c.deprecated,
        required: c.required,
    }
}

fn node_at_path<'a>(a: &'a Analysis, path: &[Segment]) -> Option<(&'a Analysis, usize)> {
    let mut node = *a.documents.first()?;
    for segment in path {
        node = match segment {
            Segment::Key(k) => a.member(node, k)?,
            Segment::Index(i) => *a.nodes[node].children.get(*i)?,
        };
    }
    Some((a, node))
}

/// A YAML plain scalar when that is safe, otherwise a quoted one.
fn yaml_scalar(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        && !matches!(
            s,
            "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
        )
        && s.parse::<f64>().is_err();
    if plain {
        s.to_owned()
    } else {
        serde_json::Value::String(s.to_owned()).to_string()
    }
}

fn toml_key(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        s.to_owned()
    } else {
        serde_json::Value::String(s.to_owned()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structured::{Limits, analyze};

    fn key(path: &[&str]) -> Vec<Segment> {
        path.iter()
            .map(|p| match p.parse::<usize>() {
                Ok(i) => Segment::Index(i),
                Err(_) => Segment::Key((*p).to_owned()),
            })
            .collect()
    }

    #[test]
    fn yaml_contexts_follow_indentation_and_sequences() {
        let text =
            "on: push\njobs:\n  build:\n    runs-on: x\n    steps:\n      - uses: a\n        wi";
        let c = context(Format::Yaml, text, None).unwrap();
        assert_eq!(c.keys, Some(key(&["jobs", "build", "steps", "0"])));
        assert_eq!(c.typed, 2);
        let text = "jobs:\n  build:\n    ";
        assert_eq!(
            context(Format::Yaml, text, None).unwrap().keys,
            Some(key(&["jobs", "build"]))
        );
        let text = "jobs:\n  build:\n    steps:\n      - ";
        let c = context(Format::Yaml, text, None).unwrap();
        assert_eq!(c.keys, Some(key(&["jobs", "build", "steps", "0"])));
        let text = "defaults:\n  run:\n    shell: ba";
        let c = context(Format::Yaml, text, None).unwrap();
        assert_eq!(
            (c.value, c.typed),
            (Some(key(&["defaults", "run", "shell"])), 2)
        );
        let text = "a: 1\n---\nna";
        assert_eq!(
            context(Format::Yaml, text, None).unwrap().keys,
            Some(vec![])
        );
    }

    #[test]
    fn toml_contexts_follow_tables_and_dotted_keys() {
        let c = context(Format::Toml, "[package]\nname = \"x\"\ned", None).unwrap();
        assert_eq!((c.keys, c.typed), (Some(key(&["package"])), 2));
        let c = context(Format::Toml, "[[bin]]\nna", None).unwrap();
        assert_eq!(c.keys, Some(key(&["bin", "0"])));
        let c = context(Format::Toml, "[package]\nedition = ", None).unwrap();
        assert_eq!(c.value, Some(key(&["package", "edition"])));
        let c = context(Format::Toml, "[package]\nedition = \"", None).unwrap();
        assert!(c.in_quotes);
        let c = context(Format::Toml, "[pack", None).unwrap();
        assert_eq!((c.keys, c.header, c.typed), (Some(vec![]), true, 4));
        let c = context(Format::Toml, "[package]\nmetadata.do", None).unwrap();
        assert_eq!((c.keys, c.typed), (Some(key(&["package", "metadata"])), 2));
    }

    #[test]
    fn json_contexts_use_the_analysis() {
        let text = "{\n  \"compilerOptions\": {\n    \"str\n  }\n}";
        let caret = text.find("\"str").unwrap() + 4;
        let a = analyze(Format::Json, text, Limits::default());
        let c = context(Format::Json, &text[..caret], Some(&a)).unwrap();
        assert_eq!(
            (c.keys, c.typed, c.in_quotes),
            (Some(key(&["compilerOptions"])), 3, true)
        );
        let text = "{\"edition\": ";
        let a = analyze(Format::Json, text, Limits::default());
        let c = context(Format::Json, text, Some(&a)).unwrap();
        assert_eq!(c.value, Some(key(&["edition"])));
    }

    #[test]
    fn proposals_are_written_in_the_files_format() {
        let schema = serde_json::json!({"properties": {"edition": {"enum": ["2021", "2024"]}, "build-dir": {"type": "string"}}});
        let set = SchemaSet::single("s", schema);
        let ctx = Context {
            typed: 0,
            keys: Some(vec![]),
            value: None,
            in_quotes: false,
            header: false,
        };
        let toml: Vec<String> = proposals(Format::Toml, &set, &ctx, None)
            .into_iter()
            .map(|p| p.insert)
            .collect();
        assert_eq!(toml, ["build-dir = ", "edition = "]);
        let yaml: Vec<String> = proposals(Format::Yaml, &set, &ctx, None)
            .into_iter()
            .map(|p| p.insert)
            .collect();
        assert_eq!(yaml, ["build-dir: ", "edition: "]);
        let json: Vec<String> = proposals(
            Format::Json,
            &set,
            &Context {
                in_quotes: true,
                ..ctx.clone()
            },
            None,
        )
        .into_iter()
        .map(|p| p.insert)
        .collect();
        assert_eq!(json, ["build-dir\": ", "edition\": "]);
        let value = Context {
            typed: 0,
            keys: None,
            value: Some(key(&["edition"])),
            in_quotes: false,
            header: false,
        };
        let yaml: Vec<String> = proposals(Format::Yaml, &set, &value, None)
            .into_iter()
            .map(|p| p.insert)
            .collect();
        assert_eq!(
            yaml,
            ["\"2021\"", "\"2024\""],
            "numbers stay quoted strings in YAML"
        );
        let toml: Vec<String> = proposals(Format::Toml, &set, &value, None)
            .into_iter()
            .map(|p| p.insert)
            .collect();
        assert_eq!(toml, ["\"2021\"", "\"2024\""]);
        let a = analyze(Format::Toml, "edition = \"2021\"\n", Limits::default());
        let left: Vec<String> = proposals(Format::Toml, &set, &ctx, Some(&a))
            .into_iter()
            .map(|p| p.label)
            .collect();
        assert_eq!(left, ["build-dir"], "existing keys are not proposed");
    }
}
