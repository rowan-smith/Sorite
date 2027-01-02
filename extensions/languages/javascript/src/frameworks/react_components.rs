//! What a file says about React components (P4E-031): read from its syntax,
//! never run and never asked of the TypeScript compiler.

use std::collections::{HashMap, HashSet};

use ide_language_api::components::{
    Alias, Component, ComponentFile, ComponentReader, Declared, Hook, MAX_PER_FILE, ModuleNames,
    NamedShape, Prop, Reference, Route, Shape, Spot, Story, Use, When,
};
use ide_language_api::frameworks::{FileInput, clip};
use tree_sitter::{Node, Tree};

use super::react::{JSX, attribute, route_elements, route_target};
use super::syntax::{
    arguments, contains, descendants, dynamic_import, pair, pairs, parse, position, route_objects,
    string_value, text,
};
use super::{PACKAGE_FILES, SCRIPTS, pascal_case};

#[derive(Debug)]
pub struct Reader;

/// How deep a type is followed.
const MAX_TYPE_DEPTH: usize = 8;
const SETTINGS: &[&str] = &[
    "package.json",
    "tsconfig.json",
    "tsconfig.app.json",
    "tsconfig.base.json",
    "jsconfig.json",
];

impl ComponentReader for Reader {
    fn extensions(&self) -> &'static [&'static str] {
        SCRIPTS
    }

    fn read(&self, input: &FileInput<'_>) -> ComponentFile {
        let Some(tree) = parse(input.rel, input.text) else {
            return ComponentFile {
                gaps: vec!["it is too large to read".into()],
                ..ComponentFile::default()
            };
        };
        read(&tree, input.rel, input.text)
    }

    fn settings_files(&self) -> &'static [&'static str] {
        SETTINGS
    }

    fn module_names(&self, file_name: &str, text: &str) -> ModuleNames {
        match PACKAGE_FILES.contains(&file_name) {
            true => package_names(text),
            false => compiler_names(text),
        }
    }

    fn hooks_title(&self) -> &'static str {
        "Hooks"
    }
}

/// The name of a package and the files that it can mean.
fn package_names(text: &str) -> ModuleNames {
    let Ok(package) = serde_json::from_str::<serde_json::Value>(text) else {
        return ModuleNames::default();
    };
    let Some(name) = package["name"].as_str() else {
        return ModuleNames::default();
    };
    let exports = match &package["exports"] {
        serde_json::Value::Object(all) if all.contains_key(".") => &all["."],
        other => other,
    };
    let of = ["source", "types", "import", "default"];
    let given = of.iter().map(|k| &exports[k]).chain([
        exports,
        &package["source"],
        &package["types"],
        &package["module"],
        &package["main"],
    ]);
    let files = given.filter_map(|v| v.as_str().map(str::to_owned));
    let usual = ["./src/index", "./index", "./src/main"].map(str::to_owned);
    ModuleNames {
        package: Some((name.to_owned(), files.chain(usual).collect())),
        ..ModuleNames::default()
    }
}

/// The names of modules in the settings of the TypeScript compiler, which
/// may have comments and commas at the end like a script.
fn compiler_names(text: &str) -> ModuleNames {
    let script = format!("({text}\n)");
    let Some(tree) = parse("settings.js", &script) else {
        return ModuleNames::default();
    };
    let Some(top) = descendants(tree.root_node(), &["object"], 1).pop() else {
        return ModuleNames::default();
    };
    let value = |n: Node<'_>| string_value(n, &script);
    let options = pair(top, "compilerOptions", &script).filter(|o| o.kind() == "object");
    let of = |key: &str| options.and_then(|o| pair(o, key, &script));
    let paths = of("paths").map_or_else(Vec::new, |paths| pairs(paths, &script));
    ModuleNames {
        paths: (paths.into_iter())
            .map(|(name, to)| {
                let all = descendants(to, &["string"], 16);
                (name, all.into_iter().filter_map(value).collect())
            })
            .collect(),
        base: of("baseUrl").and_then(value),
        extends: pair(top, "extends", &script).and_then(value),
        package: None,
    }
}

fn spot(node: Node<'_>, src: &str) -> Spot {
    let (line, character) = position(node, src);
    Spot { line, character }
}

fn named<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    let all = node.named_children(&mut cursor);
    all.filter(|c| c.kind() != "comment").collect()
}

/// A type without its colon.
fn written(node: Node<'_>, src: &str) -> String {
    let all = text(node, src).trim_start_matches(':');
    clip(&all.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The modules that the file's imported names are from.
fn imported(root: Node<'_>, src: &str) -> HashMap<String, Reference> {
    let mut out = HashMap::new();
    for statement in named(root) {
        let source = statement.child_by_field_name("source");
        let Some(module) = source.and_then(|s| string_value(s, src)) else {
            continue;
        };
        if statement.kind() != "import_statement" {
            continue;
        }
        let clause = named(statement).into_iter();
        for part in clause
            .filter(|c| c.kind() == "import_clause")
            .flat_map(named)
        {
            let mut add = |local: Node<'_>, name: &str| {
                let of = Reference::of(module.clone(), name);
                out.insert(text(local, src).to_owned(), of);
            };
            match part.kind() {
                "identifier" => add(part, "default"),
                "namespace_import" => {
                    if let Some(local) = named(part).first() {
                        add(*local, "*");
                    }
                }
                _ => {
                    for one in descendants(part, &["import_specifier"], MAX_PER_FILE) {
                        let Some(name) = one.child_by_field_name("name") else {
                            continue;
                        };
                        let local = one.child_by_field_name("alias").unwrap_or(name);
                        add(local, text(name, src));
                    }
                }
            }
        }
    }
    out
}

struct File<'t, 's> {
    src: &'s str,
    imported: HashMap<String, Reference>,
    out: ComponentFile,
    /// The component that begins at a node.
    begins: HashMap<usize, usize>,
    /// The names that are used like components in the file.
    tags: HashSet<String>,
    /// The name of what has none of its own.
    stem: String,
    root: Node<'t>,
}

fn stem_of(rel: &str) -> String {
    let mut parts = rel.rsplit('/');
    let file = parts.next().unwrap_or(rel);
    let stem = file.split('.').next().unwrap_or(file);
    match stem {
        "index" => parts.next().unwrap_or(stem).to_owned(),
        _ => stem.to_owned(),
    }
}

/// Whether a file is there to try things out.
fn is_trial(rel: &str) -> bool {
    let mut folders = rel.rsplit('/');
    let file = folders.next().unwrap_or(rel);
    [".test.", ".spec.", ".stories.", ".story.", ".cy."]
        .iter()
        .any(|m| file.contains(m))
        || folders.any(|f| f == "__tests__")
}

fn read(tree: &Tree, rel: &str, src: &str) -> ComponentFile {
    let root = tree.root_node();
    let mut file = File {
        src,
        imported: imported(root, src),
        out: ComponentFile {
            trial: is_trial(rel),
            ..ComponentFile::default()
        },
        begins: HashMap::new(),
        tags: descendants(
            root,
            &["jsx_opening_element", "jsx_self_closing_element"],
            20_000,
        )
        .into_iter()
        .filter_map(|e| e.child_by_field_name("name"))
        .map(|n| text(n, src).to_owned())
        .filter(|n| pascal_case(n))
        .collect(),
        stem: stem_of(rel),
        root,
    };
    if root.has_error() {
        file.out
            .gaps
            .push("a part of it could not be understood".into());
    }
    file.declarations();
    file.given_names();
    file.exports();
    file.later_props();
    file.walk();
    file.routes();
    if [".stories.", ".story."].iter().any(|m| rel.contains(m)) {
        file.stories();
    }
    let out = &mut file.out;
    let most = [
        out.components.len(),
        out.shapes.len(),
        out.uses.len(),
        out.hooks.len(),
    ];
    if most.iter().any(|n| *n > MAX_PER_FILE) {
        // Cut from the end only what nothing else points at.
        out.uses.truncate(MAX_PER_FILE);
        out.hooks.truncate(MAX_PER_FILE);
        out.shapes.truncate(MAX_PER_FILE);
        out.gaps.push(format!(
            "it has more than {MAX_PER_FILE} of one kind, and the rest was left out"
        ));
    }
    file.out
}

/// The last name of `React.memo`.
fn last(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The call that makes a component of another: who is called, as written,
/// without what it is told (`connect` of `connect(a)(Orders)`).
fn caller<'s>(call: Node<'_>, src: &'s str) -> &'s str {
    let mut at = call;
    while let Some(f) = at.child_by_field_name("function") {
        at = f;
    }
    text(at, src)
}

fn is_function(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "function" | "function_declaration"
    )
}

/// Take off what only the compiler sees and the brackets.
fn bare(mut node: Node<'_>) -> Node<'_> {
    while matches!(
        node.kind(),
        "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression"
    ) {
        match node.named_child(0) {
            Some(inner) => node = inner,
            None => break,
        }
    }
    node
}

impl<'t> File<'t, '_> {
    /// What a written name (`Menu.Item`) means to this file.
    fn meant(&self, name: &str) -> Reference {
        let (head, part) = match name.split_once('.') {
            Some((head, part)) => (head, Some(part.to_owned())),
            None => (name, None),
        };
        let of = (self.imported.get(head).cloned()).unwrap_or_else(|| Reference::here(head));
        match (of.name.as_str(), part) {
            ("*", Some(part)) => {
                let (name, rest) = match part.split_once('.') {
                    Some((name, rest)) => (name.to_owned(), Some(rest.to_owned())),
                    None => (part, None),
                };
                Reference {
                    module: of.module,
                    name,
                    part: rest,
                }
            }
            (_, part) => Reference { part, ..of },
        }
    }

    /// Whether a function with the name of a component is one, although
    /// nothing is made on the screen in it: it gives nothing or what it was
    /// given, or it is used like one.
    fn gives_little(&self, name: &str, body: Node<'_>) -> bool {
        let all = text(body, self.src);
        matches!(all, "null" | "children")
            || ["return null", "return children", "children;"]
                .iter()
                .any(|end| all.contains(end))
            || self.tags.contains(name)
    }

    /// Whether something is made on the screen in there.
    fn shows(&self, node: Node<'_>) -> bool {
        contains(node, JSX)
            || descendants(node, &["call_expression"], 400)
                .into_iter()
                .any(|c| last(caller(c, self.src)) == "createElement")
    }

    fn add(&mut self, component: Component, begins: Node<'_>) {
        if self.out.components.len() < MAX_PER_FILE {
            self.begins.insert(begins.id(), self.out.components.len());
            self.out.components.push(component);
        }
    }

    /// A component that is a function.
    fn function(
        &mut self,
        name: String,
        at: Node<'_>,
        function: Node<'t>,
        form: &str,
        props: Option<Node<'t>>,
    ) {
        let (props_type, shape, defaults) = self.props_of(function, props);
        let component = Component {
            name: clip(&name),
            at: spot(at, self.src),
            form: form.to_owned(),
            props_type,
            shape,
            defaults,
        };
        self.add(component, function);
    }

    /// The component that a value is, if it is one: the function, what it
    /// was given to, and the type of its props there.
    fn component_in(
        &self,
        value: Node<'t>,
        depth: usize,
    ) -> Option<(Node<'t>, String, Option<Node<'t>>)> {
        let value = bare(value);
        if is_function(value) {
            let body = value.child_by_field_name("body")?;
            return self
                .shows(body)
                .then(|| (value, "function".to_owned(), None));
        }
        if value.kind() != "call_expression" || depth > 4 {
            return None;
        }
        let callee = caller(value, self.src);
        if matches!(
            last(callee),
            "map" | "flatMap" | "filter" | "useCallback" | "useMemo"
        ) {
            return None;
        }
        let (function, form, props) =
            (arguments(value).into_iter()).find_map(|a| self.component_in(a, depth + 1))?;
        let given = value.child_by_field_name("type_arguments").map(named);
        let own = match (last(callee), given.as_deref()) {
            ("forwardRef", Some([_, props])) | ("memo" | "observer", Some([props])) => Some(*props),
            _ => None,
        };
        let form = match form.as_str() {
            "function" => callee.to_owned(),
            inner => format!("{callee}, {inner}"),
        };
        Some((function, clip(&form), own.or(props)))
    }

    fn declarations(&mut self) {
        let kinds = [
            "function_declaration",
            "variable_declarator",
            "class_declaration",
            "class",
            "interface_declaration",
            "type_alias_declaration",
        ];
        for node in descendants(self.root, &kinds, 20_000) {
            let name_node = node.child_by_field_name("name");
            let name = name_node.map_or("", |n| text(n, self.src));
            let value = node.child_by_field_name("value");
            match node.kind() {
                "interface_declaration" => self.interface(name, node),
                "type_alias_declaration" => {
                    let mut shape = Shape::default();
                    if let Some(value) = value {
                        self.shape(value, &mut shape, 0);
                    }
                    if !shape.props.is_empty() || !shape.also.is_empty() {
                        let name = name.to_owned();
                        self.out.shapes.push(NamedShape { name, shape });
                    }
                }
                "class_declaration" | "class" => self.class(name_node, node),
                "function_declaration" => {
                    let body = node.child_by_field_name("body");
                    let little = |b| name_node.is_some() && self.gives_little(name, b);
                    let is = body.is_some_and(|b| self.shows(b) || little(b));
                    let plain = name_node.is_none() || pascal_case(name);
                    if is && plain {
                        let (name, at) = match name_node {
                            Some(n) => (name.to_owned(), n),
                            None => (self.stem.clone(), node),
                        };
                        self.function(name, at, node, "function", None);
                    }
                }
                _ => {
                    if let (Some(at), Some(value)) = (name_node, value) {
                        self.variable(name, at, node, bare(value));
                    }
                }
            }
        }
    }

    fn variable(&mut self, name: &str, at: Node<'_>, node: Node<'t>, value: Node<'t>) {
        if at.kind() != "identifier" || !pascal_case(name) {
            return;
        }
        // `const Orders: React.FC<Props> = …`
        let said = (node.child_by_field_name("type"))
            .and_then(|t| descendants(t, &["type_arguments"], 1).pop())
            .and_then(|a| named(a).first().copied());
        if let Some((function, form, props)) = self.component_in(value, 0) {
            self.function(name.to_owned(), at, function, &form, said.or(props));
            return;
        }
        let body = value.child_by_field_name("body");
        if is_function(value) && body.is_some_and(|b| self.gives_little(name, b)) {
            self.function(name.to_owned(), at, value, "function", said);
            return;
        }
        let alias = |of: Reference, through: Option<&str>| Alias {
            name: name.to_owned(),
            of,
            through: through.map(clip),
        };
        match value.kind() {
            "identifier" | "member_expression" => {
                let of = self.meant(text(value, self.src));
                self.out.locals.push(alias(of, None));
            }
            "ternary_expression" | "binary_expression" | "subscript_expression" => {
                self.out.locals.push(alias(Reference::default(), None));
            }
            "call_expression" => {
                let callee = caller(value, self.src);
                if last(callee) == "createContext" {
                    self.out.contexts.push(Declared {
                        name: name.to_owned(),
                        at: spot(at, self.src),
                    });
                } else if callee == "styled" || callee.starts_with("styled.") {
                    let component = Component {
                        name: name.to_owned(),
                        at: spot(at, self.src),
                        form: "styled".into(),
                        shape: Shape {
                            unread: vec!["those of what it styles".into()],
                            ..Shape::default()
                        },
                        ..Component::default()
                    };
                    self.add(component, value);
                } else if let Some(alias) = self.made_of(name, value) {
                    self.out.locals.push(alias);
                }
            }
            _ => {}
        }
    }

    /// Names that stand for what is given when the program runs
    /// (`({ container: Box = Plain }) => …`).
    fn given_names(&mut self) {
        let kinds = [
            "pair_pattern",
            "shorthand_property_identifier_pattern",
            "object_assignment_pattern",
        ];
        for part in descendants(self.root, &kinds, 20_000) {
            let of = match part.kind() {
                "pair_pattern" => part.child_by_field_name("value"),
                _ => Some(part),
            };
            let Some(of) = of else { continue };
            let name = of.child_by_field_name("left").unwrap_or(of);
            let name = text(name, self.src);
            if !pascal_case(name) || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let otherwise = of
                .child_by_field_name("right")
                .map(|r| text(r, self.src))
                .filter(|r| pascal_case(r) && r.chars().all(|c| c.is_alphanumeric() || c == '.'));
            self.out.locals.push(Alias {
                name: name.to_owned(),
                of: otherwise.map_or_else(Reference::default, |r| self.meant(r)),
                through: otherwise.map(|_| "a prop that has it as its default".into()),
            });
        }
    }

    /// A component that a call makes of another (`lazy`, `connect`).
    fn made_of(&self, name: &str, call: Node<'t>) -> Option<Alias> {
        let callee = caller(call, self.src);
        let of = match dynamic_import(call, self.src) {
            Some(module) => {
                // `.then(m => ({ default: m.Orders }))`
                let picked = descendants(call, &["object"], 4)
                    .into_iter()
                    .find_map(|o| pair(o, "default", self.src))
                    .filter(|v| v.kind() == "member_expression")
                    .and_then(|v| v.child_by_field_name("property"))
                    .map_or("default", |p| text(p, self.src));
                Reference::of(module, picked)
            }
            None => {
                let given = arguments(call).into_iter().map(bare).find(|a| {
                    a.kind() == "identifier" && pascal_case(text(*a, self.src))
                        || a.kind() == "call_expression" && self.made_of(name, *a).is_some()
                })?;
                match given.kind() {
                    "identifier" => self.meant(text(given, self.src)),
                    _ => self.made_of(name, given)?.of,
                }
            }
        };
        Some(Alias {
            name: name.to_owned(),
            of,
            through: Some(clip(callee)),
        })
    }

    fn class(&mut self, name: Option<Node<'_>>, node: Node<'t>) {
        let Some(heritage) = named(node)
            .into_iter()
            .find(|c| c.kind() == "class_heritage")
        else {
            return;
        };
        let over = descendants(heritage, &["identifier", "member_expression"], 1).pop();
        let over = over.map_or("", |n| text(n, self.src));
        if !matches!(last(over), "Component" | "PureComponent") {
            return;
        }
        let mut shape = Shape::default();
        let said = descendants(heritage, &["type_arguments"], 1)
            .pop()
            .and_then(|a| named(a).first().copied());
        match said {
            Some(said) => self.shape(said, &mut shape, 0),
            None => shape.props = self.asked_of(node, "this.props"),
        }
        let at = name.unwrap_or(node);
        let component = Component {
            name: name.map_or_else(|| self.stem.clone(), |n| text(n, self.src).to_owned()),
            at: spot(at, self.src),
            form: "class".into(),
            props_type: said
                .filter(|s| s.kind() != "object_type")
                .map(|s| written(s, self.src)),
            shape,
            defaults: Vec::new(),
        };
        self.add(component, node);
    }

    /// The props that are only known from being used (`props.size`).
    fn asked_of(&self, body: Node<'_>, object: &str) -> Vec<Prop> {
        let mut out: Vec<Prop> = Vec::new();
        for member in descendants(body, &["member_expression"], 4_000) {
            let of = member.child_by_field_name("object");
            let Some(name) = member.child_by_field_name("property") else {
                continue;
            };
            let prop = text(name, self.src);
            if of.is_some_and(|o| text(o, self.src) == object)
                && !out.iter().any(|p| p.name == prop)
            {
                out.push(Prop {
                    name: clip(prop),
                    at: spot(name, self.src),
                    ..Prop::default()
                });
            }
        }
        out
    }

    /// What can be given to a function component: the type's name, the
    /// props, and what they are when left out.
    fn props_of(
        &self,
        function: Node<'t>,
        said: Option<Node<'t>>,
    ) -> (Option<String>, Shape, Vec<(String, String)>) {
        let mut shape = Shape::default();
        let mut defaults = Vec::new();
        let first = function.child_by_field_name("parameter").or_else(|| {
            let all = function.child_by_field_name("parameters")?;
            named(all).first().copied()
        });
        let pattern = first.map(|p| p.child_by_field_name("pattern").unwrap_or(p));
        let own = first
            .and_then(|p| p.child_by_field_name("type"))
            .and_then(|t| t.named_child(0));
        let ty = own.or(said);
        if let Some(ty) = ty {
            self.shape(ty, &mut shape, 0);
        }
        let pattern = pattern.map(|p| match p.kind() {
            "assignment_pattern" => p.child_by_field_name("left").unwrap_or(p),
            _ => p,
        });
        match pattern.map(|p| (p, p.kind())) {
            Some((pattern, "object_pattern")) => {
                for part in named(pattern) {
                    let (name, default) = match part.kind() {
                        "shorthand_property_identifier_pattern" => (Some(part), None),
                        "object_assignment_pattern" => (
                            part.child_by_field_name("left"),
                            part.child_by_field_name("right"),
                        ),
                        "pair_pattern" => (
                            part.child_by_field_name("key"),
                            part.child_by_field_name("value")
                                .and_then(|v| v.child_by_field_name("right")),
                        ),
                        _ => {
                            if ty.is_none() {
                                shape.unread.push(clip(text(part, self.src)));
                            }
                            continue;
                        }
                    };
                    let Some(name) = name else { continue };
                    let prop = clip(text(name, self.src));
                    if let Some(value) = default {
                        defaults.push((prop.clone(), written(value, self.src)));
                    }
                    if ty.is_none() {
                        shape.props.push(Prop {
                            name: prop,
                            optional: default.is_some().then_some(true),
                            at: spot(name, self.src),
                            ..Prop::default()
                        });
                    }
                }
            }
            Some((pattern, "identifier")) if ty.is_none() => {
                if let Some(body) = function.child_by_field_name("body") {
                    shape.props = self.asked_of(body, text(pattern, self.src));
                }
            }
            _ => {}
        }
        let name = ty
            .filter(|t| t.kind() != "object_type")
            .map(|t| written(t, self.src));
        (name, shape, defaults)
    }

    fn interface(&mut self, name: &str, node: Node<'t>) {
        let mut shape = Shape::default();
        for part in named(node) {
            match part.kind() {
                "extends_type_clause" => {
                    for over in named(part) {
                        self.shape(over, &mut shape, 0);
                    }
                }
                "interface_body" | "object_type" => self.shape(part, &mut shape, 0),
                _ => {}
            }
        }
        let name = name.to_owned();
        self.out.shapes.push(NamedShape { name, shape });
    }

    /// Add what a type says to `shape`.
    fn shape(&self, ty: Node<'t>, shape: &mut Shape, depth: usize) {
        let unread = |shape: &mut Shape| shape.unread.push(written(ty, self.src));
        if depth > MAX_TYPE_DEPTH {
            return unread(shape);
        }
        match ty.kind() {
            "object_type" | "interface_body" => {
                for member in named(ty) {
                    let Some(name) = member.child_by_field_name("name") else {
                        // `[key: string]: unknown`
                        shape.unread.push(written(member, self.src));
                        continue;
                    };
                    let mut cursor = member.walk();
                    let optional = member.children(&mut cursor).any(|c| c.kind() == "?");
                    let of = match member.kind() {
                        "method_signature" => member
                            .child_by_field_name("parameters")
                            .map(|p| format!("{} => …", written(p, self.src))),
                        _ => (member.child_by_field_name("type")).map(|t| written(t, self.src)),
                    };
                    let name_text = string_value(name, self.src);
                    shape.props.push(Prop {
                        name: clip(&name_text.unwrap_or_else(|| text(name, self.src).to_owned())),
                        ty: of,
                        optional: Some(optional),
                        default: None,
                        at: spot(name, self.src),
                    });
                }
            }
            "type_identifier" | "identifier" => {
                shape.also.push(self.meant(text(ty, self.src)));
            }
            "parenthesized_type" | "readonly_type" => match ty.named_child(0) {
                Some(inner) => self.shape(inner, shape, depth + 1),
                None => unread(shape),
            },
            "intersection_type" => {
                for part in named(ty) {
                    self.shape(part, shape, depth + 1);
                }
            }
            "generic_type" => {
                let name = ty.child_by_field_name("name");
                let name = name.map_or("", |n| last(text(n, self.src)));
                let given = ty.child_by_field_name("type_arguments").map(named);
                let first = given.as_deref().and_then(|g| g.first().copied());
                match (name, first) {
                    ("Readonly", Some(inner)) => self.shape(inner, shape, depth + 1),
                    ("PropsWithChildren", inner) => {
                        if let Some(inner) = inner {
                            self.shape(inner, shape, depth + 1);
                        }
                        shape.props.push(Prop {
                            name: "children".into(),
                            ty: Some("ReactNode".into()),
                            optional: Some(true),
                            default: None,
                            at: spot(ty, self.src),
                        });
                    }
                    _ => unread(shape),
                }
            }
            _ => unread(shape),
        }
    }

    /// Props that are said after the component (`Orders.propTypes = …`).
    fn later_props(&mut self) {
        let mut said: Vec<(String, &str, Node<'t>)> = Vec::new();
        for set in descendants(self.root, &["assignment_expression"], 4_000) {
            let (Some(left), Some(right)) = (
                set.child_by_field_name("left"),
                set.child_by_field_name("right"),
            ) else {
                continue;
            };
            let what = ["propTypes", "defaultProps"];
            if let Some((name, field)) = text(left, self.src).split_once('.')
                && let Some(field) = what.into_iter().find(|f| *f == field)
                && right.kind() == "object"
            {
                said.push((name.to_owned(), field, right));
            }
        }
        for (name, field, object) in said {
            let Some(at) = self.out.components.iter().position(|c| c.name == name) else {
                continue;
            };
            let all = pairs(object, self.src);
            if field == "defaultProps" {
                let more = all
                    .into_iter()
                    .map(|(k, v)| (clip(&k), written(v, self.src)));
                self.out.components[at].defaults.extend(more);
                continue;
            }
            if self.out.components[at].props_type.is_some() {
                continue;
            }
            let props: Vec<Prop> = all
                .into_iter()
                .map(|(k, v)| {
                    let ty = written(v, self.src);
                    let needed = ty.strip_suffix(".isRequired");
                    Prop {
                        name: clip(&k),
                        optional: Some(needed.is_none()),
                        ty: Some(needed.unwrap_or(&ty).to_owned()),
                        default: None,
                        at: spot(v, self.src),
                    }
                })
                .collect();
            let shape = &mut self.out.components[at].shape;
            shape
                .props
                .retain(|p| !props.iter().any(|n| n.name == p.name));
            shape.props.splice(0..0, props);
        }
    }

    fn exports(&mut self) {
        for statement in named(self.root) {
            if statement.kind() != "export_statement" {
                continue;
            }
            let src = self.src;
            let module = statement
                .child_by_field_name("source")
                .and_then(|s| string_value(s, src));
            let mut give = |name: &str, of: Reference, through: Option<String>| {
                self.out.exports.push(Alias {
                    name: name.to_owned(),
                    of,
                    through,
                });
            };
            let mut cursor = statement.walk();
            let default = statement
                .children(&mut cursor)
                .any(|c| c.kind() == "default");
            if let Some(declared) = statement.child_by_field_name("declaration") {
                let names: Vec<&str> = match declared.kind() {
                    "lexical_declaration" | "variable_declaration" => named(declared)
                        .into_iter()
                        .filter_map(|d| d.child_by_field_name("name"))
                        .map(|n| text(n, src))
                        .collect(),
                    _ => declared
                        .child_by_field_name("name")
                        .map(|n| text(n, src))
                        .into_iter()
                        .collect(),
                };
                match (default, names.first()) {
                    (true, Some(name)) => give("default", Reference::here(*name), None),
                    (true, None) => give("default", Reference::here(self.stem.as_str()), None),
                    _ => {
                        for name in names {
                            give(name, Reference::here(name), None);
                        }
                    }
                }
                continue;
            }
            if default {
                if let Some(value) = statement.child_by_field_name("value") {
                    self.default_value(statement, bare(value));
                }
                continue;
            }
            let mut specifiers = false;
            for part in named(statement) {
                match part.kind() {
                    "export_clause" => {
                        specifiers = true;
                        for one in named(part) {
                            let Some(name) = one.child_by_field_name("name") else {
                                continue;
                            };
                            let given = one.child_by_field_name("alias").unwrap_or(name);
                            let name = text(name, src);
                            let of = match &module {
                                Some(module) => Reference::of(module.clone(), name),
                                None => (self.imported.get(name).cloned())
                                    .unwrap_or_else(|| Reference::here(name)),
                            };
                            give(text(given, src), of, None);
                        }
                    }
                    "namespace_export" => {
                        specifiers = true;
                        if let (Some(name), Some(module)) = (named(part).first(), &module) {
                            give(text(*name, src), Reference::of(module.clone(), "*"), None);
                        }
                    }
                    _ => {}
                }
            }
            if let (false, Some(module)) = (specifiers, module) {
                self.out.stars.push(module);
            }
        }
    }

    /// `export default …` with something that is not a declaration.
    fn default_value(&mut self, statement: Node<'t>, value: Node<'t>) {
        let made = match value.kind() {
            "identifier" => Some(Alias {
                name: "default".into(),
                of: self.meant(text(value, self.src)),
                through: None,
            }),
            "class" => {
                // Found with the other declarations.
                let at = self.begins.get(&value.id());
                at.map(|i| Alias {
                    name: "default".into(),
                    of: Reference::here(self.out.components[*i].name.clone()),
                    through: None,
                })
            }
            _ => match self.component_in(value, 0) {
                Some((function, form, props)) => {
                    let name = match function.child_by_field_name("name") {
                        Some(name) => text(name, self.src).to_owned(),
                        None => self.stem.clone(),
                    };
                    self.function(name.clone(), statement, function, &form, props);
                    Some(Alias {
                        name: "default".into(),
                        of: Reference::here(name),
                        through: None,
                    })
                }
                None if value.kind() == "call_expression" => self.made_of("default", value),
                None => None,
            },
        };
        self.out.exports.extend(made);
    }

    /// Who uses what, from the top of the file to its end.
    fn walk(&mut self) {
        let mut stack: Vec<(Node<'t>, Option<usize>, When)> = vec![(self.root, None, When::Plain)];
        while let Some((node, by, when)) = stack.pop() {
            let (by, when) = match self.begins.get(&node.id()) {
                Some(component) => (Some(*component), When::Plain),
                None => (by, when),
            };
            match node.kind() {
                "import_statement"
                | "interface_declaration"
                | "type_alias_declaration"
                | "type_annotation"
                | "type_arguments" => continue,
                "jsx_opening_element" | "jsx_self_closing_element" => self.element(node, by, when),
                "call_expression" => self.called(node, by, when),
                _ => {}
            }
            let mut cursor = node.walk();
            let mut next = Vec::new();
            if cursor.goto_first_child() {
                loop {
                    let child = cursor.node();
                    if child.is_named() {
                        next.push((
                            child,
                            by,
                            under(node, child, cursor.field_name(), when, self.src),
                        ));
                    }
                    if !cursor.goto_next_sibling() {
                        break;
                    }
                }
            }
            stack.extend(next.into_iter().rev());
        }
    }

    fn element(&mut self, element: Node<'t>, by: Option<usize>, when: When) {
        let Some(name) = element.child_by_field_name("name") else {
            return;
        };
        let written = text(name, self.src);
        let what = self.meant(written);
        let own = what.module.as_deref() == Some("react");
        let mut given = Vec::new();
        let mut spreads = false;
        for part in named(element) {
            if part.kind() == "jsx_expression" {
                spreads = true;
                continue;
            }
            if part.kind() != "jsx_attribute" {
                continue;
            }
            let Some(name) = part.named_child(0) else {
                continue;
            };
            given.push(clip(text(name, self.src)));
            // `component={Orders}`
            if let Some(value) = part.named_child(1)
                && value.kind() == "jsx_expression"
                && let Some(value) = value.named_child(0)
                && value.kind() == "identifier"
                && pascal_case(text(value, self.src))
            {
                let handed = text(value, self.src);
                self.out.uses.push(Use {
                    by,
                    what: self.meant(handed),
                    written: clip(handed),
                    at: spot(value, self.src),
                    when: When::Handed,
                    maybe: true,
                    ..Use::default()
                });
            }
        }
        // `<div>` is not a component, and `<React.Fragment>` shows nothing.
        let component = pascal_case(written) || written.contains('.');
        let nothing = own && matches!(last(written), "Fragment" | "StrictMode");
        if !component || nothing {
            return;
        }
        self.out.uses.push(Use {
            by,
            what,
            written: clip(written),
            at: spot(name, self.src),
            when,
            given,
            spreads,
            maybe: false,
        });
    }

    fn called(&mut self, call: Node<'t>, by: Option<usize>, when: When) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        if !matches!(function.kind(), "identifier" | "member_expression") {
            return;
        }
        let name = text(function, self.src);
        let short = last(name);
        let given = arguments(call);
        let first = given.first().copied();
        let of_name = |n: Node<'_>| {
            let plain = matches!(n.kind(), "identifier" | "member_expression");
            (plain && pascal_case(text(n, self.src))).then(|| text(n, self.src).to_owned())
        };
        if short == "createElement" {
            if let Some((at, written)) = first.and_then(|f| Some((f, of_name(f)?))) {
                self.out.uses.push(Use {
                    by,
                    what: self.meant(&written),
                    written: clip(&written),
                    at: spot(at, self.src),
                    when,
                    given: given.get(1).map_or_else(Vec::new, |p| {
                        pairs(*p, self.src)
                            .into_iter()
                            .map(|(k, _)| clip(&k))
                            .collect()
                    }),
                    spreads: false,
                    maybe: false,
                });
            }
            return;
        }
        let rest = short.strip_prefix("use");
        let hook = rest.is_some_and(|r| {
            r.is_empty() && function.kind() == "identifier"
                || r.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        });
        let Some(by) = by.filter(|_| hook) else {
            return;
        };
        let about = matches!(short, "useContext" | "use")
            .then(|| first.and_then(of_name))
            .flatten();
        let head = name.split('.').next().unwrap_or(name);
        let from = self.imported.contains_key(head).then(|| self.meant(name));
        self.out.hooks.push(Hook {
            by,
            name: clip(short),
            about: about.map(|a| self.meant(&a)),
            from,
            at: spot(function, self.src),
        });
    }

    fn routes(&mut self) {
        let mut found: Vec<(String, Node<'t>, Reference)> = Vec::new();
        for (path, element, target) in route_elements(self.root, self.src) {
            let lazy = attribute(element, "lazy", self.src)
                .and_then(|l| dynamic_import(l, self.src))
                .map(|m| Reference::of(m, "Component"));
            let of = target.map(|t| self.meant(&t)).or(lazy);
            found.extend(of.map(|of| (path, element, of)));
        }
        for (path, object) in route_objects(self.root, self.src, 10_000) {
            let of = match route_target(object, self.src) {
                (Some(name), _) => self.meant(&name),
                (None, Some(module)) => Reference::of(module, "Component"),
                (None, None) => continue,
            };
            found.push((path, object, of));
        }
        for (path, at, of) in found {
            self.out.routes.push(Route {
                path: clip(&path),
                of,
                at: spot(at, self.src),
            });
        }
    }

    /// The stories of a file in Storybook's Component Story Format.
    fn stories(&mut self) {
        let src = self.src;
        // What the default export or `preview.meta({…})` says.
        let named_meta = descendants(self.root, &["object"], 400).into_iter();
        let component = named_meta
            .filter_map(|o| pair(o, "component", src))
            .find(|v| v.kind() == "identifier" || v.kind() == "member_expression");
        let Some(component) = component else {
            self.out
                .gaps
                .push("its stories name no component with `component:`".into());
            return;
        };
        let of = self.meant(text(component, src));
        for statement in named(self.root) {
            if statement.kind() != "export_statement" {
                continue;
            }
            let Some(declared) = statement.child_by_field_name("declaration") else {
                continue;
            };
            let names: Vec<Node<'_>> = match declared.kind() {
                "lexical_declaration" | "variable_declaration" => named(declared)
                    .into_iter()
                    .filter_map(|d| d.child_by_field_name("name"))
                    .collect(),
                "function_declaration" => {
                    declared.child_by_field_name("name").into_iter().collect()
                }
                _ => continue,
            };
            for name in names {
                self.out.stories.push(Story {
                    name: clip(text(name, src)),
                    of: of.clone(),
                    at: spot(name, src),
                });
            }
        }
    }
}

/// When a part of `node` is shown.
fn under(node: Node<'_>, child: Node<'_>, field: Option<&str>, when: When, src: &str) -> When {
    match (node.kind(), field) {
        ("ternary_expression", Some("consequence" | "alternative"))
        | ("binary_expression", Some("right"))
        | ("if_statement", Some("consequence" | "alternative"))
        | ("switch_case" | "switch_default", Some("body")) => When::Conditional,
        ("for_statement" | "for_in_statement" | "while_statement", Some("body")) => When::Repeated,
        ("call_expression", Some("arguments")) => match last(caller(node, src)) {
            "map" | "flatMap" | "forEach" => When::Repeated,
            _ => when,
        },
        ("jsx_attribute", _) if child.kind() != "property_identifier" => When::Handed,
        _ => when,
    }
}

#[cfg(test)]
mod tests;
