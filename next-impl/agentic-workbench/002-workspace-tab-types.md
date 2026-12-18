# AW-002 — Workspace tab type contract and contributed tabs

**Task identifier:** AW-002. **Queue:** unified agentic workbench. **Priority:** P1.

## Objective

Let any extension or subsystem contribute a non-file editor-area tab type that splits, moves, pins, maximises, closes and restores like a file tab (ADR 0080 decisions 1 to 3, 7).

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted in principle 2026-12-12; formal acceptance at AW-010). Owner decision: /docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12 (D1 to D11 as recommended, D5 conversations persisted by default). Builds on the approved agentic operation plan (ADRs 0076, 0077; /next-impl/agentic/), ADRs 0044, 0051 to 0056, 0058, 0071, 0072, 0074, 0078 and the unified UI rules (/docs/docs/roadmap/unified-ui.md#rules).

## Dependencies and prerequisites

- AW-001.

## Existing implementation to inspect or reuse

- Presentation registry (PF-010) and its bounds (existing)
- `TabKey`, `Groups<K>`, layout store (existing)
- NF-022 registry-driven views (existing by then)

## Functional requirements

- Tab type descriptor in the presentation registry: id, title, icon, content, instance rules, restore, singleton, confirm_close, origin; registered and unregistered with the owning extension or subsystem.
- `TabKey::Contributed { type, instance }`; title, icon and dirty state from the owning service through a registered capability query.
- Placeholder rendering for unresolved, refused or disabled instances, with the reason.
- Closing a contributed tab never cancels work; `confirm_close` asks only with a reason from the service.
- Restore token storage shape agreed with P4-010 (P4-010 implements restoration).

## Architectural and integration requirements

- Toolkit-free model in `ide-workbench`, tested without a window; renderers chosen by type id in `apps/desktop`.
- Isolated (extension-drawn) content stays refused.

## Performance and resource requirements

- Opening a contributed tab activates only its owning service; no activation of other contributors.
- No AI work on the UI thread or the session owner thread beyond bounded bookkeeping (F-2).
- Every queue, cache, history, job and buffer has a stated bound and overload behaviour.
- Nothing runs, polls or samples while the feature is unused, disabled or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Caller identity, agent session, generation and class are established by the host, never by request data, model output or view state.
- Conversation persistence grants no authority; every bounded execution follows the charter rules of ADR 0076.
- Approvals only in reserved first-party native chrome; the AI debugger-control exclusion stays until AG-006 and agentic debugging in normal sessions only after AG-012.
- Untrusted input (model output, tool output, stored conversation files, contributed descriptors) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No separate application modes, no AI-specific docking, tab or layout infrastructure, no second agent subsystem.
- No executable extension runtime, no external agent protocol, no remote targets, no change to accepted access policies.
- No change to the frozen WebView workbench; no merge to main, force-push, release or signing.

## Required automated and manual tests

- Registry tests: bounds, duplicates, reserved ids, origin, unregister on deactivation.
- Workbench model tests with a synthetic non-AI tab type: split, move, pin, maximise, drag, reopen closed, close.
- Placeholder tests for refused and disabled instances.
- kittest UI test for keyboard operation and the accessibility tree of a contributed tab.

## Measurable acceptance criteria

- A synthetic tab type works through every generic tab operation with no per-type shell code.
- No existing tab behaviour changes; all NF tests pass.

## Required documentation and ADR updates

- ADR 0080 implementation notes; workbench architecture page; extension platform page.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named here: rust-engineering, ai-integration, security, testing.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the CI strategy selects for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001).
- Commit as `workbench(AW-002): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md).

- Inspector tabs are tab types too: Regex Inspector (`sorite.regex`), LINQ pipeline, syntax tree viewer, SQL consoles. Validate the descriptors against at least one non-AI inspector before AW-010. Inspectors get no permanent activity bar icon; they open from editor context actions (ADR 0080 subject contexts), the command palette and workspace tabs.

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-6:** the Regex Inspector tab names its engine, and labels anything approximate.

## Amendment 2026-12-18 (AW-001 findings)

- `TabKey` now has six variants: `Document`, `Artifact`, `Comparison`, `History`, `Preview` (NF-021) and `Documentation` (Phase 3 034). `Contributed` is the seventh, and the existing ones stay first-party.
- Views: NF-022 kept the static `VIEWS` table for built-in views and adds the presentation registry's declarative views through `views::set_contributed` (a per-window thread-local), merged by `all_views()`. Contributed tab types follow the same pattern; do not add a second registry.
- Editor groups and tabs are still not restored (`WorkbenchLayout` holds docks, order, bar, options and zen only); P4-010 owns restoration.
