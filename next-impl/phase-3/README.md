# Phase 3 execution queue — Sorite

Owner requested Phase 3 and both addenda on 2026-12-09. Baseline 77b2f9398066446c4978b8052d33bad625fdb9dc. Canonical requirements: /docs/docs/roadmap/phase-3.md; evidence: /docs/docs/roadmap/phase-3-validation.md.

**Start at 001, then lowest remaining numbered file in THIS directory only.** Existing /next-impl/014-integration-handoff.md and parent Phase 2.5 README are preserved; 014 retains its separate approval gate. 001 verifies the already accepted frontend handoff and flags any actual blocker; do not execute/delete separately gated tasks or reverse ADR 0029. No unrelated queue deletion.

## Worker protocol
- Read AGENTS.md, .skills/README.md, this README, current numbered task, its corresponding numbered section of canonical spec (and applicable invariants), relevant skills, source/ADRs. Use dependency evidence; avoid loading the entire plan each iteration.
- Verify dependencies and existing implementation; reuse working functionality. Implement smallest cohesive vertical slice satisfying all assigned requirements. Keep Rust ownership, bridge and sandbox invariants in canonical spec; no new egui UI parity work. Record significant decisions as proposed ADRs, evaluate tooling/licences/maintenance/platforms, no unapproved external installation.
- Add relevant unit/integration/regression/UI and real-tool tests. Run cargo fmt --all -- --check, cargo clippy --locked -D warnings and cargo test --locked for affected workspace/crates (actual flags per CI); for WebView npm ci, npm run check, npm test, npm run build and applicable locked cargo checks/tests in src-tauri and session-host. Follow tools/ci classification and docs/testing/ci-strategy; deeper cross-platform and real tools at milestones. Docs npm ci && npm run build; no generated output. No hard performance gates.
- Append ledger entry with task ID, changed files, commit subject, requirements/evidence, exact commands/outcomes/tool versions/OS, fixes, unverified cases and blockers. Never fabricate or claim unsupported feature. Update canonical architecture/guides/limitations, record tests not run.
- Delete only completed current numbered task in same commit as code/tests/docs/ledger (phase3(NNN): ...). Blocked task stays; record blocker and stop dependent work. P2 deferral requires owner approval. No merges, force pushes, tags, publishing or security setting changes. Push only if authorised by owner. Do not erase other queues.
- Stop for independent owner review after 005, 010, 013E, 018, 025, 030, 035, 036 and 039. At checkpoint record actual extended results, outstanding issues and wait for approval; correct accepted findings before proceeding. 038 separately gated installer/signing/publication decisions per ADR 0029.
- Language compatibility record (since 013E): every package that changes what a language supports updates its file in /docs/docs/roadmap/data/languages/ in the same commit and runs `python3 tools/docs/language_matrix.py --write`; a verified or implemented cell needs evidence that resolves (`test:<file>::<fn>` or `doc:<page>#<heading>`), and CI checks it on every push.
- 039 must independently trace all requirements including supporting files and application shell. Remove Phase 3 README only with final approval, leave canonical spec and ledger and Phase 2.5 files intact.

## Amendment 2026-12-09: toolchain management brought forward

The owner asked for shared toolchain management before the remaining language work. Packages 013A–013E are inserted after 013 and before 014; the lowest-remaining-file rule already orders them correctly. They use the fuller package format of the later queues; their requirements are also summarised in the canonical spec under the same ids. 014–017 now depend on 013E and must use the shared toolchain service instead of their own discovery; each remaining package that the change touches carries an "Amendment 2026-12-09" section. The whole remaining programme and the checkpoint protocol are in /next-impl/README.md.

## Amendment 2026-12-09 (b): ecosystem language crates

The owner endorsed splitting language implementations into ecosystem crates before 014 (proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md). 013D extracts `ide-language-api` and moves Rust, .NET and Python into `ide-lang-rust`, `ide-lang-dotnet` and `ide-lang-python`; 013E reviews the boundaries; 014–016 create `ide-lang-java`, `ide-lang-javascript` and `ide-lang-cpp`. It is an extraction, not a rewrite. `ide-lsp`, `ide-syntax` and `ide-structured` are extracted only where the dependency graph justifies it. No DLL loading and no custom Rust plugin ABI. For every later package (017–033 and later queues): ecosystem-specific code goes into that ecosystem's crate, shared code into `ide-language-api` or shared infrastructure, and provider crates never depend on each other. Affected packages carry an "Amendment 2026-12-09 (b)" section: 013A, 013D, 013E, 014, 015, 016, 017.

## Amendment 2026-12-10: native frontend (ADR 0044) and the 013E freeze

The owner approved ADR 0044 and the native frontend migration specification (/docs/docs/roadmap/native-frontend-migration.md). For this queue: (1) the WebView workbench's feature set is frozen for parity at the 013E checkpoint; after it, the WebView workbench receives fixes, not new views; (2) packages 014 to 017 continue, core first, their user-interface parts built natively once the native shell exists (NF-011) or waiting for it; (3) packages from 018 on build their views in the native frontend, and only after NF-018; their core, contracts and tests may proceed earlier; (4) shared crate changes requested by the NF queue are agreed here and land as Phase 3 corrective commits or as agreed; (5) the old Phase 2.5 file /next-impl/014-integration-handoff.md is closed as superseded and removed, so the references to it above are historical; (6) "no new egui UI parity work" above is replaced after 013E by the NF queue's rules. The native frontend queue is prepared and not started; nothing here changes until the owner starts it, except the freeze rule at 013E.

## Amendment 2026-12-10 (b): Platform Foundations, Phase 3A

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). The worker of this queue also executes /next-impl/platform-foundations/ (PF-001 to PF-016 and PF-006A), interleaved as follows; /next-impl/README.md has the full list. (1) Take the current package to a safe integration point, then 013B and 013C. (2) PF-001 and PF-002 before 013D starts; PF-003 before 013E. (3) 013D and 013E; 013E also reviews Stage A and decides the formal acceptance of ADRs 0055 to 0057. (4) PF-004 to PF-010 with PF-006A, then stop at the PF-010 checkpoint. (5) 014 to 017. (6) PF-011 to PF-016, then stop at the PF-016 checkpoint. (7) 018 onward. Phase 3A evidence goes to /docs/docs/roadmap/phase-3a-validation.md with commits `pf(NNN): ...`.

For every package from 013D on: shared vocabulary comes from `ide-contracts` once PF-002 exists; a new feature in `ide-core` is a subsystem that owns its state (ADR 0054) once PF-006 exists; and a package that introduces a capability contract follows the contract rule in its own amendment section. Load the platform-contracts skill for such packages. No executable extension runtime, remote transport, external AI protocol or SDK licence is selected by any Phase 3 package.

## Order

- 001 — Phase 2 and 2.5 handoff review (depends baseline)
- 002 — Multi-root workspace ownership and trust (depends 001)
- 003 — Shared filesystem monitoring, exclusions and incremental search (depends 002)
- 004 — Local history and extended document transactions (depends 002, 003)
- 019 — Advanced shared debugger (depends 005, 014, 015, 016, 017, 018)
- 020 — Predictive debugging across six ecosystems (depends 017, 019)
- 021 — Shared compiled artifact inspection and virtual documents (depends 005, 012, 014, 015, 016, 017)
- 022 — .NET IL viewer and C# decompiler (depends 017, 021)
- 023 — Java bytecode viewer and Java decompiler (depends 014, 021)
- 024 — Rust and C/C++ assembly, disassembly and IR (depends 016, 017, 021)
- 025 — Python bytecode and generated JavaScript viewers (depends 015, 017, 021)
- 026 — Shared test discovery and explorer (depends 005, 014, 015, 016, 017, 018, 019)
- 027 — Coverage and opt-in continuous testing (depends 003, 026)
- 028 — Dependency discovery, manifest/lockfile navigation and graphs (depends 005, 013, 014, 015, 016, 017)
- 029 — Package management, version browsing and vulnerability information (depends 028)
- 030 — IDE resource monitor and service controls (depends 003, 006, 019, 021, 026, 028)
- 031 — Shared profiling, flame graphs and benchmark infrastructure (depends 005, 018, 019, 030)
- 032 — .NET and JVM profiling (depends 014, 017, 031)
- 033 — Rust, C/C++, Python and JS/TS profiling (depends 015, 016, 017, 031)
- 034 — HTTP development client and documentation viewer (depends 005, 013, 028)
- 035 — Welcome, recent projects, context menus and desktop maturity (depends 011, 013, 018, 019, 026, 028, 030, 034)
- 036 — AI context, tools and workflow expansion (depends 005, 009, 010, 013, 020, 022, 023, 024, 025, 027, 029, 030, 032, 033, 034, 035)
- 037 — Hosted Git integration and outstanding advanced features (depends 008, 009, 010, 019, 027, 031, 035, 036)
- 038 — Distribution, branded splash and first launch (depends 001, 018, 035, 036, 037)
- 039 — Independent final acceptance and advisory performance assessment (depends 001, 002, 003, 004, 005, 006, 007, 008, 009, 010, 011, 012, 013, 014, 015, 016, 017, 018, 019, 020, 021, 022, 023, 024, 025, 026, 027, 028, 029, 030, 031, 032, 033, 034, 035, 036, 037, 038)

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md). Packages 018 to 039 each carry a section of this name. Their views are built once, natively, on the unified shell (after UI-008 and NF-018), in the place the section names, following the rules for every package in unified-ui.md; core, contracts and tests may proceed earlier as before. The shared-crate requests of the unified UI queue (notification service, recent projects, token roles in the theme model) come to this queue's owner through the ledgers and are landed here as agreed.

## Amendment 2026-12-11: extension management Stage A

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/extension-management.md). After the owner clears the stop that follows 025, and before 026, this queue's worker takes /next-impl/extension-management/ EM-001 to EM-006 (with EM-005A to EM-005C, lowest remaining file first) and stops at EM-006 for owner review. Native parts go to the native frontend queue (NF-019, NF-022, NF-023). Nothing changes before that stop; current work is not interrupted.
