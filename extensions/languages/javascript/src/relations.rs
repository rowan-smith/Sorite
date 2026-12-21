//! npm build references (P4-015) as cross-language relation anchors:
//! dependencies on local folders (`file:` and `link:`) and on workspace
//! packages (`workspace:`) in `package.json`. Every `package.json` is the
//! target for its folder and for its package name.

use ide_language_api::relations::{
    Anchor, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider, RelationSpec,
    clip, resolve, utf16_column,
};

#[derive(Debug, Default)]
pub struct NpmReferences;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.npm",
    kinds: &[RelationKind::BuildReference],
    extensions: &[],
    file_names: &["package.json"],
    heuristic: false,
};

const DEPENDENCY_OBJECTS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

/// A JSON string token: its unescaped-enough text (escapes kept as
/// written, which never matter for names and paths) and byte start.
struct Token<'a> {
    text: &'a str,
    start: usize,
}

/// Walk `text` and call `found(path, key, value)` for every string value
/// whose key path is `path` (object keys from the top).
fn walk<'a>(text: &'a str, mut found: impl FnMut(&[&'a str], &Token<'a>, &Token<'a>)) {
    let bytes = text.as_bytes();
    let mut path: Vec<&'a str> = Vec::new();
    // Per nesting level: the key waiting for its value, whether it is an
    // object (arrays have no keys).
    let mut stack: Vec<(Option<&'a str>, bool)> = Vec::new();
    let mut key: Option<Token<'a>> = None;
    let mut expect_value = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j] != b'"' {
                    if bytes[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                let end = j.min(bytes.len());
                let token = Token {
                    text: &text[start..end],
                    start,
                };
                i = end + 1;
                let in_object = stack.last().is_some_and(|(_, o)| *o);
                if expect_value {
                    if let Some(k) = &key {
                        found(&path, k, &token);
                    }
                    expect_value = false;
                    key = None;
                } else if in_object {
                    key = Some(token);
                }
                continue;
            }
            b':' => expect_value = true,
            b'{' | b'[' => {
                let object = bytes[i] == b'{';
                let name = if expect_value {
                    key.take().map(|k| k.text)
                } else {
                    None
                };
                if let Some(n) = name {
                    path.push(n);
                }
                stack.push((name, object));
                expect_value = false;
            }
            b'}' | b']' => {
                if let Some((name, _)) = stack.pop()
                    && name.is_some()
                {
                    path.pop();
                }
                key = None;
                expect_value = false;
            }
            b',' => {
                key = None;
                expect_value = false;
            }
            _ => {}
        }
        i += 1;
    }
}

fn position(text: &str, at: usize) -> (u32, u32) {
    let line_start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    (
        text[..at].matches('\n').count() as u32,
        utf16_column(&text[line_start..], at - line_start),
    )
}

impl RelationProvider for NpmReferences {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        let dir = input.dir();
        out.push(Anchor {
            kind: RelationKind::BuildReference,
            end: End::Target,
            key: clip(&format!("npm-dir:{dir}")),
            name: "package.json".into(),
            line: 0,
            character: 0,
            evidence: "npm package".into(),
            file_level: true,
        });
        let text = input.text;
        walk(text, |path, key, value| {
            if out.len() >= MAX_ANCHORS_PER_FILE {
                return;
            }
            if path.is_empty() && key.text == "name" {
                let (line, character) = position(text, value.start);
                out.push(Anchor {
                    kind: RelationKind::BuildReference,
                    end: End::Target,
                    key: clip(&format!("npm:{}", value.text)),
                    name: clip(value.text),
                    line,
                    character,
                    evidence: "npm package name".into(),
                    file_level: false,
                });
                return;
            }
            if path.len() != 1 || !DEPENDENCY_OBJECTS.contains(&path[0]) {
                return;
            }
            let (target_key, evidence) = if let Some(local) = value
                .text
                .strip_prefix("file:")
                .or_else(|| value.text.strip_prefix("link:"))
            {
                match resolve(dir, local) {
                    Some(target) => (format!("npm-dir:{target}"), "local dependency"),
                    None => return,
                }
            } else if let Some(spec) = value.text.strip_prefix("workspace:") {
                // `workspace:*`, or `workspace:other-name@*` (an alias).
                let name = spec
                    .rsplit_once('@')
                    .map(|(n, _)| n)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(key.text);
                (format!("npm:{name}"), "workspace dependency")
            } else {
                return;
            };
            let (line, character) = position(text, value.start);
            out.push(Anchor {
                kind: RelationKind::BuildReference,
                end: End::Source,
                key: clip(&target_key),
                name: clip(value.text),
                line,
                character,
                evidence: evidence.into(),
                file_level: false,
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_workspace_dependencies_are_anchored() {
        let text = "{\n  \"name\": \"@acme/app\",\n  \"scripts\": { \"name\": \"file:../nope\" },\n  \"dependencies\": {\n    \"@acme/core\": \"workspace:*\",\n    \"util\": \"file:../util\",\n    \"left-pad\": \"^1.0.0\"\n  },\n  \"devDependencies\": { \"x\": [\"file:../no\"], \"t\": \"link:./tools\" }\n}\n";
        let mut out = Vec::new();
        NpmReferences.anchors(
            &FileInput {
                rel: "packages/app/package.json",
                text,
                declarations: &Vec::new,
            },
            &mut out,
        );
        let keys: Vec<(&str, End, u32, u32)> = out
            .iter()
            .map(|a| (a.key.as_str(), a.end, a.line, a.character))
            .collect();
        assert_eq!(
            keys,
            [
                ("npm-dir:packages/app", End::Target, 0, 0),
                ("npm:@acme/app", End::Target, 1, 11),
                ("npm:@acme/core", End::Source, 4, 19),
                ("npm-dir:packages/util", End::Source, 5, 13),
                ("npm-dir:packages/app/tools", End::Source, 8, 50),
            ]
        );
    }
}
