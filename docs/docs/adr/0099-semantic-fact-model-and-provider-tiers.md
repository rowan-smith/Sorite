# 0099: Semantic fact model and provider tiers

- Status: Accepted 2026-12-19 (owner, P4-006 checkpoint). Proposed (P4-002, 2026-12-18).
- Date: 2026-12-18
- Builds on: [0041](./0041-advanced-semantic-intelligence.md) (results tied to revisions), [0050](./0050-platform-contracts-crate.md) (shared contract vocabulary), [0095](./0095-in-process-language-analysers.md) (in-process analysers)

## Context

Today every semantic answer comes live from a language server or from Tree-sitter, and each feature has its own result type (`LocationList`, `Outline`, `Occurrences`, `SymbolSearch`). Phase 3 012 ties those results to a document revision and drops stale ones, but nothing says **how sure** an answer is or **who** gave it. Phase 4 adds consumers that must tell a compiler fact from a guess: the index (P4-003 to P4-006), change impact, inspections, refactoring and agents. The owner's brief of 2026-12-18 makes authority, provenance, confidence and freshness contracts mandatory for every consumer, together with the intelligence states ready, partial, stale and unavailable.

## Decision

1. **One fact type.** A `Fact` says that a subject symbol stands in a `Relation` to a symbol or a location, with `Provenance`: source (provider id and version), `Confidence` and the `Generations` (project, provider) it was computed under. Locations carry the file revision. Types live in `ide-contracts` (`wire::facts`), beside the other shared contract data; no new crate.
2. **Nine relations**, limited to what a Phase 4 consumer needs: declares, defines, references, implements, overrides, calls, imports, tests, generates. The enum is non-exhaustive; adding one is a minor version.
3. **Four confidence classes, ordered:** authoritative (the compiler's own model), derived (a language server or a resolved model), approximate (syntax only), textual (text matching). Consumers state the floor they accept.
4. **Symbol identity is honest.** A provider's own stable id is `Stable`. Otherwise the id is `Session`: made from the place the symbol was found and valid only in the provider generation it carries. Ids are opaque and never parsed.
5. **Staleness is a rule, not a cache policy.** A fact is current only while the generations match, every session id still holds and each location's file is at the fact's revision (`Fact::is_current` against a `Freshness` the consumer supplies). `IntelligenceState::of` turns a set of facts into ready, partial, stale or unavailable.
6. **Provider tiers per relation:** none, live query, indexable export, compiler model. A tier caps the confidence a provider may claim (live query and export: derived; compiler model: authoritative).
7. **An analysis host protocol** (`sorite.language.analysisHost` 1.0, listed as Unsupported in the contract table) lets an out-of-process host that knows more than LSP (for example one built on Roslyn or JDT) export facts. Hello and welcome negotiate the version; requests carry ids and generations; any request can be cancelled; replies are bounded (4 MiB per message, 5,000 facts per reply, 16 requests in flight; more is refused, never queued). The client (`ide_language_api::analysis_host::HostClient`) drops replies to cancelled requests, refuses stale ones and refuses facts outside the query, from another source or more certain than the tier allows. This package ships the contract and a fake host only; no transport, no process and no real host.
8. **Existing features are mapped, not changed.** `ide_core::facts` expresses every navigation result (definitions, references, implementations, call and type hierarchies, outline, occurrences, workspace symbols) as facts. The caller states the confidence: language-server answers are derived, answers the core makes from syntax are approximate. Results outside every root are counted, not expressed.

## Alternatives considered

- **Extend each result type with a confidence field.** Cheap, but every consumer would still need its own staleness and identity rules; the index and agents need one vocabulary.
- **Adopt LSIF or SCIP as the model.** Both describe exports, not live answers or confidence, and neither has provider generations. A later SCIP importer can produce these facts at the indexable-export tier.
- **A new `ide-semantics` crate.** No dependency cycle requires one; `ide-contracts` already holds the shared wire types.

## Consequences

- Consumers can show and reason about how sure an answer is, and refuse stale facts by rule.
- Session identities make cross-session joins impossible for most language servers; the index (P4-003) must treat them as per-generation.
- Closed files have revision 0 until the index gives them a content generation (P4-003), so a fact about a closed file goes stale only when a generation moves.
- A real analysis host needs process supervision, a transport and an owner decision on which hosts to ship; none is authorised here.

## Validation

`ide-contracts` property tests (identity, ordering, staleness) and wire shape tests; `ide-language-api` fake host tests (every relation at every tier, cancellation, stale generations, bounds, random interleavings); `ide-core` mapping tests. See the [Phase 4 ledger](../roadmap/phase-4-validation.md#p4-002).

## Amendment 2026-12-23: verified hybrid intelligence

Extend this contract with [verified hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md#verified-hybrid-intelligence-differential-verification-and-capability-promotion). Existing confidence, identity and freshness rules remain. Prefer native results only when their capability/context meets required authority, completeness and freshness and is independently verified. Compare equivalent native/provider workloads against reviewed golden/compiler evidence, not provider majority agreement. Promotion never raises confidence just because providers agree; approximate, unsupported and stale results stay explicit; unsafe operations fail closed. Reuse existing metadata and test infrastructure. No parallel production semantic engines or new host approved.
