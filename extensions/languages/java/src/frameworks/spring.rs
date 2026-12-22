//! Spring and Spring Boot: request mappings, beans, injection points and
//! configuration properties, read from Java syntax by Spring's
//! conventions (annotation names). A bean made by auto-configuration or
//! a library is not seen; names are not resolved.

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkFinding,
    FrameworkModule, FrameworkSpec, MAX_FACTS_PER_FILE, ProjectInput, clip,
};
use tree_sitter::Node;

use super::syntax::{
    Annotation, annotation_element, annotation_strings, annotations, descendants, has, parse,
    position, simple_type, text,
};

pub const ID: &str = "sorite.java.spring";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Spring Boot",
    versions: &["3", "4"],
    kinds: &[
        FactKind::Endpoint,
        FactKind::Service,
        FactKind::Injection,
        FactKind::ConfigBinding,
    ],
    extensions: &["java"],
    file_names: &[],
    project_files: super::BUILD_FILES,
    rules: &["spring/duplicate-mapping"],
};

/// Stereotype annotations that make a class a bean.
const STEREOTYPES: &[&str] = &[
    "Component",
    "Service",
    "Repository",
    "Controller",
    "RestController",
    "Configuration",
    "ControllerAdvice",
    "RestControllerAdvice",
];

/// Mapping annotations and their HTTP method.
const MAPPINGS: &[(&str, &str)] = &[
    ("GetMapping", "GET"),
    ("PostMapping", "POST"),
    ("PutMapping", "PUT"),
    ("DeleteMapping", "DELETE"),
    ("PatchMapping", "PATCH"),
    ("RequestMapping", ""),
];

#[derive(Debug)]
pub struct Spring;

impl FrameworkModule for Spring {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let text = super::build_text(project);
        let boot_target = project.target_frameworks.iter().any(|f| f == "spring-boot");
        if let Some(text) = text {
            for artifact in [
                "spring-boot-starter-parent",
                "spring-boot-dependencies",
                "org.springframework.boot",
            ] {
                if let Some(version) = super::build_version(text, artifact) {
                    return Some(Detected {
                        version: version.as_deref().and_then(super::major),
                        evidence: match version {
                            Some(v) => format!("{artifact} {v}"),
                            None => artifact.to_owned(),
                        },
                        needs_facts: false,
                    });
                }
            }
            if text.contains("spring-boot-starter") {
                return Some(Detected {
                    version: None,
                    evidence: "a spring-boot-starter dependency".into(),
                    needs_facts: false,
                });
            }
            for artifact in ["spring-context", "spring-webmvc", "spring-webflux"] {
                if super::build_version(text, artifact).is_some() {
                    // Spring without Boot: its version is not a Boot one.
                    return Some(Detected {
                        version: None,
                        evidence: format!("{artifact} (Spring Framework without Spring Boot)"),
                        needs_facts: false,
                    });
                }
            }
        }
        boot_target.then(|| Detected {
            version: None,
            evidence: "a @SpringBootApplication class".into(),
            needs_facts: false,
        })
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        for class in descendants(
            tree.root_node(),
            &["class_declaration", "record_declaration"],
            4096,
        ) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            class_facts(class, src, out);
        }
    }

    fn inspect(&self, facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
        let mut seen: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, f) in facts.iter().enumerate() {
            if f.kind == FactKind::Endpoint && f.module == ID {
                seen.entry(normalise(&f.name)).or_default().push(i);
            }
        }
        let mut out: Vec<FrameworkFinding> = seen
            .into_iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(route, facts)| FrameworkFinding {
                rule: "spring/duplicate-mapping",
                message: format!(
                    "{} handlers are mapped to {route}: Spring refuses ambiguous mappings at startup",
                    facts.len()
                ),
                facts,
                basis: Basis::Convention,
            })
            .collect();
        out.sort_by(|a, b| a.facts.cmp(&b.facts));
        out
    }
}

/// `GET /orders/{id}` and `GET /orders/{orderId}` are the same mapping.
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
    out.trim_end_matches('/').to_owned()
}

fn fact(
    kind: FactKind,
    name: String,
    detail: String,
    at: Node<'_>,
    src: &str,
    link: Option<FactLink>,
) -> FrameworkFact {
    let (line, character) = position(at, src);
    FrameworkFact {
        kind,
        name: clip(&name),
        detail: clip(&detail),
        line,
        character,
        link,
        basis: Basis::Convention,
        module: ID,
        group: None,
    }
}

fn here(node: Node<'_>, name: &str, src: &str) -> FactLink {
    let (line, character) = position(node, src);
    FactLink::Here {
        name: name.to_owned(),
        line,
        character,
    }
}

/// `/api` + `{id}` → `/api/{id}`.
pub fn join_path(prefix: &str, path: &str) -> String {
    let joined = format!(
        "{}/{}",
        prefix.trim_end_matches('/'),
        path.trim_start_matches('/')
    );
    let joined = joined.trim_end_matches('/');
    if joined.is_empty() {
        "/".into()
    } else if joined.starts_with('/') {
        joined.to_owned()
    } else {
        format!("/{joined}")
    }
}

fn class_facts(class: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(name_node) = class.child_by_field_name("name") else {
        return;
    };
    let class_name = text(name_node, src).to_owned();
    let class_annotations = annotations(class, src);
    let Some(body) = class.child_by_field_name("body") else {
        return;
    };
    let stereotype = class_annotations
        .iter()
        .find(|a| STEREOTYPES.contains(&a.name.as_str()))
        .map(|a| a.name.clone());
    if let Some(stereotype) = &stereotype {
        out.push(fact(
            FactKind::Service,
            class_name.clone(),
            format!("@{stereotype} bean{}", implements(class, src)),
            name_node,
            src,
            Some(here(name_node, &class_name, src)),
        ));
    }
    // Configuration properties.
    for a in &class_annotations {
        if a.name == "ConfigurationProperties" {
            let prefix = annotation_strings(a.node, &["value", "prefix"], src)
                .into_iter()
                .next()
                .unwrap_or_default();
            out.push(fact(
                FactKind::ConfigBinding,
                format!("{prefix}.*"),
                format!("bound to {class_name}"),
                a.node,
                src,
                Some(here(name_node, &class_name, src)),
            ));
        }
    }
    let controller = has(&class_annotations, &["RestController", "Controller"]);
    let prefixes: Vec<String> = class_annotations
        .iter()
        .filter(|a| a.name == "RequestMapping")
        .flat_map(|a| annotation_strings(a.node, &["value", "path"], src))
        .collect();
    let prefixes = if prefixes.is_empty() {
        vec![String::new()]
    } else {
        prefixes
    };
    let mut cursor = body.walk();
    let members: Vec<Node<'_>> = body.named_children(&mut cursor).collect();
    let constructors: Vec<Node<'_>> = members
        .iter()
        .copied()
        .filter(|m| m.kind() == "constructor_declaration")
        .collect();
    for member in &members {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        let member_annotations = annotations(*member, src);
        match member.kind() {
            "method_declaration" => {
                let Some(method_name) = member.child_by_field_name("name") else {
                    continue;
                };
                let method = text(method_name, src);
                if controller {
                    mappings(
                        &class_name,
                        method,
                        method_name,
                        &member_annotations,
                        &prefixes,
                        src,
                        out,
                    );
                }
                if has(&member_annotations, &["Bean"]) {
                    let ty = member
                        .child_by_field_name("type")
                        .map(|t| simple_type(text(t, src)))
                        .unwrap_or_default();
                    let names = member_annotations
                        .iter()
                        .find(|a| a.name == "Bean")
                        .map(|a| annotation_strings(a.node, &["value", "name"], src))
                        .unwrap_or_default();
                    let bean = names
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| method.to_owned());
                    out.push(fact(
                        FactKind::Service,
                        bean,
                        format!("@Bean {ty} from {class_name}.{method}"),
                        method_name,
                        src,
                        Some(FactLink::Type { name: ty }),
                    ));
                }
                if has(&member_annotations, &["Autowired", "Inject"]) {
                    // Setter injection: each parameter.
                    injected_parameters(*member, &class_name, "setter", src, out);
                }
                values(*member, &class_name, src, out);
            }
            "field_declaration" => {
                if stereotype.is_some()
                    && has(&member_annotations, &["Autowired", "Inject", "Resource"])
                {
                    let ty = member
                        .child_by_field_name("type")
                        .map(|t| text(t, src).to_owned())
                        .unwrap_or_default();
                    let declarator = member.child_by_field_name("declarator");
                    let at = declarator
                        .and_then(|d| d.child_by_field_name("name"))
                        .unwrap_or(*member);
                    out.push(fact(
                        FactKind::Injection,
                        simple_type(&ty),
                        format!("field {}.{}", class_name, text(at, src)),
                        at,
                        src,
                        Some(FactLink::Type {
                            name: simple_type(&ty),
                        }),
                    ));
                }
                values(*member, &class_name, src, out);
            }
            "constructor_declaration" => {
                // The constructor Spring uses: the only one, or the one
                // marked @Autowired.
                let chosen =
                    constructors.len() == 1 || has(&member_annotations, &["Autowired", "Inject"]);
                if stereotype.is_some() && chosen {
                    injected_parameters(*member, &class_name, "constructor", src, out);
                }
                values(*member, &class_name, src, out);
            }
            _ => {}
        }
    }
}

/// ` implements OrderService, Clock` when the class says.
fn implements(class: Node<'_>, src: &str) -> String {
    let mut cursor = class.walk();
    let Some(list) = class
        .named_children(&mut cursor)
        .find(|c| c.kind() == "super_interfaces")
    else {
        return String::new();
    };
    let names: Vec<String> = text(list, src)
        .trim_start_matches("implements")
        .split(',')
        .map(|t| simple_type(t.trim()))
        .filter(|t| !t.is_empty())
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!(", implements {}", names.join(", "))
    }
}

fn mappings(
    class_name: &str,
    method: &str,
    method_name: Node<'_>,
    member_annotations: &[Annotation<'_>],
    prefixes: &[String],
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    for a in member_annotations {
        let Some((_, verb)) = MAPPINGS.iter().find(|(n, _)| *n == a.name) else {
            continue;
        };
        let verbs: Vec<String> = if verb.is_empty() {
            // @RequestMapping(method = RequestMethod.PUT) or every method.
            match annotation_element(a.node, "method", src) {
                Some(m) => m
                    .trim_matches(|c| c == '{' || c == '}')
                    .split(',')
                    .map(|v| v.trim().rsplit('.').next().unwrap_or("").to_owned())
                    .filter(|v| !v.is_empty())
                    .collect(),
                None => vec!["ANY".into()],
            }
        } else {
            vec![(*verb).to_owned()]
        };
        let mut paths = annotation_strings(a.node, &["value", "path"], src);
        if paths.is_empty() {
            paths.push(String::new());
        }
        for prefix in prefixes {
            for path in &paths {
                for verb in &verbs {
                    out.push(fact(
                        FactKind::Endpoint,
                        format!("{verb} {}", join_path(prefix, path)),
                        format!("{class_name}.{method}"),
                        a.node,
                        src,
                        Some(here(method_name, method, src)),
                    ));
                }
            }
        }
    }
}

fn injected_parameters(
    member: Node<'_>,
    class_name: &str,
    how: &str,
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    let Some(params) = member.child_by_field_name("parameters") else {
        return;
    };
    let mut cursor = params.walk();
    for p in params.named_children(&mut cursor) {
        if p.kind() != "formal_parameter" {
            continue;
        }
        // A @Value parameter is configuration, not a bean.
        if has(&annotations(p, src), &["Value"]) {
            continue;
        }
        let Some(ty) = p.child_by_field_name("type").map(|t| text(t, src)) else {
            continue;
        };
        let at = p.child_by_field_name("name").unwrap_or(p);
        let ty = simple_type(ty);
        if ty.chars().next().is_some_and(char::is_lowercase) {
            continue; // primitives
        }
        out.push(fact(
            FactKind::Injection,
            ty.clone(),
            format!("{how} of {class_name}, parameter {}", text(at, src)),
            at,
            src,
            Some(FactLink::Type { name: ty }),
        ));
    }
}

/// `@Value("${shop.name:Shop}")` on a field, method or parameter.
fn values(member: Node<'_>, class_name: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let mut found: Vec<Annotation<'_>> = annotations(member, src);
    if let Some(params) = member.child_by_field_name("parameters") {
        let mut cursor = params.walk();
        for p in params.named_children(&mut cursor) {
            found.extend(annotations(p, src));
        }
    }
    for a in found.iter().filter(|a| a.name == "Value") {
        for value in annotation_strings(a.node, &["value"], src) {
            for key in placeholders(&value) {
                out.push(fact(
                    FactKind::ConfigBinding,
                    key,
                    format!("@Value in {class_name}"),
                    a.node,
                    src,
                    None,
                ));
            }
        }
    }
}

/// The property keys of `${a.b:default}` placeholders.
pub fn placeholders(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(at) = rest.find("${") {
        let inner = &rest[at + 2..];
        let Some(end) = inner.find('}') else {
            break;
        };
        let key = inner[..end].split(':').next().unwrap_or("").trim();
        if !key.is_empty() {
            out.push(key.to_owned());
        }
        rest = &inner[end..];
    }
    out
}
