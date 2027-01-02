//! Python framework modules (P4-022): Django, Flask, FastAPI and
//! SQLAlchemy models. Facts are read from syntax (Tree-sitter) by the
//! frameworks' conventions, never by importing or running the
//! application, so every fact is [`Basis::Convention`]. Python decides
//! routes and models at run time; what a module reads is what the source
//! says in the frameworks' usual forms, labelled as such.
//!
//! [`Basis::Convention`]: ide_language_api::frameworks::Basis::Convention

pub mod django;
pub mod fastapi;
pub mod flask;
pub mod sqlalchemy;
pub(crate) mod syntax;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FrameworkFact, FrameworkModule, FrameworkRun,
    FrameworkStart, ProjectInput, clip,
};
use tree_sitter::Node;

/// The modules this language contributes.
pub fn modules() -> Vec<Arc<dyn FrameworkModule>> {
    vec![
        Arc::new(django::Django),
        Arc::new(flask::Flask),
        Arc::new(fastapi::FastApi),
        Arc::new(sqlalchemy::SqlAlchemy),
    ]
}

/// Files that declare a project's dependencies, in the order detection
/// tries them.
pub(crate) const BUILD_FILES: &[&str] = &[
    "pyproject.toml",
    "requirements.txt",
    "setup.cfg",
    "Pipfile",
    "setup.py",
];

/// The version of the requirement `name` in a dependency file, if the
/// file names it: `Some(None)` when named without a version. Reads PEP
/// 508 requirement strings (`Django>=5.2,<7`, `fastapi[standard]==0.168`)
/// and Poetry or Pipfile tables (`django = "^5.2"`). Names compare as PEP
/// 503 normalises them (`Flask_SQLAlchemy` is `flask-sqlalchemy`).
pub(crate) fn requirement(text: &str, name: &str) -> Option<Option<String>> {
    let wanted = normalise(name);
    // Each line or list item, from its start and from after each quote
    // or bracket (`dependencies = ["django>=5"]`).
    let starts = text.split(['\n', ',']).flat_map(|line| {
        std::iter::once(line).chain(
            line.match_indices(['"', '\'', '['])
                .map(move |(i, _)| &line[i + 1..]),
        )
    });
    for piece in starts {
        let piece = piece.trim();
        let end = piece
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(piece.len());
        if end == 0 || normalise(&piece[..end]) != wanted {
            continue;
        }
        let mut rest = &piece[end..];
        // Extras: `fastapi[standard]==0.168`.
        if rest.starts_with('[') {
            rest = rest.find(']').map_or("", |i| &rest[i + 1..]);
        }
        if !rest.is_empty()
            && !rest.starts_with([' ', '=', '>', '<', '~', '!', ';', '@', '^', '"', '\'', ']'])
        {
            continue;
        }
        return Some(version_in(rest));
    }
    None
}

fn normalise(name: &str) -> String {
    name.to_ascii_lowercase().replace(['_', '.'], "-")
}

/// The first version number after a specifier (`>=5.2,<7` → `5.2`).
fn version_in(rest: &str) -> Option<String> {
    let rest: String = rest
        .chars()
        .filter(|c| !matches!(c, '"' | '\''))
        .take_while(|c| !matches!(c, ']' | ';' | '#'))
        .collect();
    let rest = rest.as_str();
    let start = rest.find(|c: char| c.is_ascii_digit())?;
    // Only a specifier before it: not a marker such as `python_version`.
    if rest[..start].chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let tail = &rest[start..];
    let end = tail
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(tail.len());
    Some(tail[..end].trim_end_matches('.').to_owned())
}

/// A version as modules state it: the major, or `0.minor` before 1.0.
pub(crate) fn release(version: &str) -> Option<String> {
    let mut parts = version.split('.');
    let major = parts.next().filter(|m| !m.is_empty())?;
    if major == "0" {
        let minor = parts.next()?;
        return Some(format!("0.{minor}"));
    }
    Some(major.to_owned())
}

/// Detection from the first of `names` a dependency file requires.
pub(crate) fn detect_requirement(project: &ProjectInput<'_>, names: &[&str]) -> Option<Detected> {
    let (file, text) = project.file?;
    names.iter().find_map(|name| {
        requirement(text, name).map(|version| Detected {
            version: version.as_deref().and_then(release),
            evidence: match &version {
                Some(v) => format!("{name} {v} in {file}"),
                None => format!("{name} in {file}"),
            },
            needs_facts: false,
        })
    })
}

pub(crate) fn fact(
    module: &'static str,
    kind: FactKind,
    name: String,
    detail: String,
    at: Node<'_>,
    src: &str,
    link: Option<FactLink>,
) -> FrameworkFact {
    let (line, character) = syntax::position(at, src);
    FrameworkFact {
        kind,
        name: clip(&name),
        detail: clip(&detail),
        line,
        character,
        link,
        basis: Basis::Convention,
        module,
        group: None,
        wiring: None,
    }
}

pub(crate) fn here(node: Node<'_>, name: &str, src: &str) -> FactLink {
    let (line, character) = syntax::position(node, src);
    FactLink::Here {
        name: name.to_owned(),
        line,
        character,
    }
}

/// The class a model relation names: `"Order"`, `Order`, `"shop.Order"`
/// or `Mapped[list["Item"]]`'s `Item`.
pub(crate) fn class_name(written: &str) -> Option<String> {
    let inner = written
        .rsplit(['[', '('])
        .next()
        .unwrap_or(written)
        .trim_matches(|c: char| matches!(c, '"' | '\'' | ']' | ')' | ' '));
    let name = inner.rsplit('.').next().unwrap_or(inner);
    // A class name: capitalised, not a constant (`models.CASCADE`).
    (name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && name.chars().any(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then(|| name.to_owned())
}

/// Findings for endpoints of `module` that answer the same method and
/// route (parameter names aside: `{id}`, `<int:id>`).
pub(crate) fn duplicate_routes(
    facts: &[FrameworkFact],
    module: &str,
    rule: &'static str,
    consequence: &str,
) -> Vec<ide_language_api::frameworks::FrameworkFinding> {
    let mut seen: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (i, f) in facts.iter().enumerate() {
        if f.kind == FactKind::Endpoint && f.module == module && !f.detail.starts_with("mounts") {
            for key in route_keys(&f.name) {
                // Keyed by group too: routes of different applications
                // never conflict.
                let group = f.group.as_deref().unwrap_or_default();
                seen.entry(format!("{key}\u{0}{group}"))
                    .or_default()
                    .push(i);
            }
        }
    }
    seen.into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(
            |(route, facts)| ide_language_api::frameworks::FrameworkFinding {
                rule,
                message: format!(
                    "{} handlers answer {}: {consequence}",
                    facts.len(),
                    route.split('\u{0}').next().unwrap_or_default()
                ),
                facts,
                basis: Basis::Convention,
            },
        )
        .collect()
}

/// `GET, POST /orders/<int:id>` → `GET /orders/{}` and `POST /orders/{}`.
fn route_keys(name: &str) -> Vec<String> {
    let Some((methods, route)) = name.rsplit_once(' ') else {
        return Vec::new();
    };
    let mut path = String::new();
    let mut depth = 0;
    for c in route.chars() {
        match c {
            '{' | '<' => {
                depth += 1;
                if depth == 1 {
                    path.push_str("{}");
                }
            }
            '}' | '>' => depth -= 1,
            _ if depth == 0 => path.push(c),
            _ => {}
        }
    }
    let path = if path.len() > 1 {
        path.trim_end_matches('/').to_owned()
    } else {
        path
    };
    methods
        .split(", ")
        .map(|m| format!("{} {path}", m.trim_end_matches(',')))
        .collect()
}

/// Variables a file assigns from one of `constructors` (`app =
/// Flask(__name__)`), with the constructor's argument list.
pub(crate) fn receivers<'t>(
    root: Node<'t>,
    src: &str,
    constructors: &[&str],
) -> Vec<(String, Node<'t>, Node<'t>)> {
    let mut out = Vec::new();
    for node in syntax::descendants(root, &["assignment"], 10_000) {
        let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            continue;
        };
        if left.kind() != "identifier" {
            continue;
        }
        if let Some((function, args)) = syntax::call(right, src)
            && constructors.contains(&syntax::last_part(&function))
        {
            out.push((syntax::text(left, src).to_owned(), args, right));
        }
    }
    out
}

/// A module path for a file (`shop/app.py` → `shop.app`).
/// A development server started as `python -m <module> <args>`.
pub(crate) fn module_run(
    name: &str,
    module: &str,
    args: &[&str],
    folder: Option<String>,
) -> FrameworkRun {
    FrameworkRun {
        name: name.to_owned(),
        start: FrameworkStart::Module {
            module: module.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        },
        folder,
    }
}

pub(crate) fn module_of(rel: &str) -> String {
    rel.trim_end_matches(".py")
        .trim_end_matches("/__init__")
        .replace('/', ".")
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn requirements_are_read_from_each_file_form() {
        let pyproject = "[project]\ndependencies = [\n  \"Django>=5.2,<7\",\n  \"fastapi[standard]==0.168.4\",\n]\n";
        assert_eq!(requirement(pyproject, "django"), Some(Some("5.2".into())));
        assert_eq!(
            requirement(pyproject, "fastapi"),
            Some(Some("0.168.4".into()))
        );
        assert_eq!(requirement(pyproject, "flask"), None);
        let txt = "# web\nFlask==3.1.3\nFlask_SQLAlchemy\nsqlalchemy ; python_version >= '3.10'\n";
        assert_eq!(requirement(txt, "flask"), Some(Some("3.1.3".into())));
        assert_eq!(requirement(txt, "flask-sqlalchemy"), Some(None));
        assert_eq!(requirement(txt, "sqlalchemy"), Some(None));
        let poetry = "[tool.poetry.dependencies]\npython = \"^3.12\"\ndjango = \"^6.1\"\n";
        assert_eq!(requirement(poetry, "django"), Some(Some("6.1".into())));
        assert_eq!(release("6.1"), Some("6".into()));
        assert_eq!(release("0.168.4"), Some("0.168".into()));
        assert_eq!(class_name("Mapped[list[\"Item\"]]"), Some("Item".into()));
        assert_eq!(class_name("'shop.Order'"), Some("Order".into()));
        assert_eq!(class_name("models.CASCADE"), None);
        assert_eq!(
            route_keys("GET, POST /orders/<int:id>/"),
            vec!["GET /orders/{}".to_string(), "POST /orders/{}".to_string()]
        );
    }
}
