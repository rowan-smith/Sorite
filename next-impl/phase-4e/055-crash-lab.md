# P4E-055 — Sorite Crash Lab (`sorite.crash-lab`)

**Task identifier:** P4E-055. **Phase:** Phase 4E — First-party extensions. **Priority:** P1 (*Proposed*). **Owner idea:** Sorite project conversation, 2026-12-19: owner explicitly selected Crash Lab and requested specification and addition to Phase 4E, reusing existing functionality and consolidating overlap. Detailed design below is *Proposed*; no early implementation authorised.

## Objective

Post-mortem dumps, symbol matching and source navigation, integrated with the existing Sorite workbench and authoritative providers.

## Extension identity

- Id: `sorite.crash-lab`; display name: Sorite Crash Lab; category: `debuggers`; proposed directory: `/extensions/debuggers/crash-lab/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Explicit local diagnostic artifact import. No implicit external execution, connection, listener or data collection.

## Owner requirements

Deliver Crash Lab with post-mortem dumps, symbol matching and source navigation. Reuse existing functionality and consolidate overlapping features; the following design details, priorities and provider choices are proposed.

## Relevant architectural context

Approved extension contracts/registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078); native unified UI and appearance roles (ADR 0065), credential store (ADR 0091), AI isolation (ADR 0092). Use host-mediated capability negotiation, source revisions and provider provenance.

## Dependencies and prerequisites

P4E-001; P4-012/026; P4E-012; existing debugger/artifact/toolchain services; AG gates unchanged. Verify delivered capabilities against code and ledgers; retain existing approval gates. Optional contributions do not impose direct extension crate dependencies or circular prerequisites.

## Existing implementation to inspect or reuse

Inspect the prerequisites and their authoritative contracts before implementation; reuse existing editor/document/diagnostic, process, toolchain, test, artifact, graph, preview, connection and schema services wherever the functional requirements name them. If existing extension owns a feature, extend or consume its shared contract rather than create a second backend or registry.

## Functional requirements (*Proposed*)

- Import local core/minidumps, supported .NET diagnostic dumps and Rust panic/exception reports; show threads, frames, exception metadata, modules and available memory/variables read-only through supported debugger tooling. No live attach or new debugger engine.
- Match build identity (build ID, UUID, PDB GUID/age or authoritative provider metadata), target architecture, module versions and source revision; warn/refuse mismatch rather than substitute current code. Missing symbols/source labelled; optional explicit approved symbol retrieval from trusted endpoint only.
- Reuse debugger visualisers, artifact inspection and source mapping; compare selected sanitized reports and export evidence with redaction. No arbitrary evaluation, debugger init scripts, macros or commands from untrusted dump.
- Treat dumps as sensitive memory images; local/private access, no automatic persistence/copy, AI upload or network. Explicit review for external debugger launch and symbol tools; disable terminates owned reader, leaves originals untouched.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers and decorations as applicable | `sorite.crash-lab.*` | Register through approved host contracts; exact contribution IDs and native placement established from the existing workbench. Reuse existing tool windows/editor tabs and accessible list/table alternatives. |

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
- Fixtures with valid/mismatched/missing symbols, corrupted/large dump, source mismatch, malicious debugger init, denied retrieval, memory secrecy, cancellation, per-OS reader capabilities; no execution of crashed binary.

## Measurable acceptance criteria

- Feature-specific tests above pass, requirement-to-evidence trace, actual tool versions and honest coverage/limitations recorded.
- Existing state and authoritative features preserved; ADR 0078 boundary test passes, exclusive resources reclaimed after disable, performance measurements recorded.
- Real native screenshots demonstrate populated workflow and failure/unsupported state.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits under product-documentation.md.
- Phase 4E validation ledger, roadmap row, compatibility matrices; proposed ADRs for significant shared contract/tool/security decisions using next free number.
- Follow queue README checks and commit protocol; no implementation before Phase 4E authorisation.

## Open owner decisions

Proposed enabled; first supported dump formats, debugger safe flags and symbol identity policies; owner review before external tools.

**Proposed checkpoint:** owner review of shared contracts and/or execution/security validation before dependent or live slices; confirm at P4E-001.
