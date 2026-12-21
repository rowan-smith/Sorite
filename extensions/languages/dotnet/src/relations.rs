//! MSBuild project references (P4-015) as cross-language relation anchors:
//! `<ProjectReference Include="…">` in project files, outside comments.
//! Paths with properties (`$(…)`) are skipped. Every project file is also
//! the target for its own path. Keys are lower case (MSBuild paths are
//! matched without case on Windows).

use ide_language_api::relations::{
    Anchor, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider, RelationSpec,
    clip, resolve, utf16_column,
};

#[derive(Debug, Default)]
pub struct MsBuildReferences;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.msbuild",
    kinds: &[RelationKind::BuildReference],
    extensions: &["csproj", "fsproj", "vbproj"],
    file_names: &[],
    heuristic: false,
};

/// `text` with XML comments replaced by spaces (line breaks kept), so
/// byte offsets stay the same.
pub(crate) fn blank_xml_comments(text: &str) -> String {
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
                // Keep byte offsets: a wide character becomes several spaces.
                out.extend(std::iter::repeat_n(' ', c.len_utf8()));
            }
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Zero-based line and UTF-16 column of byte `at` in `text`.
pub(crate) fn position(text: &str, at: usize) -> (u32, u32) {
    let line_start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = text[..at].matches('\n').count() as u32;
    let line_text = &text[line_start..];
    (line, utf16_column(line_text, at - line_start))
}

impl RelationProvider for MsBuildReferences {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        out.push(Anchor {
            kind: RelationKind::BuildReference,
            end: End::Target,
            key: clip(&format!("msbuild:{}", input.rel.to_lowercase())),
            name: input.file_name().into(),
            line: 0,
            character: 0,
            evidence: "MSBuild project".into(),
            file_level: true,
        });
        let text = blank_xml_comments(input.text);
        let mut from = 0;
        while let Some(at) = text[from..].find("<ProjectReference") {
            if out.len() >= MAX_ANCHORS_PER_FILE {
                break;
            }
            let tag_start = from + at;
            let tag_end = text[tag_start..]
                .find('>')
                .map(|e| tag_start + e)
                .unwrap_or(text.len());
            from = tag_end.max(tag_start + 1);
            let tag = &text[tag_start..tag_end];
            let Some(i) = tag.find("Include") else {
                continue;
            };
            let after = tag[i + 7..].trim_start();
            let Some(after) = after.strip_prefix('=') else {
                continue;
            };
            let after = after.trim_start();
            let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                continue;
            };
            let value_start = tag_start + (tag.len() - after.len()) + 1;
            let Some(len) = text[value_start..tag_end].find(quote) else {
                continue;
            };
            let value = &input.text[value_start..value_start + len];
            let Some(target) = resolve(input.dir(), value) else {
                continue;
            };
            let (line, character) = position(input.text, value_start);
            out.push(Anchor {
                kind: RelationKind::BuildReference,
                end: End::Source,
                key: clip(&format!("msbuild:{}", target.to_lowercase())),
                name: clip(value),
                line,
                character,
                evidence: "ProjectReference".into(),
                file_level: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_references_outside_comments_are_anchored() {
        let text = "<Project>\n  <!-- <ProjectReference Include=\"..\\Old\\Old.csproj\" /> é -->\n  <ItemGroup>\n    <ProjectReference Include=\"..\\Core\\Core.csproj\" />\n    <ProjectReference\n        Include='$(Root)\\X.csproj' />\n  </ItemGroup>\n</Project>\n";
        let mut out = Vec::new();
        MsBuildReferences.anchors(
            &FileInput {
                rel: "src/App/App.csproj",
                text,
                declarations: &Vec::new,
            },
            &mut out,
        );
        assert_eq!(out[0].key, "msbuild:src/app/app.csproj");
        let sources: Vec<(&str, u32, u32)> = out[1..]
            .iter()
            .map(|a| (a.key.as_str(), a.line, a.character))
            .collect();
        assert_eq!(sources, [("msbuild:src/core/core.csproj", 3, 31)]);
        assert_eq!(blank_xml_comments(text).len(), text.len());
    }
}
