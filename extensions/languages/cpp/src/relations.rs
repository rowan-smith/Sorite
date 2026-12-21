//! CMake subdirectories (P4-015) as cross-language relation anchors:
//! `add_subdirectory(dir …)` in `CMakeLists.txt`, outside comments.
//! Arguments with variables (`${…}`) are skipped. Every `CMakeLists.txt`
//! is also the target for its own folder.

use ide_language_api::relations::{
    Anchor, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider, RelationSpec,
    clip, resolve, utf16_column,
};

#[derive(Debug, Default)]
pub struct CmakeSubdirectories;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.cmake",
    kinds: &[RelationKind::BuildReference],
    extensions: &[],
    file_names: &["CMakeLists.txt"],
    heuristic: false,
};

/// The line without a `#` comment (outside quotes).
fn code(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

impl RelationProvider for CmakeSubdirectories {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        out.push(Anchor {
            kind: RelationKind::BuildReference,
            end: End::Target,
            key: clip(&format!("cmake:{}", input.dir())),
            name: "CMakeLists.txt".into(),
            line: 0,
            character: 0,
            evidence: "CMake project".into(),
            file_level: true,
        });
        let mut bracket_comment = false;
        for (n, line) in input.text.lines().enumerate() {
            if out.len() >= MAX_ANCHORS_PER_FILE {
                break;
            }
            if bracket_comment {
                bracket_comment = !line.contains("]]");
                continue;
            }
            if line.trim_start().starts_with("#[[") {
                bracket_comment = !line.contains("]]");
                continue;
            }
            let code = code(line);
            let lower = code.to_ascii_lowercase();
            let Some(at) = lower.find("add_subdirectory") else {
                continue;
            };
            if lower[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
            {
                continue;
            }
            let rest = &code[at + "add_subdirectory".len()..];
            let Some(open) = rest.trim_start().strip_prefix('(') else {
                continue;
            };
            let arg_start = code.len() - open.len() + (open.len() - open.trim_start().len());
            let arg = &code[arg_start..];
            let (start, value) = if let Some(q) = arg.strip_prefix('"') {
                let Some(end) = q.find('"') else { continue };
                (arg_start + 1, &q[..end])
            } else {
                let end = arg
                    .find(|c: char| c.is_whitespace() || c == ')')
                    .unwrap_or(arg.len());
                (arg_start, &arg[..end])
            };
            let Some(target) = resolve(input.dir(), value) else {
                continue;
            };
            out.push(Anchor {
                kind: RelationKind::BuildReference,
                end: End::Source,
                key: clip(&format!("cmake:{target}")),
                name: clip(value),
                line: n as u32,
                character: utf16_column(line, start),
                evidence: "add_subdirectory".into(),
                file_level: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subdirectories_outside_comments_are_anchored() {
        let text = "project(x)\nadd_subdirectory(src)\n# add_subdirectory(old)\nif(TESTS)\n  ADD_SUBDIRECTORY( \"tests/unit\" EXCLUDE_FROM_ALL)\nendif()\nadd_subdirectory(${ROOT}/gen)\n#[[\nadd_subdirectory(hidden)\n]]\nmy_add_subdirectory(no)\n";
        let mut out = Vec::new();
        CmakeSubdirectories.anchors(
            &FileInput {
                rel: "cpp/CMakeLists.txt",
                text,
                declarations: &Vec::new,
            },
            &mut out,
        );
        let keys: Vec<(&str, u32, u32)> = out
            .iter()
            .map(|a| (a.key.as_str(), a.line, a.character))
            .collect();
        assert_eq!(
            keys,
            [
                ("cmake:cpp", 0, 0),
                ("cmake:cpp/src", 1, 17),
                ("cmake:cpp/tests/unit", 4, 21)
            ]
        );
    }
}
