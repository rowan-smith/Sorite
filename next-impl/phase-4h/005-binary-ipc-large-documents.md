# P4H-005 — Binary transport for large documents

**Task identifier:** P4H-005. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Move large document contents between the core and the frontend without JSON escaping and extra copies, keeping revision and synchronisation guarantees.

## Relevant architectural context

Phase 4H spec 1, approved for investigation and implementation. 2.5H H06 measured 1.5 s to open a 50 MB file, mostly JSON over IPC. The bridge must stay runtime-independent (ADR 0028).

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

session-host protocol and transports; src-tauri invoke wrapper and request limits; frontend bridge (only `src/bridge/tauri.ts` imports Tauri); open-document path; UTF-8 to UTF-16 mapping code.

## Functional requirements

- Evaluate binary responses, chunked transfer and incremental loading (viewport first, remainder streamed) against the JSON path.
- Implement the chosen design with a size threshold below which JSON is kept.
- Preserve revisions, session generations, stale rejection and edit ordering during a streamed open.
- Correct handling of UTF-8 to UTF-16 conversion, including invalid sequences and split surrogate boundaries at chunk edges.
- Payload limits, cancellation and backpressure.
- Benchmarks for open, edit and close from 1 MB to the supported limit (64 MiB today; 100 MB only if the limit is raised by decision).

## Architectural and integration requirements

- The protocol addition is versioned and capability-negotiated; a host without it falls back to JSON.
- No whole-document copies per keystroke are introduced.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- The binary path enforces the same size caps and validation as the JSON path; IPC fuzzing covers it.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No change to edit synchronisation semantics.

## Required automated and manual tests

- Differential test: binary and JSON paths yield identical documents for a Unicode corpus.
- Chunk-boundary property tests.
- Cancel mid-transfer, edits during streaming, close during streaming.
- Fuzzing of the new frames.

## Measurable acceptance criteria

- Opening the 50 MB fixture improves by more than measured noise with data recorded, or the experiment is recorded as rejected.
- The differential and property tests pass on all three OS families in CI.

## Required documentation and ADR updates

- architecture/desktop-web.md transports.
- Proposed ADR or amendment for the bridge protocol.

## Known risks and limitations

- WebView IPC primitives differ per platform; the design must not depend on one runtime.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, property-based-testing, fuzz-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-005 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(005): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Audit recommendation R-25 (generic bridge calls) is superseded by ADR 0044 and is not placed here. Whether this package is still needed is decided with the WebView workbench disposition (NF-028).

## Measured (2026-12-27): waits for the owner's decision

Ledger: /docs/docs/roadmap/phase-4h-validation.md#p4h-005. The native workbench has no such transfer: a 50 MB file opens in 0.16 s. Recommendation: do not build it; take the requirement into the design of the connection for the IDE in the browser. Asked at the stop after P4H-008; P4H-006 to P4H-008 do not depend on it.
