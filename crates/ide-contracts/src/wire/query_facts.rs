//! Facts about query pipelines (ADR 0108 stage 2): a chain of operators
//! over a sequence, such as LINQ in C#, with what each operator yields and
//! when it runs. Language independent; the vocabulary extends the semantic
//! fact model ([`super::facts`]) and obeys its rules: every query fact has
//! a [`Provenance`], places carry the document revision, and a consumer
//! asks [`QueryFact::is_current`] before using one.
//!
//! What a fact states is **static**: which method the compiler bound and
//! what that method's contract says. How often a query really runs, how
//! many elements it yields and what a database provider makes of it are
//! runtime observations, which no value here can express.

use serde::{Deserialize, Serialize};

use super::{
    Confidence, Fact, FactLocation, FactTarget, Freshness, Provenance, Relation, SymbolId,
};

/// What passes from one operator to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryFlow {
    /// Elements, produced in this process (`IEnumerable<T>`).
    Sequence,
    /// An expression for a query provider to translate (`IQueryable<T>`).
    Queryable,
    /// Elements that arrive asynchronously (`IAsyncEnumerable<T>`).
    Async,
    /// Elements produced on several threads (`ParallelQuery<T>`).
    Parallel,
    /// One value, or something that is no sequence.
    Value,
    /// Not established.
    #[default]
    Unknown,
}

/// When an operator runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryExecution {
    /// Deferred; yields each result as it reads its input.
    Streaming,
    /// Deferred; reads all of at least one input before its first result.
    Buffered,
    /// Deferred; how much it reads at a time is not established.
    Deferred,
    /// Runs the query at once and keeps the elements.
    Collects,
    /// Runs the query at once for a single value.
    Reduces,
    /// Not established.
    #[default]
    Unresolved,
}

impl QueryExecution {
    /// Whether calling the operator runs the query; `None` when that is
    /// not established.
    pub fn runs_now(self) -> Option<bool> {
        match self {
            Self::Streaming | Self::Buffered | Self::Deferred => Some(false),
            Self::Collects | Self::Reduces => Some(true),
            Self::Unresolved => None,
        }
    }
}

/// What establishes a step's [`QueryExecution`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryEvidence {
    /// The documented contract of the standard operator that was bound.
    Operator,
    /// The method's own source, which is an iterator.
    Iterator,
    /// The name alone: what the standard operator of that name does.
    Name,
    /// Nothing.
    #[default]
    None,
}

/// How a query is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryForm {
    /// Method calls.
    #[default]
    Method,
    /// Query syntax (`from … select …`).
    Query,
}

/// What a query starts from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuerySource {
    pub location: FactLocation,
    /// Its type as shown to a person; empty when not established.
    pub type_name: String,
    pub element: Option<String>,
    pub flow: QueryFlow,
}

/// One operator of a query.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStep {
    pub name: String,
    pub location: FactLocation,
    /// The method the compiler bound; `None` when none was, or when only
    /// the name is known.
    pub symbol: Option<SymbolId>,
    /// The type declaring it, with its namespace; empty when not known.
    pub container: String,
    /// The result's type and element type.
    pub type_name: String,
    pub element: Option<String>,
    pub flow: QueryFlow,
    pub execution: QueryExecution,
    pub evidence: QueryEvidence,
}

/// One query of a document.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryFact {
    pub location: FactLocation,
    pub form: QueryForm,
    pub source: QuerySource,
    /// In the order the elements pass through them.
    pub steps: Vec<QueryStep>,
    /// A loop iterates the result where it is written.
    pub iterated: bool,
    /// Part of an expression given to a query provider: it does not run as
    /// written. `None` when that is not established.
    pub quoted: Option<bool>,
    pub provenance: Provenance,
}

/// What happens where a query is written, as far as that is static.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryOutcome {
    /// Nothing runs here: the result is a query still to be iterated.
    Deferred,
    /// The query runs here.
    Runs,
    /// It is part of an expression another query's provider translates.
    Translated,
    /// An operator that decides it is not established.
    Unresolved,
}

impl QueryFact {
    /// Valid now ([`Fact::is_current`]'s rule: generations, session ids
    /// and the document's revision all match).
    pub fn is_current(&self, now: &dyn Freshness) -> bool {
        let generations = now.generations();
        self.provenance.is_current(&generations)
            && now.revision(&self.location.path) == Some(self.location.revision)
            && self
                .steps
                .iter()
                .filter_map(|s| s.symbol.as_ref())
                .all(|s| s.holds(&generations))
    }

    pub fn outcome(&self) -> QueryOutcome {
        if self.quoted == Some(true) {
            return QueryOutcome::Translated;
        }
        // An operator that runs the query does so whatever follows it.
        let steps = self.steps.iter().map(|s| s.execution.runs_now());
        if self.iterated || steps.clone().any(|s| s == Some(true)) {
            match self.quoted {
                Some(_) => QueryOutcome::Runs,
                // Here, or in what a provider makes of the expression.
                None => QueryOutcome::Unresolved,
            }
        } else if steps.into_iter().any(|s| s.is_none()) {
            QueryOutcome::Unresolved
        } else {
            QueryOutcome::Deferred
        }
    }

    /// Whether a query provider decides how part of it runs.
    pub fn is_provider_translated(&self) -> bool {
        self.source.flow == QueryFlow::Queryable
            || self.steps.iter().any(|s| s.flow == QueryFlow::Queryable)
    }

    /// The same knowledge as plain facts: each bound operator is
    /// referenced where it is written.
    pub fn facts(&self) -> Vec<Fact> {
        self.steps
            .iter()
            .filter_map(|s| {
                Some(Fact {
                    subject: Some(s.symbol.clone()?),
                    relation: Relation::References,
                    target: FactTarget::Location(s.location.clone()),
                    provenance: self.provenance.clone(),
                })
            })
            .collect()
    }

    /// A fact read from names alone claims nothing more: no bound symbol,
    /// no types and at most [`Confidence::Approximate`].
    pub fn claims_fit_confidence(&self) -> bool {
        self.provenance.confidence.at_least(Confidence::Derived)
            || self.steps.iter().all(|s| {
                s.symbol.is_none()
                    && s.type_name.is_empty()
                    && matches!(s.evidence, QueryEvidence::Name | QueryEvidence::None)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{FactSource, Generations, Position, RelPath, RootId, WorkspacePath};

    struct Now(Generations, u64);
    impl Freshness for Now {
        fn generations(&self) -> Generations {
            self.0
        }
        fn revision(&self, _: &WorkspacePath) -> Option<u64> {
            Some(self.1)
        }
    }

    fn at() -> FactLocation {
        let p = Position {
            line: 0,
            character: 0,
        };
        FactLocation {
            path: WorkspacePath {
                root: RootId(1),
                path: RelPath::parse("A.cs").unwrap(),
            },
            start: p,
            end: p,
            revision: 7,
        }
    }

    fn step(execution: QueryExecution) -> QueryStep {
        QueryStep {
            name: "Where".into(),
            location: at(),
            symbol: SymbolId::stable("t", "M:Where").ok(),
            container: "System.Linq.Enumerable".into(),
            type_name: "IEnumerable<int>".into(),
            element: Some("int".into()),
            flow: QueryFlow::Sequence,
            execution,
            evidence: QueryEvidence::Operator,
        }
    }

    fn query(executions: &[QueryExecution]) -> QueryFact {
        QueryFact {
            location: at(),
            form: QueryForm::Method,
            source: QuerySource {
                location: at(),
                type_name: "int[]".into(),
                element: Some("int".into()),
                flow: QueryFlow::Sequence,
            },
            steps: executions.iter().map(|e| step(*e)).collect(),
            iterated: false,
            quoted: Some(false),
            provenance: Provenance {
                source: FactSource::new("t", "1").unwrap(),
                confidence: Confidence::Authoritative,
                generations: Generations {
                    project: 1,
                    provider: 2,
                },
            },
        }
    }

    #[test]
    fn the_outcome_is_only_what_is_established() {
        use QueryExecution::*;
        let outcome = |e: &[QueryExecution]| query(e).outcome();
        assert_eq!(outcome(&[Streaming, Buffered]), QueryOutcome::Deferred);
        assert_eq!(outcome(&[Deferred, Collects]), QueryOutcome::Runs);
        // It ran before the unknown operator got its result.
        assert_eq!(outcome(&[Reduces, Unresolved]), QueryOutcome::Runs);
        assert_eq!(outcome(&[Streaming, Unresolved]), QueryOutcome::Unresolved);
        let mut q = query(&[Streaming]);
        q.iterated = true;
        assert_eq!(q.outcome(), QueryOutcome::Runs);
        q.quoted = None;
        assert_eq!(q.outcome(), QueryOutcome::Unresolved);
        q.quoted = Some(true);
        assert_eq!(q.outcome(), QueryOutcome::Translated);
    }

    #[test]
    fn a_query_fact_expires_like_any_fact_and_exports_its_symbols() {
        let q = query(&[QueryExecution::Streaming]);
        let g = q.provenance.generations;
        assert!(q.is_current(&Now(g, 7)));
        assert!(!q.is_current(&Now(g, 8)), "edited");
        assert!(!q.is_current(&Now(Generations { provider: 3, ..g }, 7)));
        let facts = q.facts();
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].relation, Relation::References);
        assert!(facts[0].is_current(&Now(g, 7)) && !facts[0].is_current(&Now(g, 8)));
    }

    #[test]
    fn names_alone_cannot_claim_symbols_or_types() {
        let mut q = query(&[QueryExecution::Streaming]);
        assert!(q.claims_fit_confidence());
        q.provenance.confidence = Confidence::Approximate;
        assert!(!q.claims_fit_confidence());
        q.steps[0].symbol = None;
        q.steps[0].type_name.clear();
        q.steps[0].evidence = QueryEvidence::Name;
        assert!(q.claims_fit_confidence());
    }

    #[test]
    fn the_wire_shape_is_stable() {
        let v = serde_json::to_value(query(&[QueryExecution::Collects])).unwrap();
        assert_eq!(v["form"], "method");
        assert_eq!(v["steps"][0]["execution"], "collects");
        assert_eq!(v["steps"][0]["evidence"], "operator");
        assert_eq!(v["source"]["flow"], "sequence");
        assert_eq!(
            serde_json::from_value::<QueryFact>(v).unwrap(),
            query(&[QueryExecution::Collects])
        );
    }
}
