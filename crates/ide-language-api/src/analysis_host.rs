//! The client side of the analysis host protocol (P4-002, ADR 0099) and a
//! fake host.
//!
//! [`HostClient`] is pure bookkeeping: it builds requests, tracks the ones
//! in flight (at most [`MAX_HOST_IN_FLIGHT`]), and checks each reply before
//! anything uses it. A reply is dropped when its request was cancelled or
//! is unknown, refused as stale when it was computed under other
//! generations, and refused as invalid when a fact claims a relation it
//! was not asked for, another source, or more confidence than the host's
//! tier allows. The transport and process supervision are not here; no
//! real host exists yet (P4-002 ships the contract and [`FakeHost`]).

use std::collections::{BTreeMap, VecDeque};

use ide_contracts::{
    ContractError, ContractVersion, Fact, FactQuery, FactSource, FactTarget, Generations,
    HostReply, HostRequest, IntelligenceState, MAX_HOST_IN_FLIGHT, ProviderTiers, VersionRange,
};

/// What the host said in its welcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInfo {
    pub version: ContractVersion,
    pub source: FactSource,
    pub tiers: ProviderTiers,
}

#[derive(Debug, Clone)]
struct Pending {
    query: FactQuery,
    generations: Generations,
}

/// What became of one reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Checked facts for request `id`, with the state to show beside them.
    Answer {
        id: u64,
        facts: Vec<Fact>,
        state: IntelligenceState,
    },
    /// Request `id` failed, or its answer was refused (stale, invalid).
    Failed { id: u64, error: ContractError },
    /// A reply for a request that was cancelled or never made: ignored.
    Dropped { id: u64 },
}

/// One connection's bookkeeping.
#[derive(Debug)]
pub struct HostClient {
    accepts: VersionRange,
    info: Option<HostInfo>,
    generations: Generations,
    next_id: u64,
    in_flight: BTreeMap<u64, Pending>,
}

impl HostClient {
    /// A client that accepts host versions in `accepts`, starting at
    /// `generations`.
    pub fn new(accepts: VersionRange, generations: Generations) -> Self {
        Self {
            accepts,
            info: None,
            generations,
            next_id: 1,
            in_flight: BTreeMap::new(),
        }
    }

    /// The first message to send.
    pub fn hello(&self) -> HostRequest {
        HostRequest::Hello {
            accepts: self.accepts,
        }
    }

    /// Accept the host's welcome, or refuse a version outside the range.
    pub fn welcome(&mut self, reply: HostReply) -> Result<&HostInfo, ContractError> {
        let HostReply::Welcome {
            version,
            source,
            tiers,
        } = reply
        else {
            return Err(ContractError::invalid(
                "analysis host",
                "the first reply must be a welcome",
            ));
        };
        if !self.accepts.contains(version) {
            return Err(ContractError::Version {
                provider: source.provider().to_owned(),
                contract: ide_contracts::ANALYSIS_HOST_CONTRACT.to_owned(),
                offered: version,
                implemented: self.accepts.min(),
            });
        }
        Ok(self.info.insert(HostInfo {
            version,
            source,
            tiers,
        }))
    }

    pub fn info(&self) -> Option<&HostInfo> {
        self.info.as_ref()
    }

    /// The project or provider generation moved on: answers to requests
    /// already sent will be refused as stale.
    pub fn set_generations(&mut self, generations: Generations) {
        self.generations = generations;
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// A request for `query`, with its id. Refused before the welcome, for
    /// a relation the host has no tier for, for a malformed query, and
    /// when [`MAX_HOST_IN_FLIGHT`] requests are already waiting.
    pub fn request(&mut self, query: FactQuery) -> Result<(u64, HostRequest), ContractError> {
        let info = self
            .info
            .as_ref()
            .ok_or_else(|| ContractError::Unavailable {
                reason: "the analysis host has not said hello".into(),
            })?;
        query.check()?;
        if info.tiers.tier(query.relation).confidence().is_none() {
            return Err(ContractError::Unsupported);
        }
        if self.in_flight.len() >= MAX_HOST_IN_FLIGHT {
            return Err(ContractError::limit("analysis host requests in flight"));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.in_flight.insert(
            id,
            Pending {
                query: query.clone(),
                generations: self.generations,
            },
        );
        Ok((
            id,
            HostRequest::Facts {
                id,
                generations: self.generations,
                query,
            },
        ))
    }

    /// Cancel request `id`: the message to send, or `None` when it is not
    /// in flight. A reply that still arrives is dropped.
    pub fn cancel(&mut self, id: u64) -> Option<HostRequest> {
        self.in_flight
            .remove(&id)
            .map(|_| HostRequest::Cancel { id })
    }

    /// Check one reply.
    pub fn receive(&mut self, reply: HostReply) -> Delivery {
        let id = match &reply {
            HostReply::Facts { id, .. } | HostReply::Error { id, .. } => *id,
            _ => {
                return Delivery::Failed {
                    id: 0,
                    error: ContractError::invalid("analysis host", "an unexpected welcome"),
                };
            }
        };
        let Some(pending) = self.in_flight.remove(&id) else {
            return Delivery::Dropped { id };
        };
        let failed = |error| Delivery::Failed { id, error };
        if let Err(error) = reply.check() {
            return failed(error);
        }
        let HostReply::Facts {
            generations,
            facts,
            complete,
            ..
        } = reply
        else {
            let HostReply::Error { error, .. } = reply else {
                unreachable!("matched above")
            };
            return failed(error);
        };
        if generations != pending.generations || generations != self.generations {
            return failed(ContractError::Stale);
        }
        let Some(info) = &self.info else {
            return failed(ContractError::invalid("analysis host", "no welcome"));
        };
        if facts.len() > pending.query.limit as usize {
            return failed(ContractError::limit("facts beyond the query limit"));
        }
        let ceiling = info.tiers.tier(pending.query.relation).confidence();
        for fact in &facts {
            if let Err(why) = fits(fact, &pending.query, info, generations, ceiling) {
                return failed(ContractError::invalid("analysis host fact", why));
            }
        }
        let state = if complete {
            IntelligenceState::Ready
        } else {
            IntelligenceState::Partial("the analysis host returned part of the answer".into())
        };
        Delivery::Answer { id, facts, state }
    }
}

fn fits(
    fact: &Fact,
    query: &FactQuery,
    info: &HostInfo,
    generations: Generations,
    ceiling: Option<ide_contracts::Confidence>,
) -> Result<(), &'static str> {
    if fact.relation != query.relation {
        return Err("a fact for a relation that was not asked for");
    }
    if fact.provenance.source != info.source {
        return Err("a fact from another source");
    }
    if fact.provenance.generations != generations {
        return Err("a fact from other generations");
    }
    match ceiling {
        Some(c) if fact.provenance.confidence >= c => {}
        _ => return Err("a fact more certain than the host's tier allows"),
    }
    if let Some(subject) = &query.subject
        && fact.subject.as_ref() != Some(subject)
    {
        return Err("a fact about another symbol");
    }
    if let Some(path) = &query.path {
        let at = match &fact.target {
            FactTarget::Location(l) => Some(&l.path),
            FactTarget::Symbol(_) => None,
        };
        if query.subject.is_none() && at != Some(path) {
            return Err("a fact outside the file asked for");
        }
    }
    Ok(())
}

/// A host that answers from a fixed list of facts, for tests and for
/// exercising each tier. It can hold requests back to model a slow host,
/// and it keeps answering cancelled requests it already started, as a real
/// host may.
#[derive(Debug)]
pub struct FakeHost {
    pub version: ContractVersion,
    pub source: FactSource,
    pub tiers: ProviderTiers,
    /// The generations it computes under.
    pub generations: Generations,
    /// Every fact it knows; answers are filtered from these.
    pub facts: Vec<Fact>,
    /// Hold requests until [`FakeHost::release`].
    pub hold: bool,
    held: VecDeque<(u64, FactQuery)>,
}

impl FakeHost {
    pub fn new(source: FactSource, tiers: ProviderTiers, facts: Vec<Fact>) -> Self {
        Self {
            version: ide_contracts::ANALYSIS_HOST_VERSION,
            source,
            tiers,
            generations: Generations::default(),
            facts,
            hold: false,
            held: VecDeque::new(),
        }
    }

    /// Handle one request; the replies it sends now.
    pub fn handle(&mut self, request: HostRequest) -> Vec<HostReply> {
        match request {
            HostRequest::Hello { .. } => vec![HostReply::Welcome {
                version: self.version,
                source: self.source.clone(),
                tiers: self.tiers.clone(),
            }],
            HostRequest::Facts { id, query, .. } => {
                if self.hold {
                    self.held.push_back((id, query));
                    Vec::new()
                } else {
                    vec![self.answer(id, &query)]
                }
            }
            // A real host may already be done; the fake drops held work.
            HostRequest::Cancel { id } => {
                self.held.retain(|(held, _)| *held != id);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Answer every held request, in order.
    pub fn release(&mut self) -> Vec<HostReply> {
        let held: Vec<_> = self.held.drain(..).collect();
        held.iter().map(|(id, q)| self.answer(*id, q)).collect()
    }

    fn answer(&self, id: u64, query: &FactQuery) -> HostReply {
        if self.tiers.tier(query.relation).confidence().is_none() {
            return HostReply::Error {
                id,
                error: ContractError::Unsupported,
            };
        }
        let matching: Vec<Fact> = self
            .facts
            .iter()
            .filter(|f| f.relation == query.relation)
            .filter(|f| query.subject.is_none() || f.subject == query.subject)
            .filter(|f| match (&query.path, &f.target) {
                (None, _) => true,
                (Some(p), FactTarget::Location(l)) => &l.path == p,
                (Some(_), FactTarget::Symbol(_)) => query.subject.is_some(),
            })
            .cloned()
            .map(|mut f| {
                f.provenance.generations = self.generations;
                f
            })
            .collect();
        let limit = query.limit as usize;
        let complete = matching.len() <= limit;
        HostReply::Facts {
            id,
            generations: self.generations,
            facts: matching.into_iter().take(limit).collect(),
            complete,
        }
    }
}

#[cfg(test)]
mod tests;
