# P4E-062 — Sorite Cron Studio (`sorite.cron`)

**Task identifier:** P4E-062. **Phase:** Phase 4E — First-party extensions. **Priority:** P2 (*Proposed*). **Owner idea:** Sorite project conversation, 2026-12-19: owner explicitly selected Cron Studio and requested specification and addition to Phase 4E, reusing existing functionality and consolidating overlap. Detailed design below is *Proposed*; no early implementation authorised.

> **State, 2027-01-01.** Done in UTC ([ledger](../../docs/docs/roadmap/phase-4e-validation.md#p4e-062)). Left: times in the zone of the schedule, with the days on which its clock changes. The rules for these are written and checked (`ide-cron`, `Zone`); the data needs a time-zone library, which waits for the owner.

## Objective

Dialect-aware schedule validation and timezone-aware previews, integrated with the existing Sorite workbench and authoritative providers.

## Extension identity

- Id: `sorite.cron`; display name: Sorite Cron Studio; category: `productivity`; proposed directory: `/extensions/productivity/cron-studio/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Recognised schedule or explicit schedule editor. No implicit external execution, connection, listener or data collection.

## Owner requirements

Deliver Cron Studio with dialect-aware schedule validation and timezone-aware previews. Reuse existing functionality and consolidate overlapping features; the following design details, priorities and provider choices are proposed.

## Relevant architectural context

Approved extension contracts/registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078); native unified UI and appearance roles (ADR 0065), credential store (ADR 0091), AI isolation (ADR 0092). Use host-mediated capability negotiation, source revisions and provider provenance.

## Dependencies and prerequisites

P4E-001; P4-023/016; P4E-040 optional; existing schema providers. Verify delivered capabilities against code and ledgers; retain existing approval gates. Optional contributions do not impose direct extension crate dependencies or circular prerequisites.

## Existing implementation to inspect or reuse

Inspect the prerequisites and their authoritative contracts before implementation; reuse existing editor/document/diagnostic, process, toolchain, test, artifact, graph, preview, connection and schema services wherever the functional requirements name them. If existing extension owns a feature, extend or consume its shared contract rather than create a second backend or registry.

## Functional requirements (*Proposed*)

- Parse and validate cron dialects explicitly selected or known from context: POSIX five-field, Quartz seconds/year, Kubernetes CronJob and supported CI schedule syntax. Distinguish day-of-week conventions, special tokens and unsupported macros; never silently interpret one dialect as another.
- Human-readable explanation, next N executions with selected timezone/start and bounded horizon, previous runs where calculated; show UTC offsets, DST ambiguous/nonexistent times and provider-specific scheduling semantics or uncertainty. Use maintained timezone/dialect libraries with recorded versions.
- Inline hints and schedule editor; navigation to relevant job/pipeline declaration where provider knows it, reviewed expression replacement/undo. No background scheduler, job execution or guarantee actual runtime fires.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers and decorations as applicable | `sorite.cron.*` | Register through approved host contracts; exact contribution IDs and native placement established from the existing workbench. Reuse existing tool windows/editor tabs and accessible list/table alternatives. |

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
- Known dialect schedule fixtures, invalid expressions, day-of-month/week OR vs AND, DST transitions, leap days, bounded sparse schedules; compare against authoritative provider tests.

## Measurable acceptance criteria

- Feature-specific tests above pass, requirement-to-evidence trace, actual tool versions and honest coverage/limitations recorded.
- Existing state and authoritative features preserved; ADR 0078 boundary test passes, exclusive resources reclaimed after disable, performance measurements recorded.
- Real native screenshots demonstrate populated workflow and failure/unsupported state.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits under product-documentation.md.
- Phase 4E validation ledger, roadmap row, compatibility matrices; proposed ADRs for significant shared contract/tool/security decisions using next free number.
- Follow queue README checks and commit protocol; no implementation before Phase 4E authorisation.

## Open owner decisions

Proposed enabled; dialect catalogue and timezone dataset; DST policy displayed.

