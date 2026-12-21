//! Cargo build references (P4-015): path dependencies and explicit
//! workspace members, as cross-language relation anchors.
//!
//! Read line by line: table headers, then `path = "…"` in dependency
//! tables (also inside inline tables) and literal `members` entries.
//! Globs, comments and paths leaving the folder are skipped. Every
//! `Cargo.toml` is also the target for its own folder.

use ide_language_api::relations::{
    Anchor, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider, RelationSpec,
    clip, resolve, utf16_column,
};

#[derive(Debug, Default)]
pub struct CargoReferences;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.cargo",
    kinds: &[RelationKind::BuildReference],
    extensions: &[],
    file_names: &["Cargo.toml"],
    heuristic: false,
};

fn dependency_table(header: &str) -> bool {
    let h = header.trim();
    h.ends_with("dependencies")
        || h.contains("dependencies.")
        || h == "patch.crates-io"
        || h.starts_with("patch.")
}

/// The quoted strings of `line` from byte `from`: `(start, value)`.
fn strings(line: &str, from: usize) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'#' => break,
            q @ (b'"' | b'\'') => {
                let start = i + 1;
                let Some(len) = line[start..].find(q as char) else {
                    break;
                };
                out.push((start, &line[start..start + len]));
                i = start + len + 1;
            }
            _ => i += 1,
        }
    }
    out
}

impl RelationProvider for CargoReferences {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        let dir = input.dir();
        out.push(Anchor {
            kind: RelationKind::BuildReference,
            end: End::Target,
            key: clip(&format!("cargo:{dir}")),
            name: "Cargo.toml".into(),
            line: 0,
            character: 0,
            evidence: "Cargo manifest".into(),
            file_level: true,
        });
        let mut table = String::new();
        let mut in_members = false;
        for (n, line) in input.text.lines().enumerate() {
            if out.len() >= MAX_ANCHORS_PER_FILE {
                break;
            }
            let trimmed = line.trim_start();
            if trimmed.starts_with('#') {
                continue;
            }
            if trimmed.starts_with('[') && !in_members {
                table = trimmed
                    .trim_start_matches('[')
                    .split(']')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                continue;
            }
            let mut push = |start: usize, value: &str, evidence: &str| {
                if value.contains('*') || value.contains('?') {
                    return;
                }
                if let Some(target) = resolve(dir, value) {
                    out.push(Anchor {
                        kind: RelationKind::BuildReference,
                        end: End::Source,
                        key: clip(&format!("cargo:{target}")),
                        name: clip(value),
                        line: n as u32,
                        character: utf16_column(line, start),
                        evidence: evidence.into(),
                        file_level: false,
                    });
                }
            };
            if table == "workspace" && (in_members || trimmed.starts_with("members")) {
                let from = if in_members {
                    0
                } else {
                    line.find('=').map(|i| i + 1).unwrap_or(line.len())
                };
                for (start, value) in strings(line, from) {
                    push(start, value, "workspace member");
                }
                let code = line.split('#').next().unwrap_or("");
                in_members = !code.contains(']') && (in_members || code.contains('['));
                continue;
            }
            if !dependency_table(&table) {
                continue;
            }
            let code = line.split('#').next().unwrap_or("");
            let mut search = 0;
            while let Some(at) = code[search..].find("path") {
                let p = search + at;
                search = p + 4;
                let before = code[..p].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') {
                    continue;
                }
                let rest = code[p + 4..].trim_start();
                if !rest.starts_with('=') {
                    continue;
                }
                if let Some((start, value)) = strings(line, p + 4).into_iter().next() {
                    push(start, value, "path dependency");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchors(rel: &str, text: &str) -> Vec<Anchor> {
        let mut out = Vec::new();
        CargoReferences.anchors(
            &FileInput {
                rel,
                text,
                declarations: &Vec::new,
            },
            &mut out,
        );
        out
    }

    #[test]
    fn path_dependencies_and_members_are_anchored() {
        let found = anchors(
            "app/Cargo.toml",
            "[package]\nname = \"app\"\npath = \"nope\"\n\n[dependencies]\ncore = { path = \"../core\", version = \"1\" }\n# old = { path = \"../old\" }\nserde = \"1\"\n\n[dependencies.util]\npath = \"../util\"\n\n[workspace]\nmembers = [\n  \"tools/x\", # one\n  \"crates/*\",\n]\n",
        );
        let keys: Vec<(&str, u32, u32)> = found
            .iter()
            .filter(|a| a.end == End::Source)
            .map(|a| (a.key.as_str(), a.line, a.character))
            .collect();
        assert_eq!(
            keys,
            [
                ("cargo:core", 5, 17),
                ("cargo:util", 10, 8),
                ("cargo:app/tools/x", 14, 3)
            ]
        );
        assert_eq!(found[0].key, "cargo:app");
        assert_eq!(found[0].end, End::Target);
    }
}
