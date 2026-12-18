//! The fake host round-trips every relation at every tier, under
//! cancellation and stale generations (P4-002 acceptance).

use ide_contracts::*;

use super::*;

fn source() -> FactSource {
    FactSource::new("acme.fake-host", "1.0").unwrap()
}

fn wp(path: &str) -> WorkspacePath {
    WorkspacePath {
        root: RootId(1),
        path: RelPath::parse(path).unwrap(),
    }
}

fn pos(line: u32, column: u32) -> Position {
    Position {
        line,
        character: column,
    }
}

fn subject() -> SymbolId {
    SymbolId::stable("acme.fake-host", "shop::Cart::total").unwrap()
}

/// One fact per relation, at `confidence`.
fn facts(confidence: Confidence) -> Vec<Fact> {
    Relation::ALL
        .iter()
        .enumerate()
        .map(|(i, relation)| Fact {
            subject: Some(subject()),
            relation: *relation,
            target: if i % 2 == 0 {
                FactTarget::Location(
                    FactLocation::new(wp("src/cart.rs"), pos(i as u32, 0), pos(i as u32, 5), 3)
                        .unwrap(),
                )
            } else {
                FactTarget::Symbol(
                    SymbolId::stable("acme.fake-host", &format!("other{i}")).unwrap(),
                )
            },
            provenance: Provenance {
                source: source(),
                confidence,
                generations: Generations::default(),
            },
        })
        .collect()
}

fn query(relation: Relation) -> FactQuery {
    FactQuery {
        relation,
        subject: Some(subject()),
        path: None,
        limit: 100,
    }
}

/// Send every message through the wire encoding, as a real transport
/// would.
fn through_wire<T: Wire>(message: T) -> T {
    T::round_trip(message)
}

trait Wire: Sized {
    fn round_trip(self) -> Self;
}

impl Wire for HostRequest {
    fn round_trip(self) -> Self {
        decode_host_message(&encode_host_message(&self).unwrap()).unwrap()
    }
}

impl Wire for HostReply {
    fn round_trip(self) -> Self {
        decode_host_message(&encode_host_message(&self).unwrap()).unwrap()
    }
}

fn connect(host: &mut FakeHost) -> HostClient {
    let mut client = HostClient::new(
        VersionRange::compatible_with(ANALYSIS_HOST_VERSION),
        Generations::default(),
    );
    let mut replies = host.handle(through_wire(client.hello()));
    client.welcome(through_wire(replies.remove(0))).unwrap();
    client
}

fn ask(client: &mut HostClient, host: &mut FakeHost, q: FactQuery) -> Delivery {
    let (_, request) = client.request(q).unwrap();
    let mut replies = host.handle(through_wire(request));
    client.receive(through_wire(replies.remove(0)))
}

const TIERS: [Tier; 3] = [Tier::LiveQuery, Tier::IndexableExport, Tier::CompilerModel];

#[test]
fn every_relation_round_trips_at_every_tier() {
    for tier in TIERS {
        let confidence = tier.confidence().unwrap();
        let mut host = FakeHost::new(source(), ProviderTiers::uniform(tier), facts(confidence));
        let mut client = connect(&mut host);
        assert_eq!(client.info().unwrap().tiers.tier(Relation::Calls), tier);
        for relation in Relation::ALL {
            match ask(&mut client, &mut host, query(relation)) {
                Delivery::Answer { facts, state, .. } => {
                    assert_eq!(facts.len(), 1, "{tier:?} {relation:?}");
                    assert_eq!(facts[0].relation, relation);
                    assert_eq!(facts[0].provenance.confidence, confidence);
                    assert_eq!(state, IntelligenceState::Ready);
                }
                other => panic!("{tier:?} {relation:?}: {other:?}"),
            }
        }
        assert_eq!(client.in_flight(), 0);
    }
}

#[test]
fn a_relation_without_a_tier_is_unsupported() {
    let tiers = ProviderTiers::uniform(Tier::LiveQuery).with(Relation::Tests, Tier::None);
    let mut host = FakeHost::new(source(), tiers, facts(Confidence::Derived));
    let mut client = connect(&mut host);
    assert_eq!(
        client.request(query(Relation::Tests)).unwrap_err(),
        ContractError::Unsupported
    );
    // A host asked anyway says so too.
    let reply = host.handle(HostRequest::Facts {
        id: 99,
        generations: Generations::default(),
        query: query(Relation::Tests),
    });
    assert!(matches!(
        &reply[0],
        HostReply::Error {
            error: ContractError::Unsupported,
            ..
        }
    ));
}

#[test]
fn a_host_outside_the_accepted_versions_is_refused() {
    let mut host = FakeHost::new(
        source(),
        ProviderTiers::uniform(Tier::LiveQuery),
        Vec::new(),
    );
    host.version = ContractVersion::new(2, 0);
    let mut client = HostClient::new(
        VersionRange::compatible_with(ANALYSIS_HOST_VERSION),
        Generations::default(),
    );
    let reply = host.handle(client.hello()).remove(0);
    assert!(matches!(
        client.welcome(reply),
        Err(ContractError::Version { .. })
    ));
    // Nothing can be asked before a welcome.
    assert!(matches!(
        client.request(query(Relation::Calls)),
        Err(ContractError::Unavailable { .. })
    ));
}

#[test]
fn cancelled_requests_are_dropped_and_the_rest_answered() {
    let mut host = FakeHost::new(
        source(),
        ProviderTiers::uniform(Tier::IndexableExport),
        facts(Confidence::Derived),
    );
    let mut client = connect(&mut host);
    host.hold = true;
    let ids: Vec<u64> = Relation::ALL
        .iter()
        .map(|r| {
            let (id, request) = client.request(query(*r)).unwrap();
            assert!(host.handle(through_wire(request)).is_empty());
            id
        })
        .collect();
    for id in ids.iter().skip(1).step_by(2) {
        let cancel = client.cancel(*id).unwrap();
        // The host may finish some anyway: only tell it about half.
        if id % 4 == 0 {
            host.handle(through_wire(cancel));
        }
    }
    assert_eq!(client.cancel(ids[1]), None, "cancelling twice is a no-op");
    let mut answered = Vec::new();
    for reply in host.release() {
        match client.receive(through_wire(reply)) {
            Delivery::Answer { id, .. } => answered.push(id),
            Delivery::Dropped { id } => assert!(ids.iter().skip(1).step_by(2).any(|c| *c == id)),
            other => panic!("{other:?}"),
        }
    }
    let expected: Vec<u64> = ids.iter().step_by(2).copied().collect();
    assert_eq!(answered, expected);
    assert_eq!(client.in_flight(), 0);
}

#[test]
fn answers_from_other_generations_are_stale() {
    let mut host = FakeHost::new(
        source(),
        ProviderTiers::uniform(Tier::CompilerModel),
        facts(Confidence::Authoritative),
    );
    let mut client = connect(&mut host);
    // The project changed after the request was sent.
    for relation in Relation::ALL {
        let (id, request) = client.request(query(relation)).unwrap();
        client.set_generations(Generations {
            project: client_project(&client) + 1,
            provider: 0,
        });
        let reply = host.handle(request).remove(0);
        assert_eq!(
            client.receive(reply),
            Delivery::Failed {
                id,
                error: ContractError::Stale
            },
            "{relation:?}"
        );
        // The host catches up: answers are current again.
        host.generations = client_generations(&client);
        assert!(matches!(
            ask(&mut client, &mut host, query(relation)),
            Delivery::Answer { .. }
        ));
    }
    // A host behind the client is stale too.
    host.generations.provider = 99;
    assert!(matches!(
        ask(&mut client, &mut host, query(Relation::Calls)),
        Delivery::Failed {
            error: ContractError::Stale,
            ..
        }
    ));
}

fn client_generations(client: &HostClient) -> Generations {
    client.generations
}

fn client_project(client: &HostClient) -> u64 {
    client.generations.project
}

#[test]
fn a_host_cannot_claim_more_than_its_tier_or_another_source() {
    let mut host = FakeHost::new(
        source(),
        ProviderTiers::uniform(Tier::LiveQuery),
        facts(Confidence::Authoritative),
    );
    let mut client = connect(&mut host);
    assert!(matches!(
        ask(&mut client, &mut host, query(Relation::Calls)),
        Delivery::Failed {
            error: ContractError::Invalid { .. },
            ..
        }
    ));
    // Less certain than the tier is fine (a host may know less).
    host.facts = facts(Confidence::Textual);
    assert!(matches!(
        ask(&mut client, &mut host, query(Relation::Calls)),
        Delivery::Answer { .. }
    ));
    host.facts = facts(Confidence::Derived);
    for f in &mut host.facts {
        f.provenance.source = FactSource::new("acme.other", "").unwrap();
    }
    assert!(matches!(
        ask(&mut client, &mut host, query(Relation::Calls)),
        Delivery::Failed { .. }
    ));
}

#[test]
fn a_limited_answer_is_partial_and_requests_are_bounded() {
    let mut many = Vec::new();
    for _ in 0..5 {
        many.extend(facts(Confidence::Derived));
    }
    let mut host = FakeHost::new(source(), ProviderTiers::uniform(Tier::LiveQuery), many);
    let mut client = connect(&mut host);
    let mut q = query(Relation::Calls);
    q.limit = 2;
    match ask(&mut client, &mut host, q) {
        Delivery::Answer { facts, state, .. } => {
            assert_eq!(facts.len(), 2);
            assert!(matches!(state, IntelligenceState::Partial(_)));
        }
        other => panic!("{other:?}"),
    }
    host.hold = true;
    let mut last = 0;
    for _ in 0..MAX_HOST_IN_FLIGHT {
        last = client.request(query(Relation::Calls)).unwrap().0;
    }
    assert_eq!(
        client.request(query(Relation::Calls)).unwrap_err(),
        ContractError::limit("analysis host requests in flight")
    );
    client.cancel(last);
    assert!(client.request(query(Relation::Calls)).is_ok());
    // A query must name something, and stay within the reply bound.
    let mut bad = query(Relation::Calls);
    bad.subject = None;
    assert!(client.request(bad).is_err());
    let mut bad = query(Relation::Calls);
    bad.limit = MAX_HOST_FACTS as u32 + 1;
    assert!(client.request(bad).is_err());
}

#[test]
fn replies_that_were_never_asked_for_are_dropped() {
    let mut host = FakeHost::new(
        source(),
        ProviderTiers::uniform(Tier::LiveQuery),
        Vec::new(),
    );
    let mut client = connect(&mut host);
    let reply = HostReply::Facts {
        id: 77,
        generations: Generations::default(),
        facts: Vec::new(),
        complete: true,
    };
    assert_eq!(client.receive(reply), Delivery::Dropped { id: 77 });
    let too_big = vec![b' '; MAX_HOST_MESSAGE_BYTES + 1];
    assert_eq!(
        decode_host_message::<HostReply>(&too_big).unwrap_err(),
        ContractError::limit("analysis host message size")
    );
}

/// Random interleavings of requests, cancellations, releases and
/// generation changes: every answer is current, each request ends once,
/// and the in-flight bound holds.
#[test]
fn random_interleavings_keep_the_invariants() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let (mut answers, mut stale, mut dropped) = (0, 0, 0);
    for _round in 0..50 {
        let mut host = FakeHost::new(
            source(),
            ProviderTiers::uniform(TIERS[(next() % 3) as usize]),
            facts(Confidence::Textual),
        );
        let mut client = connect(&mut host);
        host.hold = true;
        let mut open: Vec<u64> = Vec::new();
        let mut ended = std::collections::BTreeSet::new();
        for _step in 0..200 {
            match next() % 5 {
                0 | 1 => {
                    let relation = Relation::ALL[(next() % 9) as usize];
                    match client.request(query(relation)) {
                        Ok((id, request)) => {
                            host.handle(request);
                            open.push(id);
                        }
                        Err(e) => {
                            assert_eq!(open.len(), MAX_HOST_IN_FLIGHT, "{e}");
                        }
                    }
                }
                2 if !open.is_empty() => {
                    let id = open.swap_remove((next() as usize) % open.len());
                    let cancel = client.cancel(id).expect("in flight");
                    if next() % 2 == 0 {
                        host.handle(cancel);
                    }
                    assert!(ended.insert(id));
                }
                3 => {
                    let g = Generations {
                        project: next() % 3,
                        provider: next() % 2,
                    };
                    client.set_generations(g);
                    if next() % 2 == 0 {
                        host.generations = g;
                    }
                }
                _ => {
                    for reply in host.release() {
                        match client.receive(reply) {
                            Delivery::Answer { id, facts, .. } => {
                                for f in &facts {
                                    assert!(f.provenance.is_current(&client.generations));
                                }
                                open.retain(|o| *o != id);
                                assert!(ended.insert(id));
                                answers += 1;
                            }
                            Delivery::Failed { id, error } => {
                                assert_eq!(error, ContractError::Stale);
                                open.retain(|o| *o != id);
                                assert!(ended.insert(id));
                                stale += 1;
                            }
                            Delivery::Dropped { id } => {
                                assert!(ended.contains(&id));
                                dropped += 1;
                            }
                        }
                    }
                }
            }
            assert!(client.in_flight() <= MAX_HOST_IN_FLIGHT);
            assert_eq!(client.in_flight(), open.len());
        }
    }
    // The run exercised every outcome.
    assert!(
        answers > 0 && stale > 0 && dropped > 0,
        "{answers} {stale} {dropped}"
    );
}
