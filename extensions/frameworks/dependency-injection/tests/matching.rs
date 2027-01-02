//! What answers a question, and what is a problem, by the rules of two
//! made-up frameworks: one where the last registration wins, as in .NET,
//! and one where several are a mistake, as in Spring.

use ide_injection::{Answer, Found, Injection, ProblemKind, add_cycles, bring_together};
use ide_language_api::injection::{Asked, InjectionRules, Lifetime, Provided, Unread, Wiring};

static LAST: InjectionRules = InjectionRules {
    id: "last",
    last_wins: true,
    answers_itself: false,
    holding_shorter_fails: true,
    cycles_fail: true,
    absence_fails: true,
    own: &["ILogger"],
};
static ONE: InjectionRules = InjectionRules {
    id: "one",
    last_wins: false,
    answers_itself: false,
    holding_shorter_fails: false,
    cycles_fail: true,
    absence_fails: false,
    own: &[],
};
static ITSELF: InjectionRules = InjectionRules {
    id: "itself",
    last_wins: false,
    answers_itself: true,
    holding_shorter_fails: false,
    cycles_fail: false,
    absence_fails: false,
    own: &[],
};

fn provides(service: &str, by: &str, lifetime: Lifetime) -> Provided {
    Provided {
        services: vec![service.into()],
        implementation: Some(by.into()),
        lifetime: Some(lifetime),
        lifetime_name: format!("{lifetime:?}"),
        ..Provided::default()
    }
}

fn asks(consumer: &str, service: &str) -> Asked {
    Asked {
        consumer: consumer.into(),
        service: service.into(),
        ..Asked::default()
    }
}

enum F {
    P(Provided),
    A(Asked),
}

fn all(rules: &'static InjectionRules, facts: Vec<F>) -> Injection {
    let wirings: Vec<Wiring> = (facts.into_iter())
        .map(|f| match f {
            F::P(p) => Wiring::Provides(p),
            F::A(a) => Wiring::Asks(a),
        })
        .collect();
    let found: Vec<Found<'_>> = (wirings.iter().enumerate())
        .map(|(n, wiring)| Found {
            fact: n,
            unit: None,
            rules,
            wiring,
            home: None,
            declared_in: Some("lib"),
            at: (0, n as u32),
        })
        .collect();
    bring_together(&found)
}

/// The names of what answers the first question.
fn answers(i: &Injection) -> Vec<&str> {
    let all = i.answered_by(0);
    all.iter().map(|n| i.items[*n].name.as_str()).collect()
}

fn kinds(i: &Injection) -> Vec<ProblemKind> {
    i.problems.iter().map(|p| p.kind).collect()
}

use F::{A, P};
use Lifetime::{Application, Each, Scope};

#[test]
fn the_last_registration_answers_and_all_answer_a_question_for_all() {
    let clocks = || {
        vec![
            P(provides("IClock", "Slow", Scope)),
            P(provides("IClock", "Fast", Scope)),
        ]
    };
    let mut facts = clocks();
    facts.push(A(asks("Page", "IClock")));
    assert_eq!(answers(&all(&LAST, facts)), ["Fast"]);

    let mut facts = clocks();
    facts.push(A(Asked {
        many: true,
        ..asks("Page", "IClock")
    }));
    assert_eq!(answers(&all(&LAST, facts)), ["Slow", "Fast"]);

    // One that is added only when there is none gives way, and two of
    // which a condition decides are both possible.
    let maybe = |by: &str| Provided {
        condition: Some("if none".into()),
        only_if_none: true,
        ..provides("IClock", by, Scope)
    };
    let facts = vec![
        P(provides("IClock", "Slow", Scope)),
        P(maybe("Spare")),
        A(asks("Page", "IClock")),
    ];
    assert_eq!(answers(&all(&LAST, facts)), ["Slow"]);
    let facts = vec![P(maybe("A")), P(maybe("B")), A(asks("Page", "IClock"))];
    let i = all(&LAST, facts);
    assert!(matches!(&i.asks[0].answer, Answer::Several(s) if s.len() == 2));
    assert!(i.problems.is_empty());
}

#[test]
fn keys_and_open_types_are_told_apart() {
    let keyed = |key: &str, by: &str| Provided {
        key: Some(key.into()),
        ..provides("IClock", by, Scope)
    };
    let facts = vec![
        P(keyed("fast", "Fast")),
        P(keyed("slow", "Slow")),
        A(Asked {
            key: Some("slow".into()),
            ..asks("Page", "IClock")
        }),
        A(asks("Other", "IClock")),
    ];
    let i = all(&LAST, facts);
    assert_eq!(answers(&i), ["Slow"]);
    assert_eq!(
        i.asks[1].answer,
        Answer::Nothing,
        "a key has to be asked for"
    );
    assert_eq!(kinds(&i), [ProblemKind::Missing]);
    assert_eq!(
        i.problems[0].message,
        "Other asks for IClock, and no registration of it was found"
    );

    let facts = vec![
        P(provides("IRepo<>", "Repo<>", Scope)),
        P(provides("IRepo<Order>", "Orders", Scope)),
        A(asks("Page", "IRepo<Order>")),
        A(asks("Page", "IRepo<Item>")),
        A(asks("Page", "IRepo<A,B>")),
    ];
    let i = all(&LAST, facts);
    assert_eq!(answers(&i), ["Orders"], "the very type goes first");
    assert_eq!(i.items[i.answered_by(1)[0]].name, "Repo");
    assert_eq!(i.asks[2].answer, Answer::Nothing);
}

#[test]
fn several_are_a_mistake_unless_one_is_chosen() {
    let two = |change: &dyn Fn(&mut Provided)| {
        let mut fast = Provided {
            key: Some("fast".into()),
            ..provides("Clock", "Fast", Application)
        };
        let slow = Provided {
            key: Some("slow".into()),
            ..provides("Clock", "Slow", Application)
        };
        change(&mut fast);
        vec![P(fast), P(slow)]
    };
    let ask = |name: &str, key: Option<&str>| {
        A(Asked {
            name: name.into(),
            key: key.map(str::to_owned),
            ..asks("Page", "Clock")
        })
    };
    let run = |mut facts: Vec<F>, ask: F| {
        facts.push(ask);
        all(&ONE, facts)
    };
    let i = run(two(&|_| {}), ask("clock", None));
    assert_eq!(kinds(&i), [ProblemKind::Several]);
    assert_eq!(
        i.problems[0].message,
        "Page asks for one Clock, and 2 answer: Fast, Slow"
    );
    assert_eq!(
        answers(&run(two(&|f| f.primary = true), ask("clock", None))),
        ["Fast"]
    );
    assert_eq!(answers(&run(two(&|_| {}), ask("slow", None))), ["Slow"]);
    assert_eq!(
        answers(&run(two(&|_| {}), ask("clock", Some("slow")))),
        ["Slow"]
    );
    // A condition decides when the program starts.
    let dev = two(&|f| f.condition = Some("@Profile(\"dev\")".into()));
    let i = run(dev, ask("clock", None));
    assert!(matches!(i.asks[0].answer, Answer::Several(_)) && i.problems.is_empty());
}

#[test]
fn what_lives_longer_must_not_hold_what_ends_earlier() {
    let facts = |holder, held, later| {
        vec![
            P(provides("Cache", "Cache", holder)),
            P(provides("Db", "Db", held)),
            A(Asked {
                later,
                ..asks("Cache", "Db")
            }),
        ]
    };
    let i = all(&LAST, facts(Application, Scope, false));
    assert_eq!(kinds(&i), [ProblemKind::HeldTooLong]);
    assert_eq!(
        i.problems[0].message,
        "Cache is Application and holds Db, which is Scope"
    );
    for (holder, held, later) in [
        (Application, Scope, true),
        (Application, Each, false),
        (Scope, Scope, false),
        (Each, Scope, false),
    ] {
        assert!(all(&LAST, facts(holder, held, later)).problems.is_empty());
    }
    assert!(
        all(&ONE, facts(Application, Scope, false))
            .problems
            .is_empty()
    );
}

#[test]
fn absence_is_told_only_when_it_is_known() {
    let one = |rules, asked: Asked, declared: bool| {
        let wiring = Wiring::Asks(asked);
        let unread = Wiring::Unread(Unread::anything(
            "Scan looks for services in an assembly".into(),
        ));
        let found = Found {
            fact: 0,
            unit: None,
            rules,
            wiring: &wiring,
            home: None,
            declared_in: declared.then_some("lib"),
            at: (0, 0),
        };
        let more = Found {
            wiring: &unread,
            ..found
        };
        (bring_together(&[found]), bring_together(&[found, more]))
    };
    let (sure, unsure) = one(&LAST, asks("Page", "IOrders"), true);
    assert_eq!(kinds(&sure), [ProblemKind::Missing]);
    assert!(
        unsure.problems.is_empty(),
        "it may be found in the assembly"
    );
    assert_eq!(
        unsure.gaps,
        ["Scan looks for services in an assembly. What it registers is not known."]
    );
    // A type of a library may be registered by the library.
    assert!(
        one(&LAST, asks("Page", "IMapper"), false)
            .0
            .problems
            .is_empty()
    );
    let (own, _) = one(&LAST, asks("Page", "ILogger<Page>"), true);
    assert_eq!(own.asks[0].answer, Answer::Framework);
    assert!(own.problems.is_empty());
    assert!(
        one(&ONE, asks("Page", "Orders"), true)
            .0
            .problems
            .is_empty()
    );
    let can_do_without = Asked {
        optional: true,
        ..asks("Page", "IOrders")
    };
    assert!(one(&LAST, can_do_without, true).0.problems.is_empty());
}

#[test]
fn a_call_that_names_a_type_leaves_only_that_type_open() {
    let wiring = [
        Wiring::Asks(asks("Page", "IRepo<Order>")),
        Wiring::Asks(asks("Page", "IRepo<Item>")),
        Wiring::Unread(Unread {
            what: "AddRepo is not read".into(),
            of: vec!["Order".into()],
        }),
    ];
    let found: Vec<Found<'_>> = (wiring.iter().enumerate())
        .map(|(n, wiring)| Found {
            fact: n,
            unit: None,
            rules: &LAST,
            wiring,
            home: None,
            declared_in: Some("lib"),
            at: (0, 0),
        })
        .collect();
    let i = bring_together(&found);
    assert_eq!(i.problems.len(), 1);
    assert!(i.problems[0].message.contains("IRepo<Item>"));
    assert_eq!(
        i.gaps,
        ["AddRepo is not read. Whether it registers Order is not known."]
    );
    assert!(bring_together(&found[1..]).gaps.is_empty(), "nobody asks");
}

#[test]
fn a_cycle_is_a_problem_unless_one_asks_later() {
    let facts = |later| {
        vec![
            P(provides("IA", "A", Scope)),
            P(provides("IB", "B", Scope)),
            A(asks("A", "IB")),
            A(Asked {
                later,
                ..asks("B", "IA")
            }),
        ]
    };
    let mut i = all(&LAST, facts(false));
    let graph = ide_injection::made_together(&i);
    graph.check().unwrap();
    assert_eq!(graph.edges.len(), 2);
    add_cycles(&mut i, &[vec![0, 1]]);
    assert_eq!(i.problems[0].message, "A, B ask for each other");
    assert_eq!(i.problems[0].asks, [0, 1]);
    let i = all(&LAST, facts(true));
    assert_eq!(ide_injection::made_together(&i).edges.len(), 1);
    let (graph, of) = i.graph();
    assert_eq!((graph.edges.len(), of), (2, vec![0, 1]));
}

#[test]
fn functions_answer_themselves_and_frameworks_do_not_meet() {
    // `get_user` is declared in the file `lib` and asks there.
    let (read, user) = (asks("read", "get_user"), asks("get_user", "get_db"));
    let (read, user) = (Wiring::Asks(read), Wiring::Asks(user));
    let found = |home, wiring| Found {
        fact: 0,
        unit: None,
        rules: &ITSELF,
        wiring,
        home: Some(home),
        declared_in: Some("lib"),
        at: (0, 0),
    };
    let i = bring_together(&[found("main", &read), found("lib", &user)]);
    assert_eq!(answers(&i), ["get_user"]);
    assert_eq!(i.items.len(), 3, "the one that is asked for asks as well");
    assert!(i.problems.is_empty());

    let provides = Wiring::Provides(provides("Clock", "Clock", Application));
    let asks = Wiring::Asks(asks("Page", "Clock"));
    let found = |fact, rules, wiring| Found {
        fact,
        unit: None,
        rules,
        wiring,
        home: None,
        declared_in: Some("lib"),
        at: (0, 0),
    };
    let i = bring_together(&[found(0, &LAST, &provides), found(1, &ONE, &asks)]);
    assert_eq!(i.asks[0].answer, Answer::Nothing);
}

#[test]
fn two_programs_of_one_folder_have_their_own_registrations() {
    let p = [
        Wiring::Provides(provides("IClock", "Fast", Scope)),
        Wiring::Provides(provides("IClock", "Slow", Scope)),
        Wiring::Asks(asks("Page", "IClock")),
        Wiring::Asks(asks("Shared", "IClock")),
    ];
    let found = |n: usize, unit| Found {
        fact: n,
        unit: Some(unit),
        rules: &LAST,
        wiring: &p[n],
        home: None,
        declared_in: Some("lib"),
        at: (unit, 0),
    };
    let i = bring_together(&[found(0, 0), found(1, 1), found(2, 1), found(3, 2)]);
    assert_eq!(answers(&i), ["Slow"]);
    assert!(
        matches!(&i.asks[1].answer, Answer::Several(s) if s.len() == 2),
        "a library is used by both"
    );
    assert!(i.problems.is_empty());
}
