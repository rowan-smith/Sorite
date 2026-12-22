//! SQLAlchemy models, also through Flask-SQLAlchemy and SQLModel: mapped
//! classes (`__tablename__`, `db.Model`, `SQLModel, table=True`), their
//! relationships and foreign keys, read from syntax. Read-only.

use ide_language_api::frameworks::{
    Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput,
};

use super::syntax::{
    bases, call, class_assignments, class_keyword, descendants, keyword, last_part, parse,
    positional, string_value, text,
};
use super::{class_name, fact, here};

pub const ID: &str = "sorite.python.sqlalchemy";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "SQLAlchemy",
    versions: &["2"],
    kinds: &[FactKind::Entity],
    extensions: &["py"],
    file_names: &[],
    project_files: super::BUILD_FILES,
    rules: &[],
};

#[derive(Debug)]
pub struct SqlAlchemy;

impl FrameworkModule for SqlAlchemy {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        let found = super::detect_requirement(project, &["sqlalchemy"]);
        if found.is_some() {
            return found;
        }
        // Flask-SQLAlchemy 3 and SQLModel require SQLAlchemy 2.
        super::detect_requirement(project, &["flask-sqlalchemy", "sqlmodel"]).map(|d| Detected {
            version: Some("2".into()),
            evidence: format!("{} (which requires SQLAlchemy 2)", d.evidence),
            needs_facts: false,
        })
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        let t = input.text;
        if !t.contains("sqlalchemy") && !t.contains("sqlmodel") && !t.contains("db.Model") {
            return;
        }
        let Some(tree) = parse(t) else {
            return;
        };
        let src = t;
        let root = tree.root_node();
        for class in descendants(root, &["class_definition"], 10_000) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            let Some(name_node) = class.child_by_field_name("name") else {
                continue;
            };
            let name = text(name_node, src).to_owned();
            let assignments = class_assignments(class, src);
            let table = assignments
                .iter()
                .find(|(n, _, _, _)| n == "__tablename__")
                .and_then(|(_, _, v, _)| v.and_then(|v| string_value(v, src)));
            let bases = bases(class, src);
            let flask_model = bases.iter().any(|b| b == "db.Model");
            let sqlmodel_table = bases.iter().any(|b| last_part(b) == "SQLModel")
                && class_keyword(class, "table", src).is_some_and(|v| text(v, src) == "True");
            let shown = match (&table, flask_model, sqlmodel_table) {
                (Some(t), _, _) => format!("table {t}"),
                (None, true, _) => format!("table {} by convention", snake(&name)),
                (None, _, true) => format!("table {} by convention", name.to_ascii_lowercase()),
                _ => continue,
            };
            out.push(fact(
                ID,
                FactKind::Entity,
                name.clone(),
                shown,
                name_node,
                src,
                Some(here(name_node, &name, src)),
            ));
            for (field, annotation, value, at) in &assignments {
                let Some((function, args)) = value.and_then(|v| call(v, src)) else {
                    continue;
                };
                match last_part(&function) {
                    "relationship" | "Relationship" => {
                        let target = positional(args)
                            .first()
                            .and_then(|t| string_value(*t, src))
                            .and_then(|t| class_name(&t))
                            .or_else(|| annotation.and_then(|a| class_name(text(a, src))));
                        let back = keyword(args, "back_populates", src)
                            .or_else(|| keyword(args, "backref", src))
                            .and_then(|b| string_value(b, src))
                            .map(|b| format!(", back populates {b}"))
                            .unwrap_or_default();
                        out.push(fact(
                            ID,
                            FactKind::Entity,
                            format!("{name}.{field}"),
                            format!(
                                "relationship {}{back}",
                                target.as_deref().unwrap_or("(unknown class)")
                            ),
                            *at,
                            src,
                            target.map(|name| FactLink::Type { name }),
                        ));
                    }
                    _ => {
                        // `mapped_column(ForeignKey("orders.id"))`,
                        // `Field(foreign_key="orders.id")`.
                        let key = descendants(args, &["call"], 8)
                            .into_iter()
                            .filter_map(|c| call(c, src))
                            .find(|(f, _)| last_part(f) == "ForeignKey")
                            .and_then(|(_, a)| {
                                positional(a).first().and_then(|k| string_value(*k, src))
                            })
                            .or_else(|| {
                                keyword(args, "foreign_key", src).and_then(|k| string_value(k, src))
                            });
                        if let Some(key) = key {
                            out.push(fact(
                                ID,
                                FactKind::Entity,
                                format!("{name}.{field}"),
                                format!("foreign key {key}"),
                                *at,
                                src,
                                None,
                            ));
                        }
                    }
                }
            }
        }
    }
}

/// Flask-SQLAlchemy's table name: `OrderItem` → `order_item`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
