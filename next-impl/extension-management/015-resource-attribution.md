# EM-015 — Resource measurement and attribution

**Task identifier:** EM-015. **Queue:** extension management, Stage C. **Priority:** P2.

## Objective

Expose memory and CPU only where they are really attributable.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-014.

## Existing implementation to inspect or reuse

- crates/ide-core/src/metrics.rs (Linux tree RSS/PSS, existing); ide-process owners (existing)

## Functional requirements

- Per owned subprocess: memory and CPU from the OS; processes shared by several extensions marked shared with owners.
- Bounded caches that report their size are attributed; other in-process memory and all in-process CPU are shared or unavailable.
- macOS and Windows: implement in safe code if an approved dependency or std allows, else show unavailable; no `unsafe` (ADR 0064).
- Sampling only while shown, at most once a second; sort by resource where measured.

## Architectural and integration requirements

- No new dependency without the usual licence and size review and owner approval.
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

- Attribution tests with a fake process; shared and unavailable cases; sampler stops when the view closes.

## Measurable acceptance criteria

- No number shown that is not measured.

## Required documentation and ADR updates

- performance docs; extension-management.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(015): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-24: memory attribution after Checkpoint B (owner)

The owner accepted Stage B (ledger #em-013-owner) and carried memory attribution into this package and P4H-001. Investigate the measured increase since EM-006: about 12 to 17 MiB in the core baseline and about 46 MiB in app idle PSS. Separate native rendering and presentation, editor and document state, symbol and text indexes, project and framework intelligence, extension registrations and active behaviour, AI infrastructure, allocator retention, external processes, and environmental and measurement differences. Use comparable revisions, workloads, build configurations and environments. Distinguish retained memory from temporary allocation peaks and from shared memory. Do not assume extension management caused the increase, and do not remove useful functionality before identifying the actual contributors.
