//! Django settings (P4-035): the names a settings module assigns, and the
//! code that reads them as `settings.NAME` or `getattr(settings, "NAME")`
//! after importing `django.conf.settings`. Which settings module runs is
//! not decided, so the links are approximate, and values are never read.

use ide_language_api::relations::{
    Anchor, End, FileInput, MAX_ANCHORS_PER_FILE, RelationKind, RelationProvider, RelationSpec,
    clip,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{
    call, descendants, module_assignments, parse, position, positional, string_value, text,
};

#[derive(Debug, Default)]
pub struct DjangoSettings;

const SPEC: RelationSpec = RelationSpec {
    id: "sorite.relations.django-settings",
    kinds: &[RelationKind::ConfigBinding],
    extensions: &["py"],
    file_names: &[],
    heuristic: false,
};

/// A setting's name: upper case, as Django requires.
fn is_setting(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Whether the file at `rel` is part of a settings module, and looks
/// like Django's rather than another library's.
fn is_settings_file(rel: &str, text: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let place = name == "settings.py"
        || (name.starts_with("settings_") && name.ends_with(".py"))
        || rel.rsplit('/').nth(1) == Some("settings");
    place && (text.contains("INSTALLED_APPS") || text.contains("import *"))
}

fn anchor(end: End, name: &str, at: (u32, u32), evidence: &str) -> Anchor {
    Anchor {
        kind: RelationKind::ConfigBinding,
        end,
        key: clip(&format!("django:{name}")),
        name: clip(name),
        line: at.0,
        character: at.1,
        evidence: clip(evidence),
        file_level: false,
    }
}

impl RelationProvider for DjangoSettings {
    fn spec(&self) -> &RelationSpec {
        &SPEC
    }

    fn anchors(&self, input: &FileInput<'_>, out: &mut Vec<Anchor>) {
        let src = input.text;
        let settings = is_settings_file(input.rel, src);
        let reads = src.contains("from django.conf import") && src.contains("settings");
        if !settings && !reads {
            return;
        }
        let Some(tree) = parse(src) else {
            return;
        };
        let root = tree.root_node();
        if settings {
            for (name, _, assignment) in module_assignments(root, src) {
                if is_setting(&name) {
                    out.push(anchor(End::Target, &name, position(assignment, src), &name));
                }
            }
        }
        if reads {
            uses(root, src, out);
        }
        out.truncate(MAX_ANCHORS_PER_FILE);
    }
}

fn uses(root: Node<'_>, src: &str, out: &mut Vec<Anchor>) {
    for node in descendants(root, &["attribute", "call"], 100_000) {
        if out.len() >= MAX_ANCHORS_PER_FILE {
            return;
        }
        if node.kind() == "attribute" {
            let (Some(object), Some(name)) = (
                node.child_by_field_name("object"),
                node.child_by_field_name("attribute"),
            ) else {
                continue;
            };
            let written = text(name, src);
            if text(object, src) == "settings" && is_setting(written) {
                out.push(anchor(
                    End::Source,
                    written,
                    position(name, src),
                    "django.conf.settings",
                ));
            }
        } else if let Some((function, args)) = call(node, src)
            && function == "getattr"
        {
            let args = positional(args);
            let (Some(object), Some(literal)) = (args.first(), args.get(1)) else {
                continue;
            };
            if text(*object, src) != "settings" {
                continue;
            }
            if let Some(name) = string_value(*literal, src).filter(|n| is_setting(n)) {
                let (line, column) = position(*literal, src);
                let written = text(*literal, src);
                let quote = written.find(name.as_str()).unwrap_or(0) as u32;
                out.push(anchor(
                    End::Source,
                    &name,
                    (line, column + quote),
                    "getattr",
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rel: &str, text: &str) -> Vec<(bool, String, u32, u32)> {
        let mut out = Vec::new();
        DjangoSettings.anchors(
            &FileInput {
                rel,
                text,
                declarations: &Vec::new,
            },
            &mut out,
        );
        out.into_iter()
            .map(|a| (a.end == End::Target, a.name, a.line, a.character))
            .collect()
    }

    #[test]
    fn settings_and_the_code_that_reads_them() {
        let settings =
            "INSTALLED_APPS = []\nSHOP_VAT: int = 20\nname = 1\nif x:\n    DEBUG = True\n";
        assert_eq!(
            read("shop/settings.py", settings),
            [
                (true, "INSTALLED_APPS".into(), 0, 0),
                (true, "SHOP_VAT".into(), 1, 0),
            ]
        );
        assert_eq!(
            read("shop/settings/dev.py", "from .base import *\nDEBUG = 1\n"),
            [(true, "DEBUG".into(), 1, 0)]
        );
        assert!(read("shop/settings.py", "DEBUG = 1\n").is_empty());
        let code = "from django.conf import settings\na = settings.SHOP_VAT + settings.configured\nb = getattr(settings, 'DEBUG', None)\nc = other.SHOP_VAT\n";
        assert_eq!(
            read("shop/views.py", code),
            [
                (false, "SHOP_VAT".into(), 1, 13),
                (false, "DEBUG".into(), 2, 23),
            ]
        );
        assert!(read("shop/views.py", "a = settings.SHOP_VAT").is_empty());
    }
}
