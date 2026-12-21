//! Maven modules (P4-015) as cross-language relation anchors:
//! `<module>…</module>` in `pom.xml`, outside comments. Every `pom.xml` is
//! also the target for its own folder.

use ide_language_api::relations::{
    Anchor, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider, RelationSpec,
    clip, resolve, utf16_column,
};

#[derive(Debug, Default)]
pub struct MavenModules;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.maven",
    kinds: &[RelationKind::BuildReference],
    extensions: &[],
    file_names: &["pom.xml"],
    heuristic: false,
};

fn blank_xml_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let end = after.find("-->").map(|e| e + 3).unwrap_or(after.len());
        for c in after[..end].chars() {
            if c == '\n' {
                out.push('\n');
            } else {
                out.extend(std::iter::repeat_n(' ', c.len_utf8()));
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

impl RelationProvider for MavenModules {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        out.push(Anchor {
            kind: RelationKind::BuildReference,
            end: End::Target,
            key: clip(&format!("maven:{}", input.dir())),
            name: "pom.xml".into(),
            line: 0,
            character: 0,
            evidence: "Maven project".into(),
            file_level: true,
        });
        let text = blank_xml_comments(input.text);
        let mut from = 0;
        while let Some(at) = text[from..].find("<module>") {
            if out.len() >= MAX_ANCHORS_PER_FILE {
                break;
            }
            let start = from + at + "<module>".len();
            let Some(len) = text[start..].find("</module>") else {
                break;
            };
            from = start + len;
            let raw = &input.text[start..start + len];
            let value = raw.trim();
            let lead = raw.len() - raw.trim_start().len();
            let dir = value
                .strip_suffix("/pom.xml")
                .or_else(|| value.strip_suffix("\\pom.xml"))
                .unwrap_or(value);
            let Some(target) = resolve(input.dir(), dir) else {
                continue;
            };
            let at = start + lead;
            let line_start = input.text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
            out.push(Anchor {
                kind: RelationKind::BuildReference,
                end: End::Source,
                key: clip(&format!("maven:{target}")),
                name: clip(value),
                line: input.text[..at].matches('\n').count() as u32,
                character: utf16_column(&input.text[line_start..], at - line_start),
                evidence: "Maven module".into(),
                file_level: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_outside_comments_are_anchored() {
        let text = "<project>\n  <modules>\n    <module>core</module>\n    <!-- <module>old</module> -->\n    <module> ../tools/x </module>\n  </modules>\n</project>\n";
        let mut out = Vec::new();
        MavenModules.anchors(
            &FileInput {
                rel: "parent/pom.xml",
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
                ("maven:parent", 0, 0),
                ("maven:parent/core", 2, 12),
                ("maven:tools/x", 4, 13)
            ]
        );
    }
}
