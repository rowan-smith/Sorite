# EM-005C — Provider-neutral VCS change markers

**Task identifier:** EM-005C. **Queue:** extension management, Stage A. **Priority:** P2.

## Objective

Name and prove the gutter change markers as provider-neutral VCS change markers.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-004 (can run independently of 005A and 005B).

## Existing implementation to inspect or reuse

- `Ide::vcs_document_changes()`, `vcs_diff.rs`, provider `base_revision` and `change_actions` (existing); ide-core/tests/vcs_diff.rs synthetic provider (existing); ide-ai `ContextRequest::GitChanges` (existing)

## Functional requirements

- Rename to VCS change markers throughout generic editor functionality, settings and documentation; keep `Ide::vcs_document_changes()`.
- `ContextRequest::GitChanges` / `SourceKind::GitChanges` renamed `VcsChanges` with serde aliases for stored data.
- Added, modified and deleted markers stay provider-neutral; baseline and provider semantics stay in the provider.
- Revert, annotations, staging and navigation offered only on declared provider capabilities (views in NF-019); no Git-style index or staging assumed.

## Architectural and integration requirements

- No Git-only concept in generic code.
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

- Synthetic-provider tests, independent of Git: markers without Git, a provider with no change actions (no stage or revert offered), disabling the synthetic provider removes its markers and contributions.

## Measurable acceptance criteria

- All marker tests pass with Git absent from the build or disabled.

## Required documentation and ADR updates

- guides/editor.md, architecture/version-control.md, limitations.md wording.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(005C): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: owner clarifications (ADR 0073 accepted)

- VCS change markers stay provider-neutral core functionality, not a Git feature.
- This package does not move Git into an extension. The regression test for disabling the real Git extension is added in EM-009 and re-run at the Stage B checkpoint (EM-013).
