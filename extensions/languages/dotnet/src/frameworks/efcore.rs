//! Entity Framework Core by convention, read-only: data contexts, the
//! entities of their `DbSet<T>` properties with the conventional table
//! name, `AddDbContext<T>` registrations, and migrations with the tables
//! they create. Nothing is run: migrations are listed from their source.

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput, clip, package_version,
};
use ide_language_api::injection::{InjectionRules, Lifetime, Provided, Wiring};
use tree_sitter::Node;

use super::syntax::{
    arguments, attribute_string, attributes, base_names, call, classes_and_calls, descendants,
    name_of, parse, position, simple_type_name, string_value, text,
};

pub const ID: &str = "sorite.dotnet.efcore";

const SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Entity Framework Core",
    versions: &["8", "9", "10", "11"],
    kinds: &[
        FactKind::DataContext,
        FactKind::Entity,
        FactKind::Migration,
        FactKind::Service,
    ],
    extensions: &["cs"],
    file_names: &[],
    project_files: &[],
    rules: &[],
};

#[derive(Debug, Default)]
pub struct EfCore;

pub(crate) const CONTEXT_BASES: &[&str] = &[
    "DbContext",
    "IdentityDbContext",
    "IdentityUserContext",
    "ApiAuthorizationDbContext",
];

const CONTEXT_REGISTRATIONS: &[&str] = &["AddDbContext", "AddDbContextPool", "AddDbContextFactory"];

/// The package of a database provider that is not Microsoft's own
/// (`Npgsql.EntityFrameworkCore.PostgreSQL`).
fn provider(project: &ProjectInput<'_>) -> Option<String> {
    let packages = project.facts.variants.iter().flat_map(|v| &v.packages);
    let named = packages.map(|p| p.split('@').next().unwrap_or(p));
    let text = project.file.map_or("", |(_, t)| t);
    let written = text.split("<PackageReference").skip(1).filter_map(|tag| {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        tag.split("Include=\"").nth(1)?.split('"').next()
    });
    named
        .chain(written)
        .find(|n| n.contains("EntityFrameworkCore"))
        .map(str::to_owned)
}

impl FrameworkModule for EfCore {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let Some(version) = package_version(project, "Microsoft.EntityFrameworkCore") else {
            // A provider for another database brings it along, in a version
            // that the project does not say.
            let provider = provider(project)?;
            return Some(Detected {
                evidence: format!("PackageReference {}", provider),
                version: None,
                needs_facts: false,
            });
        };
        Some(Detected {
            evidence: format!(
                "PackageReference Microsoft.EntityFrameworkCore*{}",
                version
                    .as_deref()
                    .map(|v| format!(" {v}"))
                    .unwrap_or_default()
            ),
            version: version.and_then(|v| v.split('.').next().map(str::to_owned)),
            needs_facts: false,
        })
    }

    fn injection(&self) -> Option<&'static InjectionRules> {
        Some(&super::injection::RULES)
    }

    /// The program registers the context of a library, which has the
    /// package.
    fn reads_whole_project(&self) -> bool {
        true
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let (classes, calls) = classes_and_calls(root);
        for class in classes {
            let bases = base_names(class, src);
            if bases.iter().any(|b| CONTEXT_BASES.contains(&b.as_str())) {
                context(class, src, out);
            } else if bases.iter().any(|b| b == "Migration")
                || attributes(class, src).iter().any(|(n, _)| n == "Migration")
            {
                migration(class, src, out);
            }
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
        }
        for inv in calls {
            let Some((name, types, _)) = call(inv, src) else {
                continue;
            };
            if CONTEXT_REGISTRATIONS.contains(&name.as_str()) && types.len() == 1 {
                let context = types[0].clone();
                let lifetime = lifetime(arguments(inv).map_or("", |a| text(a, src)));
                let mut add = |service: String, detail: String, lifetime| {
                    let link = FactLink::Type {
                        name: context.clone(),
                    };
                    let mut found = fact(
                        FactKind::Service,
                        service.clone(),
                        detail,
                        inv,
                        src,
                        Some(link),
                    );
                    found.wiring = Some(Box::new(Wiring::Provides(provided(
                        service, &context, lifetime,
                    ))));
                    out.push(found);
                };
                add(context.clone(), format!("{name}: data context"), lifetime);
                // The factory itself is one for the application.
                if name == "AddDbContextFactory" {
                    let service = format!("IDbContextFactory<{context}>");
                    let detail = format!("{name}: makes data contexts");
                    add(service, detail, Lifetime::Application);
                }
            }
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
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

/// The lifetime that the arguments of a registration name; without one a
/// context is shared within a scope.
fn lifetime(arguments: &str) -> Lifetime {
    match arguments {
        a if a.contains("ServiceLifetime.Singleton") => Lifetime::Application,
        a if a.contains("ServiceLifetime.Transient") => Lifetime::Each,
        _ => Lifetime::Scope,
    }
}

fn provided(service: String, context: &str, lifetime: Lifetime) -> Provided {
    // What a factory makes is not what it is.
    let own = service == context;
    Provided {
        services: vec![service],
        implementation: own.then(|| context.to_owned()),
        lifetime: Some(lifetime),
        lifetime_name: super::injection::word(lifetime).into(),
        ..Provided::default()
    }
}

/// A data context and its `DbSet<T>` properties.
fn context(class: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(name_node) = name_of(class) else {
        return;
    };
    let name = text(name_node, src).to_owned();
    let mut entities = Vec::new();
    for prop in descendants(class, &["property_declaration"], 4096) {
        let Some(ty) = prop.child_by_field_name("type") else {
            continue;
        };
        let written = text(ty, src);
        let Some(inner) = written.trim().strip_prefix("DbSet<").or_else(|| {
            written
                .trim()
                .strip_prefix("Microsoft.EntityFrameworkCore.DbSet<")
        }) else {
            continue;
        };
        let entity = simple_type_name(inner.trim_end_matches(['>', '?', ' ']));
        let Some(prop_name) = name_of(prop) else {
            continue;
        };
        let table = text(prop_name, src).to_owned();
        entities.push(entity.clone());
        out.push(fact(
            FactKind::Entity,
            entity.clone(),
            format!("{name}.{table}, table {table} by convention"),
            prop_name,
            src,
            Some(FactLink::Type { name: entity }),
        ));
    }
    let detail = if entities.is_empty() {
        "no DbSet properties".to_owned()
    } else {
        entities.join(", ")
    };
    out.push(fact(
        FactKind::DataContext,
        name,
        detail,
        name_node,
        src,
        None,
    ));
}

/// A migration: its id from `[Migration("…")]` (else the class name)
/// and the tables its `CreateTable` calls name.
fn migration(class: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(name_node) = name_of(class) else {
        return;
    };
    let class_name = text(name_node, src).to_owned();
    let id = attributes(class, src)
        .into_iter()
        .find(|(n, _)| n == "Migration")
        .and_then(|(_, a)| attribute_string(a, src).map(|(s, _)| s))
        .unwrap_or_else(|| class_name.clone());
    let mut tables = Vec::new();
    for inv in descendants(class, &["invocation_expression"], 100_000) {
        let Some((name, _, _)) = call(inv, src) else {
            continue;
        };
        if name != "CreateTable" {
            continue;
        }
        let Some(args) = inv.child_by_field_name("arguments") else {
            continue;
        };
        let mut cursor = args.walk();
        for arg in args.named_children(&mut cursor) {
            let named = arg
                .child_by_field_name("name")
                .map(|n| text(n, src))
                .or_else(|| {
                    arg.named_child(0)
                        .filter(|c| c.kind() == "name_colon")
                        .map(|c| text(c, src).trim_end_matches(':').trim())
                });
            if named == Some("name")
                && let Some(value) =
                    super::syntax::last_named(arg).and_then(|v| string_value(v, src))
                && !tables.contains(&value)
            {
                tables.push(value);
            }
        }
    }
    let (line, character) = position(name_node, src);
    out.push(fact(
        FactKind::Migration,
        id,
        if tables.is_empty() {
            class_name.clone()
        } else {
            format!("{class_name}: creates {}", tables.join(", "))
        },
        name_node,
        src,
        Some(FactLink::Here {
            name: class_name,
            line,
            character,
        }),
    ));
}
