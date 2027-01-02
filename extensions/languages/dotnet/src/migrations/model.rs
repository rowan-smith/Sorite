//! The model that `dotnet ef` writes beside the migrations
//! (`*ModelSnapshot.cs`). The tool generates it, so its form is known: one
//! `modelBuilder.Entity("Name", b => { … })` after the other, and one entity
//! can have several of them.

use ide_language_api::migrations::{
    Cardinality, Entity, Index, MAX_ENTITIES, MAX_MEMBERS, Model, Property, Relation,
};
use tree_sitter::Node;

use super::{Call, args, chain, children, line, method, said};
use crate::frameworks::syntax::{string_value, text};

/// Nested owned entities.
const MAX_DEPTH: usize = 16;

pub(super) fn read(class: Node<'_>, context: String, src: &str) -> Model {
    let mut model = Model {
        context,
        ..Model::default()
    };
    let body = method(class, "BuildModel", src).and_then(|m| m.child_by_field_name("body"));
    for (_, calls) in body.into_iter().flat_map(|b| said_in(b, src)) {
        for call in calls {
            let all = args(&call, src);
            match call.name.as_str() {
                "HasAnnotation" if said(&all, "", 0, src).as_deref() == Some("ProductVersion") => {
                    model.written_by = said(&all, "", 1, src);
                }
                "Entity" => {
                    let Some(name) = said(&all, "", 0, src) else {
                        continue;
                    };
                    let Some(at) = entity(&mut model, name, None, line(call.node)) else {
                        continue;
                    };
                    if let Some(inner) = block_of(&all) {
                        fill(&mut model, at, inner, src, 0);
                    }
                }
                _ => {}
            }
        }
    }
    model
}

/// The statements of a block that are chains of calls.
fn said_in<'t>(block: Node<'t>, src: &str) -> Vec<(Option<Node<'t>>, Vec<Call<'t>>)> {
    (children(block).into_iter())
        .filter(|s| s.kind() == "expression_statement")
        .filter_map(|s| Some(chain(s.named_child(0)?, src)))
        .collect()
}

/// The block of the last argument, when it is a function.
fn block_of<'t>(all: &[(Option<String>, Node<'t>)]) -> Option<Node<'t>> {
    let last = all.last()?.1;
    (last.kind() == "lambda_expression").then_some(())?;
    last.child_by_field_name("body")
        .filter(|b| b.kind() == "block")
}

/// The entity `name` that `owner` has, and a new one if there is none.
fn entity(model: &mut Model, name: String, owner: Option<String>, line: u32) -> Option<usize> {
    let known = |e: &Entity| e.name == name && e.owner == owner;
    if let Some(at) = model.entities.iter().position(known) {
        return Some(at);
    }
    if model.entities.len() == MAX_ENTITIES {
        model.truncated = true;
        return None;
    }
    model.entities.push(Entity {
        name,
        owner,
        line,
        ..Entity::default()
    });
    Some(model.entities.len() - 1)
}

/// The type as it is written in `Property<T>`.
fn type_argument(call: &Call<'_>, src: &str) -> Option<String> {
    let function = call.node.child_by_field_name("function")?;
    let name = function.child_by_field_name("name").unwrap_or(function);
    let list = (children(name).into_iter()).find(|c| c.kind() == "type_argument_list")?;
    let written = text(list, src);
    Some(written.strip_prefix('<')?.strip_suffix('>')?.to_owned())
}

/// Whether a type cannot be null by itself. The tool writes `?` for values
/// that can be, and `IsRequired` for references that cannot.
fn is_value(written: &str) -> bool {
    !written.ends_with('?')
        && !written.ends_with(']')
        && !written.contains('<')
        && !["string", "object"].contains(&written)
}

fn texts(all: &[(Option<String>, Node<'_>)], src: &str) -> Vec<String> {
    (all.iter())
        .filter_map(|(_, n)| string_value(*n, src))
        .collect()
}

fn fill(model: &mut Model, at: usize, block: Node<'_>, src: &str, depth: usize) {
    for (_, calls) in said_in(block, src) {
        let Some(first) = calls.first() else {
            continue;
        };
        let all = args(first, src);
        let rest = &calls[1..];
        // The arguments of a later call in the chain.
        let later = |name: &str| (rest.iter().find(|c| c.name == name)).map(|c| args(c, src));
        let full = |n: usize| n >= MAX_MEMBERS;
        match first.name.as_str() {
            "Property" => {
                let Some(name) = texts(&all, src).pop() else {
                    continue;
                };
                let type_name = type_argument(first, src).unwrap_or_default();
                let value = |call: &str| later(call).and_then(|a| texts(&a, src).pop());
                let property = Property {
                    required: later("IsRequired").is_some() || is_value(&type_name),
                    generated: rest.iter().any(|c| c.name.starts_with("ValueGeneratedOn")),
                    column: value("HasColumnName").filter(|c| *c != name),
                    column_type: value("HasColumnType"),
                    max_length: later("HasMaxLength")
                        .and_then(|a| text(a.first()?.1, src).parse().ok()),
                    name,
                    type_name,
                    line: line(first.node),
                };
                let list = &mut model.entities[at].properties;
                if full(list.len()) {
                    model.truncated = true;
                } else {
                    list.push(property);
                }
            }
            "HasKey" => model.entities[at].key = texts(&all, src),
            "HasAlternateKey" => {
                let list = &mut model.entities[at].alternate_keys;
                if !full(list.len()) {
                    list.push(texts(&all, src));
                }
            }
            "HasIndex" => {
                // `HasIndex(new[] { "A", "B" }, "name")` for one with a name.
                let mut properties = texts(&all, src);
                let mut name = later("HasDatabaseName").and_then(|a| texts(&a, src).pop());
                if let Some((_, list)) = all.first()
                    && list.kind().contains("array_creation")
                {
                    name = name.or(properties.pop());
                    properties = (children(*list).into_iter())
                        .filter(|c| c.kind() == "initializer_expression")
                        .flat_map(children)
                        .filter_map(|n| string_value(n, src))
                        .collect();
                }
                let index = Index {
                    properties,
                    name,
                    unique: later("IsUnique")
                        .is_some_and(|a| a.first().is_none_or(|(_, n)| text(*n, src) != "false")),
                };
                let list = &mut model.entities[at].indexes;
                if !full(list.len()) {
                    list.push(index);
                }
            }
            "HasBaseType" => model.entities[at].base = texts(&all, src).pop(),
            "ToTable" | "ToView" => {
                let said = texts(&all, src);
                let whole = match said.as_slice() {
                    [name, schema, ..] => Some(format!("{schema}.{name}")),
                    [name] => Some(name.clone()),
                    [] => None,
                };
                let entity = &mut model.entities[at];
                if first.name == "ToTable" {
                    entity.table = whole;
                } else {
                    entity.view = whole;
                }
            }
            "HasOne" => {
                let said = texts(&all, src);
                let Some(to) = said.first().cloned() else {
                    continue;
                };
                let with = rest.iter().find(|c| c.name.starts_with("With"));
                let one = with.is_some_and(|c| c.name == "WithOne");
                let relation = Relation {
                    to,
                    cardinality: match one {
                        true => Cardinality::OneToOne,
                        false => Cardinality::ManyToOne,
                    },
                    navigation: said.get(1).cloned(),
                    back: with.and_then(|c| texts(&args(c, src), src).pop()),
                    // For one to one the entity that holds the key is named
                    // before it.
                    foreign_key: later("HasForeignKey")
                        .map(|a| {
                            let all = texts(&a, src);
                            let skip = usize::from(one && all.len() > 1);
                            all.into_iter().skip(skip).collect()
                        })
                        .unwrap_or_default(),
                    required: later("IsRequired").is_some(),
                    on_delete: later("OnDelete").and_then(|a| {
                        let written = text(a.first()?.1, src);
                        Some(written.rsplit('.').next()?.to_owned())
                    }),
                    line: line(first.node),
                };
                let list = &mut model.entities[at].relations;
                if !full(list.len()) {
                    list.push(relation);
                }
            }
            "OwnsOne" | "OwnsMany" | "ComplexProperty" | "ComplexCollection" => {
                let said = texts(&all, src);
                // A complex type has its C# type first, which is no text.
                let (navigation, name) = match (first.name.starts_with("Owns"), said.as_slice()) {
                    (true, [name, navigation, ..]) => (navigation, name),
                    (false, [navigation, name, ..]) => (navigation, name),
                    _ => continue,
                };
                let owner = model.entities[at].name.clone();
                // Two of one type are told apart by where they are, as
                // `Shop.Tea.Origin#Place`. The type is behind the sign.
                let bare = name.rsplit('#').next().unwrap_or(name);
                let name = format!("{bare}#{navigation}");
                let Some(owned) = entity(model, name, Some(owner), line(first.node)) else {
                    continue;
                };
                if let Some(inner) = block_of(&all)
                    && depth < MAX_DEPTH
                {
                    fill(model, owned, inner, src, depth + 1);
                }
            }
            _ => {}
        }
    }
}
