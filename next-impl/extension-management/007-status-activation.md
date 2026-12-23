# EM-007 — Status model and lazy activation

**Task identifier:** EM-007. **Queue:** extension management, Stage B. **Priority:** P1.

## Objective

Derive the display status from existing state and make bundled extensions activate lazily.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-006.

## Existing implementation to inspect or reuse

- crates/ide-extensions/src/lifecycle.rs, activation.rs, lib.rs (existing)

## Functional requirements

- Derived status (Disabled, Incompatible, Failed, Awaiting permissions, Inactive, Active) as specified; no new stored state.
- Activation events `onProject:<kind>` and `onServiceKind:<id>` (the latter coordinated with DS-002).
- Bundled language extensions drop `onStartup` in favour of `onLanguage`, `onWorkspaceContains` and `onProject`.
- Declarative detection metadata (extensions, file names, root markers, grammars, project and service kinds) stays registered for enabled but inactive extensions; expensive provider initialisation happens on first use only (owner amendment 4).
- No circular activation: events are evaluated by the core from detection data; an activation caused, directly or through `requires`, by its own consequence is refused and reported.
- Language discovery, syntax highlighting, project detection and workspace restoration behave exactly as before.

## Architectural and integration requirements

- No change to transitions other than what the new events need.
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

- Status mapping table test; activation tests per event; cycle refusal test; regression tests that discovery, highlighting, project detection and workspace restoration are unchanged for each bundled language.

## Measurable acceptance criteria

- Cold and warm start and first-use activation latency measured against the EM-001 baseline: start-up work is not moved into first use (recorded, advisory).

## Required documentation and ADR updates

- extension-platform.md activation list.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(007): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Supply P4-035 with bounded existing project/service activation facts independent of extension activation. Recommendations are not activation events or permission grants. Preserve declarative metadata lookup for inactive extensions; test that detection alone never starts a disabled extension or creates an activation cycle. P4-035 owns catalogue and recommendations.
