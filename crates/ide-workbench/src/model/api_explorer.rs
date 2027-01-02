//! The API Explorer (P4E-017): the description that the core read
//! ([`ide_core::api_contracts`]) as rows by tag, and one operation or
//! schema of it as lines. Made again only when the description, the
//! filter or the choice changed.

use std::collections::BTreeSet;

use ide_core::api_contracts::contract::{Api, Operation, Others, Parameter, Place, Schema};
use ide_core::api_contracts::tools::compare::{Change, Comparison};
use ide_core::api_contracts::tools::example::{Way, example, json};
use ide_core::api_contracts::{Against, Shown};

pub use ide_core::api_contracts::VIEW as API_VIEW;

/// Most lines of one operation or schema.
const MAX_LINES: usize = 600;
/// How deep the members of a schema are written out.
const MAX_DEPTH: usize = 5;

/// What is chosen, by name: it stays chosen when the text changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chosen {
    Operation(String),
    Schema(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Group {
        name: String,
        count: usize,
        expanded: bool,
    },
    Operation(usize),
    /// By its name in the description.
    Schema(String),
}

/// A line of the details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Heading(String),
    Text(String),
    Muted(String),
    /// A parameter, a member of a schema, a header.
    Field {
        depth: usize,
        name: String,
        kind: String,
        required: bool,
        deprecated: bool,
        text: String,
    },
    /// An example, as it is sent.
    Code(String),
}

/// What the details were made of.
type Made = (u64, Option<Chosen>);

#[derive(Debug, Default)]
pub struct ApiModel {
    pub filter: String,
    /// The server that a new request is for.
    pub server: usize,
    /// The revision to compare with, as it is typed.
    pub revision: String,
    /// Only what may break, in a comparison.
    pub risky_only: bool,
    /// The active document that was last asked to be shown.
    pub followed: Option<ide_core::documents::DocumentId>,
    chosen: Option<Chosen>,
    closed: BTreeSet<String>,
    rows: Vec<Row>,
    rows_of: Option<(u64, String, usize)>,
    turns: usize,
    lines: Vec<Line>,
    lines_of: Option<Made>,
}

/// The group of operations without a tag.
const UNTAGGED: &str = "Operations";
const WEBHOOKS: &str = "Webhooks";
pub const SCHEMAS: &str = "Schemas";

fn name_of(o: &Operation) -> String {
    match o.webhook {
        true => format!("{} (webhook)", o.name()),
        false => o.name(),
    }
}

impl ApiModel {
    /// Bring rows and details up to what is shown.
    pub fn view(&mut self, shown: &Shown) {
        let Some(api) = shown.api.as_deref() else {
            self.rows.clear();
            self.lines.clear();
            (self.rows_of, self.lines_of) = (None, None);
            return;
        };
        let of = (shown.turn, self.filter.clone(), self.turns);
        if self.rows_of.as_ref() != Some(&of) {
            self.rows = self.rows_for(api);
            self.rows_of = Some(of);
        }
        let of = (shown.turn, self.chosen.clone());
        if self.lines_of.as_ref() != Some(&of) {
            self.lines = match &self.chosen {
                Some(Chosen::Operation(_)) => self
                    .operation(api)
                    .map(|i| operation_lines(api, &api.operations[i]))
                    .unwrap_or_default(),
                Some(Chosen::Schema(name)) => (api.schemas.get(name))
                    .map(|s| schema_lines(api, name, s))
                    .unwrap_or_default(),
                None => about(api),
            };
            self.lines_of = Some(of);
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn chosen(&self) -> Option<&Chosen> {
        self.chosen.as_ref()
    }

    /// The chosen operation, as an index.
    pub fn operation(&self, api: &Api) -> Option<usize> {
        let Some(Chosen::Operation(name)) = &self.chosen else {
            return None;
        };
        api.operations.iter().position(|o| name_of(o) == *name)
    }

    /// Where the chosen one is written.
    pub fn place(&self, api: &Api) -> Option<Place> {
        match self.chosen.as_ref()? {
            Chosen::Operation(_) => api.operations[self.operation(api)?].place.clone(),
            Chosen::Schema(name) => api.schemas.get(name)?.place.clone(),
        }
    }

    pub fn is_chosen(&self, row: &Row, api: &Api) -> bool {
        match (row, &self.chosen) {
            (Row::Operation(i), Some(Chosen::Operation(name))) => {
                name_of(&api.operations[*i]) == *name
            }
            (Row::Schema(a), Some(Chosen::Schema(b))) => a == b,
            _ => false,
        }
    }

    pub fn choose(&mut self, row: &Row, api: &Api) {
        match row {
            Row::Group { name, .. } => self.toggle(name),
            Row::Operation(i) => self.choose_operation(&api.operations[*i]),
            Row::Schema(name) => self.chosen = Some(Chosen::Schema(name.clone())),
        }
    }

    pub fn choose_operation(&mut self, operation: &Operation) {
        self.chosen = Some(Chosen::Operation(name_of(operation)));
        self.server = 0;
    }

    /// Show what the whole description says instead.
    pub fn choose_none(&mut self) {
        self.chosen = None;
    }

    /// Fold a group, or open it.
    pub fn toggle(&mut self, group: &str) {
        if !self.closed.remove(group) {
            self.closed.insert(group.to_owned());
        }
        self.turns += 1;
    }

    /// The row after or before the chosen one.
    pub fn step(&mut self, by: isize, api: &Api) {
        let rows = self.rows.clone();
        let items: Vec<&Row> = (rows.iter())
            .filter(|r| !matches!(r, Row::Group { .. }))
            .collect();
        let at = items.iter().position(|r| self.is_chosen(r, api));
        let to = match at {
            Some(at) => at
                .saturating_add_signed(by)
                .min(items.len().saturating_sub(1)),
            None => 0,
        };
        if let Some(row) = items.get(to) {
            self.choose(row, api);
        }
    }

    fn rows_for(&self, api: &Api) -> Vec<Row> {
        let words: Vec<String> = (self.filter.split_whitespace())
            .map(str::to_lowercase)
            .collect();
        let fits = |texts: &[&str]| {
            let all: Vec<String> = texts.iter().map(|t| t.to_lowercase()).collect();
            words
                .iter()
                .all(|w| all.iter().any(|t| t.contains(w.as_str())))
        };
        let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
        let mut put = |group: &str, row: Row| match groups.iter_mut().find(|(g, _)| g == group) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((group.to_owned(), vec![row])),
        };
        // The order of the tags is the one the document gives.
        let named = api.tags.iter().map(|t| t.name.as_str());
        let used = (api.operations.iter()).filter_map(|o| o.tags.first().map(String::as_str));
        let mut order: Vec<&str> = Vec::new();
        for tag in named.chain(used) {
            if !order.contains(&tag) {
                order.push(tag);
            }
        }
        let of_tag = |o: &Operation| o.tags.first().cloned();
        for tag in order.into_iter().map(Some).chain([None]) {
            for (i, o) in api.operations.iter().enumerate() {
                let id = o.id.as_deref().unwrap_or_default();
                let tags = o.tags.join(" ");
                if o.webhook || of_tag(o).as_deref() != tag {
                    continue;
                }
                if fits(&[&o.method, &o.path, &o.summary, id, &tags]) {
                    put(tag.unwrap_or(UNTAGGED), Row::Operation(i));
                }
            }
        }
        for (i, o) in api.operations.iter().enumerate().filter(|(_, o)| o.webhook) {
            if fits(&[&o.method, &o.path, &o.summary]) {
                put(WEBHOOKS, Row::Operation(i));
            }
        }
        for name in api.schemas.keys().filter(|n| fits(&[n])) {
            put(SCHEMAS, Row::Schema(name.clone()));
        }
        let mut out = Vec::new();
        for (name, rows) in groups {
            // What is looked for is never hidden.
            let expanded = !words.is_empty() || !self.closed.contains(&name);
            out.push(Row::Group {
                name,
                count: rows.len(),
                expanded,
            });
            if expanded {
                out.extend(rows);
            }
        }
        out
    }
}

/// The word of a schema for people: `array of Order`, `string (uuid)`.
pub fn kind_of(schema: &Schema) -> String {
    if let Some(name) = &schema.named {
        return name.clone();
    }
    if schema.never {
        return "nothing".into();
    }
    let several = |word: &str, all: &[Schema]| {
        let all: Vec<String> = all.iter().take(6).map(kind_of).collect();
        format!("{word} {}", all.join(", "))
    };
    let mut kinds: Vec<String> = Vec::new();
    for t in &schema.types {
        kinds.push(match (t.as_str(), &schema.items, &schema.format) {
            ("array", Some(items), _) => format!("array of {}", kind_of(items)),
            ("null", ..) => "null".into(),
            ("object" | "array", ..) | (_, _, None) => t.clone(),
            (_, _, Some(format)) => format!("{t} ({format})"),
        });
    }
    if kinds.is_empty() {
        kinds.push(if !schema.one_of.is_empty() {
            several("one of", &schema.one_of)
        } else if !schema.any_of.is_empty() {
            several("any of", &schema.any_of)
        } else if schema.all_of.len() == 1 {
            kind_of(&schema.all_of[0])
        } else if !schema.all_of.is_empty() {
            several("all of", &schema.all_of)
        } else if !schema.properties.is_empty() {
            "object".into()
        } else if !schema.values.is_empty() {
            "one value".into()
        } else {
            "anything".into()
        });
    }
    kinds.join(" or ")
}

/// Values, limits and the description, as one text.
fn said(schema: &Schema) -> String {
    let mut out: Vec<String> = Vec::new();
    if !schema.description.is_empty() {
        out.push(
            schema
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    if !schema.values.is_empty() {
        let values: Vec<String> = schema.values.iter().take(12).map(json).collect();
        let more = if schema.values.len() > 12 {
            ", …"
        } else {
            ""
        };
        out.push(format!("One of {}{more}.", values.join(", ")));
    }
    if !schema.limits.is_empty() {
        let limits = schema.limits.iter().map(|(k, v)| format!("{k} {v}"));
        out.push(format!("{}.", limits.collect::<Vec<_>>().join(", ")));
    }
    if let Some(default) = &schema.default {
        out.push(format!("Default {}.", json(default)));
    }
    if schema.read_only {
        out.push("Only in answers.".into());
    }
    if schema.write_only {
        out.push("Only sent.".into());
    }
    out.join(" ")
}

/// The members of a schema, a level deeper each.
fn members(api: &Api, schema: &Schema, depth: usize, above: &mut Vec<String>, out: &mut Vec<Line>) {
    if depth >= MAX_DEPTH || out.len() >= MAX_LINES {
        return;
    }
    let named = schema.named.clone();
    if let Some(name) = &named {
        // A schema in itself is not written out again.
        if above.contains(name) {
            return;
        }
        above.push(name.clone());
    }
    if let Some(schema) = api.resolve(schema) {
        for part in &schema.all_of {
            members(api, part, depth, above, out);
        }
        for p in &schema.properties {
            if out.len() >= MAX_LINES {
                break;
            }
            let own = api.resolve(&p.schema).unwrap_or(&p.schema);
            out.push(Line::Field {
                depth,
                name: p.name.clone(),
                kind: kind_of(&p.schema),
                required: p.required,
                deprecated: p.schema.deprecated || own.deprecated,
                text: match p.schema.named.is_some() && !p.schema.description.is_empty() {
                    true => said(&p.schema),
                    false => said(own),
                },
            });
            members(api, &p.schema, depth + 1, above, out);
        }
        if let Some(items) = &schema.items {
            members(api, items, depth, above, out);
        }
        if let Others::Are(of) = &schema.others {
            out.push(Line::Field {
                depth,
                name: "any other name".into(),
                kind: kind_of(of),
                required: false,
                deprecated: false,
                text: said(of),
            });
            members(api, of, depth + 1, above, out);
        }
        for (word, all) in [("one of", &schema.one_of), ("any of", &schema.any_of)] {
            for (i, one) in all.iter().enumerate() {
                if out.len() >= MAX_LINES {
                    break;
                }
                out.push(Line::Field {
                    depth,
                    name: format!("{word} {}", i + 1),
                    kind: kind_of(one),
                    required: false,
                    deprecated: false,
                    text: String::new(),
                });
                members(api, one, depth + 1, above, out);
            }
        }
    }
    if named.is_some() {
        above.pop();
    }
}

fn paragraphs(text: &str, out: &mut Vec<Line>) {
    for part in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        out.push(Line::Text(
            part.split_whitespace().collect::<Vec<_>>().join(" "),
        ));
    }
}

/// What the whole description says of itself.
fn about(api: &Api) -> Vec<Line> {
    let mut out = Vec::new();
    paragraphs(&api.description, &mut out);
    if !api.servers.is_empty() {
        out.push(Line::Heading("Servers".into()));
        for s in &api.servers {
            out.push(Line::Field {
                depth: 0,
                name: s.url.clone(),
                kind: String::new(),
                required: false,
                deprecated: false,
                text: s.description.clone(),
            });
        }
    }
    if !api.sign_in.is_empty() {
        out.push(Line::Heading("Ways to Sign In".into()));
        for (name, s) in &api.sign_in {
            out.push(Line::Field {
                depth: 0,
                name: name.clone(),
                kind: sign_in_kind(&s.kind),
                required: false,
                deprecated: false,
                text: s.description.clone(),
            });
        }
    }
    if !api.notes.is_empty() {
        out.push(Line::Heading("Left Out".into()));
        out.extend(api.notes.iter().take(50).cloned().map(Line::Muted));
    }
    out
}

fn sign_in_kind(kind: &ide_core::api_contracts::contract::SignInKind) -> String {
    use ide_core::api_contracts::contract::SignInKind as K;
    match kind {
        K::Key { name, place } => format!("key in the {} {name}", place.label()),
        K::Http { scheme } => format!("HTTP {scheme}"),
        K::OAuth2 => "OAuth 2".into(),
        K::OpenId => "OpenID Connect".into(),
        K::Certificate => "client certificate".into(),
        K::Other => "another way".into(),
    }
}

fn parameter(api: &Api, p: &Parameter) -> Line {
    let schema = p.schema.as_ref().and_then(|s| api.resolve(s));
    let mut text = p
        .description
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(schema) = schema {
        let more = said(schema);
        if more != text && !more.is_empty() {
            text = format!("{text} {more}").trim().to_owned();
        }
    }
    let kind = p.schema.as_ref().map_or_else(String::new, kind_of);
    Line::Field {
        depth: 0,
        name: p.name.clone(),
        kind: format!("{kind} in {}", p.within.label()).trim().to_owned(),
        required: p.required,
        deprecated: p.deprecated,
        text,
    }
}

fn operation_lines(api: &Api, o: &Operation) -> Vec<Line> {
    let mut out = Vec::new();
    if o.deprecated {
        out.push(Line::Muted("Deprecated.".into()));
    }
    if !o.summary.is_empty() {
        out.push(Line::Text(o.summary.clone()));
    }
    if o.description != o.summary {
        paragraphs(&o.description, &mut out);
    }
    if let Some(ways) = &o.sign_in {
        let way = |w: &Vec<(String, Vec<String>)>| match w.is_empty() {
            true => "none".to_owned(),
            false => {
                let one = |(name, scopes): &(String, Vec<String>)| match scopes.is_empty() {
                    true => name.clone(),
                    false => format!("{name} ({})", scopes.join(", ")),
                };
                w.iter().map(one).collect::<Vec<_>>().join(" and ")
            }
        };
        if !ways.is_empty() {
            let ways: Vec<String> = ways.iter().map(way).collect();
            out.push(Line::Muted(format!("Sign-in: {}", ways.join(", or "))));
        }
    }
    if !o.parameters.is_empty() {
        out.push(Line::Heading("Parameters".into()));
        out.extend(o.parameters.iter().map(|p| parameter(api, p)));
    }
    if let Some(body) = &o.body {
        let need = if body.required { "" } else { ", not required" };
        for m in &body.content {
            out.push(Line::Heading(format!("Body: {}{need}", m.kind)));
            media(api, m, Way::Sent, &mut out);
        }
    }
    for a in &o.answers {
        out.push(Line::Heading(format!("Answer {}", a.status)));
        paragraphs(&a.description, &mut out);
        out.extend(a.headers.iter().map(|h| parameter(api, h)));
        for m in &a.content {
            out.push(Line::Muted(m.kind.clone()));
            media(api, m, Way::Got, &mut out);
        }
    }
    if !o.callbacks.is_empty() {
        out.push(Line::Heading("Calls Back".into()));
        out.extend(o.callbacks.iter().cloned().map(Line::Text));
    }
    out.truncate(MAX_LINES);
    out
}

fn media(api: &Api, m: &ide_core::api_contracts::contract::Media, way: Way, out: &mut Vec<Line>) {
    if let Some(schema) = &m.schema {
        let own = api.resolve(schema).unwrap_or(schema);
        out.push(Line::Text(kind_of(schema)));
        let text = said(own);
        if !text.is_empty() {
            out.push(Line::Muted(text));
        }
        members(api, schema, 0, &mut Vec::new(), out);
    }
    let value = (m.example.clone()).or_else(|| m.schema.as_ref().map(|s| example(api, s, way)));
    if let Some(value) = value.filter(|_| m.kind.contains("json")) {
        let text = json(&value);
        if text.lines().count() > 1 {
            out.push(Line::Code(
                text.lines().take(60).collect::<Vec<_>>().join("\n"),
            ));
        }
    }
}

fn schema_lines(api: &Api, name: &str, schema: &Schema) -> Vec<Line> {
    let mut out = vec![Line::Text(kind_of(schema))];
    if schema.deprecated {
        out.push(Line::Muted("Deprecated.".into()));
    }
    let text = said(schema);
    if !text.is_empty() {
        out.push(Line::Text(text));
    }
    members(api, schema, 0, &mut vec![name.to_owned()], &mut out);
    let users: Vec<String> = (api.operations.iter())
        .filter(|o| uses(o, name))
        .map(name_of)
        .collect();
    if !users.is_empty() {
        out.push(Line::Heading("Used Directly By".into()));
        out.extend(users.into_iter().take(50).map(Line::Muted));
    }
    out.truncate(MAX_LINES);
    out
}

/// Whether an operation names a schema itself, or as the items of a list.
fn uses(o: &Operation, name: &str) -> bool {
    let is = |s: &Schema| {
        s.named.as_deref() == Some(name)
            || s.items
                .as_ref()
                .is_some_and(|i| i.named.as_deref() == Some(name))
    };
    let body = o.body.iter().flat_map(|b| &b.content);
    let answers = o.answers.iter().flat_map(|a| &a.content);
    let parameters = o.parameters.iter().filter_map(|p| p.schema.as_ref());
    (body.chain(answers).filter_map(|m| m.schema.as_ref()))
        .chain(parameters)
        .any(is)
}

/// What a comparison is with, in words.
pub fn against(a: &Against) -> String {
    match a {
        Against::Revision(r) if r == "HEAD" => "the last commit".into(),
        Against::Revision(r) => r.clone(),
        Against::File(path) => {
            (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        }
    }
}

/// `2 breaking, 1 may break, 4 compatible changes in 12 operations`.
pub fn summary(c: &Comparison) -> String {
    use ide_core::api_contracts::tools::compare::Effect;
    let [a, b, d] = [Effect::Breaks, Effect::MayBreak, Effect::Fits].map(|e| c.count(e));
    let more = if c.cut {
        " (more were found than are listed)"
    } else {
        ""
    };
    if c.changes.is_empty() {
        return format!("No change was found in {} operations.", c.compared);
    }
    format!(
        "{a} breaking, {b} may break, {d} compatible. {} operations compared{more}.",
        c.compared
    )
}

/// The operations of a change, in a few words.
pub fn seen_in(change: &Change) -> String {
    match change.operations.as_slice() {
        [] => "the whole API".into(),
        [one] => one.clone(),
        [one, two] => format!("{one}, {two}"),
        [one, rest @ ..] => format!("{one} and {} more", rest.len()),
    }
}
