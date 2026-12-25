//! Configuration keys of Spring projects (P4-035): the keys that
//! `application.properties`, `application.yml` and their profile variants
//! set, and the Java that reads them (`@Value("${…}")`,
//! `@ConfigurationProperties`, `Environment.getProperty`). Keys are
//! compared as Spring's relaxed binding does, without case, `-` and `_`.
//! Names are not resolved, so the links are approximate, and values are
//! never read.

use ide_language_api::relations::{
    Anchor, End, FileInput, KeyPrompt, MAX_ANCHORS_PER_FILE, Positions, RelationKind,
    RelationProvider, RelationSpec, clip,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{descendants, parse, position, text};

#[derive(Debug, Default)]
pub struct SpringProperties;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.spring-properties",
    kinds: &[RelationKind::ConfigBinding],
    extensions: &["java", "properties", "yml", "yaml"],
    file_names: &[],
    heuristic: false,
};

const PREFIX: &str = "spring:";
/// Deepest mapping followed.
const MAX_DEPTH: usize = 32;
/// Methods of `Environment` whose first argument is a key.
const READERS: [&str; 2] = ["getProperty", "getRequiredProperty"];

/// The extension of an `application` file of any profile.
fn settings_file(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    ((stem == "application" || stem.starts_with("application-")) && ext != "java").then_some(ext)
}

/// Whether `code` reads properties from Spring's environment rather than
/// from `System` or a `Properties` object.
fn is_environment(receiver: &str) -> bool {
    let last = receiver.rsplit('.').next().unwrap_or(receiver).trim();
    let last = last.trim_end_matches("()").to_ascii_lowercase();
    last == "env" || last.ends_with("environment")
}

/// `spring.main.banner-mode` and `spring.main.bannerMode` are one key.
fn normalise(key: &str) -> String {
    key.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn anchor(end: End, key: &str, name: &str, at: (u32, u32), evidence: &str) -> Anchor {
    Anchor {
        kind: RelationKind::ConfigBinding,
        end,
        key: clip(&format!("{PREFIX}{}", normalise(key))),
        name: clip(name),
        line: at.0,
        character: at.1,
        evidence: clip(evidence),
        file_level: false,
    }
}

impl RelationProvider for SpringProperties {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        match settings_file(input.file_name()) {
            Some("properties") => properties(input.text, out),
            Some("yml" | "yaml") => yaml(input.text, out),
            _ if input.rel.ends_with(".java")
                && (input.text.contains("${")
                    || input.text.contains("@ConfigurationProperties")
                    || READERS.iter().any(|m| input.text.contains(m))) =>
            {
                uses(input.text, out);
            }
            _ => {}
        }
    }

    fn key_prompt(&self, rel: &str, before: &str) -> Option<KeyPrompt> {
        if !rel.ends_with(".java") || before.matches('"').count().is_multiple_of(2) {
            return None;
        }
        let quote = before.rfind('"')?;
        let written = &before[quote + 1..];
        let code = before[..quote].trim_end();
        let start = if let Some(open) = written.rfind("${") {
            let typed = &written[open + 2..];
            if typed.contains(['}', ':']) || !code.contains("@Value") {
                return None;
            }
            quote + 1 + open + 2
        } else {
            let whole = code.ends_with("@ConfigurationProperties(")
                || (code.contains("@ConfigurationProperties(")
                    && code
                        .strip_suffix('=')
                        .is_some_and(|c| c.trim_end().ends_with("prefix")))
                || READERS.iter().any(|m| {
                    code.strip_suffix('(')
                        .and_then(|c| c.strip_suffix(m))
                        .and_then(|c| c.strip_suffix('.'))
                        .is_some_and(is_environment)
                });
            if !whole {
                return None;
            }
            quote + 1
        };
        Some(KeyPrompt {
            start,
            scope: PREFIX.to_owned(),
            separator: '.',
            implied: 0,
        })
    }
}

/// The keys a Java file reads.
fn uses(src: &str, out: &mut Vec<Anchor>) {
    let Some(tree) = parse(src) else {
        return;
    };
    for literal in descendants(tree.root_node(), &["string_literal"], 100_000) {
        if out.len() >= MAX_ANCHORS_PER_FILE {
            return;
        }
        let written = text(literal, src);
        let Some(inner) = written
            .strip_prefix('"')
            .and_then(|w| w.strip_suffix('"'))
            .filter(|w| !w.is_empty() && !w.contains(['\\', '\n']))
        else {
            continue;
        };
        let (line, column) = position(literal, src);
        match reader(literal, src) {
            Some(Reader::Value) => {
                // `${a.b:${c.d}}`: each name, without its default.
                let mut from = 0;
                while let Some(open) = inner[from..].find("${") {
                    let start = from + open + 2;
                    let end = inner[start..]
                        .find([':', '}', '$'])
                        .map_or(inner.len(), |e| start + e);
                    let key = &inner[start..end];
                    if !key.is_empty() {
                        let before = ide_language_api::relations::utf16_column(inner, start);
                        let at = (line, column + 1 + before);
                        out.push(anchor(End::Source, key, key, at, "@Value"));
                    }
                    from = start;
                }
            }
            Some(Reader::Prefix) => out.push(anchor(
                End::Source,
                inner,
                inner,
                (line, column + 1),
                "@ConfigurationProperties",
            )),
            Some(Reader::Property(how)) => {
                out.push(anchor(End::Source, inner, inner, (line, column + 1), how));
            }
            None => {}
        }
    }
}

enum Reader {
    Value,
    Prefix,
    Property(&'static str),
}

/// What reads the key in `literal`.
fn reader(literal: Node<'_>, src: &str) -> Option<Reader> {
    let mut element = None;
    let mut node = literal.parent()?;
    if node.kind() == "element_value_pair" {
        element = node.child_by_field_name("key").map(|k| text(k, src));
        node = node.parent()?;
    }
    let owner = node.parent()?;
    match node.kind() {
        "annotation_argument_list" => {
            let name = text(owner.child_by_field_name("name")?, src);
            match (name.rsplit('.').next()?, element) {
                ("Value", None | Some("value")) => Some(Reader::Value),
                ("ConfigurationProperties", None | Some("value" | "prefix")) => {
                    Some(Reader::Prefix)
                }
                _ => None,
            }
        }
        "argument_list" if owner.kind() == "method_invocation" => {
            let name = text(owner.child_by_field_name("name")?, src);
            let how = READERS.iter().find(|m| **m == name)?;
            let receiver = text(owner.child_by_field_name("object")?, src);
            let first = node.named_child(0)?.id() == literal.id();
            (first && is_environment(receiver)).then_some(Reader::Property(how))
        }
        _ => None,
    }
}

/// `key=value`, `key: value` and `key value` lines.
fn properties(src: &str, out: &mut Vec<Anchor>) {
    let mut positions = Positions::new(src);
    let mut at = 0;
    let mut continued = false;
    for whole in src.split_inclusive('\n') {
        let start = at;
        at += whole.len();
        let line = whole.trim_end_matches(['\n', '\r']);
        let was = continued;
        let slashes = line.len() - line.trim_end_matches('\\').len();
        let key_line = line.trim_start();
        let comment = !was && key_line.starts_with(['#', '!']);
        continued = !comment && slashes % 2 == 1;
        if was || comment || key_line.is_empty() || out.len() >= MAX_ANCHORS_PER_FILE {
            continue;
        }
        let key = key_line
            .split(|c: char| matches!(c, '=' | ':') || c.is_whitespace())
            .next()
            .unwrap_or_default();
        if key.is_empty() || key.contains('\\') {
            continue;
        }
        let place = positions.at(start + line.len() - key_line.len());
        out.push(anchor(End::Target, key, key, place, key));
    }
}

/// The keys of nested block mappings. What is inside a list, a flow
/// mapping or a block of text is left out.
fn yaml(src: &str, out: &mut Vec<Anchor>) {
    let mut positions = Positions::new(src);
    let mut at = 0;
    // (indent, length of the path without this key)
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut path = String::new();
    // Lines deeper than this belong to a list item or a block of text.
    let mut skip: Option<usize> = None;
    for whole in src.split_inclusive('\n') {
        let start = at;
        at += whole.len();
        let line = whole.trim_end();
        let content = line.trim_start_matches(' ');
        let indent = line.len() - content.len();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        if out.len() >= MAX_ANCHORS_PER_FILE {
            return;
        }
        if content == "---" || content == "..." || content.starts_with("--- ") {
            open.clear();
            path.clear();
            skip = None;
            continue;
        }
        if let Some(limit) = skip {
            if indent > limit {
                continue;
            }
            skip = None;
        }
        if content == "-" || content.starts_with("- ") {
            skip = Some(indent);
            continue;
        }
        while let Some((i, len)) = open.last().copied() {
            if i < indent {
                break;
            }
            path.truncate(len);
            open.pop();
        }
        let Some((key, quoted, rest)) = yaml_key(content) else {
            continue;
        };
        let whole_key = if path.is_empty() {
            key.to_owned()
        } else {
            format!("{path}.{key}")
        };
        let place = positions.at(start + indent + quoted);
        out.push(anchor(End::Target, &whole_key, key, place, &whole_key));
        if rest.starts_with(['|', '>']) {
            skip = Some(indent);
        } else if rest.is_empty() && open.len() < MAX_DEPTH {
            open.push((indent, path.len()));
            path = whole_key;
        }
    }
}

/// The key of `key: rest`, how many quotes come before it, and the rest
/// without a comment.
fn yaml_key(content: &str) -> Option<(&str, usize, &str)> {
    let (key, quoted, after) = match content.chars().next()? {
        q @ ('"' | '\'') => {
            let end = content[1..].find(q)? + 1;
            (&content[1..end], 1, &content[end + 1..])
        }
        '{' | '[' | '?' | '&' | '*' | '!' | '%' | '@' => return None,
        _ => {
            let end = content
                .find(": ")
                .or_else(|| content.strip_suffix(':').map(str::len))?;
            (&content[..end], 0, &content[end..])
        }
    };
    let rest = after.strip_prefix(':')?.trim_start();
    let rest = if rest.starts_with('#') { "" } else { rest };
    (!key.is_empty() && !key.contains(['\\', '#'])).then_some((key, quoted, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rel: &str, text: &str) -> Vec<(String, String, u32, u32)> {
        let mut out = Vec::new();
        SpringProperties.anchors(
            &FileInput {
                rel,
                text,
                declarations: &Vec::new,
            },
            &mut out,
        );
        out.into_iter()
            .map(|a| (a.key, a.name, a.line, a.character))
            .collect()
    }

    fn row(key: &str, name: &str, line: u32, character: u32) -> (String, String, u32, u32) {
        (format!("spring:{key}"), name.into(), line, character)
    }

    #[test]
    fn properties_and_yaml_give_the_same_keys() {
        assert_eq!(
            read(
                "src/main/resources/application-dev.properties",
                "# shop.no=1\nshop.mail-host = a\\\n  shop.not=b\n\n  shop.port:2\nshop.on\n"
            ),
            [
                row("shop.mailhost", "shop.mail-host", 1, 0),
                row("shop.port", "shop.port", 4, 2),
                row("shop.on", "shop.on", 5, 0),
            ]
        );
        let yaml = "shop: # all\n  mailHost: a # b\n  'é port': 2\n  notes: |\n    text: no\n  list:\n    - inner: no\n      more: no\n  flow: {a: 1}\nspring.main.banner-mode: off\n---\nshop:\n  on: true\n";
        assert_eq!(
            read("application.yml", yaml),
            [
                row("shop", "shop", 0, 0),
                row("shop.mailhost", "mailHost", 1, 2),
                row("shop.é port", "é port", 2, 3),
                row("shop.notes", "notes", 3, 2),
                row("shop.list", "list", 5, 2),
                row("shop.flow", "flow", 8, 2),
                row("spring.main.bannermode", "spring.main.banner-mode", 9, 0),
                row("shop", "shop", 11, 0),
                row("shop.on", "on", 12, 2),
            ]
        );
        assert!(read("docker-compose.yml", yaml).is_empty());
        assert!(read("messages.properties", "a=b").is_empty());
    }

    #[test]
    fn code_gives_the_keys_it_reads() {
        let text = r#"@ConfigurationProperties(prefix = "shop")
class A {
  @Value("${shop.mail-host:${shop.fallback}}") String host;
  @Value("plain") String plain;
  String a(Environment env, Properties p) {
    p.getProperty("shop.no");
    System.getProperty("shop.no");
    log("${shop.no}");
    return env.getProperty("shop.port", "shop.no");
  }
}"#;
        assert_eq!(
            read("A.java", text),
            [
                row("shop", "shop", 0, 35),
                row("shop.mailhost", "shop.mail-host", 2, 12),
                row("shop.fallback", "shop.fallback", 2, 29),
                row("shop.port", "shop.port", 8, 28),
            ]
        );
    }

    #[test]
    fn a_key_is_offered_only_where_one_is_written() {
        let prompt = |before: &str| {
            SpringProperties
                .key_prompt("A.java", before)
                .map(|p| p.start)
        };
        assert_eq!(prompt("@Value(\"${sho"), Some(10));
        assert_eq!(prompt("@Value(\"${a:${b"), Some(14));
        assert_eq!(prompt("@ConfigurationProperties(\""), Some(26));
        assert_eq!(prompt("@ConfigurationProperties(prefix = \"a"), Some(35));
        assert_eq!(prompt("env.getProperty(\""), Some(17));
        for no in [
            "@Value(\"",
            "@Value(\"${a:",
            "@Value(\"${a}",
            "System.getProperty(\"",
            "log(\"${",
            "@ConditionalOnProperty(prefix = \"",
        ] {
            assert_eq!(prompt(no), None, "{no}");
        }
    }
}
