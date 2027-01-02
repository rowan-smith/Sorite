//! What differs between two descriptions of an API, and what of it may
//! break those who call it.
//!
//! It follows one question: does what a caller did before still work, and
//! does the caller still get what it read before? What is sent may become
//! wider, what is received may become narrower. The answer is about the
//! two descriptions and never whole: behaviour, limits in words, and what
//! a source does not know ([`Api::unknown`]) are not in it.

use std::collections::{BTreeMap, BTreeSet};

use ide_contracts::api::{
    Answer, Api, Media, Operation, Others, Parameter, ParameterPlace, Place, Schema, Unknown,
};
use ide_contracts::tree::{Node, same, same_number};

use crate::example::{Way, json};

/// Most changes that are listed.
pub const MAX_CHANGES: usize = 2_000;
/// How deep schemas are compared.
const MAX_DEPTH: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Effect {
    /// Callers that did as described before fail or read something else.
    Breaks,
    /// It depends on how callers or the API treat it.
    MayBreak,
    /// Callers can go on as before.
    Fits,
}

impl Effect {
    pub fn label(self) -> &'static str {
        match self {
            Self::Breaks => "Breaking",
            Self::MayBreak => "May break",
            Self::Fits => "Compatible",
        }
    }
}

/// One difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub effect: Effect,
    /// The descriptions alone decide it. Otherwise it is likely.
    pub certain: bool,
    /// `The property `total` is gone`.
    pub what: String,
    /// Why it has this effect.
    pub why: String,
    /// The operations it is seen in. Empty: it is about the whole API.
    pub operations: Vec<String>,
    pub old: Option<Place>,
    pub new: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Comparison {
    /// What breaks first.
    pub changes: Vec<Change>,
    /// Operations that both have.
    pub compared: usize,
    /// More were found than are listed.
    pub cut: bool,
    /// What was not compared, in words.
    pub notes: Vec<String>,
}

impl Comparison {
    pub fn count(&self, effect: Effect) -> usize {
        self.changes.iter().filter(|c| c.effect == effect).count()
    }
}

/// A path without the names of its parameters: callers do not see them.
pub fn shape(path: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '{' => {
                inside = true;
                out.push_str("{}");
            }
            '}' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

type Key = (bool, String, String);

fn operations(api: &Api) -> BTreeMap<Key, &Operation> {
    let key = |o: &Operation| (o.webhook, shape(&o.path), o.method.clone());
    api.operations.iter().map(|o| (key(o), o)).collect()
}

/// Compare `old` with `new`.
pub fn compare(old: &Api, new: &Api) -> Comparison {
    let mut c = Comparer {
        old,
        new,
        found: BTreeMap::new(),
        order: Vec::new(),
        operation: None,
        part: Part::default(),
        pairs: BTreeMap::new(),
        parts: Vec::new(),
        named: Vec::new(),
        seen: BTreeSet::new(),
        cut: false,
        together: false,
    };
    let (before, after) = (operations(old), operations(new));
    let mut compared = 0;
    for (key, a) in &before {
        c.operation = Some(a.name());
        let Some(b) = after.get(key) else {
            let said = match a.deprecated {
                true => "Callers that still use it get no answer. It was marked as deprecated.",
                false => "Callers that use it get no answer.",
            };
            c.add(
                Effect::Breaks,
                true,
                "The operation is gone".into(),
                said,
                (&a.place, &None),
            );
            c.tell();
            continue;
        };
        compared += 1;
        c.operation(a, b);
        c.tell();
    }
    for (key, b) in &after {
        if !before.contains_key(key) {
            c.operation = Some(b.name());
            let what = "The operation is new".into();
            c.add(
                Effect::Fits,
                true,
                what,
                "Nobody calls it yet.",
                (&None, &b.place),
            );
            c.tell();
        }
    }
    c.operation = None;
    c.servers();
    c.tell();
    let mut notes = Vec::new();
    for (what, name) in [
        (Unknown::Parameters, "Parameters"),
        (Unknown::Bodies, "Bodies"),
        (Unknown::Answers, "Answers"),
        (Unknown::SignIn, "Ways to sign in"),
    ] {
        if !old.knows(what) || !new.knows(what) {
            notes.push(format!(
                "{name} are not compared: one side does not say them."
            ));
        }
    }
    notes.extend(old.notes.iter().chain(&new.notes).cloned());
    let cut = c.cut;
    let mut found = c.found;
    let mut changes: Vec<Change> = (c.order.iter()).filter_map(|k| found.remove(k)).collect();
    changes.sort_by_key(|c| (c.effect, !c.certain));
    Comparison {
        changes,
        compared,
        cut,
        notes,
    }
}

type Places<'a> = (&'a Option<Place>, &'a Option<Place>);
type Same = (Effect, String, Option<Place>, Option<Place>);

/// Two named schemas and the way their values go.
type Pair = (String, String, Way);

/// What was found in one place, and the named schemas that it leads to.
#[derive(Default)]
struct Part {
    /// Without the operations.
    said: Vec<(Same, Change)>,
    next: Vec<usize>,
}

struct Comparer<'a> {
    old: &'a Api,
    new: &'a Api,
    found: BTreeMap<Same, Change>,
    order: Vec<Same>,
    operation: Option<String>,
    /// What is being compared: an operation, or two named schemas.
    part: Part,
    /// Two named schemas are compared once, however many operations lead
    /// to them: in a large description nearly every operation leads to
    /// nearly every schema. The number is the place in `parts`, where
    /// `None` was not compared yet.
    pairs: BTreeMap<Pair, usize>,
    parts: Vec<Option<Part>>,
    /// The names, in the same order.
    named: Vec<Pair>,
    /// Named schemas without a place, which are compared where they are
    /// used, in this part.
    seen: BTreeSet<Pair>,
    cut: bool,
    /// The same change of many operations is one (the sign-in of all).
    together: bool,
}

/// The values of one that the other lacks.
fn missing<'n>(from: &[&'n Node], to: &[&Node]) -> Vec<&'n Node> {
    let gone = from
        .iter()
        .filter(|v| !to.iter().any(|w| same(&v.value, &w.value)));
    gone.copied().collect()
}

/// Names in quotes, for a sentence.
fn names<'a>(all: impl IntoIterator<Item = &'a String>) -> String {
    let all: Vec<String> = all.into_iter().take(8).map(|n| format!("`{n}`")).collect();
    all.join(", ")
}

/// Everything a schema asks at once: its own words and those of `allOf`.
#[derive(Default)]
struct Flat<'a> {
    /// `None`: nothing is said.
    types: Option<BTreeSet<&'a str>>,
    values: Vec<&'a Node>,
    format: Option<&'a str>,
    properties: BTreeMap<&'a str, (bool, &'a Schema)>,
    /// Required without being a property.
    required: BTreeSet<&'a str>,
    refused: bool,
    others: Option<&'a Schema>,
    items: Option<&'a Schema>,
    branches: Vec<&'a Schema>,
    limits: BTreeMap<&'a str, &'a str>,
    never: bool,
}

fn flatten<'a>(api: &'a Api, schema: &'a Schema, depth: usize, out: &mut Flat<'a>) {
    let Some(schema) = api.resolve(schema) else {
        return;
    };
    if depth > 16 {
        return;
    }
    out.never |= schema.never;
    if !schema.types.is_empty() {
        let own: BTreeSet<&str> = schema.types.iter().map(String::as_str).collect();
        out.types = Some(match out.types.take() {
            Some(t) => t.intersection(&own).copied().collect(),
            None => own,
        });
    }
    if out.values.is_empty() {
        out.values = schema.values.iter().collect();
    }
    out.format = out.format.or(schema.format.as_deref());
    for p in &schema.properties {
        let entry = out.properties.entry(&p.name).or_insert((false, &p.schema));
        entry.0 |= p.required;
    }
    out.required
        .extend(schema.required.iter().map(String::as_str));
    match &schema.others {
        Others::Unsaid => {}
        Others::Refused => out.refused = true,
        Others::Are(of) => out.others = Some(of),
    }
    out.items = out.items.or(schema.items.as_deref());
    out.branches
        .extend(schema.any_of.iter().chain(&schema.one_of));
    for (k, v) in &schema.limits {
        out.limits.insert(k, v);
    }
    for part in &schema.all_of {
        flatten(api, part, depth + 1, out);
    }
    if depth == 0 {
        for name in std::mem::take(&mut out.required) {
            match out.properties.get_mut(name) {
                Some(p) => p.0 = true,
                None => {
                    out.required.insert(name);
                }
            }
        }
    }
}

impl<'a> Comparer<'a> {
    fn add(&mut self, effect: Effect, certain: bool, what: String, why: &str, at: Places<'_>) {
        let (old, new) = (at.0.clone(), at.1.clone());
        let key = match self.together {
            true => (effect, what.clone(), None, None),
            false => (effect, what.clone(), old.clone(), new.clone()),
        };
        let change = Change {
            effect,
            certain,
            what,
            why: why.to_owned(),
            operations: Vec::new(),
            old,
            new,
        };
        self.part.said.push((key, change));
    }

    /// Tell what was found in an operation and in all that it leads to.
    fn tell(&mut self) {
        let own = std::mem::take(&mut self.part);
        self.record(&own);
        let mut met = vec![false; self.parts.len()];
        let mut open: Vec<usize> = own.next.iter().rev().copied().collect();
        while let Some(at) = open.pop() {
            if met.len() < self.parts.len() {
                met.resize(self.parts.len(), false);
            }
            if std::mem::replace(&mut met[at], true) {
                continue;
            }
            let part = match self.parts[at].take() {
                Some(part) => part,
                None => self.pair(at),
            };
            self.record(&part);
            open.extend(
                part.next
                    .iter()
                    .rev()
                    .filter(|n| !met.get(**n).unwrap_or(&false)),
            );
            self.parts[at] = Some(part);
        }
    }

    /// Compare two named schemas, without those that they lead to.
    fn pair(&mut self, at: usize) -> Part {
        let named = |name: &str| Schema {
            named: Some(name.to_owned()),
            ..Schema::default()
        };
        let (x, y, way) = &self.named[at];
        let (a, b, way) = (named(x), named(y), *way);
        self.seen.clear();
        self.inside(&a, &b, way, "", (&None, &None), 0);
        std::mem::take(&mut self.part)
    }

    fn record(&mut self, part: &Part) {
        for (key, said) in &part.said {
            if !self.found.contains_key(key) {
                if self.found.len() >= MAX_CHANGES {
                    self.cut = true;
                    continue;
                }
                self.order.push(key.clone());
            }
            let change = self
                .found
                .entry(key.clone())
                .or_insert_with(|| said.clone());
            // One operation is told after the other.
            if let Some(o) = &self.operation
                && change.operations.last() != Some(o)
            {
                change.operations.push(o.clone());
            }
        }
    }

    fn both_know(&self, what: Unknown) -> bool {
        self.old.knows(what) && self.new.knows(what)
    }

    fn servers(&mut self) {
        let urls = |api: &Api| -> BTreeSet<String> {
            let all = api.servers.iter();
            all.map(|s| s.url.trim_end_matches('/').to_owned())
                .collect()
        };
        let (a, b) = (urls(self.old), urls(self.new));
        let gone: Vec<&String> = a.difference(&b).collect();
        if !gone.is_empty() && !b.is_empty() {
            let what = format!("No longer listed as a server: {}", names(gone));
            let why = "Callers that use the address may not reach the API there.";
            self.add(Effect::MayBreak, false, what, why, (&None, &None));
        }
    }

    fn operation(&mut self, a: &Operation, b: &Operation) {
        let at = (&a.place, &b.place);
        self.seen.clear();
        // The API calls a webhook, so the ways are turned round.
        let (sent, got) = match a.webhook {
            false => (Way::Sent, Way::Got),
            true => (Way::Got, Way::Sent),
        };
        if b.deprecated && !a.deprecated {
            let what = "The operation is deprecated now".into();
            self.add(Effect::Fits, true, what, "It works as before.", at);
        }
        if let (Some(x), Some(y)) = (&a.id, &b.id)
            && x != y
        {
            let what = format!("Its `operationId` is `{y}`, not `{x}`");
            let why = "Generated clients name their functions after it.";
            self.add(Effect::MayBreak, false, what, why, at);
        }
        if self.both_know(Unknown::Parameters) {
            self.parameters(a, b, sent);
        }
        if self.both_know(Unknown::Bodies) {
            self.body(a, b, sent);
        }
        if self.both_know(Unknown::Answers) {
            self.answers(a, b, got);
        }
        if self.both_know(Unknown::SignIn) {
            self.together = true;
            self.sign_in(a, b);
            self.together = false;
        }
    }

    fn parameters(&mut self, a: &Operation, b: &Operation, way: Way) {
        let key = |p: &Parameter| match p.within {
            // Headers have no upper and lower case, and the names in a
            // path are not seen by callers.
            ParameterPlace::Header => p.name.to_ascii_lowercase(),
            _ => p.name.clone(),
        };
        let path = |o: &'_ Operation| -> Vec<Parameter> {
            let names = o.path.split('{').skip(1).filter_map(|s| s.split_once('}'));
            let found = names.filter_map(|(name, _)| {
                let mut all = o.parameters.iter();
                all.find(|p| p.within == ParameterPlace::Path && p.name == name)
            });
            found.cloned().collect()
        };
        for (p, q) in path(a).iter().zip(&path(b)) {
            self.parameter(p, q, way);
        }
        let others = |o: &Operation| -> Vec<Parameter> {
            let all = o.parameters.iter();
            all.filter(|p| p.within != ParameterPlace::Path)
                .cloned()
                .collect()
        };
        let (old, new) = (others(a), others(b));
        for p in &old {
            let twin = new
                .iter()
                .find(|q| q.within == p.within && key(q) == key(p));
            match twin {
                Some(q) => self.parameter(p, q, way),
                None => {
                    let what = format!("The {} parameter `{}` is gone", p.within.label(), p.name);
                    let why = "An API may refuse what it does not know, or pass over it, and then the answer is another one.";
                    self.add(Effect::MayBreak, false, what, why, (&p.place, &None));
                }
            }
        }
        for q in &new {
            if old.iter().any(|p| q.within == p.within && key(q) == key(p)) {
                continue;
            }
            let name = format!("{} parameter `{}`", q.within.label(), q.name);
            let at = (&None, &q.place);
            match q.required {
                true => {
                    let what = format!("The {name} is new and required");
                    self.add(
                        Effect::Breaks,
                        true,
                        what,
                        "Callers do not send it yet.",
                        at,
                    );
                }
                false => {
                    let what = format!("The {name} is new");
                    self.add(Effect::Fits, true, what, "It can be left out.", at);
                }
            }
        }
    }

    fn parameter(&mut self, p: &Parameter, q: &Parameter, way: Way) {
        let name = format!("{} parameter `{}`", q.within.label(), q.name);
        let at = (&p.place, &q.place);
        match (p.required, q.required) {
            (false, true) => {
                let what = format!("The {name} is required now");
                self.add(
                    Effect::Breaks,
                    true,
                    what,
                    "Callers could leave it out.",
                    at,
                );
            }
            (true, false) => {
                let what = format!("The {name} is no longer required");
                self.add(
                    Effect::Fits,
                    true,
                    what,
                    "Callers can go on sending it.",
                    at,
                );
            }
            _ => {}
        }
        if let (Some(a), Some(b)) = (&p.schema, &q.schema) {
            self.schema(a, b, way, &name, at, 0);
        }
    }

    fn body(&mut self, a: &Operation, b: &Operation, way: Way) {
        match (&a.body, &b.body) {
            (None, None) => {}
            (None, Some(body)) => {
                let (effect, what, why) = match body.required {
                    true => (
                        Effect::Breaks,
                        "A body is required now",
                        "Callers do not send one yet.",
                    ),
                    false => (
                        Effect::Fits,
                        "It can have a body now",
                        "It can be left out.",
                    ),
                };
                self.add(effect, true, what.into(), why, (&a.place, &body.place));
            }
            (Some(body), None) => {
                let why = "An API may refuse a body that it does not expect, or pass over it.";
                let what = "It has no body any more".into();
                self.add(Effect::MayBreak, false, what, why, (&body.place, &b.place));
            }
            (Some(x), Some(y)) => {
                let at = (&x.place, &y.place);
                if y.required && !x.required {
                    let what = "The body is required now".into();
                    self.add(
                        Effect::Breaks,
                        true,
                        what,
                        "Callers could leave it out.",
                        at,
                    );
                } else if x.required && !y.required {
                    let what = "The body is no longer required".into();
                    self.add(
                        Effect::Fits,
                        true,
                        what,
                        "Callers can go on sending it.",
                        at,
                    );
                }
                self.content(&x.content, &y.content, way, "body", at);
            }
        }
    }

    fn content(&mut self, a: &[Media], b: &[Media], way: Way, whose: &str, at: Places<'_>) {
        for m in a {
            let Some(n) = b.iter().find(|n| n.kind.eq_ignore_ascii_case(&m.kind)) else {
                let what = format!("The {whose} can no longer be `{}`", m.kind);
                let why = match way {
                    Way::Sent => "Callers that send it are refused.",
                    Way::Got => "Callers that read it get something else.",
                };
                self.add(Effect::Breaks, true, what, why, at);
                continue;
            };
            if let (Some(x), Some(y)) = (&m.schema, &n.schema) {
                self.schema(x, y, way, whose, at, 0);
            }
        }
        for n in b {
            if !a.iter().any(|m| m.kind.eq_ignore_ascii_case(&n.kind)) && !a.is_empty() {
                let what = format!("The {whose} can be `{}` too", n.kind);
                self.add(Effect::Fits, true, what, "The other kinds stay.", at);
            }
        }
    }

    fn answers(&mut self, a: &Operation, b: &Operation, way: Way) {
        let good = |status: &str| status.starts_with(['2', '3']);
        for x in &a.answers {
            let Some(y) = b
                .answers
                .iter()
                .find(|y| y.status.eq_ignore_ascii_case(&x.status))
            else {
                let what = format!("The answer {} is gone", x.status);
                let at = (&x.place, &b.place);
                match good(&x.status) {
                    true => {
                        let why = "Callers that wait for it get another one.";
                        self.add(Effect::Breaks, true, what, why, at);
                    }
                    false => {
                        let why = "Callers that handle this mistake may meet another one.";
                        self.add(Effect::MayBreak, false, what, why, at);
                    }
                }
                continue;
            };
            self.answer(x, y, way);
        }
        for y in &b.answers {
            if a.answers
                .iter()
                .any(|x| x.status.eq_ignore_ascii_case(&y.status))
            {
                continue;
            }
            let what = format!("The answer {} is new", y.status);
            let why = "Callers do not expect it yet.";
            self.add(Effect::MayBreak, false, what, why, (&a.place, &y.place));
        }
    }

    fn answer(&mut self, x: &Answer, y: &Answer, way: Way) {
        let at = (&x.place, &y.place);
        let whose = format!("answer {}", y.status);
        if !x.content.is_empty() && y.content.is_empty() {
            let what = format!("The {whose} holds nothing any more");
            self.add(Effect::Breaks, true, what, "Callers read what it held.", at);
        } else {
            self.content(&x.content, &y.content, way, &whose, at);
        }
        for h in &x.headers {
            let twin = y
                .headers
                .iter()
                .find(|g| g.name.eq_ignore_ascii_case(&h.name));
            match twin {
                Some(g) => {
                    if let (Some(s), Some(t)) = (&h.schema, &g.schema) {
                        let whose = format!("header `{}` of the {whose}", g.name);
                        self.schema(s, t, way, &whose, (&h.place, &g.place), 0);
                    }
                }
                None => {
                    let what = format!("The {whose} has no header `{}` any more", h.name);
                    let why = "Callers that read it do not find it.";
                    self.add(Effect::MayBreak, false, what, why, (&h.place, &y.place));
                }
            }
        }
    }

    fn sign_in(&mut self, a: &Operation, b: &Operation) {
        // Without a word about it, no sign-in is asked for.
        let open = vec![Vec::new()];
        let ways = |o: &Operation| match &o.sign_in {
            Some(w) if !w.is_empty() => w.clone(),
            _ => open.clone(),
        };
        let (old, new) = (ways(a), ways(b));
        let enough = |has: &[(String, Vec<String>)], asked: &[(String, Vec<String>)]| {
            asked.iter().all(|(name, scopes)| {
                let mine = has.iter().find(|(n, _)| n == name);
                mine.is_some_and(|(_, own)| scopes.iter().all(|s| own.contains(s)))
            })
        };
        let said = |way: &[(String, Vec<String>)]| -> String {
            let one = |(name, scopes): &(String, Vec<String>)| match scopes.is_empty() {
                true => format!("`{name}`"),
                false => format!("`{name}` ({})", scopes.join(", ")),
            };
            match way.is_empty() {
                true => "no sign-in".into(),
                false => way.iter().map(one).collect::<Vec<_>>().join(" and "),
            }
        };
        let at = (&a.place, &b.place);
        for way in &old {
            if !new.iter().any(|n| enough(way, n)) {
                let asked: Vec<String> = new.iter().map(|w| said(w)).collect();
                let what = format!("It asks for {} now", asked.join(", or "));
                let why = format!("Callers with {} are refused.", said(way));
                self.add(Effect::Breaks, true, what, &why, at);
            }
        }
        if old.iter().all(|w| new.iter().any(|n| enough(w, n)))
            && !new.iter().all(|w| old.iter().any(|o| enough(w, o)))
        {
            let asked: Vec<String> = new.iter().map(|w| said(w)).collect();
            let what = format!("{} is enough now", asked.join(", or "));
            self.add(
                Effect::Fits,
                true,
                what,
                "What callers use stays enough.",
                at,
            );
        }
    }

    /// Compare what `whose` may be. Two named schemas are only noted.
    fn schema(
        &mut self,
        a: &'_ Schema,
        b: &'_ Schema,
        way: Way,
        whose: &str,
        at: Places<'_>,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            self.cut = true;
            return;
        }
        if let (Some(x), Some(y)) = (&a.named, &b.named) {
            let pair = (x.clone(), y.clone(), way);
            let placed = |api: &Api, s: &Schema| api.resolve(s).is_some_and(|s| s.place.is_some());
            if placed(self.old, a) && placed(self.new, b) {
                let fresh = self.parts.len();
                let at = *self.pairs.entry(pair.clone()).or_insert(fresh);
                if at == fresh {
                    self.parts.push(None);
                    self.named.push(pair);
                }
                self.part.next.push(at);
                return;
            }
            if !self.seen.insert(pair) {
                return;
            }
        }
        self.inside(a, b, way, whose, at, depth);
    }

    fn inside(
        &mut self,
        a: &'_ Schema,
        b: &'_ Schema,
        way: Way,
        whose: &str,
        at: Places<'_>,
        depth: usize,
    ) {
        let (old, new) = (self.old, self.new);
        let (mut x, mut y) = (Flat::default(), Flat::default());
        flatten(old, a, 0, &mut x);
        flatten(new, b, 0, &mut y);
        // A named schema has a better place than what uses it, and is the
        // same one in all that do.
        let place =
            |api: &Api, s: &Schema| s.named.as_ref().and_then(|_| api.resolve(s)?.place.clone());
        let (p, q) = (place(old, a), place(new, b));
        let at = (
            if p.is_some() { &p } else { at.0 },
            if q.is_some() { &q } else { at.1 },
        );
        let whose = match (&p, &q, &b.named) {
            (Some(_), Some(_), Some(name)) => format!("schema `{name}`"),
            _ => whose.to_owned(),
        };
        let whose = whose.as_str();
        if y.never && !x.never {
            let what = format!("The {whose} allows nothing any more");
            self.add(Effect::Breaks, true, what, "No value fits.", at);
            return;
        }
        if !self.types(&x, &y, way, whose, at) {
            return;
        }
        self.values(&x, &y, way, whose, at);
        if let (Some(f), Some(g)) = (x.format, y.format)
            && f != g
        {
            let what = format!("The format of the {whose} is `{g}`, not `{f}`");
            let why = "Values are written in another way.";
            self.add(Effect::MayBreak, false, what, why, at);
        }
        self.limits(&x, &y, way, whose, at);
        self.properties(&x, &y, way, whose, at, depth);
        if let (Some(i), Some(j)) = (x.items, y.items) {
            self.schema(i, j, way, &format!("items of the {whose}"), at, depth + 1);
        }
        if let (Some(i), Some(j)) = (x.others, y.others) {
            let whose = format!("other members of the {whose}");
            self.schema(i, j, way, &whose, at, depth + 1);
        }
        self.branches(&x, &y, way, whose, at, depth);
    }

    /// `false` when the types have nothing in common, and the rest needs
    /// no comparison.
    fn types(&mut self, x: &Flat<'_>, y: &Flat<'_>, way: Way, whose: &str, at: Places<'_>) -> bool {
        let (wide, narrow) = match way {
            // What was allowed before must still be.
            Way::Sent => (&y.types, &x.types),
            Way::Got => (&x.types, &y.types),
        };
        let said = |t: &Option<BTreeSet<&str>>| match t {
            None => "anything".to_owned(),
            Some(t) => t.iter().copied().collect::<Vec<_>>().join(" or "),
        };
        if x.types == y.types {
            return true;
        }
        let what = format!("The {whose} is {}, not {}", said(&y.types), said(&x.types));
        // Branches say their types themselves.
        let sure = x.branches.is_empty() && y.branches.is_empty();
        let covered = |t: &str, wide: &BTreeSet<&str>| {
            wide.contains(t) || t == "integer" && wide.contains("number")
        };
        let fits = match (wide, narrow) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(w), Some(n)) => n.iter().all(|t| covered(t, w)),
        };
        if fits {
            let why = match way {
                Way::Sent => "What callers send still fits.",
                Way::Got => "Callers read it as before.",
            };
            self.add(Effect::Fits, sure, what, why, at);
        } else {
            let why = match way {
                Way::Sent => "What callers send may not fit any more.",
                Way::Got => "Callers may get what they cannot read.",
            };
            let effect = match sure && x.types.is_some() && y.types.is_some() {
                true => Effect::Breaks,
                false => Effect::MayBreak,
            };
            self.add(effect, effect == Effect::Breaks, what, why, at);
        }
        match (&x.types, &y.types) {
            (Some(a), Some(b)) => a.intersection(b).any(|t| *t != "null"),
            _ => true,
        }
    }

    fn values(&mut self, x: &Flat<'_>, y: &Flat<'_>, way: Way, whose: &str, at: Places<'_>) {
        if x.values.is_empty() && y.values.is_empty() {
            return;
        }
        let said = |all: &[&Node]| {
            let all: Vec<String> = all
                .iter()
                .take(8)
                .map(|n| format!("`{}`", json(n)))
                .collect();
            all.join(", ")
        };
        if x.values.is_empty() {
            let what = format!("The {whose} can only be {} now", said(&y.values));
            let (effect, why) = match way {
                Way::Sent => (Effect::Breaks, "Callers could send other values."),
                Way::Got => (Effect::Fits, "Callers read it as before."),
            };
            return self.add(effect, true, what, why, at);
        }
        if y.values.is_empty() {
            let what = format!("The {whose} can be any value now");
            let (effect, why) = match way {
                Way::Sent => (Effect::Fits, "What callers send still fits."),
                Way::Got => (Effect::MayBreak, "Callers may get values they do not know."),
            };
            return self.add(effect, effect == Effect::Fits, what, why, at);
        }
        let gone = missing(&x.values, &y.values);
        if !gone.is_empty() {
            let what = format!("The {whose} can no longer be {}", said(&gone));
            let (effect, why) = match way {
                Way::Sent => (Effect::Breaks, "Callers that send it are refused."),
                Way::Got => (Effect::Fits, "Callers only read what they know."),
            };
            self.add(effect, true, what, why, at);
        }
        let new = missing(&y.values, &x.values);
        if !new.is_empty() {
            let what = format!("The {whose} can be {} too", said(&new));
            let (effect, why) = match way {
                Way::Sent => (Effect::Fits, "What callers send still fits."),
                Way::Got => (Effect::MayBreak, "Callers may not know the value."),
            };
            self.add(effect, effect == Effect::Fits, what, why, at);
        }
    }

    fn limits(&mut self, x: &Flat<'_>, y: &Flat<'_>, way: Way, whose: &str, at: Places<'_>) {
        let keys: BTreeSet<&str> = x.limits.keys().chain(y.limits.keys()).copied().collect();
        for key in keys {
            let (a, b) = (x.limits.get(key).copied(), y.limits.get(key).copied());
            let equal = match (a, b) {
                (Some(a), Some(b)) => same_number(a, b),
                _ => false,
            };
            if equal || (a.is_none() && b == Some("false")) || (b.is_none() && a == Some("false")) {
                continue;
            }
            let number = |v: Option<&str>| v.and_then(|v| v.parse::<f64>().ok());
            let lower = key.starts_with("min") || key == "exclusiveMinimum";
            let upper = key.starts_with("max") || key == "exclusiveMaximum";
            // Whether fewer values fit than before. `None`: that is open.
            let narrower = match (a, b) {
                (None, Some(_)) => Some(true),
                (Some(_), None) => Some(false),
                _ => match (number(a), number(b)) {
                    (Some(a), Some(b)) if lower => Some(b > a),
                    (Some(a), Some(b)) if upper => Some(b < a),
                    _ => None,
                },
            };
            let said = |v: Option<&str>| v.map_or("not set".to_owned(), |v| format!("`{v}`"));
            let what = format!("`{key}` of the {whose} is {}, not {}", said(b), said(a));
            let (effect, why) = match (narrower, way) {
                (None, _) => (Effect::MayBreak, "Whether the same values fit is open."),
                (Some(true), Way::Sent) => {
                    (Effect::Breaks, "Values that fitted before are refused.")
                }
                (Some(false), Way::Sent) => (Effect::Fits, "What callers send still fits."),
                (Some(true), Way::Got) => (Effect::Fits, "Callers read it as before."),
                (Some(false), Way::Got) => (
                    Effect::MayBreak,
                    "Callers may get values they do not expect.",
                ),
            };
            self.add(
                effect,
                narrower.is_some() && effect != Effect::MayBreak,
                what,
                why,
                at,
            );
        }
    }

    fn properties(
        &mut self,
        x: &Flat<'_>,
        y: &Flat<'_>,
        way: Way,
        whose: &str,
        at: Places<'_>,
        depth: usize,
    ) {
        for (name, (required, schema)) in &x.properties {
            let Some((now, other)) = y.properties.get(name) else {
                let what = format!("The property `{name}` of the {whose} is gone");
                let (effect, certain, why) = match way {
                    Way::Sent if y.refused => (
                        Effect::Breaks,
                        true,
                        "Other members are refused, so callers that send it are.",
                    ),
                    Way::Sent => (
                        Effect::MayBreak,
                        false,
                        "The API may pass over it, and what callers wanted with it does not happen.",
                    ),
                    Way::Got if *required => (
                        Effect::Breaks,
                        true,
                        "It was always there, and callers may read it.",
                    ),
                    Way::Got => (
                        Effect::MayBreak,
                        false,
                        "Callers may read it when it is there.",
                    ),
                };
                self.add(effect, certain, what, why, at);
                continue;
            };
            let what = match (required, now) {
                (false, true) => format!("The property `{name}` of the {whose} is required now"),
                (true, false) => {
                    format!("The property `{name}` of the {whose} is no longer required")
                }
                _ => String::new(),
            };
            if !what.is_empty() {
                let (effect, why) = match (way, now) {
                    (Way::Sent, true) => (Effect::Breaks, "Callers could leave it out."),
                    (Way::Sent, false) => (Effect::Fits, "Callers can go on sending it."),
                    (Way::Got, true) => (Effect::Fits, "It is always there now."),
                    (Way::Got, false) => (Effect::Breaks, "Callers could rely on it."),
                };
                self.add(effect, true, what, why, at);
            }
            let whose = format!("property `{name}` of the {whose}");
            self.schema(schema, other, way, &whose, at, depth + 1);
        }
        for (name, (required, _)) in &y.properties {
            if x.properties.contains_key(name) {
                continue;
            }
            let (effect, certain, more, why) = match (way, required) {
                (Way::Sent, true) => (
                    Effect::Breaks,
                    true,
                    " and required",
                    "Callers do not send it yet.",
                ),
                (Way::Sent, false) => (Effect::Fits, true, "", "It can be left out."),
                (Way::Got, _) if x.refused => (
                    Effect::MayBreak,
                    false,
                    "",
                    "Other members were ruled out before, so strict callers may refuse it.",
                ),
                (Way::Got, _) => (Effect::Fits, true, "", "Callers can pass over it."),
            };
            let what = format!("The property `{name}` of the {whose} is new{more}");
            self.add(effect, certain, what, why, at);
        }
        if y.refused && !x.refused && way == Way::Sent && !y.properties.is_empty() {
            let what = format!("The {whose} allows no other members now");
            let why = "Callers that send more than is described are refused.";
            self.add(Effect::MayBreak, false, what, why, at);
        }
    }

    /// `anyOf` and `oneOf`, by the names of what they list. What has no
    /// name is compared in the order it stands in when the number is the
    /// same.
    fn branches(
        &mut self,
        x: &Flat<'_>,
        y: &Flat<'_>,
        way: Way,
        whose: &str,
        at: Places<'_>,
        depth: usize,
    ) {
        if x.branches.is_empty() && y.branches.is_empty() {
            return;
        }
        let named = |f: &Flat<'_>| -> BTreeSet<String> {
            f.branches.iter().filter_map(|b| b.named.clone()).collect()
        };
        let (a, b) = (named(x), named(y));
        let gone: Vec<&String> = a.difference(&b).collect();
        let new: Vec<&String> = b.difference(&a).collect();
        let all_named = a.len() == x.branches.len() && b.len() == y.branches.len();
        if all_named && !a.is_empty() && !b.is_empty() {
            if !gone.is_empty() {
                let what = format!("The {whose} can no longer be {}", names(gone));
                let (effect, why) = match way {
                    Way::Sent => (Effect::Breaks, "Callers that send it are refused."),
                    Way::Got => (Effect::Fits, "Callers only read what they know."),
                };
                self.add(effect, true, what, why, at);
            }
            if !new.is_empty() {
                let what = format!("The {whose} can be {} too", names(new));
                let (effect, why) = match way {
                    Way::Sent => (Effect::Fits, "What callers send still fits."),
                    Way::Got => (Effect::MayBreak, "Callers may not know it."),
                };
                self.add(effect, effect == Effect::Fits, what, why, at);
            }
            for i in &x.branches {
                if let Some(j) = y.branches.iter().find(|j| j.named == i.named) {
                    self.schema(i, j, way, whose, at, depth + 1);
                }
            }
        } else if x.branches.len() == y.branches.len() {
            for (n, (i, j)) in x.branches.iter().zip(&y.branches).enumerate() {
                let whose = format!("choice {} of the {whose}", n + 1);
                self.schema(i, j, way, &whose, at, depth + 1);
            }
        } else {
            let what = format!(
                "The {whose} has {} choices, not {}",
                y.branches.len(),
                x.branches.len()
            );
            let why = "Which choice became which is not known.";
            self.add(Effect::MayBreak, false, what, why, at);
        }
    }
}
