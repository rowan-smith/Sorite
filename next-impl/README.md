# Phase 2.5 execution queue (temporary; not canonical docs)

Baseline: ce2494c (main, hardened Phase 2). Source: the Phase 2.5 specification (frontend modernisation, Tauri 2 + React + TypeScript + CodeMirror 6), reconciled with the repository in docs/docs/roadmap/phase-2-5-feasibility.md. This is the same temporary operational exception to AGENTS.md as the Phase 2 and hardening queues; permanent documentation goes in docs/docs/.

## Approval gate

001–004K are the feasibility effort (accepted 2026-12-07). 005–013 are approved; **stop after 013**. 014 requires separate approval. If feasibility is rejected, delete 005–014 and this README, keep the egui app, and keep the assessment as the record.

## Worker protocol
1. Read AGENTS.md, .skills/README.md, this file, the lowest remaining numbered file ONLY, ADR 0027 and docs/docs/architecture/desktop-web.md. Inspect current code; names in task files are proposals unless marked existing.
2. Smallest working vertical slice with error paths, regression tests and canonical docs. The egui app (apps/desktop) stays buildable, tested and unchanged in behaviour until 014.
3. Checks: cargo fmt --all -- --check; cargo clippy -D warnings and cargo test --locked for affected crates; for apps/desktop-web: npm ci, npm run check (tsc strict), npm test (Vitest), npm run build, and cargo clippy/test in src-tauri with --locked. Docs: cd docs && npm ci && npm run build.
4. Record evidence in docs/docs/roadmap/phase-2-5-feasibility.md (001–004) or a phase-2-5 migration log (005+): task id, files, decisions, tests, exact commands and real outcomes, measurements with environment, limitations, unverified behaviour, blockers. Never fabricate results; numbers are advisory, never CI gates.
5. Delete the task file in the same commit as its code, tests and evidence ("phase2.5(NNN): ..."). A blocked task keeps its file with a short blocker note. No force-push, no merge, no release.

## Shared invariants
- Rust (ide-core::Ide, ide-text::Document) is authoritative for text, revisions, undo/redo, selection of record, persistence, trust, AI approval and processes. React is presentation; CodeMirror is a revision-tagged replica.
- One undo history (Rust). CodeMirror history extension is never enabled for Rust-backed documents.
- Edits cross the bridge as incremental UTF-16 changes against an explicit base revision; never whole documents per keystroke. Revisions travel as decimal strings.
- One owner thread per Ide session; frontend handlers never hold the session. No global lock across process, network or slow filesystem work.
- Every bridge input is untrusted: validate ids, generations, revisions, ranges, sizes and paths (workspace-relative only). No generic filesystem, shell, process or network command; no Tauri plugin that grants them.
- Trust, sharing and AI approvals are confirmed outside the WebView (native dialog or existing core rule), never by a WebView call alone.
- Bounded queues, payloads and event subscriptions with explicit overload behaviour; stale events rejected by session generation and revision.
- New dependencies need licence, maintenance and size review in docs/docs/development/dependencies.md; lockfiles committed.

## Extended feasibility (004A–004J)

**Status (2026-12-08): 005–013 complete. STOPPED for the final architectural and feature-parity review (results: docs/docs/roadmap/phase-2-5-migration.md, section 013). 014 needs separate explicit approval.**

**Review follow-ups (before 005):** sandbox on by default via the pinned Wry patch with diagnostics and isolation regression tests (also as an unprivileged user); renderer policy applied before WebView creation and better GPU detection; open/close memory cycles with CodeMirror mounted; lazy-load diagnostic/self-test/benchmark modules. Native-platform validation as early as hardware allows; never claimed without it.

Requested by the owner after 004 (Tauri 3, Servo, runtime independence). Same protocol and invariants. Experimental hosts live in their own Cargo workspaces with pinned versions and are never part of mandatory CI; the egui app and the Tauri 2 candidate stay working. Stop a Servo line of work and record the reason if basic CodeMirror editing is incompatible, document correctness or security boundaries cannot be kept, it needs a substantial engine fork, dependencies cannot be resolved, the platform prevents evaluation, or performance cannot be measured reliably. No open-ended Servo repair. **Stop after 004J** for the owner's runtime selection.

## Order
001 architecture review, ADR, benchmark plan; 002 Tauri + React host; 003 CodeMirror bridge; 004 bridge correctness and feasibility assessment; 004A bridge correctness fixes; 004B Tauri 3 + Wry; 004C Servo integrations; 004D Servo candidate; 004E browser compatibility; 004F transport independence; 004G comparative performance; 004H security; 004I licensing and maintenance; 004J assessment and runtime ADR; 004K final feasibility hardening. STOP for architectural review. Then, if approved: 005 production bridge (done); 006 workbench (done); 007 editor features (done); 008 appearance and decorations (done); 009 workspace and languages (done); 010 tasks, terminal, debugging (done); 011 AI and extensions (done); 012 platforms, accessibility, security (done); 013 performance and parity (done); 014 integration and handoff.

## Phase 2.5H — Performance hardening (authorised 2026-12-08)

The owner accepted 005–013 functionally but not their performance, and authorised Phase 2.5H instead of 014. Work H01–H10 in order; commits "phase2.5h(NNN): ...". Evidence log: docs/docs/roadmap/phase-2-5h.md (Task 013 numbers stay unchanged in the migration log for comparison). Each optimisation: measure the bottleneck, record alternatives, smallest maintainable change, regression tests, targeted benchmark, before/after, limitations, commit. Advisory targets: idle PSS under 150 MiB (about 200 interim), warm startup under 300 ms, typing-to-frame p95 under 25 ms (preferably 16.7), near-zero idle CPU, tab switch p95 under 25 ms, no fixed diagnostic delay, bounded inactive-editor memory and reclamation. Never disable the sandbox, CSP, native dialogs or functionality to meet a number; no CodeMirror fork or new framework rewrite without evidence and approval. **Stop after H10**; 014 and Phase 3 need separate approval.

**Status (2026-12-09): H01–H10 complete and reviewed. Owner decisions recorded in ADR 0029 (WebView is the primary development frontend and the production default; egui kept as a lightweight fallback; no duplicate UI work; no other framework migration). The default-selection and docs part of 014 is done; its Phase 3 handoff is not started. 014 and Phase 3 still need separate explicit approval.**

## Phase 3 queue (owner request 2026-12-09)

The owner has requested the Phase 3 requirements and addenda be prepared for sequential implementation. Begin at `phase-3/README.md`, then `phase-3/001-phase2-review.md`. This does not retire egui or reverse ADR 0029. The old 014 remains separately gated and intact; Phase 3 task 001 reconciles technical prerequisites without assuming separate 014 approval. No automatic signing, installers or publication; see ADR 0029 and Phase 3 task 038. Do not mix the two queues or delete this Phase 2.5 record when closing Phase 3.
