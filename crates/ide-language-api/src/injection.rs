//! What framework facts say about dependency injection (P4E-061): what is
//! registered, who asks for what, and how a framework brings the two
//! together.
//!
//! A module reads registrations and questions from syntax, one file at a
//! time. It also says by which rules its framework matches them
//! ([`InjectionRules`]), because a scope means something else in .NET than
//! in Spring. Whoever shows injection uses these rules and has none of its
//! own. Nothing is started: no container is built and nothing is resolved
//! by the framework itself.

/// How long an instance is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lifetime {
    /// One for the application.
    Application,
    /// One for a request or another scope.
    Scope,
    /// A new one each time.
    Each,
}

/// What a fact says about injection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wiring {
    /// Something is registered.
    Provides(Provided),
    /// Something asks for a service.
    Asks(Asked),
    /// More may be registered here than can be read.
    Unread(Unread),
}

/// A place that may register what cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Unread {
    /// In words (`Scan looks for services in an assembly`).
    pub what: String,
    /// The types that it names, as [`type_key`] has them: what it
    /// registers has to do with them. Empty when it can be anything.
    pub of: Vec<String>,
}

impl Unread {
    /// Something that may register anything.
    pub fn anything(what: String) -> Self {
        Self {
            what,
            of: Vec::new(),
        }
    }

    /// Whether what it registers may answer a question for `service`.
    pub fn may_have(&self, service: &str) -> bool {
        let names = |key: &str| -> Vec<String> {
            let all = key.split(['<', '>', ',']).filter(|n| !n.is_empty());
            all.map(str::to_owned).collect()
        };
        let asked = names(service);
        self.of.is_empty()
            || self
                .of
                .iter()
                .flat_map(|t| names(t))
                .any(|n| asked.contains(&n))
    }
}

/// A registration.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Provided {
    /// What is asked for to get it, as [`type_key`] has it. More than one
    /// when it answers to its interfaces as well.
    pub services: Vec<String>,
    /// The type that answers, when it is written. A factory has none.
    pub implementation: Option<String>,
    pub lifetime: Option<Lifetime>,
    /// The framework's word for it (`Scoped`, `prototype`).
    pub lifetime_name: String,
    /// The key or name that it is registered under.
    pub key: Option<String>,
    /// When it counts, as written (`@Profile("dev")`, `only if none is
    /// registered yet`). It is not worked out.
    pub condition: Option<String>,
    /// Only counts when nothing else is registered.
    pub only_if_none: bool,
    /// Chosen before others.
    pub primary: bool,
}

/// A question for a service.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Asked {
    /// Who asks: a type, a function or an endpoint.
    pub consumer: String,
    /// What for, as [`type_key`] has it.
    pub service: String,
    pub key: Option<String>,
    /// The parameter or field. Some frameworks choose by it.
    pub name: String,
    /// It can do without.
    pub optional: bool,
    /// It asks for all that are registered.
    pub many: bool,
    /// It asks later, through a provider or a factory, which also ends a
    /// cycle.
    pub later: bool,
    pub counts: Counts,
}

/// Whether a question is one for the framework. One file does not always
/// tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Counts {
    /// It is.
    #[default]
    Always,
    /// It is when the consumer is registered: any class has constructors.
    IfConsumerIsProvided,
    /// It is when the service is registered: else the parameter is filled
    /// from the request.
    IfServiceIsProvided,
}

/// How a framework matches questions with registrations.
#[derive(Debug, PartialEq, Eq)]
pub struct InjectionRules {
    /// The rules' owner in names of problems (`dotnet`).
    pub id: &'static str,
    /// Of several registrations the last one answers. Otherwise it is a
    /// mistake, unless one is primary or has the name that is asked for.
    pub last_wins: bool,
    /// What is asked for and is itself a class or function answers without
    /// a registration.
    pub answers_itself: bool,
    /// One for the application must not hold one for a scope.
    pub holding_shorter_fails: bool,
    /// A cycle through constructors fails.
    pub cycles_fail: bool,
    /// Something declared in the project and not registered fails.
    pub absence_fails: bool,
    /// What the framework registers itself, by simple name.
    pub own: &'static [&'static str],
}

impl InjectionRules {
    pub fn is_own(&self, service: &str) -> bool {
        let simple = service.split('<').next().unwrap_or(service);
        self.own.contains(&simple)
    }
}

/// A type as it is compared: without spaces, namespaces and `?`, with its
/// type arguments (`App.IRepo<App.Order>?` is `IRepo<Order>`).
pub fn type_key(written: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    for c in written.chars() {
        match c {
            '.' | ':' => out.truncate(from),
            '<' | '>' | ',' => {
                out.push(c);
                from = out.len();
            }
            '?' => {}
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

/// The types of a list, as in `A,B<C,D>`.
pub fn split_arguments(list: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0usize;
    for c in list.chars() {
        match c {
            ',' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out.retain(|t| !t.is_empty());
    out
}

/// The form of a type without its arguments, as an open registration has
/// it (`IRepo<Order>` and `IRepo<>` are both `IRepo<>`).
pub fn open_key(key: &str) -> Option<String> {
    let (name, rest) = key.split_once('<')?;
    let mut depth = 0;
    let mut commas = 0;
    for c in rest.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    Some(format!("{name}<{}>", ",".repeat(commas)))
}

/// Which of the facts count, now that all files are read ([`Counts`]).
pub fn settled<'a>(all: impl Iterator<Item = &'a Wiring> + Clone) -> Vec<bool> {
    let mut services = std::collections::HashSet::new();
    let mut made = std::collections::HashSet::new();
    for w in all.clone() {
        if let Wiring::Provides(p) = w {
            services.extend(p.services.iter().cloned());
            let named = p.implementation.as_ref().or(p.services.first());
            made.extend(named.map(|n| n.split('<').next().unwrap_or(n).to_owned()));
        }
    }
    let known = |service: &str| {
        services.contains(service) || open_key(service).is_some_and(|o| services.contains(&o))
    };
    all.map(|w| match w {
        Wiring::Asks(a) => match a.counts {
            Counts::Always => true,
            Counts::IfConsumerIsProvided => made.contains(&a.consumer),
            Counts::IfServiceIsProvided => known(&a.service),
        },
        Wiring::Provides(_) | Wiring::Unread(_) => true,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_compared_without_what_does_not_matter() {
        assert_eq!(type_key("global::App.IRepo< App.Order >?"), "IRepo<Order>");
        assert_eq!(type_key("IMap<A.B, C.D<E.F>>"), "IMap<B,D<F>>");
        assert_eq!(open_key("IMap<B,D<F,G>>").as_deref(), Some("IMap<,>"));
        assert_eq!(open_key("IRepo<>").as_deref(), Some("IRepo<>"));
        assert_eq!(open_key("IRepo"), None);
        assert_eq!(split_arguments("A,B<C,D>,,E"), ["A", "B<C,D>", "E"]);
    }

    #[test]
    fn a_question_counts_once_the_rest_is_known() {
        let provides = |service: &str, by: &str| {
            Wiring::Provides(Provided {
                services: vec![service.into()],
                implementation: Some(by.into()),
                ..Provided::default()
            })
        };
        let asks = |consumer: &str, service: &str, counts| {
            Wiring::Asks(Asked {
                consumer: consumer.into(),
                service: service.into(),
                counts,
                ..Asked::default()
            })
        };
        let all = [
            provides("IRepo<>", "Repo<>"),
            asks("Repo", "Db", Counts::IfConsumerIsProvided),
            asks("Dto", "Db", Counts::IfConsumerIsProvided),
            asks("GET /a", "IRepo<Order>", Counts::IfServiceIsProvided),
            asks("GET /a", "OrderBody", Counts::IfServiceIsProvided),
            asks("Page", "Anything", Counts::Always),
        ];
        assert_eq!(settled(all.iter()), [true, true, false, true, false, true]);
    }
}
