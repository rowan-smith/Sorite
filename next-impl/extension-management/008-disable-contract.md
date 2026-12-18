# EM-008 — Disable contract and deactivation in every owning subsystem

**Task identifier:** EM-008. **Queue:** extension management, Stage B. **Priority:** P1.

## Objective

Make disabling genuine (ADR 0072): plan, cancel, terminate, release, unregister; prove it.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-007.

## Existing implementation to inspect or reuse

- extension_host.rs, rebuild_contributions (existing); ide-process `Owner` (existing); subsystems per ADR 0054; Services operations (ADR 0067) when present

## Functional requirements

- Disable plan: dependents, active owned operations (tasks, debug sessions, refactorings, Services operations), unsaved documents kept with plain-text fallback.
- Ordered apply: refuse activation and new work, cancel, terminate exclusively owned processes, remove watchers, release caches, unregister, mark invalidations; keep configuration and grants.
- Activation generations: work carries its generation; late results of cancelled work or older generations are dropped by the core and cannot publish diagnostics, register capabilities, change workspace state or fill caches (owner amendment 2).
- Idempotent, bounded (timeout per step, then termination after grace), safe under rapid enable and disable cycles; reported Disabled only when exclusively owned work has ended, otherwise disable failed with the reason and activation still prevented.
- Shared resources (owner amendment 3): release ownership only; resources other active extensions use keep running; persisted indexes and configuration kept; user-owned containers, unrelated processes and external services never touched.
- A deactivation step in every subsystem holding per-extension state, keyed by the qualified provider prefix.
- Fallbacks that cannot be disabled are enforced (plain text, supporting files, minimal theme, procedural icons, default keymap).

## Architectural and integration requirements

- No timer or poll; teardown runs on worker threads with bounded waits; the owner thread only bookkeeps.
- Reuse the one registry, manifest model, contribution contracts and lifecycle; no second extension manager.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Trust, provenance and grants are derived by the Rust host, never from self-declared manifest data or a frontend.
- Workspace trust and per-root permissions are unchanged; disabling never revokes grants or deletes configuration.
- No extension code runs (ADR 0055); untrusted manifest input is size-, depth- and count-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No executable extension runtime; no marketplace, signing, registry or remote catalogue; no new process boundary.

## Required automated and manual tests

- 'Disabled is dead' test per subsystem: after disable, zero processes, watchers, jobs, cache entries and activations for that extension, and no work on later events.
- Cancellation, timeouts, partial teardown failure and stale results of an older generation; 100 rapid enable and disable cycles with no leak.
- A shared server survives disabling one of its two owners.
- Dependents and active-operation prompts; unsaved document survives a language disable.

## Measurable acceptance criteria

- Disabling a language extension with a running server finishes teardown < 250 ms excluding the server's exit grace (advisory).

## Required documentation and ADR updates

- extension-management.md disable contract; lifecycle.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(008): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). Agent-owned resources (debug sessions, temporary breakpoints, runs, captures, process trees) are owned operations like any other: a disable plan that affects them stops or waits for them through the agent session cleanup (AG-005), never by a separate path. Applies once the agentic queue exists; no change to this package's order.

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **SQL acceptance:** disabling `sorite.sql` unregisters `sorite.sql/plan` and the `sql` language contribution. An open plan inspection becomes inert and says the extension is disabled. Re-enabling restores both without a restart. Include it in the "disabled is dead" tests.

## Amendment (2026-12-16): embedded-language deactivation (ADR 0096)

The "disabled is dead" tests also cover embedded languages:
- Disabling `sorite.sql` or `sorite.regex` removes their `(embedded)` diagnostics from host documents and stops region jobs on their analysers.
- Disabling a host's literals provider (`sorite.rust/literals`, `sorite.python/literals`) removes that host's regions, region diagnostics, highlighting and completion.
- Re-enabling restores them without a restart.
- Stale region results and their notices are dropped by the activation generation.
