# Native frontend migration queue — Sorite

Prepared 2026-12-10 after the owner approved ADR 0044 and the migration specification with amendments. **Not started: do not work this queue until the owner instructs it.** Canonical requirements: /docs/docs/adr/0044-native-workbench-and-editor.md and /docs/docs/roadmap/native-frontend-migration.md; evidence: /docs/docs/roadmap/native-frontend-validation.md (created by 001).

**Start at 001, then the lowest remaining numbered file in THIS directory only.** Identifiers are NF-001 to NF-029, unique across queues. This queue runs beside the Phase 3 queue; it never executes or deletes another queue's files.

## Standing owner decisions

- egui is the initial workbench toolkit; Slint is a conditional alternative. The workbench model and the editor view stay toolkit-independent. No general-purpose GUI framework.
- The shared Rust core and the authoritative document are preserved. Reuse existing implementations.
- The WebView workbench stays the production default, buildable, tested and available until the owner explicitly approves the native default switch (027).
- Phase 3 freezes for parity after 013E. Foundation packages (001 to 010) may run alongside Phase 3.
- Missing hardware, platforms or testers never block an intermediate checkpoint: record a pending verification row and continue. Physical hardware, accessibility and input-method verification are mandatory before the default switch.
- 004 chooses the initial renderer on evidence; the retained software renderer and damage tracking are permanent.
- Untrusted extension content keeps an enforceable security boundary on every platform. A separate preview window on Wayland is an acceptable fallback.
- Remote readiness is a requirement on every package: environment-aware paths, document identities, revision synchronisation, unsaved changes, asynchronous services, reconnection; the editor never waits synchronously on a workspace operation.
- Experimental limits (Unicode shaping, soft wrap, document-relative accessibility, multi-caret) are not accepted production gaps.
- Feature parity, existing test coverage, workspace trust and security requirements are preserved.
- No stand-alone feasibility investigations unless a concrete blocker emerges.

## Ownership with the Phase 3 queue and the foundational architecture review

- `ide-core` and the crates below it belong to the Phase 3 queue, within decisions of the foundational architecture review (docs/audits/platform/). NF packages do not change shared crates unilaterally: write the request in the ledger, agree it with the Phase 3 owner, land it as agreed.
- `ide-editor-view`, `ide-workbench`, `apps/desktop` and the preview host belong to this queue. Phase 3 packages add native views only after checkpoint B (018).
- `apps/desktop-web` and the session host are the behavioural reference; NF packages do not modify them before 028.
- Each commit belongs to one queue and names it. CI configuration changes are additive and recorded in both ledgers. ADRs take the next free number at the time of writing.

## Worker protocol

- Read AGENTS.md, .skills/README.md, this README, the current numbered task, ADR 0044, the sections of the specification the task names, relevant skills, source and ADRs. Do not load the whole plan each iteration.
- Verify dependencies and existing implementation; reuse working functionality. Implement the smallest cohesive vertical slice that satisfies all assigned requirements. Record significant decisions as proposed ADRs; evaluate dependencies for licence, maintenance and platforms; no unapproved external installation.
- Add unit, integration, UI, snapshot and regression tests as the task lists. Port the WebView frontend's test cases for the area; never drop coverage without a recorded reason.
- Run cargo fmt --all -- --check, cargo clippy --locked with warnings denied and cargo test --locked for the affected workspace and crates (flags as CI uses them); the WebView checks (npm ci, npm run check, npm test, npm run build, locked cargo checks in src-tauri and session-host) whenever a shared crate changed; docs: cd docs && npm ci && npm run build. Follow tools/ci classification and docs/docs/testing/ci-strategy.md; deeper cross-platform runs at checkpoints. No generated output committed.
- Append the ledger entry: task id, changed files, commit subject, requirement-to-evidence trace, exact commands and outcomes with tool versions and operating systems, measurements with their full conditions, parity lines closed, pending verification rows, unverified cases and blockers. Never fabricate; virtual-machine figures are labelled and never stand in for hardware.
- Delete only the completed current task file, in the same commit as code, tests, docs and ledger (`nf(NNN): ...`). A blocked task stays with a blocker note; stop dependent work. Deferring a requirement needs the owner's approval. No merges, force pushes, tags, publishing or security-setting changes. Push only if authorised by the owner.
- Stop for owner review after 010, 018, 026, 027 and 029 with the checkpoint protocol of /next-impl/README.md. 027 additionally needs the owner's explicit approval before the default changes.
- Remove this README only with the owner's final approval; the specification and ledger stay.

## Order

- 001 — Promote the view and model crates; queue, ledger and CI
- 002 — Editor view text correctness: shaping with context, direction, soft wrap, fuzzing
- 003 — The native application uses the editor view
- 004 — Rendering: presenter interface, renderer evaluation and choice, retained surface, caret
- 005 — Accessibility foundation and document-relative text
- 006 — Input: input methods, key maps, clipboard, drag and drop
- 007 — Workbench model: views, docks, tabs, commands, menus, focus, core events
- 008 — Workspace service boundary and remote readiness
- 009 — Test and measurement harness; budget instrumentation
- 010 — Checkpoint A: foundation review
- 011 — Shell: rails, docks, tabs, splits, status bar, palette, quick open, menus
- 012 — Explorer, multi-root, file operations, local history
- 013 — Editor features and multi-caret correctness
- 014 — Language features in the editor
- 015 — Search, problems, inspections, workspace symbols
- 016 — Terminal and tasks
- 017 — Debugger and prediction
- 018 — Checkpoint B: daily editing
- 019 — Version control views
- 020 — AI panel, preview, inline suggestions, agent approvals
- 021 — Preview host and Markdown preview
- 022 — Extensions view, declarative contributions, web panels
- 023 — Appearance, settings, supporting files, development-environment settings
- 024 — Dialogs, trust, external changes, recovery
- 025 — Security review of the native application
- 026 — Checkpoint C: parity
- 027 — Production verification and default switch (owner approval required)
- 028 — WebView workbench disposition; workspace contract kept
- 029 — Hardening and final acceptance (checkpoint D)

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md). The worker of this queue also works `/next-impl/unified-ui/` (UI-001 to UI-008): finish the NF package in progress, then UI-001 to UI-008, then 013 onward. UI-008 is an owner checkpoint; while it waits, 013 may proceed up to any decision the checkpoint could change, and no other view package starts. From 013 on every package builds its views on the unified shell, tokens and shared components, as its own amendment section says, and follows the rules for every package in unified-ui.md. Older egui panels are removed by the package that replaces them. Checkpoints 018 and 026 also present the unified-UI inventory, measurements against the UI-001 baseline and an interim report.
