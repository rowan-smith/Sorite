# P5-017 — Accessibility, input, scaling and platform conventions

**Task identifier:** P5-017. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Verify and complete accessibility, international input, scaling and native conventions on each platform.

## Relevant architectural context

Phase 5 spec 9; owner brief section 8. Screen-reader support has been checked at tree level only, never with a person using a screen reader on physical hardware.

## Dependencies and prerequisites

P5-004 to P5-016.

## Existing implementation to inspect or reuse

apps/desktop-web/a11y checks; keyboard and IME scripts; renderer policy.

## Functional requirements

- Keyboard navigation and focus management across the whole workbench.
- Accessible names for every icon control.
- Screen readers: NVDA on Windows, VoiceOver on macOS, Orca on Linux, with a documented manual protocol and results.
- Contrast for both Architect themes and a high-contrast option.
- Native IME in editor and inputs.
- Text scaling and high-DPI and mixed-DPI displays; reference dimensions scale correctly.
- Platform conventions: menu placement, standard shortcuts, window controls, dialogs, file associations where development archives allow.

## Architectural and integration requirements

- Accessibility fixes go into shared components.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No custom rendering of platform controls where the platform provides them.

## Required automated and manual tests

- Automated accessibility-tree checks extended.
- Manual protocols per OS, recorded as physical, VM or not available.

## Measurable acceptance criteria

- No blocking issue remains in the manual protocols that were run; unrun protocols are listed plainly.

## Required documentation and ADR updates

- limitations.md.
- architect.md accessibility section.

## Known risks and limitations

- Needs physical machines and assistive technology; availability is the owner's.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: accessibility-testing, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-017 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(017): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Editor, views, onboarding and accessibility (012–017): cross-platform evidence and remaining accessibility gaps reviewed with the owner. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. This package is the full U21 verification of the unified UI: keyboard navigation, visible focus, accessible names, tooltips, configurable shortcuts, contrast, high-DPI scaling, modal focus, Escape, small displays, with real assistive technology and input methods where available.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Keyboard-only and screen-reader paths through the Sessions window, conversation tabs (transcript, prompt, references) and the Agents window, including approvals.
