# NF-025 — Security review of the native application

**Task identifier:** NF-025. **Queue:** native frontend migration. **Priority:** P0.

## Objective

An independent review of the native application and the preview channel against the project's security model, before parity is declared.

## Relevant architectural context

The trust picture changed: no script engine in the main process, but untrusted text shaped there; previews and extension panels behind new boundaries; native dependencies maintained by the project (Stage C ledger C5).

## Dependencies and prerequisites

NF-021, NF-022, NF-024.

## Existing implementation to inspect or reuse

docs/docs/architecture/security.md; Stage C ledger C5; apps/desktop-web/src-tauri/tests/ipc_fuzz.rs as the model for channel fuzzing; deny.toml; scripts/notices.py.

## Functional requirements

- Threat review of: main-process parsing and shaping of untrusted content; the preview channel and scheme handler; extension panels per platform; confirmations and focus; clipboard and drag and drop; recovery data.
- Audit `unsafe` in the project's own native frontend code and summarise it for the text stack dependencies.
- Fuzz campaigns: editor view text, preview channel, scheme handler requests.
- Dependency audit and notices for the native application; advisories policy.
- Map every protection of the WebView workbench to its native equivalent with a test, or list the gap for the owner.

## Architectural and integration requirements

- Findings are fixed or explicitly accepted by the owner; none is silently deferred.

## Performance and resource requirements

- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Fuzz targets in the extended tier.
- Regression tests for every finding fixed.

## Measurable acceptance criteria

- A written review in the ledger with the mapping table complete.
- No open critical or high finding.

## Required documentation and ADR updates

- Security architecture page updated for the native frontend.
- Ledger section for NF-025.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Reviewing one's own work; use the code-review and security skills strictly and list what was not examined.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: security, fuzz-testing, code-review.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-025 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(025): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Shared contracts are defined by Phase 3A and built by the Phase 3 queue owner; this package consumes them and defines none. Reviews, together with P4-041: the single access check at the frontend boundary (the frontend establishes only the user caller; no request field can assert identity), confirmation binding, and the boundary for untrusted extension content on each platform.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The review also covers the unified UI surfaces: toolbar selectors, Search Everywhere, notification actions and targets, contributed activity-bar entries and settings pages, and that no layout or theme can hide or imitate trust, approval or attribution chrome.
