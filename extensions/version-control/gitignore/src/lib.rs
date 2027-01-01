//! Gitignore Generator: what the templates say, which of them the files of
//! a project ask for, and how rules are added to a file that has some.
//!
//! Whether a path is ignored is not decided here: that is the version
//! control provider's (`ide_vcs::IgnoreRules`).

use std::collections::BTreeMap;
use std::path::Path;

mod templates;

pub use templates::{CATALOGUE, TEMPLATES};

/// The file that the templates are for.
pub const FILE: &str = ".gitignore";

/// Where a template is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Languages,
    Editors,
    Systems,
    Local,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Languages => "Languages and builds",
            Group::Editors => "Editors",
            Group::Systems => "Systems",
            Group::Local => "Local files",
        }
    }
}

/// What in a project asks for a template: names only, no file is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Name(&'static str),
    Starts(&'static str),
    Ends(&'static str),
    /// A folder of this name holds a file.
    Inside(&'static str),
}

impl Mark {
    fn is_on(self, path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match self {
            Mark::Name(is) => name == is,
            Mark::Starts(start) => name.starts_with(start),
            Mark::Ends(end) => name.ends_with(end),
            Mark::Inside(folder) => path
                .parent()
                .is_some_and(|p| p.iter().any(|part| part == folder)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    pub marks: &'static [Mark],
    /// In their order, which matters where one of them re-includes.
    pub rules: &'static [&'static str],
    /// The document that says so.
    pub source: &'static str,
    /// What to know before it is used.
    pub note: Option<&'static str>,
}

impl Template {
    /// Whether a file of this name asks for the template.
    pub fn is_project(&self, path: &Path) -> bool {
        self.marks.iter().any(|m| m.is_on(path))
    }
}

pub fn template(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

/// The templates that `paths` ask for, each with the first path that
/// does, in the order of [`TEMPLATES`].
pub fn suggested<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
) -> Vec<(&'static Template, &'a Path)> {
    let mut found: BTreeMap<usize, &'a Path> = BTreeMap::new();
    for path in paths {
        for (at, template) in TEMPLATES.iter().enumerate() {
            if !found.contains_key(&at) && template.is_project(path) {
                found.insert(at, path);
            }
        }
    }
    found
        .into_iter()
        .map(|(at, path)| (&TEMPLATES[at], path))
        .collect()
}

/// A chosen rule that the file already decides, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    pub rule: &'static str,
    /// 1-based.
    pub line: usize,
}

/// What is added to a file, and what is not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Addition {
    /// To be put at the end of the file; `\n` ends its lines. Empty when
    /// the file has every rule.
    pub text: String,
    pub added: usize,
    /// The file has the same rule, and nothing after it takes it back.
    pub present: Vec<Decided>,
    /// The file says the opposite on that line: left as it is.
    pub opposed: Vec<Decided>,
}

/// A line as Git reads it: `None` for a comment or a blank line.
fn rule(line: &str) -> Option<&str> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.starts_with('#') {
        return None;
    }
    let mut end = line.len();
    while line[..end].ends_with(' ') {
        let before = &line[..end - 1];
        let escapes = before.len() - before.trim_end_matches('\\').len();
        if escapes % 2 == 1 {
            break;
        }
        end -= 1;
    }
    (end > 0).then(|| &line[..end])
}

/// The pattern and whether it takes paths back in.
fn sides(rule: &str) -> (&str, bool) {
    match rule.strip_prefix('!') {
        Some(pattern) => (pattern, true),
        None => (rule, false),
    }
}

/// Add the rules of `chosen` to the file with the text `existing`.
///
/// Nothing of the file is changed. A rule counts as there only when it is
/// written the same way: `/target` and `target/` hide different things. A
/// rule whose opposite is the file's last word on that pattern is left
/// out, because it would win from the end of the file.
pub fn add(existing: &str, chosen: &[&'static Template]) -> Addition {
    // The last line that has each pattern, and which way.
    let mut last: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
    for (at, line) in existing.split('\n').enumerate() {
        if let Some((pattern, back)) = rule(line).map(sides) {
            last.insert(pattern, (at + 1, back));
        }
    }
    let mut out = Addition::default();
    for template in chosen {
        let mut block = String::new();
        for rule in template.rules {
            let (pattern, back) = sides(rule);
            match last.get(pattern) {
                // What is taken back in has to follow what was just added.
                Some(&(line, as_it_is)) if as_it_is == back && (!back || block.is_empty()) => {
                    // Line 0: of a template before this one.
                    if line > 0 {
                        out.present.push(Decided { rule, line });
                    }
                }
                Some(&(line, as_it_is)) if as_it_is != back => {
                    out.opposed.push(Decided { rule, line });
                }
                _ => {
                    block.push_str(rule);
                    block.push('\n');
                    last.insert(pattern, (0, back));
                    out.added += 1;
                }
            }
        }
        if !block.is_empty() {
            if out.text.is_empty() {
                if !existing.is_empty() && !existing.ends_with('\n') {
                    out.text.push('\n');
                }
                if !existing.trim().is_empty() {
                    out.text.push('\n');
                }
            } else {
                out.text.push('\n');
            }
            out.text.push_str("# ");
            out.text.push_str(template.name);
            out.text.push('\n');
            out.text.push_str(&block);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ids: &[&str]) -> Vec<&'static Template> {
        ids.iter().map(|id| template(id).unwrap()).collect()
    }

    #[test]
    fn the_catalogue_is_sound() {
        let mut ids: Vec<_> = TEMPLATES.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), TEMPLATES.len());
        for t in TEMPLATES {
            assert!(t.source.starts_with("https://"), "{}", t.id);
            assert!(!t.rules.is_empty(), "{}", t.id);
            for r in t.rules {
                assert_eq!(rule(r), Some(*r), "{}", t.id);
                // None hides everything, and none names a path elsewhere.
                assert!(!["*", "**", "/", "/*"].contains(r) && !r.contains(".."));
            }
        }
        // Files that may hold secrets are never suggested.
        assert!(template("local-environment").unwrap().marks.is_empty());
    }

    #[test]
    fn a_projects_files_ask_for_templates() {
        let paths = [
            "web/package.json",
            "web/tsconfig.json",
            "Cargo.toml",
            "crates/a/Cargo.toml",
            ".vscode/settings.json",
            "docs/.vscode",
            "src/App.csproj",
        ];
        let found = suggested(paths.iter().map(Path::new));
        let found: Vec<_> = found
            .iter()
            .map(|(t, p)| (t.id, p.to_str().unwrap()))
            .collect();
        assert_eq!(
            found,
            [
                ("rust", "Cargo.toml"),
                ("dotnet", "src/App.csproj"),
                ("node", "web/package.json"),
                ("typescript", "web/tsconfig.json"),
                ("vscode", ".vscode/settings.json"),
            ]
        );
        assert!(suggested([Path::new("notes.txt")]).is_empty());
    }

    #[test]
    fn a_new_file_has_a_block_for_each_template() {
        let made = add("", &t(&["rust", "maven", "macos"]));
        // Maven's only rule is Rust's.
        assert_eq!(made.text, "# Rust\ntarget/\n\n# macOS\n.DS_Store\n._*\n");
        assert_eq!((made.added, made.present.len()), (3, 0));
    }

    #[test]
    fn what_is_there_stays_and_is_not_repeated() {
        let made = add(
            "# mine\r\ntarget/  \r\n/node_modules",
            &t(&["rust", "node"]),
        );
        assert_eq!(
            made.present,
            [Decided {
                rule: "target/",
                line: 2
            }]
        );
        assert!(made.text.starts_with("\n\n# Node.js\nnode_modules/\n"));
        assert_eq!(made.added, 5);
        let all = format!("# mine\n{}", add("", &t(&["node"])).text);
        let made = add(&all, &t(&["node"]));
        assert_eq!(
            (made.text.as_str(), made.added, made.present.len()),
            ("", 0, 5)
        );
        // A comment is no rule, and an escaped space is part of one.
        assert_eq!(add("#target/\n", &t(&["rust"])).added, 1);
        assert_eq!(add("target/\\ \n", &t(&["rust"])).added, 1);
        assert_eq!(rule("a\\\\  "), Some("a\\\\"));
        assert_eq!(rule("a\\  "), Some("a\\ "));
    }

    #[test]
    fn a_rule_that_was_taken_back_is_left_out() {
        let made = add("target/\n!target/\n", &t(&["rust"]));
        assert_eq!(
            made.opposed,
            [Decided {
                rule: "target/",
                line: 2
            }]
        );
        assert!(made.text.is_empty());
        let made = add("!target/\ntarget/\n", &t(&["rust"]));
        assert!(made.opposed.is_empty() && made.present[0].line == 2);
    }

    #[test]
    fn what_is_taken_back_in_follows_what_hides_it() {
        // Alone, the first line would lose to the added `.vscode/*`.
        let made = add("!.vscode/tasks.json\n", &t(&["vscode"]));
        let hides = made.text.find(".vscode/*").unwrap();
        assert!(made.text.find("!.vscode/tasks.json").unwrap() > hides);
        assert_eq!((made.added, made.present.len()), (5, 0));
        // The person hides one of them: that stays so.
        let made = add(".vscode/tasks.json\n", &t(&["vscode"]));
        assert_eq!(made.opposed[0].rule, "!.vscode/tasks.json");
        assert_eq!(made.added, 4);
    }
}
