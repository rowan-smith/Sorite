# P4E-022 — Sorite Localization (`sorite.localization`)

**Task identifier:** P4E-022. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** 2026-12-19, Sorite project conversation: "Translation resource management". The owner requested this extension and its addition to P4E. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Translation tables, locale/fallback comparison, placeholder validation, navigation and reviewed key refactoring within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.localization`; display name: Sorite Localization; category: `productivity`; directory: `/extensions/productivity/localization/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

Translation resource management (P2). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; P4-007–009/013/014/016/023. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Document and schema services, logical scopes, reference queries, inspection and transactional edits; Translation Editor tab, navigation/validation/rename commands.

## Functional requirements (*Proposed*)

- Format providers: RESX and JSON dictionaries first, then PO/POT, Java properties, Android XML and other supported formats. Preserve encoding, comments, ordering, escapes and unsupported content; reject lossy edits.
- Translation table, locale selection, key search, fallback/reference locale comparison, missing/duplicate/empty keys and completeness. Distinguish intended fallback.
- Validate format-specific placeholders, plural/select rules and interpolation; do not conflate ICU, gettext and .NET syntax.
- Source/resource navigation where keys can be resolved; label dynamic lookups unknown and unused-key results incomplete.
- Reviewed key rename, new locale and resource entry operations through transaction/undo; preview import/export conflicts and loss. No external translation by default.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.localization.*` | Document and schema services, logical scopes, reference queries, inspection and transactional edits; Translation Editor tab, navigation/validation/rename commands. Final IDs follow host registry conventions. |

## Architectural and integration requirements

- Compiled-in Rust extension, format 5 manifest, composition-root registration; no new executable runtime, no dependency on ide-core or another extension (ADR 0078).
- Manifest settings (ADR 0074), appearance roles and icons (ADR 0065), native registered views, keyboard and accessible list/table alternatives.
- Reuse shared connection, process, graph, document and intelligence services as applicable; no duplicate stores or registries. Record missing contracts and propose smallest shared change; stop for owner review before dependents consume changed contracts.
- Deliver vertical slices; optional providers degrade honestly when disabled; owner approval before deferring required scope.

## Performance and resource requirements

- Disable-is-dead: no registrations, processes, watchers, timers, tasks or caches. Unused: no polling or background work beyond bounded registration/discovery.
- Heavy work off UI and session owner threads; cancellable, generation-aware operations; bounded queues, caches, streams, parsing and outputs with stated overload behaviour.
- Measure enabled/disabled startup, memory, CPU, activation, interaction, executable size and resource reclamation against Phase 4H baseline, including subprocesses. Advisory measurements, never CI gates; deterministic resource-safety checks may gate.

## Security and data-integrity requirements

- Host-enforced workspace trust, per-root permissions, execution and network consent; credentials via ADR 0091; AI isolation ADR 0092; no required AI. Size/depth/time/retention limits for hostile inputs.
- Local-only processing, no external entity resolution or uploads; bounded parsing, root-scoped edits, no AI translation without separate approval.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Round-trip fixtures for each format, placeholders/plurals/fallback, malformed XML, dynamic references, stale edits, undo and large resource files.

## Measurable acceptance criteria

- Fixtures round-trip without semantic loss; diagnostics match format rules; reviewed rename refuses incomplete unsafe changes.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

Format/provider catalogue, parser licences, default enablement.

