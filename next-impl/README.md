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

**Status (2026-12-07): 004A–004K complete and accepted. ADR 0027 accepted for incremental migration: work 005–013 (with the review follow-ups below first), then STOP for the final architectural and feature-parity review. 014 needs separate explicit approval.**

**Review follow-ups (before 005):** sandbox on by default via the pinned Wry patch with diagnostics and isolation regression tests (also as an unprivileged user); renderer policy applied before WebView creation and better GPU detection; open/close memory cycles with CodeMirror mounted; lazy-load diagnostic/self-test/benchmark modules. Native-platform validation as early as hardware allows; never claimed without it.

Requested by the owner after 004 (Tauri 3, Servo, runtime independence). Same protocol and invariants. Experimental hosts live in their own Cargo workspaces with pinned versions and are never part of mandatory CI; the egui app and the Tauri 2 candidate stay working. Stop a Servo line of work and record the reason if basic CodeMirror editing is incompatible, document correctness or security boundaries cannot be kept, it needs a substantial engine fork, dependencies cannot be resolved, the platform prevents evaluation, or performance cannot be measured reliably. No open-ended Servo repair. **Stop after 004J** for the owner's runtime selection.

## Order
001 architecture review, ADR, benchmark plan; 002 Tauri + React host; 003 CodeMirror bridge; 004 bridge correctness and feasibility assessment; 004A bridge correctness fixes; 004B Tauri 3 + Wry; 004C Servo integrations; 004D Servo candidate; 004E browser compatibility; 004F transport independence; 004G comparative performance; 004H security; 004I licensing and maintenance; 004J assessment and runtime ADR; 004K final feasibility hardening. STOP for architectural review. Then, if approved: 005 production bridge (done); 006 workbench (done); 007 editor features (done); 008 appearance and decorations (done); 009 workspace and languages (done); 010 tasks, terminal, debugging (done); 011 AI and extensions (done); 012 platforms, accessibility, security (done); 013 performance and parity; 014 integration and handoff.
