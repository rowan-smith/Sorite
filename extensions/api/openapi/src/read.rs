//! What an OpenAPI document describes.

use std::collections::{BTreeMap, VecDeque};

use ide_contracts::api::{
    Answer, Api, ApiProvider, Body, Files, Media, Operation, Others, Parameter, ParameterPlace,
    Place, Property, Schema, Server, SignIn, SignInKind, Tag,
};
use ide_contracts::tree::{Node, Value};

use crate::reference::{self, Library, Lost, Target};

/// Most operations taken from one document.
pub const MAX_OPERATIONS: usize = 10_000;
/// Most named schemas.
const MAX_SCHEMAS: usize = 20_000;
/// How deep schemas are written into each other without a name.
const MAX_DEPTH: usize = 64;
/// Most notes about what was left out.
const MAX_NOTES: usize = 50;

/// The methods of a Path Item, in the order they are shown.
pub(crate) const METHODS: [&str; 9] = [
    "get", "query", "post", "put", "patch", "delete", "head", "options", "trace",
];

/// Reads OpenAPI 3.0, 3.1 and 3.2.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenApi;

/// The version that a document says it has: `3.1.0`, or `2.0` of Swagger.
pub fn version(root: &Node) -> Option<&str> {
    let field = |name| match &root.value.get(name)?.value {
        Value::Text(t) | Value::Number(t) => Some(t.as_str()),
        _ => None,
    };
    field("openapi").or_else(|| field("swagger"))
}

impl ApiProvider for OpenApi {
    fn id(&self) -> &'static str {
        "sorite.openapi"
    }

    fn name(&self) -> &'static str {
        "OpenAPI"
    }

    fn reads(&self, root: &Node) -> bool {
        version(root).is_some()
    }

    fn describe(&self, file: &str, files: &dyn Files) -> Result<Api, String> {
        let mut library = Library::new(files);
        let root = library.open(file).map_err(|lost| match lost {
            Lost::File { why, .. } => why,
            other => other.to_string(),
        })?;
        let version =
            version(&root).ok_or("It has no `openapi` field, so it is no OpenAPI document.")?;
        match version.split('.').collect::<Vec<_>>()[..] {
            ["3", "0" | "1" | "2", ..] => {}
            ["2", ..] => {
                return Err("This is Swagger 2.0. Convert it to OpenAPI 3 to see it here.".into());
            }
            _ => {
                return Err(format!(
                    "OpenAPI {version} is not known here, only 3.0 to 3.2."
                ));
            }
        }
        let form = format!("OpenAPI {version}");
        let mut reader = Reader {
            library,
            api: Api {
                form,
                ..Api::default()
            },
            left: VecDeque::new(),
            names: BTreeMap::new(),
            old: version.starts_with("3.0"),
        };
        reader.document(file, &root);
        Ok(reader.api)
    }
}

struct Reader<'a> {
    library: Library<'a>,
    api: Api,
    /// Named schemas that are still to be read.
    left: VecDeque<(String, Target)>,
    names: BTreeMap<Target, String>,
    /// 3.0, where `nullable` is a word and types are single.
    old: bool,
}

fn text(node: &Node, key: &str) -> String {
    optional(node, key).unwrap_or_default()
}

fn optional(node: &Node, key: &str) -> Option<String> {
    node.value.get(key)?.value.as_text().map(str::to_owned)
}

fn flag(node: &Node, key: &str) -> bool {
    node.value
        .get(key)
        .is_some_and(|n| n.value == Value::Bool(true))
}

fn texts(node: Option<&Node>) -> Vec<String> {
    let items = node.map_or(&[][..], |n| n.value.items());
    (items.iter())
        .filter_map(|n| n.value.as_text().map(str::to_owned))
        .collect()
}

/// A value as it is written on one line, for limits.
fn plain(value: &Value) -> Option<String> {
    Some(match value {
        Value::Bool(b) => b.to_string(),
        Value::Number(n) | Value::DateTime(n) => n.clone(),
        Value::Text(t) => t.clone(),
        _ => return None,
    })
}

/// The address of a server with its variables filled in.
fn server(node: &Node) -> Server {
    let mut url = text(node, "url");
    let variables = node.value.get("variables");
    for (name, v) in variables.map_or(&[][..], |v| v.value.members()) {
        let default = v.value.get("default").and_then(|d| plain(&d.value));
        url = url.replace(&format!("{{{name}}}"), &default.unwrap_or_default());
    }
    Server {
        url,
        description: text(node, "description"),
    }
}

fn servers(node: &Node) -> Vec<Server> {
    let list = node
        .value
        .get("servers")
        .map_or(&[][..], |n| n.value.items());
    list.iter().map(server).collect()
}

impl Reader<'_> {
    fn note(&mut self, note: String) {
        if self.api.notes.len() < MAX_NOTES && !self.api.notes.contains(&note) {
            self.api.notes.push(note);
        }
    }

    /// The thing that `node` is, or that its reference names, with the
    /// text that stands beside the reference.
    fn whole(&mut self, file: &str, node: &Node) -> Option<(String, Node)> {
        let (mut file, mut node) = (file.to_owned(), node.clone());
        for _ in 0..16 {
            let Some(reference) = reference::of(&node) else {
                return Some((file, node));
            };
            let beside = ["summary", "description"].map(|k| (k, node.value.get(k).cloned()));
            let (target, root) = match self.library.follow(&file, reference) {
                Ok(found) => found,
                Err(lost) => {
                    self.note(format!("`{reference}` in {file} is left out: {lost}."));
                    return None;
                }
            };
            node = reference::at(&root, &target.steps)?.clone();
            file = target.file;
            if let Value::Map(members) = &mut node.value {
                for (key, value) in beside {
                    let Some(value) = value else { continue };
                    members.retain(|(k, _)| k != key);
                    members.push((key.to_owned(), value));
                }
            }
        }
        self.note(format!("References in {file} go in a circle."));
        None
    }

    fn document(&mut self, file: &str, root: &Node) {
        if let Some(info) = root.value.get("info") {
            self.api.title = text(info, "title");
            self.api.version = text(info, "version");
            self.api.description = text(info, "description");
        }
        self.api.servers = servers(root);
        for tag in root.value.get("tags").map_or(&[][..], |n| n.value.items()) {
            self.api.tags.push(Tag {
                name: text(tag, "name"),
                description: optional(tag, "description").unwrap_or_else(|| text(tag, "summary")),
            });
        }
        let components = root.value.get("components");
        let part = |name| {
            components
                .and_then(|c| c.value.get(name))
                .map_or(&[][..], |n| n.value.members())
        };
        for (name, node) in part("securitySchemes") {
            if let Some((at, node)) = self.whole(file, node) {
                let sign_in = sign_in(&at, &node);
                self.api.sign_in.insert(name.clone(), sign_in);
            }
        }
        for (name, _) in part("schemas") {
            let steps = ["components", "schemas", name].map(str::to_owned).to_vec();
            let target = Target {
                file: file.to_owned(),
                steps,
            };
            self.name_of(target);
        }
        let everywhere = requirements(root.value.get("security"));
        for (part, webhook) in [("paths", false), ("webhooks", true)] {
            for (path, item) in root.value.get(part).map_or(&[][..], |n| n.value.members()) {
                if !path.starts_with("x-") {
                    self.path(file, path, item, webhook, everywhere.as_ref());
                }
            }
        }
        // What the operations and schemas name, which can name more.
        while let Some((name, target)) = self.left.pop_front() {
            if self.api.schemas.len() >= MAX_SCHEMAS {
                self.note(format!("Only the first {MAX_SCHEMAS} schemas are read."));
                break;
            }
            let Ok(root) = self.library.open(&target.file) else {
                continue;
            };
            let Some(node) = reference::at(&root, &target.steps) else {
                continue;
            };
            let mut schema = self.schema(&target.file, node, 0);
            let range = if node.key.is_empty() {
                &node.range
            } else {
                &node.key
            };
            schema.place = Some(Place::new(&target.file, range));
            self.api.schemas.insert(name, schema);
        }
    }

    /// The name of a schema that a reference names: `Order` of
    /// `#/components/schemas/Order`, or the whole place when two files
    /// have an `Order`. It is read later.
    fn name_of(&mut self, target: Target) -> String {
        if let Some(name) = self.names.get(&target) {
            return name.clone();
        }
        let file = target.file.rsplit('/').next().unwrap_or_default();
        let stem = file.split('.').next().unwrap_or_default();
        let last = target.steps.last().map_or(stem, String::as_str);
        let mut name = last.trim_start_matches('#').to_owned();
        if name.is_empty() || self.names.values().any(|n| *n == name) {
            name = format!("{}{}", target.file, reference::pointer(&target.steps));
        }
        self.names.insert(target.clone(), name.clone());
        self.left.push_back((name.clone(), target));
        name
    }

    fn path(
        &mut self,
        file: &str,
        path: &str,
        item: &Node,
        webhook: bool,
        sign_in: Option<&Needs>,
    ) {
        let Some((file, item)) = self.whole(file, item) else {
            return;
        };
        let shared = self.parameters(&file, item.value.get("parameters"));
        let here = servers(&item);
        let own = METHODS
            .iter()
            .filter_map(|m| Some((m.to_uppercase(), item.value.get(m)?)));
        let more = item.value.get("additionalOperations");
        let more = more.map_or(&[][..], |n| n.value.members());
        let all: Vec<(String, &Node)> = own
            .chain(more.iter().map(|(k, n)| (k.clone(), n)))
            .collect();
        for (method, node) in all {
            if self.api.operations.len() >= MAX_OPERATIONS {
                self.note(format!(
                    "Only the first {MAX_OPERATIONS} operations are read."
                ));
                return;
            }
            let mut parameters = self.parameters(&file, node.value.get("parameters"));
            for p in &shared {
                if !parameters
                    .iter()
                    .any(|q| q.name == p.name && q.within == p.within)
                {
                    parameters.push(p.clone());
                }
            }
            let mut servers = servers(node);
            if servers.is_empty() {
                servers.clone_from(&here);
            }
            let callbacks = node
                .value
                .get("callbacks")
                .map_or(&[][..], |n| n.value.members());
            let description = text(node, "description");
            let operation = Operation {
                method,
                path: path.to_owned(),
                webhook,
                id: optional(node, "operationId"),
                summary: optional(node, "summary").unwrap_or_else(|| text(&item, "summary")),
                description: match description.is_empty() {
                    true => text(&item, "description"),
                    false => description,
                },
                deprecated: flag(node, "deprecated"),
                tags: texts(node.value.get("tags")),
                parameters,
                body: node
                    .value
                    .get("requestBody")
                    .and_then(|b| self.body(&file, b)),
                answers: self.answers(&file, node.value.get("responses")),
                sign_in: requirements(node.value.get("security")).or_else(|| sign_in.cloned()),
                servers,
                callbacks: callbacks.iter().map(|(k, _)| k.clone()).collect(),
                place: Some(Place::new(&file, &node.key)),
            };
            self.api.operations.push(operation);
        }
    }

    fn parameters(&mut self, file: &str, list: Option<&Node>) -> Vec<Parameter> {
        let items = list.map_or(&[][..], |n| n.value.items());
        let mut out = Vec::new();
        for item in items {
            let Some((at, node)) = self.whole(file, item) else {
                continue;
            };
            let within = match text(&node, "in").as_str() {
                "path" => ParameterPlace::Path,
                "querystring" => ParameterPlace::QueryString,
                "header" => ParameterPlace::Header,
                "cookie" => ParameterPlace::Cookie,
                _ => ParameterPlace::Query,
            };
            out.push(self.parameter(&at, &node, text(&node, "name"), within));
        }
        out
    }

    fn parameter(
        &mut self,
        file: &str,
        node: &Node,
        name: String,
        within: ParameterPlace,
    ) -> Parameter {
        let content = self.content(file, node).into_iter().next();
        let schema = node.value.get("schema").map(|s| self.schema(file, s, 0));
        let (schema, example) = match content {
            Some(media) => (schema.or(media.schema), media.example),
            None => (schema, example(node)),
        };
        Parameter {
            name,
            within,
            required: flag(node, "required") || within == ParameterPlace::Path,
            deprecated: flag(node, "deprecated"),
            description: text(node, "description"),
            schema,
            example,
            place: Some(Place::new(file, &node.range)),
        }
    }

    fn body(&mut self, file: &str, node: &Node) -> Option<Body> {
        let place = Place::new(file, &node.key);
        let (file, node) = self.whole(file, node)?;
        Some(Body {
            required: flag(&node, "required"),
            description: text(&node, "description"),
            content: self.content(&file, &node),
            place: Some(place),
        })
    }

    fn content(&mut self, file: &str, node: &Node) -> Vec<Media> {
        let members = node
            .value
            .get("content")
            .map_or(&[][..], |n| n.value.members());
        let mut out = Vec::new();
        for (kind, media) in members {
            let Some((at, media)) = self.whole(file, media) else {
                continue;
            };
            let schema = media
                .value
                .get("schema")
                .or_else(|| media.value.get("itemSchema"));
            out.push(Media {
                kind: kind.clone(),
                schema: schema.map(|s| self.schema(&at, s, 0)),
                example: example(&media),
            });
        }
        out
    }

    fn answers(&mut self, file: &str, node: Option<&Node>) -> Vec<Answer> {
        let mut out = Vec::new();
        for (status, answer) in node.map_or(&[][..], |n| n.value.members()) {
            if status.starts_with("x-") {
                continue;
            }
            let place = Place::new(file, &answer.key);
            let Some((at, answer)) = self.whole(file, answer) else {
                continue;
            };
            let mut headers = Vec::new();
            for (name, header) in answer
                .value
                .get("headers")
                .map_or(&[][..], |n| n.value.members())
            {
                if let Some((at, header)) = self.whole(&at, header) {
                    headers.push(self.parameter(
                        &at,
                        &header,
                        name.clone(),
                        ParameterPlace::Header,
                    ));
                }
            }
            out.push(Answer {
                status: status.clone(),
                description: optional(&answer, "description")
                    .unwrap_or_else(|| text(&answer, "summary")),
                headers,
                content: self.content(&at, &answer),
                place: Some(place),
            });
        }
        out
    }

    fn schema(&mut self, file: &str, node: &Node, depth: usize) -> Schema {
        match &node.value {
            Value::Bool(false) => {
                return Schema {
                    never: true,
                    ..Schema::default()
                };
            }
            Value::Map(_) => {}
            _ => return Schema::default(),
        }
        if depth > MAX_DEPTH {
            self.note(format!(
                "Schemas in {file} are nested too deeply to be read whole."
            ));
            return Schema::default();
        }
        let reference =
            reference::of(node).or_else(|| node.value.get("$dynamicRef")?.value.as_text());
        let mut named = None;
        if let Some(reference) = reference {
            match self.library.follow(file, reference) {
                Ok((target, _)) => named = Some(self.name_of(target)),
                Err(lost) => self.note(format!("`{reference}` in {file} is left out: {lost}.")),
            }
            // Other words beside it count from 3.1 on.
            let beside = [
                "description",
                "deprecated",
                "summary",
                "$ref",
                "$dynamicRef",
            ];
            let more = (node.value.members().iter()).any(|(k, _)| !beside.contains(&k.as_str()));
            if self.old || !more {
                return Schema {
                    named,
                    description: text(node, "description"),
                    deprecated: flag(node, "deprecated"),
                    ..Schema::default()
                };
            }
        }
        let list = |reader: &mut Self, key: &str| -> Vec<Schema> {
            let items = node.value.get(key).map_or(&[][..], |n| n.value.items());
            (items.iter())
                .map(|s| reader.schema(file, s, depth + 1))
                .collect()
        };
        let mut out = Schema {
            all_of: list(self, "allOf"),
            any_of: list(self, "anyOf"),
            one_of: list(self, "oneOf"),
            format: optional(node, "format"),
            description: optional(node, "description").unwrap_or_else(|| text(node, "title")),
            deprecated: flag(node, "deprecated"),
            read_only: flag(node, "readOnly"),
            write_only: flag(node, "writeOnly"),
            default: node.value.get("default").cloned(),
            example: node.value.get("example").cloned(),
            ..Schema::default()
        };
        if let Some(name) = named {
            out.all_of.insert(
                0,
                Schema {
                    named: Some(name),
                    ..Schema::default()
                },
            );
        }
        if out.example.is_none() {
            let examples = node
                .value
                .get("examples")
                .map_or(&[][..], |n| n.value.items());
            out.example = examples.first().cloned();
        }
        out.types = match node.value.get("type") {
            Some(Node {
                value: Value::Text(t),
                ..
            }) => vec![t.clone()],
            list => texts(list),
        };
        if flag(node, "nullable") && !out.types.is_empty() {
            out.types.push("null".into());
        }
        out.values = match (node.value.get("enum"), node.value.get("const")) {
            (Some(list), _) => list.value.items().to_vec(),
            (None, Some(one)) => vec![one.clone()],
            (None, None) => Vec::new(),
        };
        let required = texts(node.value.get("required"));
        for (name, schema) in node
            .value
            .get("properties")
            .map_or(&[][..], |n| n.value.members())
        {
            out.properties.push(Property {
                name: name.clone(),
                required: required.contains(name),
                schema: self.schema(file, schema, depth + 1),
            });
        }
        out.required = required;
        out.required
            .retain(|r| !out.properties.iter().any(|p| p.name == *r));
        let others = ["additionalProperties", "unevaluatedProperties"];
        out.others = match others.iter().find_map(|k| node.value.get(k)) {
            None => Others::Unsaid,
            Some(n) => match &n.value {
                Value::Bool(false) => Others::Refused,
                Value::Map(m) if !m.is_empty() => {
                    Others::Are(Box::new(self.schema(file, n, depth + 1)))
                }
                _ => Others::Unsaid,
            },
        };
        out.items = (node.value.get("items")).map(|n| Box::new(self.schema(file, n, depth + 1)));
        out.told_by = (node.value.get("discriminator")).and_then(|d| optional(d, "propertyName"));
        for (key, value) in node.value.members() {
            if LIMITS.contains(&key.as_str())
                && let Some(value) = plain(&value.value)
            {
                out.limits.insert(key.clone(), value);
            }
        }
        // 3.0 says it with a flag beside the limit.
        for (flag, limit) in [
            ("exclusiveMinimum", "minimum"),
            ("exclusiveMaximum", "maximum"),
        ] {
            match out.limits.get(flag).map(String::as_str) {
                Some("true") => {
                    if let Some(value) = out.limits.remove(limit) {
                        out.limits.insert(flag.into(), value);
                    }
                }
                Some("false") => {
                    out.limits.remove(flag);
                }
                _ => {}
            }
        }
        out
    }
}

const LIMITS: [&str; 14] = [
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minLength",
    "maxLength",
    "pattern",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minProperties",
    "maxProperties",
    "contentEncoding",
];

type Needs = Vec<Vec<(String, Vec<String>)>>;

fn requirements(node: Option<&Node>) -> Option<Needs> {
    let one = |n: &Node| {
        let schemes = n.value.members().iter();
        schemes
            .map(|(name, scopes)| (name.clone(), texts(Some(scopes))))
            .collect()
    };
    Some(node?.value.items().iter().map(one).collect())
}

fn sign_in(file: &str, node: &Node) -> SignIn {
    let kind = match text(node, "type").as_str() {
        "apiKey" => SignInKind::Key {
            name: text(node, "name"),
            place: match text(node, "in").as_str() {
                "header" => ParameterPlace::Header,
                "cookie" => ParameterPlace::Cookie,
                _ => ParameterPlace::Query,
            },
        },
        "http" => SignInKind::Http {
            scheme: text(node, "scheme").to_ascii_lowercase(),
        },
        "oauth2" => SignInKind::OAuth2,
        "openIdConnect" => SignInKind::OpenId,
        "mutualTLS" => SignInKind::Certificate,
        _ => SignInKind::Other,
    };
    SignIn {
        kind,
        description: text(node, "description"),
        place: Some(Place::new(file, &node.key)),
    }
}

/// The example of a parameter or a body: its own, or the first of several.
fn example(node: &Node) -> Option<Node> {
    if let Some(one) = node.value.get("example") {
        return Some(one.clone());
    }
    let several = node.value.get("examples")?.value.members();
    let value = |n: &Node| {
        n.value
            .get("value")
            .or_else(|| n.value.get("dataValue"))
            .cloned()
    };
    several.iter().find_map(|(_, n)| value(n))
}
