# EM-012 — Global and workspace enablement

**Task identifier:** EM-012. **Queue:** extension management, Stage B. **Priority:** P1.

## Objective

Let a workspace override enablement without trusting the workspace (ADR 0072).

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-008.

## Existing implementation to inspect or reuse

- settings `disabled_extensions`, profiles (existing); grants keyed by workspace (existing)

## Functional requirements

- Precedence as specified (owner amendment 1): preferences layer profile < global < workspace; restrictions (security policy, compatibility, permissions, workspace trust, invalid packages) always win and are never overridden by a preference; dependencies resolve last.
- Workspace preferences stored in user-owned configuration keyed by the workspace identity; never read from workspace files.
- The view shows the effective state, which layer decided it and any blocking restriction, and lets the user change the global or the workspace preference.

## Architectural and integration requirements

- Reuse the grants' workspace key.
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

- Full precedence matrix including every restriction; a workspace preference cannot override trust, permissions or compatibility; a cloned repository cannot enable anything; dependency interplay across scopes.

## Measurable acceptance criteria

- Switching workspaces applies the right set without restart; workspace switching time measured against the baseline.

## Required documentation and ADR updates

- extension-management.md scopes; settings docs.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(012): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

- Enablement scopes (this package) and setting scopes (EM-004A) are separate models; both are user-owned and never read from workspace files. The view presents them consistently.

## Amendment 2026-12-23: contextual extension profiles and recommendations

P4-035 profile application reuses this user-owned preference and dependency path. Explicit global/workspace choices win over profile defaults; repository recommendations stay advisory. Project relevance is not a new enablement scope. Test composition against explicit preferences and restrictions; reuse existing preview/disable-plan semantics.
