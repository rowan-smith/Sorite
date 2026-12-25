//! Configuration keys of .NET projects (P4-035): the keys that
//! `appsettings.json` and its variants set, and the C# that reads them
//! (`GetSection`, `GetValue`, `GetConnectionString`, `BindConfiguration`
//! and `configuration["…"]`). Names are not resolved, so the links are
//! approximate, and values are never read.

use ide_language_api::relations::{
    Anchor, End, FileInput, KeyPrompt, MAX_ANCHORS_PER_FILE, Positions, RelationKind,
    RelationProvider, RelationSpec, clip,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{argument, arguments, call, descendants, parse, position, text};

#[derive(Debug, Default)]
pub struct AppSettings;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.appsettings",
    kinds: &[RelationKind::ConfigBinding],
    extensions: &["cs", "json"],
    file_names: &[],
    heuristic: false,
};

const PREFIX: &str = "appsettings:";
/// Deepest object followed.
const MAX_DEPTH: usize = 32;
/// Methods whose first argument is a key, and whether the name alone
/// says so (`GetValue` is also a method of data readers).
const READERS: [(&str, bool); 5] = [
    ("GetSection", true),
    ("GetRequiredSection", true),
    ("GetConnectionString", true),
    ("BindConfiguration", true),
    ("GetValue", false),
];

fn is_settings_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "appsettings.json" || (name.starts_with("appsettings.") && name.ends_with(".json"))
}

/// Whether an expression reads like the application's configuration.
fn is_configuration(written: &str) -> bool {
    let last = written.rsplit('.').next().unwrap_or(written).trim();
    let last = last.trim_start_matches('_').to_ascii_lowercase();
    last.ends_with("configuration") || last == "config"
}

impl RelationProvider for AppSettings {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        if is_settings_file(input.file_name()) {
            json_keys(input.text, out);
        } else if input.rel.ends_with(".cs")
            && (READERS.iter().any(|(m, _)| input.text.contains(m))
                || input.text.contains("onfiguration[")
                || input.text.contains("onfig["))
        {
            uses(input.text, out);
        }
    }

    fn key_prompt(&self, rel: &str, before: &str) -> Option<KeyPrompt> {
        if !rel.ends_with(".cs") {
            return None;
        }
        // An odd number of quotes: the caret is in a string.
        if before.matches('"').count().is_multiple_of(2) {
            return None;
        }
        let quote = before.rfind('"')?;
        let code = before[..quote].trim_end();
        let (receiver, method) = if let Some(receiver) = code.strip_suffix('[') {
            (receiver, None)
        } else {
            let call = code.strip_suffix('(')?;
            let call = match call.strip_suffix('>') {
                Some(generic) => &generic[..generic.rfind('<')?],
                None => call,
            };
            let dot = call.rfind('.')?;
            (&call[..dot], Some(&call[dot + 1..]))
        };
        let chained = section_before(receiver);
        match method {
            None if chained.is_none() && !is_configuration(receiver) => return None,
            Some(m) => {
                let (_, sure) = READERS.iter().find(|(name, _)| *name == m)?;
                if !sure && chained.is_none() && !is_configuration(receiver) {
                    return None;
                }
            }
            None => {}
        }
        let mut section = chained.unwrap_or_default();
        if method == Some("GetConnectionString") {
            section = join(&section, "ConnectionStrings");
        }
        let implied = if section.is_empty() {
            0
        } else {
            section.split(':').count()
        };
        let mut scope = format!("{PREFIX}{}", section.to_lowercase());
        if implied > 0 {
            scope.push(':');
        }
        Some(KeyPrompt {
            start: quote + 1,
            scope,
            separator: ':',
            implied,
        })
    }
}

/// The section that text ending in `….GetSection("A")` names.
fn section_before(code: &str) -> Option<String> {
    let rest = code.trim_end().strip_suffix("\")")?;
    let quote = rest.rfind('"')?;
    let key = &rest[quote + 1..];
    let call = rest[..quote].strip_suffix('(')?;
    let receiver = call
        .strip_suffix(".GetRequiredSection")
        .or_else(|| call.strip_suffix(".GetSection"))?;
    Some(match section_before(receiver) {
        Some(outer) => join(&outer, key),
        None => key.to_owned(),
    })
}

fn join(section: &str, key: &str) -> String {
    if section.is_empty() {
        key.to_owned()
    } else {
        format!("{section}:{key}")
    }
}

fn anchor(end: End, key: &str, name: &str, at: (u32, u32), evidence: String) -> Anchor {
    Anchor {
        kind: RelationKind::ConfigBinding,
        end,
        key: clip(&format!("{PREFIX}{}", key.to_lowercase())),
        name: clip(name),
        line: at.0,
        character: at.1,
        evidence: clip(&evidence),
        file_level: false,
    }
}

/// The keys a C# file reads.
fn uses(src: &str, out: &mut Vec<Anchor>) {
    let Some(tree) = parse(src) else {
        return;
    };
    let kinds = ["invocation_expression", "element_access_expression"];
    for node in descendants(tree.root_node(), &kinds, 100_000) {
        if out.len() >= MAX_ANCHORS_PER_FILE {
            return;
        }
        if let Some((key, literal, how)) = read_key(node, src) {
            let written = text(literal, src).trim_matches(['@', '"']);
            let (line, column) = position(literal, src);
            // The name starts after the opening quote.
            let quote = text(literal, src).find('"').unwrap_or(0) as u32 + 1;
            out.push(anchor(
                End::Source,
                &key,
                written,
                (line, column + quote),
                how,
            ));
        }
    }
}

/// The whole key `node` reads, its literal, and by what.
fn read_key<'t>(node: Node<'t>, src: &str) -> Option<(String, Node<'t>, String)> {
    let (receiver, args, method) = if node.kind() == "invocation_expression" {
        let (name, _, receiver) = call(node, src)?;
        let (name, sure) = READERS.iter().find(|(m, _)| **m == name)?;
        (receiver, arguments(node)?, Some((*name, *sure)))
    } else {
        let args = node.child_by_field_name("subscript")?;
        (node.child_by_field_name("expression"), args, None)
    };
    let literal = argument(args, 0)?;
    let key = plain_string(literal, src)?;
    let chained = receiver.and_then(|r| section_of(r, src));
    if !method.is_some_and(|(_, sure)| sure)
        && chained.is_none()
        && !receiver.is_some_and(|r| is_configuration(text(r, src)))
    {
        return None;
    }
    let mut whole = chained.unwrap_or_default();
    if method.is_some_and(|(m, _)| m == "GetConnectionString") {
        whole = join(&whole, "ConnectionStrings");
    }
    Some((
        join(&whole, &key),
        literal,
        method.map_or("configuration[…]", |(m, _)| m).to_owned(),
    ))
}

/// The section `node` is, when it is `….GetSection("A")`.
fn section_of(node: Node<'_>, src: &str) -> Option<String> {
    let (name, _, receiver) = (node.kind() == "invocation_expression")
        .then(|| call(node, src))
        .flatten()?;
    if name != "GetSection" && name != "GetRequiredSection" {
        return None;
    }
    let key = plain_string(argument(arguments(node)?, 0)?, src)?;
    Some(match receiver.and_then(|r| section_of(r, src)) {
        Some(outer) => join(&outer, &key),
        None => key,
    })
}

/// A string literal without escapes, whose text is its value.
fn plain_string(node: Node<'_>, src: &str) -> Option<String> {
    let value = crate::frameworks::syntax::string_value(node, src)?;
    (!value.is_empty() && !value.contains(['\\', '"', '\n']) && text(node, src).contains(&value))
        .then_some(value)
}

/// Every object key of a JSON text (comments and trailing commas
/// allowed), with its path. Keys inside arrays are left out: their
/// places have numbers, not names.
fn json_keys(src: &str, out: &mut Vec<Anchor>) {
    enum Level {
        /// How long the path is without this object's key.
        Object(usize),
        Array,
    }
    let bytes = src.as_bytes();
    let mut positions = Positions::new(src);
    let mut path = String::new();
    let mut levels: Vec<Level> = Vec::new();
    let mut arrays = 0_usize;
    // The key read last, until its value is over.
    let mut key: Option<String> = None;
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_ANCHORS_PER_FILE {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = src[i..].find('\n').map_or(bytes.len(), |n| i + n);
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = src[i + 2..].find("*/").map_or(bytes.len(), |n| i + n + 4);
                continue;
            }
            b'"' => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                if end >= bytes.len() {
                    return;
                }
                i = end + 1;
                let written = &src[start..end];
                let after = src[i..].trim_start();
                if arrays == 0
                    && matches!(levels.last(), Some(Level::Object(_)))
                    && after.starts_with(':')
                    && !written.is_empty()
                    && !written.contains(['\\', '\n'])
                {
                    let whole = join(&path, written);
                    let at = positions.at(start);
                    out.push(anchor(End::Target, &whole, written, at, whole.clone()));
                    key = Some(written.to_owned());
                }
                continue;
            }
            b'{' => {
                if levels.len() >= MAX_DEPTH {
                    return;
                }
                levels.push(Level::Object(path.len()));
                if let Some(k) = key.take() {
                    path = join(&path, &k);
                }
            }
            b'[' => {
                if levels.len() >= MAX_DEPTH {
                    return;
                }
                levels.push(Level::Array);
                arrays += 1;
            }
            b'}' | b']' => match levels.pop() {
                Some(Level::Object(len)) => path.truncate(len),
                Some(Level::Array) => arrays -= 1,
                None => return,
            },
            b',' => key = None,
            _ => {}
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rel: &str, text: &str) -> Vec<(String, String, u32, u32)> {
        let mut out = Vec::new();
        AppSettings.anchors(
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
        (format!("appsettings:{key}"), name.into(), line, character)
    }

    #[test]
    fn settings_files_give_their_keys_and_never_a_value() {
        let text = "{ // note: \"a\": 1\n  \"Smtp\": { \"Host\": \"mail\", \"Ports\": [{\"In\": 1}], },\n  \"é\": {\"Logging:Level\": \"x{\"}\n}";
        assert_eq!(
            read("api/appsettings.Development.json", text),
            [
                row("smtp", "Smtp", 1, 3),
                row("smtp:host", "Host", 1, 13),
                row("smtp:ports", "Ports", 1, 29),
                row("é", "é", 2, 3),
                row("é:logging:level", "Logging:Level", 2, 9),
            ]
        );
        assert!(read("api/package.json", text).is_empty());
        // Cut short, or closed too often: what was read stays.
        assert_eq!(read("appsettings.json", "{\"A\": {\"B\": \"").len(), 2);
        assert_eq!(read("appsettings.json", "{\"A\": 1}}}}\"B\":").len(), 1);
        assert_eq!(read("appsettings.json", &"[{".repeat(100_000)).len(), 0);
    }

    #[test]
    fn code_gives_the_keys_it_reads() {
        let text = r#"class A {
  void M(IConfiguration configuration, SqlDataReader reader) {
    var a = configuration["Smtp:Host"];
    var b = configuration.GetSection("Smtp").GetValue<int>("Port");
    var c = _config.GetConnectionString("Main");
    var d = reader.GetValue("Port");
    var e = names["Smtp"];
    var f = configuration.GetSection(Name);
    services.AddOptions<Smtp>().BindConfiguration("Smtp");
  }
}"#;
        assert_eq!(
            read("A.cs", text),
            [
                row("smtp:host", "Smtp:Host", 2, 27),
                row("smtp:port", "Port", 3, 60),
                row("smtp", "Smtp", 3, 38),
                row("connectionstrings:main", "Main", 4, 41),
                row("smtp", "Smtp", 8, 51),
            ]
        );
    }

    #[test]
    fn a_key_is_offered_only_where_one_is_written() {
        let prompt = |before: &str| {
            AppSettings
                .key_prompt("A.cs", before)
                .map(|p| (p.start, p.scope, p.implied))
        };
        assert_eq!(
            prompt("var a = builder.Configuration[\"Sm"),
            Some((31, "appsettings:".into(), 0))
        );
        assert_eq!(
            prompt("c.GetConnectionString(\""),
            Some((23, "appsettings:connectionstrings:".into(), 1))
        );
        assert_eq!(
            prompt("c.GetSection(\"Smtp\").GetValue<int>(\"P"),
            Some((36, "appsettings:smtp:".into(), 1))
        );
        for no in [
            "reader.GetValue(\"",
            "names[\"",
            "configuration[\"A\"]",
            "Write(\"",
            "\"",
            ">(\"",
        ] {
            assert_eq!(prompt(no), None, "{no}");
        }
        assert!(
            AppSettings
                .key_prompt("a.json", "configuration[\"")
                .is_none()
        );
    }
}
