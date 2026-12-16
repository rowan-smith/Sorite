# NF-028 — Two maintained frontends; workspace contract kept

**Task identifier:** NF-028. **Queue:** native frontend migration. **Priority:** P1.

> **Reconciled 2026-12-16** (owner's NF-027 checkpoint review, item 4). This file was written when the WebView workbench was expected to be frozen or removed after the switch. The owner decided at checkpoint C (2026-12-15) that **both frontends are kept for good**. The sections above the amendments now state that decision; the original freeze/removal options are kept, struck through, in [the original wording](#original-wording-superseded) for the record. Where any older text in this file or its amendments differs, this reconciled text wins.

## Objective

Keep two maintained frontends over one core, document their roles, and keep the session host's contract as the workspace-facing contract:

- **Native workbench** (`apps/desktop`): intended to become the preferred local desktop frontend, subject to NF-027's verification and the owner's separate, explicit approval of the default switch.
- **WebView workbench** (`apps/desktop-web`): maintained, buildable, tested and available, with development artifacts. It is not frozen towards removal and may become the base for future browser and cloud work.

## Relevant architectural context

Both applications use the shared core and service contracts. Neither holds business logic or language intelligence of its own: a feature reaches the WebView through the core and `sorite-session-host`, not through a second implementation. The session host's command and event types describe the workspace-facing surface and are the starting point for a remote protocol. Browser deployment is separate future work with its own plan, transport, authentication and threat model.

## Dependencies and prerequisites

NF-027 (verification; the default switch itself needs the owner's separate approval). The owner's decision on the WebView workbench is made (checkpoint C, 2026-12-15). Preparatory work (documentation of roles, duplicated-logic audit, CI coverage statement) was authorised on 2026-12-16 while NF-027 stays open; this package is **not** closed, and its file is not deleted, before NF-027 is accepted.

## Existing implementation to inspect or reuse

apps/desktop, apps/desktop-web (src, src-tauri, session-host, hosts/, vendor/wry), apps/preview-host; CI jobs for both applications and their development builds; ADRs 0027, 0028, 0029, 0044, 0084.

## Functional requirements

- Name each frontend's role in the README, getting started, the architecture overview and `desktop-web.md`. Exactly one default is stated at any time: the WebView until the owner approves the switch, then the native workbench.
- Keep both applications building, tested and producing development artifacts on three systems. State which CI jobs cover each.
- Keep the session host's contract types documented as the workspace-facing contract, with their tests. Remove nothing the WebView, the preview host or that contract needs.
- Find business logic that exists in a frontend rather than in the core (in either application) and move it to the core or a shared crate; record what was found, moved and left with its reason.
- Remove the WebView's transitional TypeScript rainbow-bracket code; the WebView draws decorations from the core's decoration contract (one decoration architecture).
- Record in ADR 0029 and ADR 0044 (statuses or amendments) that both frontends are retained, with the roles above; record that ADRs 0027 and 0028 stay in force for the WebView workbench and the preview host.
- Say in the limitations page how the two frontends differ, without promising parity work on the WebView beyond what the core delivers to both.

### Original wording (superseded)

Kept for the record; replaced by the requirements above.

- ~~After the switch the WebView workbench is either a frozen fallback for a stated period or removed.~~
- ~~If kept: freeze, mark as fallback in documentation, keep building and testing with a stated end date or review date.~~
- ~~If removed: delete the page, the Tauri host and their CI, keeping the pinned Wry and sandbox code the preview host uses.~~
- ~~Remove only the transport that no longer has a user.~~ The WebView keeps its transport.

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
- Changes to the WebView workbench (`apps/desktop-web`) are maintenance: fixes, core-contract adoption and removal of duplicated logic, agreed with the Phase 3 owner. It stays the default until the owner approves the switch, and buildable and tested after it.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- The checks of the checkpoint protocol; no new tests are required beyond regression tests for findings fixed here.

## Measurable acceptance criteria

- The repository builds and tests both applications on three systems, and CI produces development artifacts for both.
- Documentation names one default and the role of the other frontend.
- No business logic is implemented in only one frontend where the core could hold it; the audit is in the ledger.

## Required documentation and ADR updates

- Architecture overview; desktop-web.md states the WebView's role (default until the switch, maintained afterwards); ADR statuses.
- Ledger section for NF-028.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Two frontends double the surface that core changes must keep working; keeping logic in the core and running both test suites in CI is the mitigation.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, ci-cd, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-028 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(028): …`. Delete this file only when the package is accepted, which is after NF-027's acceptance. A blocked package keeps its file with a blocker note; stop dependent work.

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

## Amendment 2026-12-16: preparation authorised, reconciliation (owner, NF-027 checkpoint review)

The owner authorised independent preparatory work for permanent dual-frontend maintenance while NF-027 is blocked on owner-run verification: reconcile this specification's freeze/removal language with permanent retention (done above and in the migration specification), keep both frontends maintained, buildable, tested and available, preserve the shared workspace contract and eliminate duplicated business logic. Dependent acceptance packages are not closed early: this file stays until NF-027 is accepted.
