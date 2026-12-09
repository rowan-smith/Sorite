---
title: Differentiation assessment
---

# Differentiation assessment

The owner asked which capabilities could usefully distinguish Sorite, beyond predictive debugging. This page assesses each candidate and says where it sits in the plan.

:::warning[Comparisons are not yet verified]

The "comparable features elsewhere" column comes from general knowledge of these products at planning time, not from a check of their current documentation. Phase 4 package P4-001 must verify each entry, with dates, before any package below starts. No candidate is claimed to be unique.

:::

## Assessment

Ratings are low, medium or high. Cost is implementation cost on top of the foundations the roadmap already builds.

| Candidate | Comparable features elsewhere (to verify) | User value | Feasibility | Cost | Runtime cost | Decision |
|---|---|---|---|---|---|---|
| Transparent resource use and language-service control | Process and extension monitors exist in several editors; per-service budgets and unloading are less common | High | High | Low | Low when the view is closed | Phase 3 030; governance in P4H-010 |
| Evidence labels on every semantic result (authoritative, approximate, textual) | Most IDEs mix exact and textual results with limited labelling | High | High | Low | None | P4-002; applies everywhere |
| Impacted tests for a change | Commercial IDE editions and build systems offer test impact analysis, often for one ecosystem | High | Medium: good with per-test coverage, approximate otherwise | Medium | On demand | P4-024 |
| Change-impact analysis before commit or refactoring | Dependency and usage views are common; a combined pre-commit impact summary across languages is less so | High | Medium | Medium | On demand | P4-030, experimental until measured |
| API and contract change analysis | Ecosystem tools exist (semver and API-compatibility checkers, OpenAPI and protobuf diff tools); IDE integration is uneven | Medium | Medium: host existing tools | Medium | On demand | P4-030 |
| Dependency upgrade impact | Update assistants and advisory views exist; usage-aware upgrade previews are less common | Medium | Medium | Medium | On demand | P4-030 |
| Cross-language relationship navigation | Strong in some commercial IDEs for specific pairs (for example web frameworks, injected languages) | High for polyglot work | Medium to low per relation kind | High | Index cost | P4-015, limited to kinds with measured precision |
| Architecture and dependency visualisation with boundary rules | Diagram and architecture-rule tools exist, some as commercial editions or separate products | Medium | High for project level, medium for module level | Medium | Lazy | P4-031, priority P2 |
| Code evolution and historical context | History, annotations and hotspot tools exist as extensions and separate services | Medium | High | Low to medium | On demand | P4-032, priority P2 |
| Performance-aware inspections | Analyser rules exist per language; linking profiler evidence to code is less common | Medium | Medium: needs profiles | Medium | On demand | Overlay in P4-032; analyser rules through P4-016; a dedicated feature is deferred |
| Evidence-driven AI tied to deterministic intelligence | AI assistants are widespread; strict separation of proven facts from model hypotheses, with citations that resolve, is a design stance rather than a feature others lack | High | High given P4-033 | Medium | Network and tokens, opt-in | P4-033, P4-034 |
| Context-aware development workflows | Vague as stated; overlaps task, run configuration and AI features | Unclear | Unclear | Unknown | Unknown | Deferred to the backlog until a concrete workflow is named |
| Predictive debugging (existing) | Time-travel and predictive debuggers exist for particular runtimes | High | Demonstrated in a small subset | Ongoing | Bounded worker | Phase 3 020; extended in P4-027 |

## Where Sorite can honestly differ

The strongest position is not one feature. It is a combination that the architecture already favours:

1. **Honesty of results.** Every answer says how it is known.
2. **Low, visible resource use.** Lazy services, budgets, and a monitor that shows the whole process tree.
3. **Change awareness.** Impact, affected tests and history at the moment of commit or refactoring, across languages.
4. **Deterministic first, AI second.** AI consumes the same evidence and cannot act outside reviewed transactions.

## Not pursued

Natural-language code search over embeddings, team analytics, and automatic architectural refactoring are left to the [backlog](./backlog.md#after-phase-5): each needs new infrastructure, and none is required for a dependable daily driver.
