# DS-002 — Services contracts: lazy resource trees, actions, filters and details

**Task identifier:** DS-002. **Queue:** Docker services extension, Stage A. **Priority:** P2.

## Objective

Implement the Services model of ADR 0067 in the core and contracts: the `services` subsystem, the `sorite.services.resources` 1.0 contract, lazy children with stable node ids, declared resource kinds and actions, filters, selection and detail views, and the native Services tool window that draws them.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-001.
- NF-022 declarative components (tree, table, form, badge).

## Existing implementation to inspect or reuse

- `ide_core::presentation` (PF-010) view registry, `TreePage`, bounds and reserved ids
- `ide_core::capabilities` and `command_handlers` (PF-007, PF-009)
- `ide_core::invalidations` (ADR 0052), `ide_core::subsystem` (ADR 0054)
- `ide-workbench` tool windows (UI-004), shared components (UI-003)

## Functional requirements

- `ServiceProvider` trait and wire types in `ide-contracts` as the specification sketches, with a contract version and validators.
- `services` subsystem: provider registration by origin, per-node cache, coalesced `children` calls, filter push-down with a local fallback over loaded nodes, operation records with progress and cancellation (shared notifications).
- Manifest `[[contributes.services]]` (kinds, connection kinds, resource kinds, actions with class, placement, confirmation and node limit, filter facets) validated like other format 4 contributions.
- Invalidation `Services { connection }` with bounded changed ids (Invalidation contract minor version).
- Native Services tool window: tree with lazy expansion, status tones, inline badges, toolbar, context menu, filter field, multi-select within the action's limit, detail pane with form, table, text and Markdown sections, loading, empty, error and unavailable states.
- A synthetic provider (tests only) with 100,000 nodes and a churn generator.

## Architectural and integration requirements

- The window is registered like any other view; the provider supplies data only.
- Detail sections are text; Markdown is rendered without HTML.
- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- Expanding a node fetches one page of its children only; refreshes touch only changed, expanded nodes.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Destroy and Execute actions are confirmed in a first-party dialog that a provider cannot style.
- Sensitive fields are masked until an explicit reveal action that needs Inspect.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Unit tests for every bound and validator; integration tests with the synthetic provider for lazy paging, filter, change coalescing and overflow to All, cancellation on disable.
- Native view snapshot tests in light and dark.

## Measurable acceptance criteria

- Opening a node of the synthetic 100,000-node provider shows its first page without loading siblings; 1,000 changes per second leave the owner thread within its budget (advisory, recorded).
- No Docker term appears in core, contracts or workbench code (grep test).

## Required documentation and ADR updates

- /docs/docs/architecture/platform/services.md status; interfaces.md; extensions.md manifest reference; ADR 0067 status.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: platform-contracts, native-frontend, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-002 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(002): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Extend the existing presentation, command, notification and output infrastructure; add only what Docker and databases (P4-028) both need. No Docker terminology anywhere in contracts, core or frontend.
- If Stage A runs before P4-035, built-in registration is enough here and the manifest `[[contributes.services]]` table is delivered by DS-007 after P4-035.
- Global limits (connections, providers, calls, streams, series, jobs, cached nodes) are implemented and tested with the per-connection bounds.
- Operation records distinguish cancelled locally, cancel requested from the service, completed, failed and uncertain; uncertain outcomes trigger a reconciliation read. Rollback is never offered.

## Amendment 2026-12-24: `onServiceKind` from EM-007

EM-007 added the `onServiceKind:<id>` activation event (parsed, listed in details) and left firing it to this package. When Services first reports a service of a kind, call the registry's `activate_caused` with that kind (the core's `extensions_projects_found` is the pattern: bounded, rebuild only when behaviour registered, refusals reported) and fill `ActivationFacts::service_kinds` for P4-035. Kinds come from providers' detection data, never from an extension's activation; a disabled extension is never woken.
