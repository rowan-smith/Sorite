//! Jakarta Persistence (JPA, Hibernate) and Spring Data repositories:
//! entities with their tables and relationships, read-only, from Java
//! syntax by the specification's conventions (annotation names).

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput, clip,
};
use ide_language_api::injection::{InjectionRules, Lifetime, Provided, Wiring};
use tree_sitter::Node;

use super::syntax::{
    annotation_strings, annotations, descendants, element_type, has, parse, position, text,
    type_arguments,
};

pub const ID: &str = "sorite.java.jpa";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Jakarta Persistence (JPA)",
    versions: &["3"],
    kinds: &[FactKind::Entity, FactKind::DataContext],
    extensions: &["java"],
    file_names: &[],
    project_files: super::BUILD_FILES,
    rules: &[],
};

const RELATIONS: &[&str] = &["OneToMany", "ManyToOne", "OneToOne", "ManyToMany"];

/// Spring Data repository interfaces whose first type argument is the
/// entity.
const REPOSITORIES: &[&str] = &[
    "JpaRepository",
    "CrudRepository",
    "ListCrudRepository",
    "PagingAndSortingRepository",
    "ListPagingAndSortingRepository",
    "Repository",
];

#[derive(Debug)]
pub struct Jpa;

impl FrameworkModule for Jpa {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let text = super::build_text(project)?;
        // Jakarta Persistence 3 (jakarta.*) or the javax.* API 2.x.
        let found = [
            ("jakarta.persistence-api", true),
            ("spring-boot-starter-data-jpa", true),
            ("hibernate-core", true),
            ("javax.persistence-api", false),
        ]
        .into_iter()
        .find_map(|(artifact, jakarta)| {
            super::build_version(text, artifact).map(|v| (artifact, v, jakarta))
        })?;
        let (artifact, version, jakarta) = found;
        let api = match (artifact, version.as_deref().and_then(super::major)) {
            ("jakarta.persistence-api", Some(m)) => Some(m),
            ("hibernate-core", Some(m)) => Some(if m.parse::<u32>().unwrap_or(0) >= 6 {
                "3".to_owned()
            } else {
                "2".to_owned()
            }),
            (_, _) if !jakarta => Some("2".to_owned()),
            // A Spring Boot starter: Boot 3 and 4 use Jakarta Persistence 3.
            ("spring-boot-starter-data-jpa", _) => {
                let boot = super::build_version(text, "spring-boot-starter-parent")
                    .or_else(|| super::build_version(text, "org.springframework.boot"))
                    .flatten()
                    .and_then(|v| super::major(&v));
                boot.and_then(|b| (b.parse::<u32>().unwrap_or(0) >= 3).then(|| "3".to_owned()))
            }
            _ => None,
        };
        Some(Detected {
            version: api,
            evidence: match version {
                Some(v) => format!("{artifact} {v}"),
                None => artifact.to_owned(),
            },
            needs_facts: false,
        })
    }

    fn injection(&self) -> Option<&'static InjectionRules> {
        Some(&super::spring::RULES)
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        for decl in descendants(
            tree.root_node(),
            &["class_declaration", "interface_declaration"],
            4096,
        ) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            match decl.kind() {
                "class_declaration" => entity(decl, src, out),
                _ => repository(decl, src, out),
            }
        }
    }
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
        wiring: None,
    }
}

fn entity(class: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let found = annotations(class, src);
    if !has(&found, &["Entity"]) {
        return;
    }
    let Some(name_node) = class.child_by_field_name("name") else {
        return;
    };
    let name = text(name_node, src).to_owned();
    let table = found.iter().find(|a| a.name == "Table").and_then(|a| {
        annotation_strings(a.node, &["name"], src)
            .into_iter()
            .next()
    });
    let detail = match table {
        Some(t) => format!("table {t}"),
        None => {
            format!("table {name} by convention (the provider's naming strategy may change it)")
        }
    };
    let (line, character) = position(name_node, src);
    out.push(fact(
        FactKind::Entity,
        name.clone(),
        detail,
        name_node,
        src,
        Some(FactLink::Here {
            name: name.clone(),
            line,
            character,
        }),
    ));
    // Relationships of its fields.
    let Some(body) = class.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    for field in body
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "field_declaration")
    {
        let field_annotations = annotations(field, src);
        let Some(relation) = field_annotations
            .iter()
            .find(|a| RELATIONS.contains(&a.name.as_str()))
        else {
            continue;
        };
        let ty = field
            .child_by_field_name("type")
            .map(|t| text(t, src))
            .unwrap_or_default();
        let target = element_type(ty);
        let field_name = field
            .child_by_field_name("declarator")
            .and_then(|d| d.child_by_field_name("name"))
            .map(|n| text(n, src))
            .unwrap_or_default();
        let mapped_by = annotation_strings(relation.node, &["mappedBy"], src)
            .into_iter()
            .next()
            .map(|m| format!(", mapped by {target}.{m}"))
            .unwrap_or_default();
        out.push(fact(
            FactKind::Entity,
            format!("{name}.{field_name}"),
            format!("@{} {target}{mapped_by}", relation.name),
            relation.node,
            src,
            Some(FactLink::Type { name: target }),
        ));
    }
}

fn repository(interface: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let mut cursor = interface.walk();
    let Some(extends) = interface
        .named_children(&mut cursor)
        .find(|c| c.kind() == "extends_interfaces")
    else {
        return;
    };
    let extends_text = text(extends, src);
    let Some(base) = REPOSITORIES.iter().find(|r| {
        extends_text
            .match_indices(*r)
            .any(|(at, _)| extends_text[at + r.len()..].starts_with('<'))
    }) else {
        return;
    };
    let at = extends_text.find(&format!("{base}<")).unwrap_or(0);
    let args = type_arguments(&extends_text[at..]);
    let Some(entity) = args.first().cloned() else {
        return;
    };
    let Some(name_node) = interface.child_by_field_name("name") else {
        return;
    };
    let name = text(name_node, src).to_owned();
    let mut found = fact(
        FactKind::DataContext,
        name.clone(),
        format!("Spring Data {base} of {entity}"),
        name_node,
        src,
        Some(FactLink::Type { name: entity }),
    );
    // Spring Data makes a bean of it.
    found.wiring = Some(Box::new(Wiring::Provides(Provided {
        services: vec![name.clone()],
        implementation: Some(name),
        lifetime: Some(Lifetime::Application),
        lifetime_name: "singleton".into(),
        ..Provided::default()
    })));
    out.push(found);
}
