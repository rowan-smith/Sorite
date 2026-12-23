//! Query facts of the active document (ADR 0108 stage 2): what the LINQ
//! Inspector shows.
//!
//! Two answers, in the order they arrive. **Preliminary**: the language's
//! syntax reader on a worker, at once and without a server; names only,
//! so [`Confidence::Approximate`]. **Compiler**: Sorite's extension inside
//! the language server that already serves the document, when there is
//! one; what the compiler bound, so [`Confidence::Authoritative`]. The
//! second replaces the first and they are never merged. Asking starts no
//! server of its own.
//!
//! Nothing runs until asked. An answer is used only for the text it was
//! computed from: the request's revision, server generation and
//! permission epoch must still hold, and the extension's checksum of the
//! text must match the document's.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use ide_contracts::{
    Confidence, FactLocation, FactSource, Freshness, Generations, IntelligenceState, Position,
    Provenance, QueryFact, QuerySource, QueryStep, SymbolId, WorkspacePath,
};
use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest, SemanticResponse};
use ide_languages::provider::{LanguageProvider, ProviderRole};
use ide_languages::queries::{self, At, MAX_QUERIES, QueryReply, ReadQuery};

use crate::Ide;
use crate::documents::DocumentId;
use crate::invalidations::Invalidation;
use crate::semantics::Purpose;
use crate::session::SemanticStatus;

/// The compiler's answer about one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilerQueries {
    pub facts: Vec<QueryFact>,
    pub source: FactSource,
    /// The build context answered for (a target framework), and every one
    /// the document is compiled for.
    pub context: Option<String>,
    pub contexts: Vec<String>,
    /// Why the answer may not cover everything.
    pub partial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer<T> {
    Waiting,
    Ready(T),
    /// No answer, and why.
    Unavailable(String),
}

/// The queries of one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryReport {
    pub document: DocumentId,
    pub path: PathBuf,
    /// The document revision both answers are about.
    pub revision: u64,
    pub preliminary: Answer<Vec<QueryFact>>,
    pub compiler: Answer<CompilerQueries>,
    /// A build selection the server does not follow.
    pub context_note: Option<String>,
}

impl QueryReport {
    /// The facts to show: the compiler's when there are any to trust, the
    /// preliminary ones until then.
    pub fn facts(&self) -> &[QueryFact] {
        match (&self.compiler, &self.preliminary) {
            (Answer::Ready(c), _) => &c.facts,
            (_, Answer::Ready(p)) => p,
            _ => &[],
        }
    }
}

#[derive(Debug)]
struct Reading {
    document: DocumentId,
    revision: u64,
    answer: Receiver<Option<Vec<ReadQuery>>>,
}

#[derive(Debug, Default)]
pub(crate) struct QueryState {
    report: Option<QueryReport>,
    reading: Option<Reading>,
    /// The document has a server but is not attached to it yet (the
    /// project is still being discovered, or another server is ending):
    /// ask it then, for this build context.
    unasked: Option<Option<String>>,
}

struct Now<'a> {
    ide: &'a Ide,
    generations: Generations,
}

impl Freshness for Now<'_> {
    fn generations(&self) -> Generations {
        self.generations
    }
    fn revision(&self, path: &WorkspacePath) -> Option<u64> {
        let report = self.ide.query_report()?;
        let (at, _) = self.ide.fact_place(&report.path)?;
        (at == *path)
            .then(|| self.ide.document(report.document))
            .flatten()
            .map(|d| d.revision().0)
    }
}

impl Ide {
    fn query_provider(&self, id: DocumentId) -> Option<Arc<dyn LanguageProvider>> {
        let language = self.documents.get(&id)?.language.clone();
        self.language_provider(&language, ProviderRole::Project)
            .filter(|p| p.queries().is_some())
    }

    /// Whether the document's language has query facts at all.
    pub fn reads_queries(&self, id: DocumentId) -> bool {
        self.query_provider(id).is_some()
    }

    /// Read the queries of document `id`: preliminary facts from syntax at
    /// once, and the compiler's when the language server has them.
    pub fn inspect_queries(&mut self, id: DocumentId) -> Result<(), String> {
        let provider = self
            .query_provider(id)
            .ok_or("No query analysis for this language yet")?;
        let doc = self.documents.get(&id).ok_or("no document")?;
        let (path, revision, text) = (doc.path.clone(), doc.revision().0, doc.text.text());
        if self.fact_place(&path).is_none() {
            return Err("Open a file of the workspace first".into());
        }
        let (tx, answer) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let reader = Arc::clone(&provider);
        std::thread::Builder::new()
            .name("query-facts".into())
            .spawn(move || {
                let _ = tx.send(reader.queries().and_then(|q| q.preliminary(&text)));
                waker();
            })
            .map_err(|e| format!("could not start reading: {e}"))?;
        self.semantic.queries.reading = Some(Reading {
            document: id,
            revision,
            answer,
        });
        let project = self.project_context_for(&path).map(|p| p.id.clone());
        let selected = project
            .as_deref()
            .map(|p| self.project_selections(p))
            .unwrap_or_default();
        let context = provider.queries().and_then(|q| q.context(&selected));
        // A selection the request carries itself is followed; any other is
        // subject to what the server was launched with.
        let context_note = project.as_deref().and_then(|p| {
            let mut c = self.semantic_context(p);
            if context.is_some() && c.selected.iter().all(|(key, _)| key == "project.variant") {
                c.applied = true;
            }
            let name = self.project_model.model().project(p).map(|m| m.name());
            c.note(name.as_deref().unwrap_or(p))
        });
        let compiler = self.start_compiler_queries(id, context);
        self.semantic.queries.report = Some(QueryReport {
            document: id,
            path,
            revision,
            preliminary: Answer::Waiting,
            compiler,
            context_note,
        });
        self.mark(Invalidation::Search);
        Ok(())
    }

    fn start_compiler_queries(
        &mut self,
        id: DocumentId,
        context: Option<String>,
    ) -> Answer<CompilerQueries> {
        let attached = self.documents.get(&id).is_some_and(|d| d.service.is_some());
        if !attached
            && matches!(
                self.language_status(id).semantic,
                SemanticStatus::Service { .. }
            )
        {
            self.semantic.queries.unasked = Some(context);
            return Answer::Waiting;
        }
        self.semantic.queries.unasked = None;
        match self.ask_compiler_queries(id, context) {
            Ok(()) => Answer::Waiting,
            Err(why) => Answer::Unavailable(why),
        }
    }

    fn ask_compiler_queries(
        &mut self,
        id: DocumentId,
        context: Option<String>,
    ) -> Result<(), String> {
        let (key, _) = self
            .semantic_target(id, SemanticOp::QueryFacts)
            .map_err(|why| {
                // Say which server could, not that this one cannot.
                if why.contains("does not support") {
                    format!("{why}. {COMPILER_HINT}")
                } else {
                    why
                }
            })?;
        let extension = self
            .services
            .launched_config(&key)
            .and_then(|c| c.startup.as_ref())
            .and_then(|s| s.extension.as_ref())
            .ok_or(COMPILER_HINT)?;
        let request = SemanticRequest::QueryFacts {
            handler: extension.queries.clone(),
            message: serde_json::json!({
                "contract": extension.contract,
                "framework": context,
                "maxChains": MAX_QUERIES,
            }),
        };
        self.send_semantic(id, request, Purpose::Plain)
    }

    /// The compiler's answer arrived (or will not).
    pub(crate) fn finish_queries(
        &mut self,
        id: DocumentId,
        revision: u64,
        generation: u64,
        stale: Option<&'static str>,
        result: Result<SemanticResponse, String>,
    ) {
        let answer = match (stale, result) {
            (Some(why), _) => Err(format!("The answer was dropped: {why}")),
            (None, Err(why)) => Err(why),
            (None, Ok(SemanticResponse::ExtensionAnswer(json))) => {
                self.compiler_queries(id, revision, generation, &json)
            }
            (None, Ok(_)) => Err("unexpected language server answer".into()),
        };
        if let Some(report) = &mut self.semantic.queries.report
            && report.document == id
            && report.revision == revision
        {
            report.compiler = match answer {
                Ok(facts) => Answer::Ready(facts),
                Err(why) => Answer::Unavailable(why),
            };
        }
        self.mark(Invalidation::Search);
    }

    fn compiler_queries(
        &self,
        id: DocumentId,
        revision: u64,
        generation: u64,
        json: &str,
    ) -> Result<CompilerQueries, String> {
        let doc = self.documents.get(&id).ok_or("the document was closed")?;
        let extension = doc
            .service
            .as_ref()
            .and_then(|key| self.services.launched_config(key))
            .and_then(|c| c.startup.as_ref())
            .and_then(|s| s.extension.as_ref())
            .ok_or("the language server changed")?;
        let reply = QueryReply::parse(json, extension.contract)?;
        if reply.checksum != queries::checksum(&doc.text.text()) {
            return Err("the language server analysed another version of the text".into());
        }
        let source =
            FactSource::new(&extension.id, &extension.version).map_err(|e| e.to_string())?;
        let provenance = Provenance {
            source: source.clone(),
            confidence: Confidence::Authoritative,
            generations: Generations {
                project: self.project_generation(),
                provider: generation,
            },
        };
        let mut partial = Vec::new();
        if reply.incomplete {
            partial.push("the file has compile errors, so queries may be missing");
        }
        if reply.truncated {
            partial.push("the file has more queries than are read");
        }
        Ok(CompilerQueries {
            facts: self.query_facts(id, revision, reply.chains, &provenance)?,
            source,
            context: reply.framework,
            contexts: reply.frameworks,
            partial: (!partial.is_empty()).then(|| partial.join("; ")),
        })
    }

    /// `read` as facts about document `id`. A place outside the text
    /// refuses them all: they describe something else.
    fn query_facts(
        &self,
        id: DocumentId,
        revision: u64,
        read: Vec<ReadQuery>,
        provenance: &Provenance,
    ) -> Result<Vec<QueryFact>, String> {
        let doc = self.documents.get(&id).ok_or("the document was closed")?;
        let (path, _) = self
            .fact_place(&doc.path)
            .ok_or("the document is outside the workspace")?;
        let lines = doc.text.len_lines();
        let place = |start: At, end: At| {
            if end.line as usize >= lines {
                return Err("a place lies outside the document".to_owned());
            }
            FactLocation::new(
                path.clone(),
                Position::from(start),
                Position::from(end),
                revision,
            )
            .map_err(|e| e.to_string())
        };
        read.into_iter()
            .map(|q| {
                let fact = QueryFact {
                    location: place(q.start, q.end)?,
                    form: q.form,
                    source: QuerySource {
                        location: place(q.source.start, q.source.end)?,
                        type_name: q.source.type_name,
                        element: q.source.element,
                        flow: q.source.flow,
                    },
                    steps: q
                        .steps
                        .into_iter()
                        .map(|s| {
                            Ok(QueryStep {
                                name: s.name,
                                location: place(s.start, s.end)?,
                                // Longer ids than the contract allows are
                                // left out, not cut: a cut id is another.
                                symbol: s.symbol.and_then(|v| {
                                    SymbolId::stable(provenance.source.provider(), &v).ok()
                                }),
                                container: s.container,
                                type_name: s.type_name,
                                element: s.element,
                                flow: s.flow,
                                execution: s.execution,
                                evidence: s.evidence,
                            })
                        })
                        .collect::<Result<_, String>>()?,
                    iterated: q.iterated,
                    quoted: q.quoted,
                    provenance: provenance.clone(),
                };
                if fact.claims_fit_confidence() {
                    Ok(fact)
                } else {
                    Err("a preliminary fact claims more than syntax shows".into())
                }
            })
            .collect()
    }

    fn project_generation(&self) -> u64 {
        self.project_model.model().generation
    }

    pub fn query_report(&self) -> Option<&QueryReport> {
        self.semantic.queries.report.as_ref()
    }

    /// How far the report can be relied on now.
    pub fn query_intelligence(&self) -> IntelligenceState {
        let Some(report) = self.query_report() else {
            return IntelligenceState::Unavailable("nothing was asked".into());
        };
        let edited = self
            .document(report.document)
            .is_none_or(|d| d.revision().0 != report.revision);
        let provider = self
            .document(report.document)
            .and_then(|d| d.service.as_ref())
            .and_then(|key| self.services.generation(key))
            .unwrap_or(0);
        let now = Now {
            ide: self,
            generations: Generations {
                project: self.project_generation(),
                provider,
            },
        };
        if edited {
            return IntelligenceState::Stale;
        }
        match (&report.compiler, &report.preliminary) {
            (Answer::Ready(c), _) if c.facts.iter().any(|f| !f.is_current(&now)) => {
                IntelligenceState::Stale
            }
            (Answer::Ready(c), _) => match c.partial.as_ref().or(report.context_note.as_ref()) {
                Some(why) => IntelligenceState::Partial(why.clone()),
                None => IntelligenceState::Ready,
            },
            (Answer::Waiting, _) => IntelligenceState::Partial("asking the compiler".into()),
            (Answer::Unavailable(why), Answer::Unavailable(_)) => {
                IntelligenceState::Unavailable(why.clone())
            }
            (Answer::Unavailable(why), _) => IntelligenceState::Partial(why.clone()),
        }
    }

    pub fn close_queries(&mut self) {
        if self.semantic.queries.report.take().is_some() {
            self.semantic.queries.reading = None;
            self.semantic.queries.unasked = None;
            self.cancel_queries();
            self.mark(Invalidation::Search);
        }
    }

    /// Open the place a query or operator is written at.
    pub fn open_query_place(&mut self, at: &FactLocation) -> Vec<crate::IdeEvent> {
        let mut events = Vec::new();
        let Some(path) = self
            .semantic
            .queries
            .report
            .as_ref()
            .map(|r| r.path.clone())
        else {
            return events;
        };
        self.go_to_path(
            &path,
            ide_text::Utf16Position {
                line: at.start.line,
                character: at.start.character,
            },
            &mut events,
        );
        events
    }

    /// Collect the preliminary answer (from [`Ide::poll`]).
    pub(crate) fn query_tick(&mut self) {
        if let Some(context) = self.semantic.queries.unasked.clone()
            && let Some(id) = self.semantic.queries.report.as_ref().map(|r| r.document)
        {
            let edited = self.query_intelligence() == IntelligenceState::Stale;
            let answer = if edited {
                self.semantic.queries.unasked = None;
                Answer::Unavailable("the document changed before it was asked".into())
            } else {
                self.start_compiler_queries(id, context)
            };
            if self.semantic.queries.unasked.is_some() {
                // Still waiting for its server.
            } else if let Some(report) = &mut self.semantic.queries.report {
                report.compiler = answer;
                self.mark(Invalidation::Search);
            }
        }
        // A request that was cancelled with the rest of the semantic state
        // (trust revoked, folder closed) gets no answer.
        let waiting = self.semantic.queries.unasked.is_some()
            || self.semantic_pending(SemanticOp::QueryFacts);
        let stale = self.query_intelligence() == IntelligenceState::Stale;
        if let Some(report) = &mut self.semantic.queries.report
            && report.compiler == Answer::Waiting
            && !waiting
        {
            let why = if stale {
                "the document changed; the answer for its earlier text was dropped"
            } else {
                "the request was cancelled"
            };
            report.compiler = Answer::Unavailable(why.into());
            self.mark(Invalidation::Search);
        }
        let Some(reading) = &self.semantic.queries.reading else {
            return;
        };
        let read = match reading.answer.try_recv() {
            Ok(read) => read,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let (id, revision) = (reading.document, reading.revision);
        self.semantic.queries.reading = None;
        let provenance = FactSource::new("sorite.syntax", env!("CARGO_PKG_VERSION"))
            .map(|source| Provenance {
                source,
                confidence: Confidence::Approximate,
                generations: Generations::default(),
            })
            .map_err(|e| e.to_string());
        let answer = read
            .ok_or_else(|| "The file is too large to read its syntax".to_owned())
            .and_then(|read| self.query_facts(id, revision, read, &provenance?));
        if let Some(report) = &mut self.semantic.queries.report
            && report.document == id
            && report.revision == revision
        {
            report.preliminary = match answer {
                Ok(facts) => Answer::Ready(facts),
                Err(why) => Answer::Unavailable(why),
            };
        }
        self.mark(Invalidation::Search);
    }
}

const COMPILER_HINT: &str =
    "The compiler's facts need the experimental Roslyn language server with Sorite's extension";
