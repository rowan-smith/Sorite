//! Dependency Injection (P4E-061): brings together what is
//! registered and who asks for it.
//!
//! The facts come from framework support in the language extensions, read
//! from the source by the framework's conventions. The rules by which a
//! framework matches them come with them
//! ([`ide_language_api::injection::InjectionRules`]). Here are functions
//! over both. No container is built, and what only the running program
//! knows is called unknown.

use std::collections::{HashMap, HashSet};

use ide_contracts::graph::{Basis, Edge, Graph, Node, NodeKind, Relation};
use ide_language_api::injection::{
    Asked, InjectionRules, Lifetime, Provided, Unread, Wiring, open_key,
};

/// A fact about injection, and what the host knows of it.
#[derive(Debug, Clone, Copy)]
pub struct Found<'a> {
    /// What the host calls the fact.
    pub fact: usize,
    /// The part of the project it was read in, such as a .NET project.
    pub unit: Option<usize>,
    pub rules: &'static InjectionRules,
    pub wiring: &'a Wiring,
    /// The file that declares the one that answers or asks, when it is in
    /// the project. Two parts may have types with the same name.
    pub home: Option<&'a str>,
    /// The file that declares what is asked for, when it is in the project.
    pub declared_in: Option<&'a str>,
    /// Where it stands: an order of files, and the line in it.
    pub at: (usize, u32),
}

/// Something that answers, asks, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub rules: &'static InjectionRules,
    /// Indexes into [`Injection::registrations`].
    pub registered: Vec<usize>,
    /// Indexes into [`Injection::asks`]: what it asks for.
    pub asks: Vec<usize>,
    /// And who asks for it.
    pub asked_by: Vec<usize>,
}

/// A registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub fact: usize,
    pub item: usize,
    pub unit: Option<usize>,
    pub provided: Provided,
    at: (usize, u32),
}

/// What answers a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// This registration.
    One(usize),
    /// Each of them, as asked.
    All(Vec<usize>),
    /// One of them. Which one cannot be told from the source, or is a
    /// mistake.
    Several(Vec<usize>),
    /// The thing itself, without a registration.
    Itself(usize),
    /// The framework has it.
    Framework,
    /// Nothing was found.
    Nothing,
}

/// A question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub fact: usize,
    /// Who asks.
    pub item: usize,
    pub asked: Asked,
    pub answer: Answer,
    pub declared: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProblemKind {
    Missing,
    Several,
    HeldTooLong,
    Cycle,
}

impl ProblemKind {
    /// Its name in lists of problems.
    pub fn id(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Several => "several",
            Self::HeldTooLong => "held-too-long",
            Self::Cycle => "cycle",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub message: String,
    /// The questions it is about.
    pub asks: Vec<usize>,
}

/// What is known of injection in a project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Injection {
    pub items: Vec<Item>,
    pub registrations: Vec<Registration>,
    pub asks: Vec<Ask>,
    pub problems: Vec<Problem>,
    /// What could not be read, in words.
    pub gaps: Vec<String>,
}

fn simple(name: &str) -> &str {
    name.split('<').next().unwrap_or(name)
}

/// Finds items by name, or makes them.
#[derive(Default)]
struct Names {
    by: HashMap<(&'static str, String, String), usize>,
}

impl Names {
    fn item(&mut self, items: &mut Vec<Item>, f: &Found<'_>, name: &str) -> usize {
        // Without a file the part of the project tells two apart.
        let home = match (f.home, f.unit) {
            (Some(home), _) => home.to_owned(),
            (None, Some(unit)) => format!("\u{0}{unit}"),
            (None, None) => String::new(),
        };
        let key = (f.rules.id, home, simple(name).to_owned());
        *self.by.entry(key).or_insert_with(|| {
            items.push(Item {
                name: simple(name).to_owned(),
                rules: f.rules,
                registered: Vec::new(),
                asks: Vec::new(),
                asked_by: Vec::new(),
            });
            items.len() - 1
        })
    }
}

/// Bring `found` together. The facts of several frameworks may be mixed;
/// only those with the same rules meet.
pub fn bring_together(found: &[Found<'_>]) -> Injection {
    let mut out = Injection::default();
    let mut names = Names::default();
    let mut unread = Vec::new();
    // By framework and service. An open registration has the open form.
    let mut answers: HashMap<(&'static str, &str), Vec<usize>> = HashMap::new();
    for f in found {
        match f.wiring {
            Wiring::Provides(p) => {
                let Some(service) = p.services.first() else {
                    continue;
                };
                let name = p.implementation.as_ref().unwrap_or(service);
                let item = names.item(&mut out.items, f, name);
                let n = out.registrations.len();
                out.items[item].registered.push(n);
                for service in &p.services {
                    let of = answers.entry((f.rules.id, service)).or_default();
                    of.push(n);
                }
                out.registrations.push(Registration {
                    fact: f.fact,
                    item,
                    unit: f.unit,
                    provided: p.clone(),
                    at: f.at,
                });
            }
            Wiring::Unread(what) => {
                unread.push((f.rules.id, what));
                if what.of.is_empty() {
                    out.is_not_known(what);
                }
            }
            Wiring::Asks(_) => {}
        }
    }
    let registrations = &out.registrations;
    for f in found {
        let Wiring::Asks(asked) = f.wiring else {
            continue;
        };
        let item = names.item(&mut out.items, f, &asked.consumer);
        let of = |service: &str| answers.get(&(f.rules.id, service)).cloned();
        // The very type goes before an open registration of it.
        let all = of(&asked.service)
            .or_else(|| of(&open_key(&asked.service)?))
            .unwrap_or_default();
        let answer = match answer(f, asked, &all, registrations) {
            Some(answer) => answer,
            None if f.rules.answers_itself => {
                // A function that is depended on, by its name.
                let of = Found {
                    home: f.declared_in,
                    ..*f
                };
                Answer::Itself(names.item(&mut out.items, &of, &asked.service))
            }
            None if f.rules.is_own(&asked.service) => Answer::Framework,
            None => Answer::Nothing,
        };
        let n = out.asks.len();
        out.items[item].asks.push(n);
        for to in answered_by(&answer, registrations) {
            out.items[to].asked_by.push(n);
        }
        out.asks.push(Ask {
            fact: f.fact,
            item,
            asked: asked.clone(),
            answer,
            declared: f.declared_in.is_some(),
        });
    }
    // What is not found may be registered where it cannot be read. Say so
    // where that leaves a question open.
    let mut open = Vec::new();
    for ask in out.asks.iter().filter(|a| a.answer == Answer::Nothing) {
        let id = out.items[ask.item].rules.id;
        let of = unread.iter().filter(|(rules, _)| *rules == id);
        open.extend(
            of.filter(|(_, u)| u.may_have(&ask.asked.service))
                .map(|(_, u)| *u),
        );
    }
    for what in open {
        out.is_not_known(what);
    }
    let may_be = |rules: &InjectionRules, service: &str| {
        (unread.iter()).any(|(id, u)| *id == rules.id && u.may_have(service))
    };
    out.problems = problems(&out, &may_be);
    out
}

/// The items of an answer.
fn answered_by(answer: &Answer, registrations: &[Registration]) -> Vec<usize> {
    let mut items: Vec<usize> = match answer {
        Answer::One(r) => vec![registrations[*r].item],
        Answer::All(all) | Answer::Several(all) => {
            all.iter().map(|r| registrations[*r].item).collect()
        }
        Answer::Itself(item) => vec![*item],
        Answer::Framework | Answer::Nothing => Vec::new(),
    };
    items.sort_unstable();
    items.dedup();
    items
}

/// Which of `all`, the registrations of the service, answers.
fn answer(
    f: &Found<'_>,
    asked: &Asked,
    all: &[usize],
    registrations: &[Registration],
) -> Option<Answer> {
    let rules = f.rules;
    let of = |r: usize| &registrations[r];
    let key = |r: usize| of(r).provided.key.as_deref();
    // In .NET a key belongs to the service, and both have to have it or
    // none. In Spring it is the name of every bean.
    let fits = |r: &usize| match &asked.key {
        Some(k) => key(*r) == Some(k),
        None => !rules.last_wins || key(*r).is_none(),
    };
    let mut all: Vec<usize> = all.iter().copied().filter(fits).collect();
    // Each part of a project is a program of its own, if it registers.
    if all.iter().any(|r| of(*r).unit == f.unit) {
        all.retain(|r| of(*r).unit == f.unit);
    }
    if all.is_empty() {
        return None;
    }
    if asked.many {
        return Some(Answer::All(all));
    }
    // One that only counts when nothing else does gives way to one that
    // counts always.
    if (all.iter()).any(|r| of(*r).provided.condition.is_none()) {
        all.retain(|r| !of(*r).provided.only_if_none);
    }
    if let [one] = all[..] {
        return Some(Answer::One(one));
    }
    if rules.last_wins {
        // The last one, when one file has them all in order.
        let first = of(all[0]);
        let together = (all.iter()).all(|r| (of(*r).unit, of(*r).at.0) == (first.unit, first.at.0));
        let sure = all.iter().all(|r| of(*r).provided.condition.is_none());
        let last = all.iter().copied().max_by_key(|r| of(*r).at);
        return match last.filter(|_| together && sure) {
            Some(last) => Some(Answer::One(last)),
            None => Some(Answer::Several(all)),
        };
    }
    let only = |keep: &dyn Fn(usize) -> bool| {
        let mut kept = all.iter().copied().filter(|r| keep(*r));
        kept.next().filter(|_| kept.next().is_none())
    };
    let chosen =
        only(&|r| of(r).provided.primary).or_else(|| only(&|r| key(r) == Some(&asked.name)));
    Some(chosen.map_or(Answer::Several(all), Answer::One))
}

impl Injection {
    /// The items that answer a question.
    pub fn answered_by(&self, ask: usize) -> Vec<usize> {
        answered_by(&self.asks[ask].answer, &self.registrations)
    }

    /// Who uses what, as a graph: the nodes are the items, in their order.
    /// With `strict`, only what is made together with the one that asks.
    /// Beside it is the question that each relation comes from; several for
    /// the same are one relation.
    fn relations(&self, strict: bool) -> (Graph, Vec<usize>) {
        // A name that is there twice gets a number.
        let mut times: HashMap<&str, usize> = HashMap::new();
        let mut key = |name| {
            let n = times.entry(name).or_default();
            *n += 1;
            match *n {
                1 => name.to_owned(),
                n => format!("{name} #{n}"),
            }
        };
        let nodes = (self.items.iter())
            .map(|item| Node {
                key: key(item.name.as_str()),
                name: item.name.clone(),
                kind: match item.rules.answers_itself {
                    true => NodeKind::Function,
                    false => NodeKind::Type,
                },
                group: (item.registered.first())
                    .map(|r| self.registrations[*r].provided.lifetime_name.clone())
                    .filter(|g| !g.is_empty()),
                version: None,
            })
            .collect();
        let (mut edges, mut of) = (Vec::new(), Vec::new());
        let mut met = HashSet::new();
        for (n, ask) in self.asks.iter().enumerate() {
            let sure = !matches!(ask.answer, Answer::Several(_));
            if strict && (ask.asked.later || !sure) {
                continue;
            }
            let relation = match ask.asked.later || ask.asked.optional {
                true => Relation::Optional,
                false => Relation::Uses,
            };
            for to in self.answered_by(n) {
                if !met.insert((ask.item, to, relation)) {
                    continue;
                }
                of.push(n);
                edges.push(Edge {
                    from: ask.item,
                    to,
                    relation,
                    basis: Basis::Inferred,
                    asked: Some(ask.asked.service.clone()),
                });
            }
        }
        let graph = Graph {
            nodes,
            edges,
            gaps: self.gaps.clone(),
            cut: false,
        };
        (graph, of)
    }

    fn is_not_known(&mut self, what: &Unread) {
        let why = match what.of.is_empty() {
            true => format!("{}. What it registers is not known.", what.what),
            false => format!(
                "{}. Whether it registers {} is not known.",
                what.what,
                what.of.join(", ")
            ),
        };
        if !self.gaps.contains(&why) {
            self.gaps.push(why);
        }
    }

    /// Not all of the project was read, and `why`: nothing is called
    /// missing then.
    pub fn is_not_all(&mut self, why: String) {
        self.problems.retain(|p| p.kind != ProblemKind::Missing);
        self.gaps.push(why);
    }

    /// Who uses what, and the question that each relation comes from.
    pub fn graph(&self) -> (Graph, Vec<usize>) {
        self.relations(false)
    }

    /// The items with this name.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        (self.items.iter().enumerate())
            .filter(move |(_, i)| i.name == name)
            .map(|(n, _)| n)
    }

    /// The registrations of a service.
    pub fn of_service<'a>(&'a self, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        (self.registrations.iter().enumerate())
            .filter(move |(_, r)| r.provided.services.iter().any(|s| simple(s) == name))
            .map(|(n, _)| n)
    }
}

fn problems(all: &Injection, may_be: &dyn Fn(&InjectionRules, &str) -> bool) -> Vec<Problem> {
    let mut out = Vec::new();
    let name = |item: usize| all.items[item].name.as_str();
    for (n, ask) in all.asks.iter().enumerate() {
        let rules = all.items[ask.item].rules;
        let (who, what) = (name(ask.item), ask.asked.service.as_str());
        match &ask.answer {
            // What a part that cannot be read registers may be this.
            Answer::Nothing
                if rules.absence_fails
                    && ask.declared
                    && !ask.asked.optional
                    && !may_be(rules, what) =>
            {
                let key = ask.asked.key.as_ref();
                let key = key
                    .map(|k| format!(" with the key {k}"))
                    .unwrap_or_default();
                out.push(Problem {
                    kind: ProblemKind::Missing,
                    message: format!(
                        "{who} asks for {what}{key}, and no registration of it was found"
                    ),
                    asks: vec![n],
                });
            }
            Answer::Several(several) if !rules.last_wins => {
                let provided = |r: &usize| &all.registrations[*r].provided;
                // Conditions decide when the program starts.
                if several.iter().any(|r| provided(r).condition.is_some()) {
                    continue;
                }
                let names: Vec<&str> = (several.iter())
                    .map(|r| name(all.registrations[*r].item))
                    .collect();
                out.push(Problem {
                    kind: ProblemKind::Several,
                    message: format!(
                        "{who} asks for one {what}, and {} answer: {}",
                        names.len(),
                        names.join(", ")
                    ),
                    asks: vec![n],
                });
            }
            Answer::One(r) if rules.holding_shorter_fails && !ask.asked.later => {
                let held = &all.registrations[*r].provided;
                let holder = (all.items[ask.item].registered.iter())
                    .map(|r| &all.registrations[*r].provided)
                    .find(|p| p.lifetime == Some(Lifetime::Application));
                if let (Some(holder), Some(Lifetime::Scope)) = (holder, held.lifetime) {
                    out.push(Problem {
                        kind: ProblemKind::HeldTooLong,
                        message: format!(
                            "{who} is {} and holds {what}, which is {}",
                            holder.lifetime_name, held.lifetime_name
                        ),
                        asks: vec![n],
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// The graph to look for cycles in, and [`add_cycles`] what was found. The
/// host has the one function that finds them.
pub fn made_together(all: &Injection) -> Graph {
    all.relations(true).0
}

/// Add the cycles of [`made_together`] to the problems, for frameworks in
/// which a cycle fails.
pub fn add_cycles(all: &mut Injection, cycles: &[Vec<usize>]) {
    for cycle in cycles {
        let fails = |i: &usize| all.items.get(*i).is_some_and(|i| i.rules.cycles_fail);
        if !cycle.iter().all(fails) {
            continue;
        }
        let asks: Vec<usize> = (0..all.asks.len())
            .filter(|n| {
                let ask = &all.asks[*n];
                let within = |i: &usize| cycle.contains(i);
                within(&ask.item) && !ask.asked.later && all.answered_by(*n).iter().any(within)
            })
            .collect();
        let names: Vec<&str> = cycle.iter().map(|i| all.items[*i].name.as_str()).collect();
        let message = match names[..] {
            [one] => format!("{one} asks for itself"),
            _ => format!("{} ask for each other", names.join(", ")),
        };
        all.problems.push(Problem {
            kind: ProblemKind::Cycle,
            message,
            asks,
        });
    }
    all.problems.sort_by_key(|p| p.kind);
}
