# NF-027 — Production verification and default switch (owner approval required)

**Task identifier:** NF-027. **Queue:** native frontend migration. **Priority:** P0. **Owner checkpoint: stop after this package.**

## Objective

Clear every pending verification on every supported platform and, only with the owner's explicit approval, make the native application the production default.

## Relevant architectural context

Mandatory by owner decision before the switch: physical-hardware performance results, real screen readers and real input methods, on each supported platform. Until the switch the WebView application stays the default, buildable and available.

## Dependencies and prerequisites

NF-026 and explicit owner approval to proceed.

## Existing implementation to inspect or reuse

The pending verification table; the hardware kit; the manual protocols; docs/docs/development/web-dev-builds.md; ADR 0029 and 0044.

## Functional requirements

- Run the workload matrix on physical machines for each supported platform, with display resolution, scale and refresh rate recorded, for both frontends.
- Run the screen-reader protocol with each listed screen reader and the input-method protocol with each listed input method.
- Evaluate against the budgets and the regression criteria, scope by scope.
- If every mandatory item passes and the owner approves: switch the default in documentation, build instructions and development builds; update ADR statuses.
- If anything fails: record it, do not switch, and propose the fix or the stop condition.

## Architectural and integration requirements

- The switch is a separate commit after the owner's written approval; nothing else changes in it.
- The WebView application remains maintained, buildable, tested and available after the switch, for good (owner decision at checkpoint C; NF-028).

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

- The pending verification table is empty, or the default is not switched.
- The owner's approval is quoted in the ledger.

## Required documentation and ADR updates

- ADR 0029 and 0044 status; README, getting started, architecture overview.
- Ledger section for NF-027.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Hardware or testers unavailable: then this package waits; it is the one place where waiting is required.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: performance, accessibility-testing, cross-platform-testing, release-engineering.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-027 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(027): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Production verification covers the unified UI on physical hardware: the U20 measures, and the U21 list (keyboard, focus, names, contrast, scaling, modal focus, small displays) with real assistive technology. Unverified items are never reported as verified.

## Amendment 2026-12-15: checkpoint C conditions (owner)

The owner approved checkpoint C with conditions, so this package is prepared but does not start without the owner's go-ahead.

- **Plan.** Follow [/docs/docs/testing/production-verification.md](../../docs/docs/testing/production-verification.md): what each pending row needs, what is missing (physical machines, a GPU, testers with screen readers and input methods, external timing tools off X11), and the order of the steps.
- **Popups and accessibility.** Popups inside the window, off-screen accessibility rectangles and long lines in large documents were deferred until real screen-reader results (PV-5). They are not accepted permanently: reassess each one with the PV-5 results, before the switch is proposed.
- **Missing hardware or testers** are documented as pending rows, never replaced by claims from CI or virtual machines.
- **Both frontends are kept** (NF-028 amendment). The switch changes the default only. The WebView workbench stays maintained, built and tested.
- **No default switch** without the owner's separate, explicit approval, quoted in the ledger.

## Amendment 2026-12-15: owner approval to start verification

The owner approved the start of this package on 2026-12-15 (quoted in the ledger, [NF-027](../../docs/docs/roadmap/native-frontend-validation.md#nf-027)). The approval covers verification only.

- **Default.** The WebView application stays the production default until every mandatory verification passes and the owner gives a separate, explicit approval. Both frontends stay maintained, buildable and tested for good. Nothing is merged, published or tagged, and neither frontend is removed.
- **Verification.** Do every automated and manual check available here. For physical hardware, screen readers, input methods and other environments not available here, ship an owner-run kit: exact commands, prerequisites, expected behaviour and how to send the results back. Virtual-machine results never stand in for physical hardware.
- **CI.** The repeated real-toolchain runner shutdowns are infrastructure failures, not passes. Split the real-toolchain job into smaller jobs that can be re-run on their own, with caching and the same platform coverage, keeping every mandatory assertion and security check. Finish the C# debugger acceptance once the debugger is available.
- **Native integration with Phase 3**, on the shared components, registries and core APIs: HTTP client and documentation viewer (034); Welcome screen and recent projects, project creation and cloning (035); context menus and status-bar actions; the rest of coverage (import, compare, editor marks); later Phase 3 capabilities.
- **Correctness and security.** Fix the four remaining generated-text failures. S-4 and S-5 are accepted residual risks, with the current mitigations, dependency review and fuzz tests; no new process boundary without new evidence. Reassess the popup and accessibility limitations against real screen-reader results before the switch is proposed.
- **Performance.** Measurements stay advisory. The Phase 4H follow-ups stay; no renderer or framework rewrite.
- **Checkpoint.** Finish everything that can be verified independently, list the owner-run requirements, and stop before the default switch.
