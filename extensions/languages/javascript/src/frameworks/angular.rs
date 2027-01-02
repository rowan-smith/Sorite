//! Angular: components (`@Component`), services (`@Injectable`),
//! injection points (constructor parameters and `inject()`), and router
//! routes (`{ path, component }`, `loadComponent`), read from TypeScript
//! syntax. Template intelligence is the Angular language server's.

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput,
};
use ide_language_api::injection::{
    Asked, InjectionRules, Lifetime, Provided, Unread, Wiring, type_key,
};
use tree_sitter::Node;

use super::syntax::{
    arguments, call, descendants, dynamic_import, imports, pair, parse, route_objects,
    string_value, text,
};
use super::{fact, here};

pub const ID: &str = "sorite.javascript.angular";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Angular",
    versions: &["22"],
    kinds: &[
        FactKind::Component,
        FactKind::Service,
        FactKind::Injection,
        FactKind::Endpoint,
    ],
    extensions: &["ts"],
    file_names: &[],
    project_files: super::PACKAGE_FILES,
    rules: &[],
};

/// How Angular matches: a later provider replaces an earlier one. Which
/// injector a provider belongs to is told for components only.
static RULES: InjectionRules = InjectionRules {
    id: "angular",
    last_wins: true,
    answers_itself: false,
    holding_shorter_fails: false,
    cycles_fail: true,
    absence_fails: true,
    own: &[
        "ActivatedRoute",
        "ChangeDetectorRef",
        "DestroyRef",
        "ElementRef",
        "Injector",
        "NgZone",
        "Renderer2",
        "Router",
        "TemplateRef",
        "ViewContainerRef",
    ],
};

#[derive(Debug)]
pub struct Angular;

impl FrameworkModule for Angular {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_dependency(project, &["@angular/core"])
    }

    fn injection(&self) -> Option<&'static InjectionRules> {
        Some(&RULES)
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if !input.text.contains("@angular/") {
            return;
        }
        let Some(tree) = parse(input.rel, input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let imported = imports(root, src);
        for class in descendants(root, &["class_declaration"], 4096) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            class_facts(class, input.rel, src, out);
        }
        providers(root, src, out);
        // Routes only in files that use the router.
        if input.text.contains("@angular/router") || input.text.contains("Routes") {
            for (path, object) in route_objects(root, src, 10_000) {
                if out.len() >= MAX_FACTS_PER_FILE {
                    return;
                }
                if let Some((detail, link)) = route_target(object, input.rel, &imported, src) {
                    out.push(fact(
                        ID,
                        FactKind::Endpoint,
                        path,
                        detail,
                        object,
                        src,
                        link,
                    ));
                }
            }
        }
    }
}

/// `providers: [Orders, { provide: Clock, useClass: FastClock }]` of a
/// component, a module, a route or the application.
fn providers(root: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    for object in descendants(root, &["object"], 10_000) {
        let lists = ["providers", "viewProviders"];
        let lists = lists.iter().filter_map(|k| pair(object, k, src));
        for list in lists.filter(|l| l.kind() == "array") {
            // Those of a component live as long as the component.
            let component = object
                .parent()
                .and_then(|a| a.parent())
                .filter(|c| c.kind() == "call_expression")
                .and_then(|c| call(c, src))
                .is_some_and(|(n, _)| n == "Component" || n == "Directive");
            let (lifetime, word) = match component {
                true => (Lifetime::Scope, "Component"),
                false => (Lifetime::Application, "Injector"),
            };
            let mut cursor = list.walk();
            for item in list.named_children(&mut cursor) {
                if out.len() >= MAX_FACTS_PER_FILE {
                    return;
                }
                let found = match item.kind() {
                    "identifier" if text(item, src).starts_with(char::is_uppercase) => {
                        let name = text(item, src).to_owned();
                        Some((name.clone(), Some(name)))
                    }
                    "object" => pair(item, "provide", src).map(|service| {
                        let by = ["useClass", "useExisting"];
                        let by = by.iter().find_map(|k| pair(item, k, src));
                        (
                            text(service, src).to_owned(),
                            by.map(|b| text(b, src).to_owned()),
                        )
                    }),
                    // A list from elsewhere, or a function that gives some.
                    "identifier" | "spread_element" => {
                        let words = format!("{} is a list of providers", text(item, src));
                        let mut f = fact(
                            ID,
                            FactKind::Service,
                            text(item, src).to_owned(),
                            "a list of providers, not read".into(),
                            item,
                            src,
                            None,
                        );
                        f.wiring = Some(Box::new(Wiring::Unread(Unread::anything(words))));
                        out.push(f);
                        None
                    }
                    _ => None,
                };
                let Some((service, by)) = found else {
                    continue;
                };
                let detail = match &by {
                    Some(b) if *b != service => format!("provider: {b}"),
                    Some(_) => "provider".to_owned(),
                    None => "provider, a value or a factory".to_owned(),
                };
                let link = by.as_ref().unwrap_or(&service).clone();
                let mut f = fact(
                    ID,
                    FactKind::Service,
                    service.clone(),
                    detail,
                    item,
                    src,
                    Some(FactLink::Symbol { name: link }),
                );
                f.wiring = Some(Box::new(Wiring::Provides(Provided {
                    services: vec![service],
                    implementation: by,
                    lifetime: Some(lifetime),
                    lifetime_name: word.into(),
                    ..Provided::default()
                })));
                out.push(f);
            }
        }
    }
}

/// Decorators on a class: on the class itself, or on its `export`.
fn decorators<'t>(class: Node<'t>, src: &str) -> Vec<(String, Node<'t>)> {
    let mut found = Vec::new();
    let mut scan = |n: Node<'t>| {
        let mut cursor = n.walk();
        for d in n
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "decorator")
        {
            let call_node = descendants(d, &["call_expression"], 1).into_iter().next();
            let name = call_node
                .and_then(|c| call(c, src))
                .map(|(n, _)| n)
                .or_else(|| d.named_child(0).map(|i| text(i, src).to_owned()));
            if let Some(name) = name {
                found.push((name, call_node.unwrap_or(d)));
            }
        }
    };
    scan(class);
    if let Some(parent) = class.parent().filter(|p| p.kind() == "export_statement") {
        scan(parent);
    }
    found
}

fn class_facts(class: Node<'_>, rel: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(name_node) = class.child_by_field_name("name") else {
        return;
    };
    let name = text(name_node, src).to_owned();
    let found = decorators(class, src);
    fn config(d: Node<'_>) -> Option<Node<'_>> {
        arguments(d).into_iter().find(|a| a.kind() == "object")
    }
    let mut injectable = false;
    for (decorator, node) in &found {
        match decorator.as_str() {
            "Component" => {
                injectable = true;
                let object = config(*node);
                let selector = object
                    .and_then(|o| pair(o, "selector", src))
                    .and_then(|s| string_value(s, src));
                let template = object
                    .and_then(|o| pair(o, "templateUrl", src))
                    .and_then(|s| string_value(s, src));
                let mut detail = format!("component {name}");
                if let Some(t) = &template {
                    detail.push_str(&format!(", template {t}"));
                }
                let mut found = fact(
                    ID,
                    FactKind::Component,
                    selector.map_or_else(|| name.clone(), |s| format!("<{s}>")),
                    detail,
                    name_node,
                    src,
                    Some(here(name_node, &name, src)),
                );
                // What is inside it can ask for it.
                found.wiring = Some(Box::new(Wiring::Provides(Provided {
                    services: vec![name.clone()],
                    implementation: Some(name.clone()),
                    lifetime_name: "Components".into(),
                    ..Provided::default()
                })));
                out.push(found);
                // The template file as its own row.
                if let Some(t) = template
                    && let Some(path) = super::file_import(rel, &t)
                {
                    out.push(fact(
                        ID,
                        FactKind::Component,
                        format!("{name} template"),
                        t,
                        name_node,
                        src,
                        Some(FactLink::File { path }),
                    ));
                }
            }
            "Injectable" => {
                injectable = true;
                let provided = config(*node)
                    .and_then(|o| pair(o, "providedIn", src))
                    .and_then(|s| string_value(s, src));
                let mut found = fact(
                    ID,
                    FactKind::Service,
                    name.clone(),
                    match &provided {
                        Some(p) => format!("@Injectable, provided in {p}"),
                        None => "@Injectable".into(),
                    },
                    name_node,
                    src,
                    Some(here(name_node, &name, src)),
                );
                // Without `providedIn` it needs a provider.
                found.wiring = provided.map(|p| {
                    Box::new(Wiring::Provides(Provided {
                        services: vec![name.clone()],
                        implementation: Some(name.clone()),
                        lifetime: (p == "root" || p == "platform").then_some(Lifetime::Application),
                        lifetime_name: p,
                        ..Provided::default()
                    }))
                });
                out.push(found);
            }
            "Directive" | "Pipe" => injectable = true,
            _ => {}
        }
    }
    if !injectable {
        return;
    }
    let Some(body) = class.child_by_field_name("body") else {
        return;
    };
    // Constructor parameters with a type.
    for method in descendants(body, &["method_definition"], 256) {
        if method.child_by_field_name("name").map(|n| text(n, src)) != Some("constructor") {
            continue;
        }
        let Some(params) = method.child_by_field_name("parameters") else {
            continue;
        };
        let mut cursor = params.walk();
        for p in params.named_children(&mut cursor) {
            let Some(ty) = p
                .child_by_field_name("type")
                .map(|t| text(t, src).trim_start_matches(':').trim().to_owned())
            else {
                continue;
            };
            let at = p.child_by_field_name("pattern").unwrap_or(p);
            let marks: Vec<Node<'_>> = descendants(p, &["decorator"], 8);
            let token = marks
                .iter()
                .filter_map(|d| text(*d, src).strip_prefix("@Inject(")?.strip_suffix(')'))
                .map(|t| t.trim().to_owned())
                .next();
            let optional = marks.iter().any(|d| text(*d, src).starts_with("@Optional"));
            let shown = ty.split('<').next().unwrap_or(&ty).to_owned();
            let mut found = fact(
                ID,
                FactKind::Injection,
                shown.clone(),
                format!("constructor of {name}, parameter {}", text(at, src)),
                at,
                src,
                Some(FactLink::Type {
                    name: shown.clone(),
                }),
            );
            found.wiring = Some(Box::new(Wiring::Asks(Asked {
                consumer: name.clone(),
                // Type arguments are gone when the program runs.
                service: token.unwrap_or(shown),
                name: text(at, src).to_owned(),
                optional,
                ..Asked::default()
            })));
            out.push(found);
        }
    }
    // `inject(Type)` anywhere in the class.
    for c in descendants(body, &["call_expression"], 10_000) {
        if call(c, src).map(|(n, r)| n == "inject" && r.is_none()) != Some(true) {
            continue;
        }
        let Some(ty) = arguments(c)
            .first()
            .filter(|a| a.kind() == "identifier")
            .map(|a| text(*a, src).to_owned())
        else {
            continue;
        };
        let optional = arguments(c)
            .get(1)
            .and_then(|o| pair(*o, "optional", src))
            .is_some_and(|o| text(o, src) == "true");
        let mut found = fact(
            ID,
            FactKind::Injection,
            ty.clone(),
            format!("inject() in {name}"),
            c,
            src,
            Some(FactLink::Type { name: ty.clone() }),
        );
        found.wiring = Some(Box::new(Wiring::Asks(Asked {
            consumer: name.clone(),
            service: type_key(&ty),
            optional,
            ..Asked::default()
        })));
        out.push(found);
    }
}

fn route_target(
    object: Node<'_>,
    rel: &str,
    imported: &HashMap<String, String>,
    src: &str,
) -> Option<(String, Option<FactLink>)> {
    if let Some(c) = pair(object, "component", src).filter(|c| c.kind() == "identifier") {
        let name = text(c, src).to_owned();
        let link = match imported.get(&name).and_then(|s| super::file_import(rel, s)) {
            Some(path) => FactLink::File { path },
            None => FactLink::Type { name: name.clone() },
        };
        return Some((format!("route to {name}"), Some(link)));
    }
    for key in ["loadComponent", "loadChildren"] {
        if let Some(l) = pair(object, key, src) {
            // `() => import('./x').then(m => m.X)`: the member is the class.
            let member = descendants(l, &["member_expression"], 8)
                .into_iter()
                .filter_map(|m| m.child_by_field_name("property"))
                .map(|p| text(p, src).to_owned())
                .find(|p| p != "then");
            let spec = dynamic_import(l, src);
            let detail = format!(
                "lazy route ({key}{})",
                spec.as_deref().map(|s| format!(" {s}")).unwrap_or_default()
            );
            let link = member
                .map(|name| FactLink::Type { name })
                .or_else(|| spec.and_then(|s| super::module_link(rel, &s)));
            return Some((detail, link));
        }
    }
    pair(object, "redirectTo", src)
        .and_then(|r| string_value(r, src))
        .map(|to| (format!("redirect to {to}"), None))
}
