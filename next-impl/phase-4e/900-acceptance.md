# P4E-900 — Phase 4E acceptance

**Task identifier:** P4E-900. **Phase:** Phase 4E — First-party extensions. **Priority:** P0. **Checkpoint.**

## Objective

Prove every Phase 4E extension meets the exit criteria in the queue README and stop for the owner's review.

## Dependencies and prerequisites

Every other Phase 4E package complete or deferred by the owner.

## Functional requirements

- Per extension: default enablement, global and workspace enablement, disable-is-dead evidence, settings, contributions, and disabled and enabled resource cost against the P4E-001 baseline with environment.
- Extension boundary test, full CI including the extended tier on Linux, macOS and Windows, and the automated security review of each extension's data flows.
- Contract changes made during the phase, reviewed and documented.
- Product documentation complete for every extension, with real screenshots of the native app from the automated harness, light and dark (/docs/docs/development/product-documentation.md); docs build and link check pass; the acceptance trace says so.
- Owner-run and physical-hardware items listed in FINAL-000.
- Experimental archives built from the acceptance commit (run artefacts only).
- Remaining limitations and owner decisions.

## Exclusions and scope boundaries

- No new extensions or features.

## Required documentation and ADR updates

- Ledger acceptance report; /docs/docs/roadmap/phase-4e.md and remaining-roadmap.md status; limitations.

**Stop for owner review.** Phase 5 does not start without the owner's approval.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Verify every delivered extension is represented accurately or explicitly user-selected/optional, every supported language has a generated recommendation matrix, and framework/dependency matches (including Minecraft and EF Core) are explainable, deduplicated and compatibility/availability-aware. Trace suppression, explicit application, trust, no automatic external effects, polyglot project relevance and disable semantics. Repeat Phase 4H recommendation workloads with expanded catalogue; record advisory results, native screenshots and documentation. Preserve existing gates and checkpoints.
