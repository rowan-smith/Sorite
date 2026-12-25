//! Django: URL patterns (`path`, `re_path`, `include`), models with their
//! relations, settings (`INSTALLED_APPS`, `ROOT_URLCONF`, database
//! engines) and the `manage.py` entry point, read from syntax. An
//! `include`d URL configuration is listed as a mount; its patterns are
//! listed from their own file without the including prefix.

use ide_language_api::frameworks::{
    Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkRun,
    FrameworkSpec, MAX_FACTS_PER_FILE, ProjectInput,
};
use tree_sitter::Node;

use super::syntax::{
    bases, call, class_assignments, descendants, keyword, last_part, module_assignments, parse,
    positional, string_value, strings, text,
};
use super::{class_name, fact, here};

pub const ID: &str = "sorite.python.django";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Django",
    versions: &["6"],
    kinds: &[
        FactKind::Endpoint,
        FactKind::Entity,
        FactKind::ConfigBinding,
        FactKind::LaunchProfile,
    ],
    extensions: &["py"],
    file_names: &[],
    project_files: super::BUILD_FILES,
    rules: &[],
};

/// Model fields that relate two models.
const RELATIONS: &[&str] = &["ForeignKey", "OneToOneField", "ManyToManyField"];

#[derive(Debug)]
pub struct Django;

impl FrameworkModule for Django {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_requirement(project, &["django"])
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if !input.text.contains("django") && !input.rel.ends_with("settings.py") {
            return;
        }
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let file = input.rel.rsplit('/').next().unwrap_or(input.rel);
        if file == "manage.py" {
            out.push(fact(
                ID,
                FactKind::LaunchProfile,
                "manage.py runserver".into(),
                "Django development server".into(),
                root,
                src,
                Some(here(root, "manage.py", src)),
            ));
        }
        if input.text.contains("urlpatterns") {
            urls(root, input.rel, src, out);
        }
        if input.text.contains("Model") {
            models(root, input.rel, src, out);
        }
        if file == "settings.py" || input.rel.contains("/settings/") {
            settings(root, input.rel, src, out);
        }
        out.truncate(MAX_FACTS_PER_FILE);
    }

    /// `manage.py` is run as the module `manage` from its own folder, so
    /// the project's interpreter and the debugger both start it.
    fn run(&self, rel: &str, fact: &FrameworkFact) -> Option<FrameworkRun> {
        if fact.kind != FactKind::LaunchProfile {
            return None;
        }
        let folder = rel.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        Some(super::module_run(
            &fact.name,
            "manage",
            &["runserver"],
            folder,
        ))
    }
}

fn urls(root: Node<'_>, rel: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    for node in descendants(root, &["call"], 100_000) {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        let Some((function, args)) = call(node, src) else {
            continue;
        };
        let kind = last_part(&function);
        if kind != "path" && kind != "re_path" {
            continue;
        }
        let items = positional(args);
        let (Some(route), Some(view)) = (
            items.first().and_then(|r| string_value(*r, src)),
            items.get(1),
        ) else {
            continue;
        };
        let shown = if kind == "re_path" {
            format!("regex {route}")
        } else {
            format!("/{route}")
        };
        let name = keyword(args, "name", src)
            .and_then(|n| string_value(n, src))
            .map(|n| format!(", name {n}"))
            .unwrap_or_default();
        let (detail, link) = match call(*view, src) {
            Some((f, inner)) if last_part(&f) == "include" => {
                let target = positional(inner)
                    .first()
                    .and_then(|t| string_value(*t, src));
                (
                    format!(
                        "includes {}{name}",
                        target.as_deref().unwrap_or("a URL configuration")
                    ),
                    target.map(|t| FactLink::File {
                        path: module_path(rel, &t),
                    }),
                )
            }
            // `OrderView.as_view()`: the class.
            Some((f, _)) if f.ends_with(".as_view") => {
                let class = last_part(f.trim_end_matches(".as_view")).to_owned();
                (
                    format!("view {class}{name}"),
                    Some(FactLink::Type { name: class }),
                )
            }
            _ => {
                let written = text(*view, src);
                let function = last_part(written).to_owned();
                (
                    format!("view {function}{name}"),
                    Some(FactLink::Symbol { name: function }),
                )
            }
        };
        out.push(fact(ID, FactKind::Endpoint, shown, detail, node, src, link));
    }
}

/// Where `include("orders.urls")` leads: the module beside the including
/// configuration's package (`shop/urls.py` → `orders/urls.py`), as
/// Django's usual layout puts apps next to the project package.
fn module_path(rel: &str, module: &str) -> String {
    let base = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
    let base = base.rsplit_once('/').map_or("", |(dir, _)| dir);
    let file = format!("{}.py", module.replace('.', "/"));
    if base.is_empty() {
        file
    } else {
        format!("{base}/{file}")
    }
}

fn models(root: Node<'_>, rel: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    // The app label is the models module's package (`orders/models.py`).
    let app = rel
        .rsplit('/')
        .nth(1)
        .filter(|_| rel.ends_with("models.py"))
        .or_else(|| rel.rsplit('/').nth(2))
        .unwrap_or("app")
        .to_owned();
    for class in descendants(root, &["class_definition"], 10_000) {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        let model = bases(class, src)
            .iter()
            .any(|b| b == "models.Model" || b == "Model");
        let Some(name_node) = class.child_by_field_name("name") else {
            continue;
        };
        if !model {
            continue;
        }
        let name = text(name_node, src).to_owned();
        let (abstract_model, table) = meta(class, src);
        if abstract_model {
            continue;
        }
        let table = match table {
            Some(t) => format!("table {t}"),
            None => format!("table {app}_{} by convention", name.to_ascii_lowercase()),
        };
        out.push(fact(
            ID,
            FactKind::Entity,
            name.clone(),
            table,
            name_node,
            src,
            Some(here(name_node, &name, src)),
        ));
        for (field, _, value, at) in class_assignments(class, src) {
            let Some((function, args)) = value.and_then(|v| call(v, src)) else {
                continue;
            };
            let relation = last_part(&function);
            if !RELATIONS.contains(&relation) {
                continue;
            }
            let target = positional(args)
                .first()
                .or(keyword(args, "to", src).as_ref())
                .map(|t| text(*t, src).to_owned())
                .unwrap_or_default();
            // `"self"` relates the model to itself.
            let other = if target.trim_matches(['"', '\'']) == "self" {
                Some(name.clone())
            } else {
                class_name(&target)
            };
            let related = keyword(args, "related_name", src)
                .and_then(|r| string_value(r, src))
                .map(|r| format!(", related name {r}"))
                .unwrap_or_default();
            out.push(fact(
                ID,
                FactKind::Entity,
                format!("{name}.{field}"),
                format!(
                    "{relation} {}{related}",
                    other.as_deref().unwrap_or(target.as_str())
                ),
                at,
                src,
                other.map(|name| FactLink::Type { name }),
            ));
        }
    }
}

/// A model's `class Meta`: whether it is abstract, and its `db_table`.
fn meta(class: Node<'_>, src: &str) -> (bool, Option<String>) {
    let Some(body) = class.child_by_field_name("body") else {
        return (false, None);
    };
    let mut cursor = body.walk();
    for inner in body.named_children(&mut cursor) {
        if inner.kind() != "class_definition"
            || inner
                .child_by_field_name("name")
                .is_none_or(|n| text(n, src) != "Meta")
        {
            continue;
        }
        let mut abstract_model = false;
        let mut table = None;
        for (name, _, value, _) in class_assignments(inner, src) {
            match (name.as_str(), value) {
                ("abstract", Some(v)) => abstract_model = text(v, src) == "True",
                ("db_table", Some(v)) => table = string_value(v, src),
                _ => {}
            }
        }
        return (abstract_model, table);
    }
    (false, None)
}

fn settings(root: Node<'_>, rel: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    for (name, value, at) in module_assignments(root, src) {
        match name.as_str() {
            "INSTALLED_APPS" => {
                for app in strings(value, src) {
                    // Django's own apps are not the project's.
                    if app.starts_with("django.") {
                        continue;
                    }
                    out.push(fact(
                        ID,
                        FactKind::ConfigBinding,
                        format!("INSTALLED_APPS {app}"),
                        "installed app".into(),
                        at,
                        src,
                        None,
                    ));
                }
            }
            "ROOT_URLCONF" => {
                if let Some(module) = string_value(value, src) {
                    out.push(fact(
                        ID,
                        FactKind::ConfigBinding,
                        "ROOT_URLCONF".into(),
                        module.clone(),
                        at,
                        src,
                        Some(FactLink::File {
                            path: module_path(rel, &module),
                        }),
                    ));
                }
            }
            "DATABASES" => {
                for pair in descendants(value, &["pair"], 64) {
                    let (Some(key), Some(engine)) = (
                        pair.child_by_field_name("key")
                            .and_then(|k| string_value(k, src)),
                        pair.child_by_field_name("value"),
                    ) else {
                        continue;
                    };
                    if key != "ENGINE" {
                        continue;
                    }
                    if let Some(engine) = string_value(engine, src) {
                        out.push(fact(
                            ID,
                            FactKind::ConfigBinding,
                            "DATABASES ENGINE".into(),
                            engine,
                            pair,
                            src,
                            None,
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}
