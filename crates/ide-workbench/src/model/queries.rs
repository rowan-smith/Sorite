//! The LINQ Inspector tool window (ADR 0108 stage 2): the core's query
//! report ([`ide_core::queries::QueryReport`]) as rows to draw.
//!
//! The window says what each statement rests on. Facts read from syntax
//! are headed "Approximate" and show no types; facts the compiler bound
//! name the provider and the target framework. When something runs is
//! what the operator's contract states, never an observation of the
//! program, and the rows say so where a query provider decides instead.
//!
//! It is offered only while a report exists and asks for nothing by
//! itself: Inspect LINQ Queries and Refresh do.

use ide_core::contracts::{
    Confidence, FactLocation, IntelligenceState, QueryEvidence, QueryExecution, QueryFact,
    QueryFlow, QueryForm, QueryOutcome, QueryStep,
};
use ide_core::queries::{Answer, QueryReport};

/// The view's id in the shell's layout.
pub const QUERIES_VIEW: &str = "queries";

/// Said when the document has no query.
pub const NO_QUERIES: &str = "No queries were found in this file.";

/// What the host should do after an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// Open the place a query or an operator is written at.
    Open(FactLocation),
    Refresh,
    Close,
}

/// One operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRow {
    pub name: String,
    /// "deferred, streaming".
    pub execution: &'static str,
    /// What the execution rests on, and the method bound (a tooltip).
    pub basis: String,
    /// The type it yields; empty when not established.
    pub result: String,
    pub at: FactLocation,
}

/// One query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryRow {
    /// "Line 12: orders".
    pub title: String,
    /// "Deferred: nothing runs here".
    pub outcome: &'static str,
    /// The type it starts from; empty when not established.
    pub source: String,
    /// What the static facts do not settle for this query.
    pub notes: Vec<&'static str>,
    pub steps: Vec<StepRow>,
    pub at: FactLocation,
}

/// Everything the window draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub file: String,
    /// What the rows rest on: "Compiler facts from … for net10.0", or
    /// "Approximate: …".
    pub basis: String,
    /// The rows are not (yet) the compiler's.
    pub approximate: bool,
    /// The compiler is still being asked.
    pub waiting: bool,
    /// Why the rows are incomplete, or not the compiler's.
    pub warnings: Vec<String>,
    pub rows: Vec<QueryRow>,
    /// Said instead of rows.
    pub empty: Option<&'static str>,
}

fn execution(e: QueryExecution) -> &'static str {
    match e {
        QueryExecution::Streaming => "deferred, streams",
        QueryExecution::Buffered => "deferred, reads all input first",
        QueryExecution::Deferred => "deferred",
        QueryExecution::Collects => "runs now, keeps the elements",
        QueryExecution::Reduces => "runs now, returns one value",
        QueryExecution::Unresolved => "not established",
    }
}

fn outcome(o: QueryOutcome) -> &'static str {
    match o {
        QueryOutcome::Deferred => "Deferred: nothing runs here",
        QueryOutcome::Runs => "Runs here",
        QueryOutcome::Translated => "Part of an expression for a query provider",
        QueryOutcome::Unresolved => "Not established",
    }
}

fn basis(s: &QueryStep) -> String {
    let rests_on = match s.evidence {
        QueryEvidence::Operator => "The documented behaviour of the standard operator",
        QueryEvidence::Iterator => "The method's source is an iterator",
        QueryEvidence::Name => "The standard operator of this name; the method is not resolved",
        QueryEvidence::None => "Nothing states when this method runs",
    };
    if s.container.is_empty() {
        rests_on.to_owned()
    } else {
        format!("{}.{}\n{rests_on}", s.container, s.name)
    }
}

/// `text` gives the source of a place while it can be trusted.
fn row(fact: &QueryFact, text: &dyn Fn(&FactLocation) -> Option<String>) -> QueryRow {
    let line = fact.location.start.line + 1;
    let what = text(&fact.source.location)
        .and_then(|t| t.lines().next().map(|l| l.chars().take(40).collect()))
        .unwrap_or_else(|| {
            match fact.form {
                QueryForm::Query => "query expression",
                QueryForm::Method => "method calls",
            }
            .to_owned()
        });
    let mut notes = Vec::new();
    if fact.is_provider_translated() {
        notes.push(
            "A query provider translates this query: what it runs, and where, \
             is decided when the program runs.",
        );
    }
    if fact.steps.iter().any(|s| s.flow == QueryFlow::Parallel) {
        notes.push("Runs on several threads.");
    }
    if fact.quoted.is_none() {
        notes
            .push("Written inside another query: it runs here only if that one is not translated.");
    }
    if fact.iterated {
        notes.push("A loop iterates the result here.");
    }
    QueryRow {
        title: format!("Line {line}: {what}"),
        outcome: outcome(fact.outcome()),
        source: fact.source.type_name.clone(),
        notes,
        steps: fact
            .steps
            .iter()
            .map(|s| StepRow {
                name: s.name.clone(),
                execution: execution(s.execution),
                basis: basis(s),
                result: s.type_name.clone(),
                at: s.location.clone(),
            })
            .collect(),
        at: fact.location.clone(),
    }
}

/// The window's rows for `report`.
pub fn model(
    report: &QueryReport,
    state: &IntelligenceState,
    text: &dyn Fn(&FactLocation) -> Option<String>,
) -> Model {
    let stale = *state == IntelligenceState::Stale;
    let mut warnings = Vec::new();
    if stale {
        warnings.push(
            "The file or its project changed since. Places and types may be wrong: refresh."
                .to_owned(),
        );
    }
    let (basis, approximate) = match &report.compiler {
        Answer::Ready(c) => {
            if let Some(why) = &c.partial {
                warnings.push(format!("Incomplete: {why}."));
            }
            let mut basis = format!("Compiler facts from {}", c.source);
            if let Some(context) = &c.context {
                basis.push_str(&format!(", for {context}"));
                let others: Vec<&str> = c
                    .contexts
                    .iter()
                    .filter(|o| *o != context)
                    .map(String::as_str)
                    .collect();
                if !others.is_empty() {
                    basis.push_str(&format!(" (not {})", others.join(", ")));
                }
            }
            (basis, false)
        }
        compiler => {
            match compiler {
                Answer::Unavailable(why) => warnings.push(format!("No compiler facts: {why}.")),
                _ => warnings.extend((!stale).then(|| "Asking the compiler…".to_owned())),
            }
            if let Answer::Unavailable(why) = &report.preliminary {
                warnings.push(why.clone());
            }
            (
                "Approximate: read from names in the source, without types".to_owned(),
                true,
            )
        }
    };
    warnings.extend(report.context_note.clone());
    let facts = report.facts();
    debug_assert!(
        facts
            .iter()
            .all(|f| { (f.provenance.confidence == Confidence::Authoritative) != approximate })
    );
    let nowhere = |_: &FactLocation| None;
    let text: &dyn Fn(&FactLocation) -> Option<String> = if stale { &nowhere } else { text };
    let rows: Vec<QueryRow> = facts.iter().map(|f| row(f, text)).collect();
    let read = matches!(report.compiler, Answer::Ready(_))
        || matches!(report.preliminary, Answer::Ready(_));
    Model {
        file: report
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        basis,
        approximate,
        waiting: report.compiler == Answer::Waiting || report.preliminary == Answer::Waiting,
        warnings: warnings.into_iter().map(|w| w.replace("..", ".")).collect(),
        empty: (rows.is_empty() && read).then_some(NO_QUERIES),
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::contracts::{
        FactSource, Generations, Position, Provenance, QuerySource, RelPath, RootId, SymbolId,
        WorkspacePath,
    };
    use ide_core::documents::DocumentId;
    use ide_core::queries::CompilerQueries;

    fn at(line: u32) -> FactLocation {
        let p = Position { line, character: 0 };
        FactLocation {
            path: WorkspacePath {
                root: RootId(1),
                path: RelPath::parse("A.cs").unwrap(),
            },
            start: p,
            end: p,
            revision: 1,
        }
    }

    fn fact(confidence: Confidence, flow: QueryFlow) -> QueryFact {
        let bound = confidence == Confidence::Authoritative;
        let ty = if bound { "IQueryable<Order>" } else { "" };
        QueryFact {
            location: at(4),
            form: QueryForm::Method,
            source: QuerySource {
                location: at(4),
                type_name: ty.into(),
                element: bound.then(|| "Order".into()),
                flow,
            },
            steps: vec![QueryStep {
                name: "Where".into(),
                location: at(4),
                symbol: bound.then(|| SymbolId::stable("t", "M:Where").unwrap()),
                container: if bound { "System.Linq.Queryable" } else { "" }.into(),
                type_name: ty.into(),
                element: None,
                flow,
                execution: QueryExecution::Deferred,
                evidence: if bound {
                    QueryEvidence::Operator
                } else {
                    QueryEvidence::Name
                },
            }],
            iterated: false,
            quoted: Some(false),
            provenance: Provenance {
                source: FactSource::new("sorite.roslyn", "1.0.0").unwrap(),
                confidence,
                generations: Generations::default(),
            },
        }
    }

    fn report(compiler: Answer<CompilerQueries>) -> QueryReport {
        QueryReport {
            document: DocumentId::for_tests(1),
            path: "/w/A.cs".into(),
            revision: 1,
            preliminary: Answer::Ready(vec![fact(Confidence::Approximate, QueryFlow::Unknown)]),
            compiler,
            context_note: None,
        }
    }

    #[test]
    fn approximate_rows_say_so_and_show_no_types() {
        let m = model(
            &report(Answer::Unavailable("it is restricted".into())),
            &IntelligenceState::Partial("it is restricted".into()),
            &|_| Some("orders".into()),
        );
        assert!(m.approximate && m.basis.starts_with("Approximate"));
        assert_eq!(m.warnings, ["No compiler facts: it is restricted."]);
        assert_eq!(m.rows[0].title, "Line 5: orders");
        assert!(m.rows[0].source.is_empty() && m.rows[0].steps[0].result.is_empty());
        assert!(m.rows[0].steps[0].basis.contains("not resolved"));
        assert!(!m.waiting);
    }

    #[test]
    fn compiler_rows_name_their_source_and_what_a_provider_decides() {
        let answer = CompilerQueries {
            facts: vec![fact(Confidence::Authoritative, QueryFlow::Queryable)],
            source: FactSource::new("sorite.roslyn", "1.0.0").unwrap(),
            context: Some("net10.0".into()),
            contexts: vec!["net10.0".into(), "netstandard2.0".into()],
            partial: Some("the file has compile errors".into()),
        };
        let report = report(Answer::Ready(answer));
        let m = model(&report, &IntelligenceState::Partial(String::new()), &|_| {
            None
        });
        assert!(!m.approximate);
        assert_eq!(
            m.basis,
            "Compiler facts from sorite.roslyn 1.0.0, for net10.0 (not netstandard2.0)"
        );
        assert_eq!(m.warnings, ["Incomplete: the file has compile errors."]);
        assert_eq!(m.rows[0].title, "Line 5: method calls");
        assert!(m.rows[0].notes[0].contains("query provider"));
        assert!(
            m.rows[0].steps[0]
                .basis
                .starts_with("System.Linq.Queryable.Where")
        );
        // Stale rows quote no source: their places have moved.
        let m = model(&report, &IntelligenceState::Stale, &|_| {
            Some("wrong".into())
        });
        assert!(m.warnings[0].contains("refresh"));
        assert!(!m.rows[0].title.contains("wrong"));
    }
}
