# P4H-008 — Native WebView idle and rendering overhead

**Task identifier:** P4H-008. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P2.

## Objective

Investigate engine-level idle cost on WebKitGTK, WKWebView and WebView2 and act only where the measured gain justifies it.

## Relevant architectural context

Phase 4H spec 2, low priority. 2.5H H08 traced residual idle cost to WebKitGTK's native caret.

## Dependencies and prerequisites

P4H-001, P4H-003.

## Existing implementation to inspect or reuse

idle_cpu.py and its diagnostic switches; renderer policy (renderer.rs); vendored Wry patch.

## Functional requirements

- Per engine: identify repaint, compositing, timer and background activity at idle and while typing.
- Test supported runtime settings and document upstream issues or contributions.
- Apply only supported configuration changes with measurable benefit.

## Architectural and integration requirements

- No substantial engine patch for a negligible gain.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Sandbox, CSP and security settings are never changed for this.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No rendering architecture change.

## Required automated and manual tests

- Accessibility, IME and caret behaviour checks after any change.

## Measurable acceptance criteria

- A per-engine finding with numbers and a decision.
- No accessibility or input regression.

## Required documentation and ADR updates

- Ledger.
- limitations.md.

## Known risks and limitations

- Little may be changeable; that is an acceptable result.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-008 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(008): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Core efficiency experiments (001–008): review of evidence, adopted and rejected changes, and regression results before the wider-system packages. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## From P4H-004 (2026-12-27)

- Opening a Markdown preview starts an isolated host each time: 0.3 s on the VM, 1.1 to 1.5 s on CI for Windows and macOS (ADR 0084). Find out what of it can be made faster in the host and its engine. **No preview process is kept warm** (owner, ADR 0044 rule 5).
