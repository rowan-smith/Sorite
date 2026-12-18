//! Navigation results as semantic facts (P4-002, ADR 0099).
//!
//! The features that already exist keep their own result types and
//! behaviour; these functions express each result in the fact model, with
//! the source, confidence and generations the caller gives, so that later
//! consumers (the index, change impact, inspections, agents) read one
//! vocabulary. Nothing here runs a request, keeps state or changes what a
//! feature shows.
//!
//! Language servers rarely give a symbol identity, so a symbol found at a
//! place gets a session identity made from that place
//! ([`located_symbol`]), valid for the provider generation only. A result
//! outside every workspace root (a dependency or the standard library) is
//! counted in [`Mapped::outside`], not expressed: facts describe workspace
//! code.

use std::path::Path;

use ide_contracts::{
    Confidence, Fact, FactLocation, FactSource, FactTarget, Generations, Position, Provenance,
    RelPath, Relation, SymbolId, WorkspacePath,
};

use crate::semantics::{Hierarchy, LocationList, Occurrences, Outline};
use crate::symbols::SymbolSearch;
use crate::workspace::Workspace;

/// Who answered, how sure it is, and under which generations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactMapping {
    pub source: FactSource,
    pub confidence: Confidence,
    pub generations: Generations,
}

impl FactMapping {
    fn provenance(&self) -> Provenance {
        Provenance {
            source: self.source.clone(),
            confidence: self.confidence,
            generations: self.generations,
        }
    }

    fn fact(&self, subject: Option<SymbolId>, relation: Relation, target: FactTarget) -> Fact {
        Fact {
            subject,
            relation,
            target,
            provenance: self.provenance(),
        }
    }
}

/// Facts made from one result, and how many entries could not be
/// expressed because they lie outside every root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mapped {
    pub facts: Vec<Fact>,
    pub outside: usize,
}

/// Which request produced a [`LocationList`]: the list itself does not
/// say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    Definitions,
    References,
    Implementations,
    Hierarchy(Hierarchy),
}

/// Where a file is in the workspace, and the revision a fact about it is
/// computed for (the open document's revision; 0 for a file that is not
/// open, until P4-003 gives closed files a content generation).
pub type Place<'a> = &'a dyn Fn(&Path) -> Option<(WorkspacePath, u64)>;

/// The session identity of the symbol at `path`, `position`: the same
/// place gives the same id within one provider generation.
pub fn located_symbol(
    how: &FactMapping,
    path: &WorkspacePath,
    position: Position,
) -> Option<SymbolId> {
    let value = format!(
        "{}:{}#{}:{}",
        path.root.0,
        path.path.as_str(),
        position.line,
        position.character
    );
    SymbolId::session(how.source.provider(), &value, how.generations.provider).ok()
}

fn point(path: WorkspacePath, position: Position, revision: u64) -> FactLocation {
    FactLocation {
        path,
        start: position,
        end: position,
        revision,
    }
}

/// A definitions, references, implementations or hierarchy list about the
/// symbol `at`.
pub fn location_facts(
    list: &LocationList,
    navigation: Navigation,
    at: &SymbolId,
    how: &FactMapping,
    place: Place<'_>,
) -> Mapped {
    let mut mapped = Mapped::default();
    for item in &list.items {
        let Some((path, revision)) = place(&item.path) else {
            mapped.outside += 1;
            continue;
        };
        let position = Position {
            line: item.position.line,
            character: item.position.character,
        };
        let location = FactTarget::Location(point(path.clone(), position, revision));
        let relation = match navigation {
            Navigation::Definitions => Some(Relation::Defines),
            Navigation::References => Some(Relation::References),
            _ => None,
        };
        if let Some(relation) = relation {
            mapped
                .facts
                .push(how.fact(Some(at.clone()), relation, location));
            continue;
        }
        // The other end is a symbol: say where it is, then how it relates.
        let Some(other) = located_symbol(how, &path, position) else {
            mapped.outside += 1;
            continue;
        };
        mapped
            .facts
            .push(how.fact(Some(other.clone()), Relation::Declares, location));
        let (subject, relation, object) = match navigation {
            Navigation::Implementations | Navigation::Hierarchy(Hierarchy::Subtypes) => {
                (other, Relation::Implements, at.clone())
            }
            Navigation::Hierarchy(Hierarchy::Supertypes) => {
                (at.clone(), Relation::Implements, other)
            }
            Navigation::Hierarchy(Hierarchy::IncomingCalls) => (other, Relation::Calls, at.clone()),
            Navigation::Hierarchy(Hierarchy::OutgoingCalls) => (at.clone(), Relation::Calls, other),
            Navigation::Definitions | Navigation::References => unreachable!("handled above"),
        };
        mapped
            .facts
            .push(how.fact(Some(subject), relation, FactTarget::Symbol(object)));
    }
    mapped
}

/// Workspace symbol search results: each symbol is declared where it was
/// found (the start of its file when the server gave no position).
pub fn symbol_facts(search: &SymbolSearch, how: &FactMapping, place: Place<'_>) -> Mapped {
    let mut mapped = Mapped::default();
    for item in &search.items {
        let found = if item.external {
            None
        } else {
            place(&item.path)
        };
        let Some((path, revision)) = found else {
            mapped.outside += 1;
            continue;
        };
        let position = item.position.map_or(
            Position {
                line: 0,
                character: 0,
            },
            |p| Position {
                line: p.line,
                character: p.character,
            },
        );
        let Some(symbol) = located_symbol(how, &path, position) else {
            mapped.outside += 1;
            continue;
        };
        mapped.facts.push(how.fact(
            Some(symbol),
            Relation::Declares,
            FactTarget::Location(point(path, position, revision)),
        ));
    }
    mapped
}

/// A document outline: each entry is a symbol declared over its range.
/// `position` turns a char offset of the outlined revision into a
/// position.
pub fn outline_facts(
    outline: &Outline,
    path: &WorkspacePath,
    how: &FactMapping,
    position: &dyn Fn(usize) -> Position,
) -> Mapped {
    let mut mapped = Mapped::default();
    for entry in &outline.entries {
        let name = position(entry.selection.start);
        let Some(symbol) = located_symbol(how, path, name) else {
            mapped.outside += 1;
            continue;
        };
        let (start, end) = (position(entry.range.start), position(entry.range.end));
        let location = FactLocation {
            path: path.clone(),
            start,
            end: end.max(start),
            revision: outline.revision.0,
        };
        mapped.facts.push(how.fact(
            Some(symbol),
            Relation::Declares,
            FactTarget::Location(location),
        ));
    }
    mapped
}

/// Highlighted occurrences of the symbol at a caret: places that refer to
/// one symbol the server did not name, so the facts have no subject.
pub fn occurrence_facts(
    occurrences: &Occurrences,
    path: &WorkspacePath,
    how: &FactMapping,
    position: &dyn Fn(usize) -> Position,
) -> Mapped {
    let facts = occurrences
        .ranges
        .iter()
        .map(|(range, _write)| {
            let (start, end) = (position(range.start), position(range.end));
            how.fact(
                None,
                Relation::References,
                FactTarget::Location(FactLocation {
                    path: path.clone(),
                    start,
                    end: end.max(start),
                    revision: occurrences.revision.0,
                }),
            )
        })
        .collect();
    Mapped { facts, outside: 0 }
}

/// The workspace path of `path` among `roots`, by prefix (the paths in
/// navigation results are already absolute and canonical).
pub fn workspace_path(roots: &[Workspace], path: &Path) -> Option<WorkspacePath> {
    roots.iter().find_map(|root| {
        let rel = path.strip_prefix(root.root()).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        let rel = RelPath::parse(&parts?.join("/")).ok()?;
        Some(WorkspacePath {
            root: ide_contracts::RootId(root.id().0),
            path: rel,
        })
    })
}

impl crate::Ide {
    /// Where `path` is for a fact: its workspace path, and the open
    /// document's revision (0 when it is not open).
    pub fn fact_place(&self, path: &Path) -> Option<(WorkspacePath, u64)> {
        let at = workspace_path(self.roots(), path)?;
        let revision = self
            .documents()
            .find(|d| !d.untitled && d.path == path)
            .map_or(0, |d| d.text.revision().0);
        Some((at, revision))
    }

    /// The position of char `offset` in open document `id`.
    pub fn fact_position(
        &self,
        id: crate::documents::DocumentId,
        offset: usize,
    ) -> Option<Position> {
        let doc = self.document(id)?;
        let p = doc.text.char_to_utf16(offset);
        Some(Position {
            line: p.line,
            character: p.character,
        })
    }
}
