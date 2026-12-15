# NF-028 — Two frontends after the switch; workspace contract kept

**Task identifier:** NF-028. **Queue:** native frontend migration. **Priority:** P1.

## Objective

Carry out the owner's decision on the WebView workbench after the switch, and keep what is still valuable from it.

## Relevant architectural context

After the switch the WebView workbench is either a frozen fallback for a stated period or removed. The session host's command and event types describe the workspace-facing surface and are the starting point for a remote protocol.

## Dependencies and prerequisites

NF-027 and an owner decision on the WebView workbench's fate.

## Existing implementation to inspect or reuse

apps/desktop-web (src, src-tauri, session-host, hosts/, vendor/wry); CI jobs for the WebView build; ADRs 0027, 0028.

## Functional requirements

- If kept: freeze, mark as fallback in documentation, keep building and testing with a stated end date or review date.
- If removed: delete the page, the Tauri host and their CI, keeping the pinned Wry and sandbox code the preview host uses.
- Either way: keep the session host's contract types as a documented workspace contract crate or module, with its tests; remove only the transport that no longer has a user.
- Update ADR 0027 and 0028 statuses.

## Architectural and integration requirements

- Nothing the preview host depends on is removed.
- History is not rewritten.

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

- The checks of the checkpoint protocol; no new tests are required beyond regression tests for findings fixed here.

## Measurable acceptance criteria

- The repository builds and tests on three systems with the decided set of applications.
- Documentation names one default and says what else exists.

## Required documentation and ADR updates

- Architecture overview; desktop-web.md marked historical or fallback; ADR statuses.
- Ledger section for NF-028.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Removing code the preview host or remote work will need; check dependants first.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, ci-cd, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-028 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(028): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The WebView workbench is the superseded interface of U22 step 9: it is removed or kept as the owner decides only after parity is confirmed and without functional regression. Whatever stays is not restyled.

## Amendment 2026-12-11: transitional decoration code

Owner decision with ADR 0073. If the frozen WebView kept its TypeScript rainbow bracket code as a documented transitional exception (EM-005B), it is removed here with the WebView workbench's disposition; there are no two long-term decoration architectures.

## Amendment 2026-12-15: retain both frontends (owner, checkpoint C)

The owner approved checkpoint C on 2026-12-15 with a decision on this package. It replaces the "if kept" and "if removed" options above. **Both frontends are kept.**

- **Native workbench** (`apps/desktop`): intended to become the preferred local desktop frontend, subject to the production verification of NF-027. The default does not change without the owner's separate, explicit approval.
- **WebView workbench** (`apps/desktop-web`): maintained and available, not frozen towards removal. It may become the base for future browser-based and cloud development. It keeps building and testing in CI and keeps its development artifacts.
- **One core.** Both use the shared core and service contracts. Business logic and language intelligence are not duplicated in either frontend. A feature reaches the WebView through the core and the session host's contract, not through a second implementation.
- **Browser deployment is separate future work.** The Tauri application is not cloud-ready: it is a local desktop process with local files, processes and trust. A browser or cloud product needs its own plan, transport, authentication and threat model.

This package therefore becomes:

- Name each frontend's role in the README, getting started, the architecture overview and `desktop-web.md`. One default is stated at any time, and that is the WebView until NF-027's approval.
- Keep both applications building, tested and producing development artifacts on three systems. State which CI jobs cover each.
- Keep the session host's contract types documented as the workspace-facing contract (the starting point for a remote protocol), with their tests. Remove nothing the WebView, the preview host or that contract needs.
- Record in ADR 0029 and ADR 0044 (statuses or amendments) that both frontends are retained, with the roles above.
- Say in the limitations page how the two differ, without promising parity work on the WebView beyond what the core delivers to both.

The rainbow-bracket TypeScript exception of the earlier amendment is still removed. A kept WebView draws decorations from the core's decoration contract, so that there is one decoration architecture.
