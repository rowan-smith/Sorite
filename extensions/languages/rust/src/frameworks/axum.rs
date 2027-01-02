//! Axum: routes declared with `Router::route(path, get(handler).post(…))`,
//! joined to the prefixes of `nest(prefix, router)` written around them,
//! and nested routers built elsewhere listed as mounts. Read from syntax:
//! routers assembled by macros or loops are not seen.

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkFinding,
    FrameworkModule, FrameworkSpec, MAX_FACTS_PER_FILE, ProjectInput, clip,
};
use ide_language_api::relations::utf16_column;
use tree_sitter::{Node, Parser};

pub const ID: &str = "sorite.rust.axum";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Axum",
    versions: &["0.8"],
    kinds: &[FactKind::Endpoint],
    extensions: &["rs"],
    file_names: &[],
    project_files: &["Cargo.toml"],
    rules: &["axum/duplicate-route"],
};

const VERBS: &[&str] = &[
    "get", "post", "put", "delete", "patch", "head", "options", "trace", "connect", "any",
];

/// Largest source read for facts.
const MAX_SOURCE: usize = 1024 * 1024;

#[derive(Debug)]
pub struct Axum;

impl FrameworkModule for Axum {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let (file, text) = project.file?;
        if !file.eq_ignore_ascii_case("Cargo.toml") {
            return None;
        }
        let version = super::cargo_dependency(text, "axum")?;
        Some(Detected {
            version: version.as_deref().and_then(super::release),
            evidence: match version {
                Some(v) => format!("axum {v} in Cargo.toml"),
                None => "axum in Cargo.toml".into(),
            },
            needs_facts: false,
        })
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if !input.text.contains(".route(") && !input.text.contains(".nest(") {
            return;
        }
        if input.text.len() > MAX_SOURCE {
            return;
        }
        let mut parser = Parser::new();
        if parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .is_err()
        {
            return;
        }
        let Some(tree) = parser.parse(input.text, None) else {
            return;
        };
        let src = input.text;
        let first = out.len();
        self.read(tree.root_node(), src, input.rel, out);
        // In source order (calls are found outermost first).
        out[first..].sort_by_key(|f| (f.line, f.character));
    }

    fn inspect(&self, facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
        inspect(facts)
    }
}

impl Axum {
    fn read(&self, root: Node<'_>, src: &str, rel: &str, out: &mut Vec<FrameworkFact>) {
        for call in descendants(root, "call_expression", 100_000) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            let Some((method, args)) = method_call(call, src) else {
                continue;
            };
            let items = arguments(args);
            match method {
                "route" => {
                    let (Some(path), Some(router)) =
                        (items.first().and_then(|p| string(*p, src)), items.get(1))
                    else {
                        continue;
                    };
                    let route = join(&prefix(call, src), &path);
                    let mut handlers = Vec::new();
                    method_router(*router, src, &mut handlers);
                    for (verb, handler) in handlers {
                        let name = handler.rsplit("::").next().unwrap_or(&handler).to_owned();
                        let link = name
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_')
                            .then(|| FactLink::Symbol { name: name.clone() });
                        out.push(fact(
                            format!("{verb} {route}"),
                            format!("handler {handler}"),
                            call,
                            src,
                            link,
                        ));
                        if let Some(last) = out.last_mut() {
                            last.group = Some(group(rel, call, src));
                        }
                    }
                }
                "nest" => {
                    let (Some(path), Some(router)) =
                        (items.first().and_then(|p| string(*p, src)), items.get(1))
                    else {
                        continue;
                    };
                    // Written inline, its routes carry the prefix already.
                    if !descendants(*router, "call_expression", 10_000)
                        .into_iter()
                        .any(|c| method_call(c, src).is_some_and(|(m, _)| m == "route"))
                    {
                        let written = text(*router, src).to_owned();
                        let function = written
                            .split('(')
                            .next()
                            .and_then(|f| f.rsplit("::").next())
                            .filter(|f| f.chars().all(|c| c.is_alphanumeric() || c == '_'))
                            // `Router::new().route_with_tsr(..)` builds a
                            // router in place: no function to link.
                            .filter(|f| *f != "new" && !written.contains(")."))
                            .map(str::to_owned);
                        out.push(fact(
                            join(&prefix(call, src), &path),
                            format!("mounts {written}"),
                            call,
                            src,
                            function.map(|name| FactLink::Symbol { name }),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

fn inspect(facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
    let mut seen: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (i, f) in facts.iter().enumerate() {
        if f.kind == FactKind::Endpoint && f.module == ID && !f.detail.starts_with("mounts") {
            let group = f.group.as_deref().unwrap_or_default();
            seen.entry(format!("{}\u{0}{group}", normalise(&f.name)))
                .or_default()
                .push(i);
        }
    }
    seen.into_iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(route, facts)| FrameworkFinding {
                rule: "axum/duplicate-route",
                message: format!(
                    "{} handlers answer {}: Axum panics when the router is built with overlapping method routes",
                    facts.len(),
                    route.split('\u{0}').next().unwrap_or_default()
                ),
                facts,
                basis: Basis::Convention,
            })
            .collect()
}

/// `GET /orders/{id}` and `GET /orders/{order}` are the same route.
fn normalise(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '{' => {
                depth += 1;
                if depth == 1 {
                    out.push_str("{}");
                }
            }
            '}' => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// `x.route(…)`: the method name and the argument list.
fn method_call<'t>(call: Node<'t>, src: &'t str) -> Option<(&'t str, Node<'t>)> {
    let function = call.child_by_field_name("function")?;
    if function.kind() != "field_expression" {
        return None;
    }
    let field = function.child_by_field_name("field")?;
    Some((text(field, src), call.child_by_field_name("arguments")?))
}

/// The verbs and handlers of a method router: `get(list)`,
/// `get(list).post(create)`, `routing::get(list)`.
fn method_router(node: Node<'_>, src: &str, out: &mut Vec<(String, String)>) {
    if node.kind() != "call_expression" {
        return;
    }
    let (Some(function), Some(args)) = (
        node.child_by_field_name("function"),
        node.child_by_field_name("arguments"),
    ) else {
        return;
    };
    let handler = arguments(args)
        .first()
        .map(|h| text(*h, src).to_owned())
        .unwrap_or_default();
    let (verb, inner) = match function.kind() {
        "identifier" => (text(function, src), None),
        "scoped_identifier" => (
            function
                .child_by_field_name("name")
                .map_or("", |n| text(n, src)),
            None,
        ),
        "field_expression" => (
            function
                .child_by_field_name("field")
                .map_or("", |n| text(n, src)),
            function.child_by_field_name("value"),
        ),
        _ => return,
    };
    if let Some(inner) = inner {
        method_router(inner, src, out);
    }
    if VERBS.contains(&verb) {
        out.push((verb.to_ascii_uppercase(), handler));
    }
}

/// The prefixes of the `nest(prefix, …)` calls whose router argument holds
/// `call`, outermost first.
fn prefix(call: Node<'_>, src: &str) -> String {
    let mut prefixes = Vec::new();
    let mut child = call;
    let mut parent = call.parent();
    while let Some(node) = parent {
        if node.kind() == "arguments"
            && let Some(outer) = node.parent()
            && let Some(("nest", _)) = method_call(outer, src)
        {
            let items = arguments(node);
            if items
                .get(1)
                .is_some_and(|r| r.byte_range().contains(&child.start_byte()))
                && let Some(p) = items.first().and_then(|p| string(*p, src))
            {
                prefixes.push(p);
            }
        }
        child = node;
        parent = node.parent();
    }
    prefixes
        .iter()
        .rev()
        .fold(String::new(), |acc, p| join(&acc, p))
}

fn join(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        return path.to_owned();
    }
    let prefix = prefix.trim_end_matches('/');
    if path == "/" || path.is_empty() {
        return prefix.to_owned();
    }
    format!("{prefix}/{}", path.trim_start_matches('/'))
}

fn arguments(args: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|c| {
            !matches!(
                c.kind(),
                "line_comment" | "block_comment" | "attribute_item"
            )
        })
        .collect()
}

fn string(node: Node<'_>, src: &str) -> Option<String> {
    if node.kind() != "string_literal" {
        return None;
    }
    let mut cursor = node.walk();
    let mut value = String::new();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "string_content" => value.push_str(text(child, src)),
            _ => return None,
        }
    }
    Some(value)
}

fn text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    src.get(node.byte_range()).unwrap_or("")
}

fn descendants<'t>(root: Node<'t>, kind: &str, limit: usize) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == kind {
            out.push(node);
            if out.len() >= limit {
                break;
            }
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'t>> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    }
    out
}

fn fact(
    name: String,
    detail: String,
    at: Node<'_>,
    src: &str,
    link: Option<FactLink>,
) -> FrameworkFact {
    // The `.route` call's field: where the route is written.
    let at = at
        .child_by_field_name("function")
        .and_then(|f| f.child_by_field_name("field"))
        .unwrap_or(at);
    let p = at.start_position();
    let line_start = at.start_byte() - p.column;
    FrameworkFact {
        kind: FactKind::Endpoint,
        name: clip(&name),
        detail: clip(&detail),
        line: p.row as u32,
        character: utf16_column(&src[line_start..], p.column),
        link,
        basis: Basis::Convention,
        module: ID,
        group: None,
        wiring: None,
    }
}

/// The group of a route declared at `node` (ADR 0109 `group`): the file
/// and the functions around it. Each function (a test, an example's
/// `app()`) builds its own router, so its routes never conflict with
/// another function's. Routers merged across functions are not followed.
fn group(rel: &str, node: Node<'_>, src: &str) -> String {
    let mut names = Vec::new();
    let mut current = node.parent();
    while let Some(n) = current {
        if n.kind() == "function_item"
            && let Some(name) = n.child_by_field_name("name")
        {
            names.push(text(name, src).to_owned());
        }
        current = n.parent();
    }
    names.reverse();
    format!("{rel}:{}", names.join("::"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::project_model::ProjectFacts;

    fn facts(text: &str) -> Vec<FrameworkFact> {
        let none = Vec::new;
        let mut out = Vec::new();
        Axum.facts(
            &FileInput {
                rel: "src/main.rs",
                text,
                declarations: &none,
            },
            &mut out,
        );
        out
    }

    #[test]
    fn routes_join_nest_prefixes_and_link_handlers() {
        let src = r#"
use axum::{routing::{get, post}, Router};

fn app() -> Router {
    Router::new()
        .route("/health", get(health))
        .nest(
            "/api",
            Router::new()
                .route("/orders", get(orders::list).post(orders::create))
                .route("/orders/{id}", axum::routing::delete(remove)),
        )
        .nest("/admin", admin_routes())
        .route("/health", get(other))
}
"#;
        let rows: Vec<(String, String)> =
            facts(src).into_iter().map(|f| (f.name, f.detail)).collect();
        let want = [
            ("GET /health", "handler health"),
            ("GET /api/orders", "handler orders::list"),
            ("POST /api/orders", "handler orders::create"),
            ("DELETE /api/orders/{id}", "handler remove"),
            ("/admin", "mounts admin_routes()"),
            ("GET /health", "handler other"),
        ];
        assert_eq!(
            rows,
            want.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        );
        let f = facts(src);
        assert_eq!(
            f[1].link,
            Some(FactLink::Symbol {
                name: "list".into()
            })
        );
        assert_eq!(
            f[4].link,
            Some(FactLink::Symbol {
                name: "admin_routes".into()
            })
        );
        let found = Axum.inspect(&f);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facts, vec![0, 5]);
    }

    #[test]
    fn routers_built_by_different_functions_never_conflict() {
        let src = r#"
fn app() -> Router {
    Router::new().route("/", get(root))
}

#[tokio::test]
async fn hello() {
    let app = Router::new().route("/", get(handler));
}

#[tokio::test]
async fn twice() {
    let app = Router::new().route("/", get(one)).route("/", get(two));
}
"#;
        let f = facts(src);
        assert_eq!(f.len(), 4);
        assert_eq!(f[0].group.as_deref(), Some("src/main.rs:app"));
        let found = Axum.inspect(&f);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].facts, vec![2, 3]);
        assert!(found[0].message.starts_with("2 handlers answer GET /:"));
    }

    #[test]
    fn detection_reads_cargo_requirements() {
        let model = ProjectFacts::default();
        let detect = |text: &str| {
            Axum.detect(&ProjectInput {
                file: Some(("Cargo.toml", text)),
                target_frameworks: &[],
                facts: &model,
            })
            .map(|d| (d.version, d.evidence))
        };
        assert_eq!(
            detect("[package]\nname = \"a\"\n[dependencies]\naxum = \"0.8.9\"\n"),
            Some((Some("0.8".into()), "axum 0.8.9 in Cargo.toml".into()))
        );
        assert_eq!(
            detect("[dependencies]\naxum = { version = \"0.8\", features = [\"macros\"] }\n")
                .map(|d| d.0),
            Some(Some("0.8".into()))
        );
        assert_eq!(
            detect("[dependencies]\naxum.workspace = true\n").map(|d| d.0),
            Some(None)
        );
        assert_eq!(detect("[dependencies]\nserde = \"1\"\n"), None);
    }
}
