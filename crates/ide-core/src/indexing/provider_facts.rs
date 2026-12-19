//! Facts a provider exports in bulk (P4-006): declarations and references
//! from a provider that offers an export or batch query, kept in the
//! index with the provider's version and generations (ADR 0099).
//!
//! - **Never shown stale.** Each provider's current generations are kept
//!   beside its facts; [`set_generations`] moves them when the project or
//!   the provider changes, and a read keeps only facts recorded under the
//!   current ones. Nothing is rewritten for that: stale facts stay until
//!   the next export replaces them, and are counted, never returned.
//! - **One export replaces the last** for that provider.
//! - **Bounded and checked.** An export over [`MAX_DECLARATIONS`] or
//!   [`MAX_REFERENCES`], with a relation other than the one its list
//!   holds, a target that is not a location, a confidence of `Textual`,
//!   or generations other than the export's own, is refused whole.
//!
//! No provider in this build exports facts (the analysis host has no real
//! implementation yet, P4-002); the store, its checks and the merge into
//! symbol search are in place for the first that does.

use ide_contracts::{Confidence, Fact, FactSource, FactTarget, Generations, Relation, SymbolId};
use ide_index_store::{Batch, FamilySpec, IndexStore, StoreError};
use ide_languages::declarations::DeclarationKind;
use serde::{Deserialize, Serialize};

pub const PROVIDER_FACTS_FAMILY: FamilySpec = FamilySpec {
    name: "sorite.index.provider-facts",
    schema: 1,
};
/// Most declarations in one export.
pub const MAX_DECLARATIONS: usize = 200_000;
/// Most references in one export.
pub const MAX_REFERENCES: usize = 1_000_000;
/// Longest declaration name kept, in bytes.
const MAX_NAME: usize = 256;

/// A declaration with what symbol search needs: its name and kind (the
/// fact's symbol id is opaque).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedDeclaration {
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
    /// `Declares`, subject the symbol, target its location.
    pub fact: Fact,
}

/// One provider's export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactExport {
    pub source: FactSource,
    /// The generations the export was made under.
    pub generations: Generations,
    pub declarations: Vec<ExportedDeclaration>,
    /// `References`, subject the symbol, target the referring location.
    pub references: Vec<Fact>,
}

/// What [`ingest`] stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ingested {
    pub declarations: usize,
    pub references: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct Current {
    generations: Generations,
    version: String,
}

fn provider_prefix(provider: &str) -> Vec<u8> {
    let mut k = provider.as_bytes().to_vec();
    k.push(0);
    k
}

fn key(provider: &str, tag: u8, n: u32) -> Vec<u8> {
    let mut k = provider_prefix(provider);
    k.push(tag);
    k.extend_from_slice(&n.to_be_bytes());
    k
}

fn current_key(provider: &str) -> Vec<u8> {
    let mut k = provider_prefix(provider);
    k.push(b'G');
    k
}

fn check(export: &FactExport) -> Result<(), String> {
    if export.declarations.len() > MAX_DECLARATIONS {
        return Err(format!("more than {MAX_DECLARATIONS} declarations"));
    }
    if export.references.len() > MAX_REFERENCES {
        return Err(format!("more than {MAX_REFERENCES} references"));
    }
    let fact_ok = |f: &Fact, relation: Relation| -> Result<(), String> {
        if f.relation != relation {
            return Err(format!("a {:?} fact in the {relation:?} list", f.relation));
        }
        if f.subject.is_none() || !matches!(f.target, FactTarget::Location(_)) {
            return Err("a fact without a symbol or a location".into());
        }
        if f.provenance.confidence == Confidence::Textual {
            return Err("textual facts are not exported facts".into());
        }
        if f.provenance.source != export.source || f.provenance.generations != export.generations {
            return Err("a fact from another provider or generation".into());
        }
        Ok(())
    };
    for d in &export.declarations {
        fact_ok(&d.fact, Relation::Declares)?;
        if d.name.is_empty() || d.name.len() > MAX_NAME || d.name.chars().any(char::is_control) {
            return Err(
                "a declaration name that is empty, too long or has control characters".into(),
            );
        }
        if DeclarationKind::from_label(&d.kind).is_none() {
            return Err(format!("unknown declaration kind `{}`", d.kind));
        }
    }
    for r in &export.references {
        fact_ok(r, Relation::References)?;
    }
    Ok(())
}

/// Store `export` in place of the provider's previous one, and make its
/// generations current. Run it off the owner thread.
pub fn ingest(store: &IndexStore, export: &FactExport) -> Result<Ingested, String> {
    check(export)?;
    let provider = export.source.provider();
    let prefix = provider_prefix(provider);
    let snap = match store.read(&PROVIDER_FACTS_FAMILY) {
        Ok(s) => Some(s),
        Err(StoreError::Missing) => None,
        Err(e) => return Err(e.to_string()),
    };
    let mut batch = Batch::new();
    let err = |e: StoreError| e.to_string();
    if let Some(snap) = &snap {
        let mut old = Vec::new();
        snap.visit_prefix(&prefix, &mut |k, _| {
            old.push(k.to_vec());
            true
        })
        .map_err(err)?;
        for k in old {
            batch.delete(&k).map_err(err)?;
        }
    }
    for (i, d) in export.declarations.iter().enumerate() {
        let value = serde_json::to_vec(d).map_err(|e| e.to_string())?;
        batch
            .put(&key(provider, b'D', i as u32), &value)
            .map_err(err)?;
    }
    for (i, r) in export.references.iter().enumerate() {
        let value = serde_json::to_vec(r).map_err(|e| e.to_string())?;
        batch
            .put(&key(provider, b'R', i as u32), &value)
            .map_err(err)?;
    }
    let current = Current {
        generations: export.generations,
        version: export.source.version().to_owned(),
    };
    batch
        .put(
            &current_key(provider),
            &serde_json::to_vec(&current).map_err(|e| e.to_string())?,
        )
        .map_err(err)?;
    store.write(&PROVIDER_FACTS_FAMILY, &batch).map_err(err)?;
    Ok(Ingested {
        declarations: export.declarations.len(),
        references: export.references.len(),
    })
}

/// The provider's generations moved (a project or provider change): its
/// stored facts stop being returned until it exports again.
pub fn set_generations(
    store: &IndexStore,
    provider: &str,
    generations: Generations,
) -> Result<(), String> {
    let snap = match store.read(&PROVIDER_FACTS_FAMILY) {
        Ok(s) => s,
        Err(StoreError::Missing) => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let Some(old) = snap
        .get(&current_key(provider))
        .map_err(|e| e.to_string())?
    else {
        return Ok(());
    };
    let mut current: Current = serde_json::from_slice(&old).map_err(|e| e.to_string())?;
    current.generations = generations;
    let mut batch = Batch::new();
    batch
        .put(
            &current_key(provider),
            &serde_json::to_vec(&current).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    store
        .write(&PROVIDER_FACTS_FAMILY, &batch)
        .map_err(|e| e.to_string())
}

/// Current facts of every provider, and how many stored ones were stale.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CurrentFacts {
    pub declarations: Vec<ExportedDeclaration>,
    pub references: Vec<Fact>,
    pub stale: usize,
}

/// Read the current facts: declarations whose name `matches`, and the
/// references of the symbols in `references_of` (none when empty).
pub fn read_current(
    store: &IndexStore,
    matches: &mut dyn FnMut(&ExportedDeclaration) -> bool,
    references_of: &[SymbolId],
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<CurrentFacts, String> {
    let snap = match store.read(&PROVIDER_FACTS_FAMILY) {
        Ok(s) => s,
        Err(StoreError::Missing) => return Ok(CurrentFacts::default()),
        Err(e) => return Err(e.to_string()),
    };
    let mut out = CurrentFacts::default();
    // Keys sort by provider, then tag: `D` < `G` < `R`, so a provider's
    // generations are known before its references but not before its
    // declarations; declarations are held until then.
    let mut provider: Option<Vec<u8>> = None;
    let mut generations: Option<Generations> = None;
    let mut held: Vec<ExportedDeclaration> = Vec::new();
    let mut failed: Option<String> = None;
    let flush = |held: &mut Vec<ExportedDeclaration>,
                 generations: Option<Generations>,
                 out: &mut CurrentFacts| {
        for d in held.drain(..) {
            if Some(d.fact.provenance.generations) == generations {
                out.declarations.push(d);
            } else {
                out.stale += 1;
            }
        }
    };
    snap.visit_prefix(b"", &mut |k, v| {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        let Some(split) = k.iter().position(|b| *b == 0) else {
            return true;
        };
        let (name, rest) = (&k[..split], &k[split + 1..]);
        if provider.as_deref() != Some(name) {
            flush(&mut held, generations, &mut out);
            provider = Some(name.to_vec());
            generations = None;
        }
        match rest.first() {
            Some(b'D') => match serde_json::from_slice::<ExportedDeclaration>(v) {
                Ok(d) if matches(&d) => held.push(d),
                Ok(_) => {}
                Err(e) => failed = Some(e.to_string()),
            },
            Some(b'G') => match serde_json::from_slice::<Current>(v) {
                Ok(c) => {
                    generations = Some(c.generations);
                    flush(&mut held, generations, &mut out);
                }
                Err(e) => failed = Some(e.to_string()),
            },
            Some(b'R') if !references_of.is_empty() => match serde_json::from_slice::<Fact>(v) {
                Ok(f) if Some(f.provenance.generations) != generations => out.stale += 1,
                Ok(f)
                    if f.subject
                        .as_ref()
                        .is_some_and(|s| references_of.contains(s)) =>
                {
                    out.references.push(f);
                }
                Ok(_) => {}
                Err(e) => failed = Some(e.to_string()),
            },
            _ => {}
        }
        failed.is_none()
    })
    .map_err(|e| e.to_string())?;
    flush(&mut held, generations, &mut out);
    if let Some(e) = failed {
        return Err(format!("a stored fact could not be read: {e}"));
    }
    Ok(out)
}
