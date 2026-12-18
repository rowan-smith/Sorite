//! The semantic fact model (P4-002, ADR 0099): what Sorite knows about
//! code, and how sure it is.
//!
//! A [`Fact`] says that a symbol stands in a [`Relation`] to another symbol
//! or to a location, with [`Provenance`]: which provider said so, how
//! certain the answer is ([`Confidence`]) and for which document revision
//! and generations it holds. A fact is valid only while those match
//! ([`Provenance::is_current`]); consumers never use one without asking.
//!
//! Language servers are one source among several: each provider declares a
//! [`Tier`] per relation ([`ProviderTiers`]), from nothing to a
//! compiler-backed model, and the optional analysis host protocol
//! (`analysis_host`) lets providers that know more than LSP export facts.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ContractError, Position, WorkspacePath};

/// Longest symbol identity value, in bytes.
pub const MAX_SYMBOL_ID: usize = 512;
/// Longest provider id, in bytes.
pub const MAX_PROVIDER_ID: usize = 128;

/// How a symbol identity was made, which says how long it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IdentityScope {
    /// The provider's own stable id (a compiler's symbol key, a moniker):
    /// the same symbol has it across sessions and revisions.
    Stable,
    /// Made up for one provider generation (most language servers give
    /// no identity): valid only with the generation it carries.
    Session,
}

/// Who knows a symbol and by what name. Opaque: never parsed, only
/// compared.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "SymbolIdData", into = "SymbolIdData")]
pub struct SymbolId {
    scope: IdentityScope,
    provider: String,
    value: String,
    /// For [`IdentityScope::Session`], the provider generation it belongs
    /// to; 0 for stable ids.
    generation: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SymbolIdData {
    scope: IdentityScope,
    provider: String,
    value: String,
    #[serde(default)]
    generation: u64,
}

impl SymbolId {
    /// A provider's stable id.
    pub fn stable(provider: &str, value: &str) -> Result<Self, ContractError> {
        Self::check(IdentityScope::Stable, provider, value, 0)
    }

    /// An id valid for one provider `generation` only.
    pub fn session(provider: &str, value: &str, generation: u64) -> Result<Self, ContractError> {
        Self::check(IdentityScope::Session, provider, value, generation)
    }

    fn check(
        scope: IdentityScope,
        provider: &str,
        value: &str,
        generation: u64,
    ) -> Result<Self, ContractError> {
        if !valid_provider(provider) {
            return Err(ContractError::invalid(
                "symbol id",
                "a provider id is plain ASCII of at most 128 bytes",
            ));
        }
        if value.is_empty() || value.len() > MAX_SYMBOL_ID || value.chars().any(char::is_control) {
            return Err(ContractError::invalid(
                "symbol id",
                "a symbol id is plain text of 1 to 512 bytes",
            ));
        }
        Ok(Self {
            scope,
            provider: provider.to_owned(),
            value: value.to_owned(),
            generation: if scope == IdentityScope::Stable {
                0
            } else {
                generation
            },
        })
    }

    pub fn scope(&self) -> IdentityScope {
        self.scope
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the id still names the same symbol under `generations`.
    pub fn holds(&self, generations: &Generations) -> bool {
        self.scope == IdentityScope::Stable || self.generation == generations.provider
    }
}

impl TryFrom<SymbolIdData> for SymbolId {
    type Error = ContractError;
    fn try_from(d: SymbolIdData) -> Result<Self, Self::Error> {
        Self::check(d.scope, &d.provider, &d.value, d.generation)
    }
}

impl From<SymbolId> for SymbolIdData {
    fn from(s: SymbolId) -> Self {
        Self {
            scope: s.scope,
            provider: s.provider,
            value: s.value,
            generation: s.generation,
        }
    }
}

fn valid_provider(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_PROVIDER_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/:@".contains(&b))
}

/// What a fact says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Relation {
    /// The symbol is declared at the location.
    Declares,
    /// The symbol is defined (its body) at the location.
    Defines,
    /// The location refers to the symbol.
    References,
    /// The symbol implements the other (a type an interface, a method a
    /// trait method).
    Implements,
    /// The symbol overrides the other.
    Overrides,
    /// The symbol calls the other.
    Calls,
    /// The file or symbol imports the other.
    Imports,
    /// The symbol (a test) tests the other.
    Tests,
    /// The symbol (or file) is generated from the other.
    Generates,
}

impl Relation {
    pub const ALL: [Relation; 9] = [
        Self::Declares,
        Self::Defines,
        Self::References,
        Self::Implements,
        Self::Overrides,
        Self::Calls,
        Self::Imports,
        Self::Tests,
        Self::Generates,
    ];
}

/// How certain a fact is, most certain first. Ordered: a consumer that
/// needs at least `Derived` accepts `Authoritative` too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    /// From the compiler's own model of the program (a compiler-backed
    /// analysis host, the build's resolved graph).
    Authoritative,
    /// From a semantic analysis that may be incomplete: a language
    /// server's answer, a resolved but not compiled model.
    Derived,
    /// From syntax alone (Tree-sitter, a manifest parse): right shape,
    /// names unresolved.
    Approximate,
    /// From text matching: may be a comment, a string or another symbol of
    /// the same name.
    Textual,
}

impl Confidence {
    /// At least as certain as `floor`.
    pub fn at_least(self, floor: Confidence) -> bool {
        self <= floor
    }
}

/// How far a provider goes for one relation, least first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    /// It does not know the relation.
    #[default]
    None,
    /// It answers live questions (a language server request) but cannot
    /// export the relation for an index.
    LiveQuery,
    /// It can export the relation for every file, for an index.
    IndexableExport,
    /// It exports the compiler's own model: answers are authoritative.
    CompilerModel,
}

impl Tier {
    /// The confidence a fact from this tier carries at best.
    pub fn confidence(self) -> Option<Confidence> {
        match self {
            Tier::None => None,
            Tier::LiveQuery | Tier::IndexableExport => Some(Confidence::Derived),
            Tier::CompilerModel => Some(Confidence::Authoritative),
        }
    }
}

/// A provider's tier for each relation; relations not listed have the
/// default.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderTiers {
    pub default: Tier,
    #[serde(default)]
    pub relations: BTreeMap<Relation, Tier>,
}

impl ProviderTiers {
    /// Every relation at `tier`.
    pub fn uniform(tier: Tier) -> Self {
        Self {
            default: tier,
            relations: BTreeMap::new(),
        }
    }

    pub fn with(mut self, relation: Relation, tier: Tier) -> Self {
        self.relations.insert(relation, tier);
        self
    }

    pub fn tier(&self, relation: Relation) -> Tier {
        self.relations
            .get(&relation)
            .copied()
            .unwrap_or(self.default)
    }
}

/// Which provider, at which version.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "SourceData", into = "SourceData")]
pub struct FactSource {
    provider: String,
    version: String,
}

#[derive(Serialize, Deserialize)]
struct SourceData {
    provider: String,
    #[serde(default)]
    version: String,
}

impl FactSource {
    /// `version` may be empty when the provider gives none.
    pub fn new(provider: &str, version: &str) -> Result<Self, ContractError> {
        if !valid_provider(provider) || version.len() > 64 || version.chars().any(char::is_control)
        {
            return Err(ContractError::invalid(
                "fact source",
                "a provider id and a plain version of at most 64 bytes",
            ));
        }
        Ok(Self {
            provider: provider.to_owned(),
            version: version.to_owned(),
        })
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn version(&self) -> &str {
        &self.version
    }
}

impl TryFrom<SourceData> for FactSource {
    type Error = ContractError;
    fn try_from(d: SourceData) -> Result<Self, Self::Error> {
        Self::new(&d.provider, &d.version)
    }
}

impl From<FactSource> for SourceData {
    fn from(s: FactSource) -> Self {
        Self {
            provider: s.provider,
            version: s.version,
        }
    }
}

impl fmt::Display for FactSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.version.is_empty() {
            f.write_str(&self.provider)
        } else {
            write!(f, "{} {}", self.provider, self.version)
        }
    }
}

/// The generations a fact was computed under: the project model (a
/// manifest, a lockfile or the toolchain changed) and the provider (its
/// process restarted, its configuration changed).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct Generations {
    pub project: u64,
    pub provider: u64,
}

/// Where a fact holds: a file, a range in it, and the file's revision the
/// range belongs to (the document revision for an open file, the content
/// fingerprint's generation for a closed one).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "LocationData")]
pub struct FactLocation {
    pub path: WorkspacePath,
    pub start: Position,
    pub end: Position,
    pub revision: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocationData {
    path: WorkspacePath,
    start: Position,
    end: Position,
    revision: u64,
}

impl TryFrom<LocationData> for FactLocation {
    type Error = ContractError;
    fn try_from(d: LocationData) -> Result<Self, Self::Error> {
        Self::new(d.path, d.start, d.end, d.revision)
    }
}

impl FactLocation {
    pub fn new(
        path: WorkspacePath,
        start: Position,
        end: Position,
        revision: u64,
    ) -> Result<Self, ContractError> {
        if end < start {
            return Err(ContractError::invalid(
                "fact location",
                "the range ends before it starts",
            ));
        }
        Ok(Self {
            path,
            start,
            end,
            revision,
        })
    }
}

/// Where a fact came from and what it holds for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub source: FactSource,
    pub confidence: Confidence,
    pub generations: Generations,
}

/// What a consumer checks a fact against: the generations now, and the
/// current revision of a file (`None` when the file is gone).
pub trait Freshness {
    fn generations(&self) -> Generations;
    fn revision(&self, path: &WorkspacePath) -> Option<u64>;
}

impl Provenance {
    /// Valid under the current generations (a location's revision is
    /// checked by [`Fact::is_current`]).
    pub fn is_current(&self, now: &Generations) -> bool {
        self.generations == *now
    }
}

/// What a relation points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum FactTarget {
    Symbol(SymbolId),
    Location(FactLocation),
}

/// One thing known about code.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    /// The symbol the fact is about; `None` for a fact about a place only
    /// (a textual match, an import of a file).
    pub subject: Option<SymbolId>,
    pub relation: Relation,
    pub target: FactTarget,
    pub provenance: Provenance,
}

impl Fact {
    /// Valid now: generations match, every session id still holds, and a
    /// location's file is at the revision the fact was computed for.
    pub fn is_current(&self, now: &dyn Freshness) -> bool {
        let generations = now.generations();
        if !self.provenance.is_current(&generations) {
            return false;
        }
        if self
            .subject
            .as_ref()
            .is_some_and(|s| !s.holds(&generations))
        {
            return false;
        }
        match &self.target {
            FactTarget::Symbol(s) => s.holds(&generations),
            FactTarget::Location(l) => now.revision(&l.path) == Some(l.revision),
        }
    }
}

/// How much a feature knows right now (owner brief 2026-12-18): shown to
/// the person and given to every consumer with the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "reason", rename_all = "camelCase")]
pub enum IntelligenceState {
    /// Answers cover the workspace at the current revision.
    Ready,
    /// Answers are current but incomplete (indexing, a provider at a low
    /// tier, a limit reached); the reason says which.
    Partial(String),
    /// Answers are from an earlier revision or generation; refreshing.
    Stale,
    /// Nothing can answer; the reason says why (no provider, untrusted
    /// folder, a tool missing).
    Unavailable(String),
}

impl IntelligenceState {
    /// The state of an answer made of `facts`, judged against `now`, from
    /// providers that cover `complete` (false: partial).
    pub fn of(facts: &[Fact], now: &dyn Freshness, complete: bool, why: &str) -> Self {
        if facts.iter().any(|f| !f.is_current(now)) {
            IntelligenceState::Stale
        } else if complete {
            IntelligenceState::Ready
        } else {
            IntelligenceState::Partial(why.to_owned())
        }
    }
}
