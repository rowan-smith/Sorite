# EM-008 — Disable contract and deactivation in every owning subsystem

**Task identifier:** EM-008. **Queue:** extension management, Stage B. **Priority:** P1.

## Objective

Make disabling genuine (ADR 0072): plan, cancel, terminate, release, unregister; prove it.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md. Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (proposed; the owner's decisions and amendments, once recorded, bind this package). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-007.

## Existing implementation to inspect or reuse

- extension_host.rs, rebuild_contributions (existing); ide-process `Owner` (existing); subsystems per ADR 0054; Services operations (ADR 0067) when present

## Functional requirements

- Disable plan: dependents, active owned operations (tasks, debug sessions, refactorings, Services operations), unsaved documents kept with plain-text fallback.
- Ordered apply: refuse activation, cancel, terminate exclusively owned processes (shared ones on last owner), remove watchers, release caches, unregister, mark invalidations; keep configuration and grants.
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
