# P4E-065 — Sorite Snapshot Testing (`sorite.snapshot-testing`)

**Task identifier:** P4E-065. **Phase:** Phase 4E — First-party extensions. **Priority:** P2 (*Proposed*). **Owner idea:** Sorite project conversation, 2026-12-19: owner explicitly selected Snapshot Testing and requested specification and addition to Phase 4E, reusing existing functionality and consolidating overlap. Detailed design below is *Proposed*; no early implementation authorised.

## Objective

Golden-file, structured and visual snapshot review, integrated with the existing Sorite workbench and authoritative providers.

## Extension identity

- Id: `sorite.snapshot-testing`; display name: Sorite Snapshot Testing; category: `testing`; proposed directory: `/extensions/testing/snapshot-testing/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Explicit snapshot failure or comparison view. No implicit external execution, connection, listener or data collection.

## Owner requirements

Deliver Snapshot Testing with golden-file, structured and visual snapshot review. Reuse existing functionality and consolidate overlapping features; the following design details, priorities and provider choices are proposed.

## Relevant architectural context

Approved extension contracts/registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078); native unified UI and appearance roles (ADR 0065), credential store (ADR 0091), AI isolation (ADR 0092). Use host-mediated capability negotiation, source revisions and provider provenance.

## Dependencies and prerequisites

P4E-001; P4-013/024; P4E-014; optional P4E-007/037. Verify delivered capabilities against code and ledgers; retain existing approval gates. Optional contributions do not impose direct extension crate dependencies or circular prerequisites.

## Existing implementation to inspect or reuse

Inspect the prerequisites and their authoritative contracts before implementation; reuse existing editor/document/diagnostic, process, toolchain, test, artifact, graph, preview, connection and schema services wherever the functional requirements name them. If existing extension owns a feature, extend or consume its shared contract rather than create a second backend or registry.

## Functional requirements (*Proposed*)

- Discover snapshot files and test associations through existing framework/runner providers (Jest/Vitest, Rust insta, .NET Verify, Python snapshot tools proposed); retain provider-specific update rules and identify orphan candidates with uncertainty.
- Review expected vs actual text/JSON/structured/image output, side-by-side/unified diff and optional mask/threshold only when explicitly selected; show raw data, effective comparison config and source test/revision.
- Review individual/batch snapshot updates, exact file paths, diffs and conflicts through shared transaction/undo or approved native tool staging. Never auto-accept failures, rewrite expected outputs or run update mode without approval.
- Reuse Test Lab history, test runner, image/data diff and artifact services; no separate test runner or visual regression engine. Sanitise sensitive artifacts and bound decoding/output.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers and decorations as applicable | `sorite.snapshot-testing.*` | Register through approved host contracts; exact contribution IDs and native placement established from the existing workbench. Reuse existing tool windows/editor tabs and accessible list/table alternatives. |

## Architectural and integration requirements

- Bundled compiled-in Rust pattern, format 5 manifest, composition-root registration; use declarative contributions where sufficient. No executable extension runtime, no dependency on ide-core or another extension (ADR 0078).
- Manifest-declared settings and appearance roles, single command path, revision-aware document/undo, common decoration/layout budgets. Any new host contract is the smallest needed change owned by shared crate; review before consumers depend on it.
- Preserve existing state and core features when disabled. No parallel semantic engine, sampler, runner, connection pool, store or preview framework.

## Performance and resource requirements

- Disabled means no exclusive registrations, processes, watchers, timers, tasks or caches. Enabled but unused means no active background work, polling or connection. Reuse shared services; only active views subscribe.
- Heavy work off UI/session owner threads; cancellable generation-aware work, bounded queues/caches/input/output/streams with explicit overload behaviour. Honour viewport and large-document budgets.
- Record enabled/disabled startup, binary size, process-tree memory/CPU, activation and interaction latency, resource reclamation against Phase 4H; include tool/instrumentation overhead when applicable. Measurements advisory, never CI gates; deterministic safety checks may gate.

## Security and data-integrity requirements

Workspace trust, root and effect permissions enforced by Rust host; explicit network and execution consent; credential service, AI-off guarantees and no raw secrets in logs/ordinary settings/AI. Bound untrusted input size/depth/time and retention. No implicit installs, uploads, remote mutations or agent-driven external effects; exact target and revision checks, reviewed writes and undo where applicable. Treat configs, tools, previews, artifacts and imported reports as hostile. Do not claim cancellation rolls back external effects.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64. Record actual provider/platform coverage, CI vs physical evidence and unsupported capabilities; physical/owner checks in FINAL-000.

## Exclusions and scope boundaries

No duplicate foundational backend, unsupported capability fabrication, new executable extension runtime or general-purpose remote development. Provider-specific operations fail closed; advanced scope may be deferred only by owner decision.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, native light/dark and accessibility tests.
- Text/structured/image fixtures, threshold and masks, stale expected values, path escape, missing association, failed/cancelled update, undo and no automatic acceptance; native runner results agree.

## Measurable acceptance criteria

- Feature-specific tests above pass, requirement-to-evidence trace, actual tool versions and honest coverage/limitations recorded.
- Existing state and authoritative features preserved; ADR 0078 boundary test passes, exclusive resources reclaimed after disable, performance measurements recorded.
- Real native screenshots demonstrate populated workflow and failure/unsupported state.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits under product-documentation.md.
- Phase 4E validation ledger, roadmap row, compatibility matrices; proposed ADRs for significant shared contract/tool/security decisions using next free number.
- Follow queue README checks and commit protocol; no implementation before Phase 4E authorisation.

## Open owner decisions

Proposed enabled; initial framework catalogue, image threshold defaults and staging methods.

