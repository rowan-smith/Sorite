# EM-009 — Git as the bundled extension sorite.git

**Task identifier:** EM-009. **Queue:** extension management, Stage B. **Priority:** P1.

## Objective

Move Git from session construction to an ordinary bundled extension binding the VCS contracts.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-008.

## Existing implementation to inspect or reuse

- crates/ide-core/src/session.rs (Git construction), ide-vcs registry and `BUILT_IN_EXTENSION` (existing); VCS contracts in contracts.rs (existing)

## Functional requirements

- `extensions/git/extension.toml` (format 5, category version-control) binding `sorite.vcs.provider`, `diff`, `operations`, `history`, `conflicts` to the compiled-in Git provider.
- The VCS registry admits providers from active bindings; the provider header id keeps working through an alias (`sorite.vcs/git`).
- Disabling Git: repositories show as unmanaged, no Git process, watcher or cache remains; the VCS infrastructure and the synthetic provider still work.
- Disabling Git removes its VCS change markers, decorations and contributions (amendment after NF-013).

## Architectural and integration requirements

- Provider-neutral VCS rules unchanged; Git-only concepts stay in the Git provider.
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

- Existing VCS suites pass with Git enabled; disabled-is-dead test; mixed-VCS test with the synthetic provider while Git is disabled.

## Measurable acceptance criteria

- No behaviour change with Git enabled; no Git process after disable.

## Required documentation and ADR updates

- version-control.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(009): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: owner clarifications (ADR 0073 accepted)

- Add the integration regression test deferred from EM-005C: disabling the real `sorite.git` extension removes its VCS change markers, decorations and contributions, and re-enabling restores them; the synthetic provider is unaffected.
