# NF-020 — AI panel, preview, inline suggestions, agent approvals

**Task identifier:** NF-020. **Queue:** native frontend migration. **Priority:** P1.

## Objective

AI features natively, with every approval rule intact.

## Relevant architectural context

AiPanel.tsx, AiPreview.tsx, inline.ts over `ide_core::ai_session`; ai_ui.rs and agent_ui.rs exist in the egui application.

## Dependencies and prerequisites

NF-018.

## Existing implementation to inspect or reuse

apps/desktop/src/ai_ui.rs, agent_ui.rs; apps/desktop-web/src/workbench/AiPanel.tsx, AiPreview.tsx, aiModel.ts, src/editor/inline.ts; session-host ai.rs; `ide_core::ai_session`.

## Functional requirements

- Chat, context selection, send preview, proposals reviewed through the reviewed-edit flow.
- Inline suggestions as ghost text with accept and dismiss.
- Agent runs: plan, tool and task approvals, debugger sharing, each through a first-party confirmation.
- External sharing rules shown exactly as today.

## Architectural and integration requirements

- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input. No view keeps state in egui memory that the model does not own.
- Views reach workspace services only through the core's interfaces and typed events: no local paths, `std::fs`, process handles or polling in the model or views (ADR 0044 section 7).
- Any text that can contain user content is shaped by the editor view's layout, not the toolkit's text engine.
- Every control is keyboard reachable and present in the accessibility tree with a role and a name.
- Shared crates (`ide-core` and below) are not changed unilaterally: write the request in the ledger and follow the ownership rules of the specification.
- Approvals are native confirmations that no other view can draw over.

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

- Port the test cases of aiModel.ts and the ai tests (fake provider) to the Rust model; a case that no longer applies is removed with a reason in the ledger.
- UI tests without a display (kittest) for the main flows, including keyboard-only operation and the accessibility tree of the view.
- Scene or picture snapshots in both themes.
- Run against the synthetic slow and disconnecting workspace of NF-008: the view shows pending, stale and disconnected states and never blocks input.
- Real-window check on three systems in the deep tier.

## Measurable acceptance criteria

- Every line of the parity list for AI is marked done with evidence, or carries an owner-accepted gap.
- The WebView workbench is unchanged and its tests still pass.
- No new warning, no skipped or weakened test.

## Required documentation and ADR updates

- AI guide.
- Ledger section for NF-020.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Regressing an approval path is a security defect, not a parity gap.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, ai-integration, security, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-020 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(020): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Shared contracts are defined by Phase 3A and built by the Phase 3 queue owner; this package consumes them and defines none. Presents run state, approvals and proposals owned by the core (PF-008, PF-015). Approvals are native and bound to the exact request; no view can grant one on an agent's behalf. No debugger control by AI.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-008. **Place: a registered right tool window (U11), shown when an AI provider is configured; inline suggestions and previews in the editor workspace.** Visibility is configurable. Approval chrome keeps its fixed first-party appearance and is never themed, moved or contributed. Agent runs report progress and outcome through the notification service. The older `ai_ui.rs` and `agent_ui.rs` panels are removed at parity.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). No change to this package: "no debugger control by AI" stands. Agent session views (charter dialog, interrupt and takeover controls, agent breakpoint rendering, audit view) are built in Phase 4 by AG-010 on the unified shell with this package's components; if the NF queue is still active then, AG-010 is coordinated with its owner.
