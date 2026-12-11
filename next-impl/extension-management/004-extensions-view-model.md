# EM-004 — Extensions view model in the core

**Task identifier:** EM-004. **Queue:** extension management, Stage A. **Priority:** P1.

## Objective

Expose one frontend-neutral view of extensions: list, filters, sorting, details.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-003.

## Existing implementation to inspect or reuse

- crates/ide-core/src/extension_host.rs (existing); presentation registry (PF-010); core invalidations (ADR 0052)

## Functional requirements

- `ExtensionsView` snapshot: rows (name, id, version, authors, publisher, categories, tags, trust, status, reason), facet counts for chips, the parsed query and its problems.
- Details: description, licence, links, dependencies and reverse dependents, conflicts, contributions by kind, permissions requested and granted per workspace, provenance (source, digest, times, signer none), activation events.
- Built on request when the view opens; dropped when it closes; marks an `Extensions` invalidation (existing kind if present, otherwise added per ADR 0052).
- Both frontends use these contracts: the WebView list sends the query and renders the result through the bridge contract (additive, no restyle); neither frontend keeps its own lifecycle, filtering or sorting (owner amendment 7).

## Architectural and integration requirements

- A subsystem per ADR 0054 if new state is held; no fields added to `Ide`.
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

- View-model tests for each filter, sort, details section and reverse dependency.
- Bridge contract test for the WebView addition.

## Measurable acceptance criteria

- Opening the view with 256 extensions < 16 ms on the owner thread (advisory); nothing is computed while closed.

## Required documentation and ADR updates

- architecture/extensions.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(004): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

- Rows carry `has_settings` (at least one visible setting) so the frontend shows the cog only then. The list state (query, filters, sort, selection, scroll anchor) is restorable when returning from an extension's settings.
