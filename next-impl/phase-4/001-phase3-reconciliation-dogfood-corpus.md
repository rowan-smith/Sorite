# P4-001 — Phase 3 reconciliation, architecture review and dogfooding corpus

**Task identifier:** P4-001. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Establish exactly what Phase 3 delivered, reconcile every Phase 4 requirement against it, and set up the real-repository corpus that every later package and checkpoint validates against.

## Relevant architectural context

Phase 4 spec workstream 4.1. Phase 3 already covers parts of the Phase 4 spec (semantic features 012, debugger 019, prediction 020, tests 026–027, profiling 031–033, AI 036, toolchains 013A–013E). Planned functionality must not be assumed delivered; the ledger and code decide.

## Dependencies and prerequisites

Phase 3 package 039 accepted by the owner (done 2026-12-18, revision `29b47db9`). Start from the carried requirements, deferrals, defects and findings in docs/docs/roadmap/phase-4-handoff.md. Phase 4 itself still needs the owner's separate authorisation.

## Existing implementation to inspect or reuse

docs/docs/roadmap/phase-3-validation.md and limitations.md; all ADRs; crates/*; apps/desktop-web; tools/ci; .github/workflows/ci.yml; docs/docs/roadmap/differentiation.md.

## Functional requirements

- A traceability table: every numbered requirement of docs/docs/roadmap/phase-4.md marked implemented, partial, missing, deferred or superseded, with code and test evidence; the Phase 4 queue files are amended where Phase 3 already delivered a part.
- A dogfooding corpus manifest: pinned public repositories (small, medium, large; Rust, .NET, Java, JS/TS, Python, C and C++; one polyglot monorepo; one multi-root set) with licence, commit, size and the workflows exercised. Repositories are fetched by script on demand and never vendored.
- A corpus runner that opens a repository in a headless session, performs scripted workflows and records results and process-tree resource use as JSON.
- Review of technical debt, architectural weaknesses, security concerns and performance regressions since the 2.5H baseline, each with a disposition.
- Verification of the competitor claims in differentiation.md against current public documentation, with dates; packages 030–032 are confirmed, re-scoped or moved to the backlog by the owner on that evidence.

## Architectural and integration requirements

- The corpus runner reuses the session-host protocol and existing perf scripts (apps/desktop-web/scripts, tools/perf); no second automation stack.
- The corpus runs in the extended tier and on demand only, never on every push.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Corpus repositories are untrusted: opened restricted by default, trusted only in an isolated runner for the workflows that need execution.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new product features.
- No fixes beyond confirmed P0 defects found by the review.

## Required automated and manual tests

- Runner self-test on a tiny local repository in the fast tier.
- One full corpus run on Linux recorded; macOS and Windows runs dispatched and recorded as run or not available.

## Measurable acceptance criteria

- Every Phase 4 requirement has a status and evidence or an explicit gap.
- The corpus manifest and one recorded run exist.
- Queue amendments are committed before 002 starts.

## Required documentation and ADR updates

- New ledger docs/docs/roadmap/phase-4-validation.md.
- docs/docs/development/dogfooding.md.
- differentiation.md verification notes.
- phase-4.md status column.

## Known risks and limitations

- Large public repositories change or disappear; pin commits and keep alternates.
- Runner time on hosted CI is limited; large entries may be manual.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: architecture, code-review, performance, ci-cd.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-001 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(001): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The reconciliation refreshes the unified-UI inventory (unified-ui-validation.md) for everything Phase 3 delivered and lists views still off the shell.

## Amendment 2026-12-18: Phase 3 performance baseline and reconciliation (owner authorisation)

The owner's authorisation adds to this package:

- **Integration record.** The Phase 3 squash merge on `main` is the integrated baseline; record its equivalence with the accepted revision and the post-merge CI result in the ledger.
- **Reconciliation.** Review AGENTS.md, the skills, accepted ADRs, the handoff, this queue and the remaining roadmap; correct outdated documentation and assumptions (frontend roles above all) and carry forward every outstanding requirement, defect and approved deferral.
- **Phase 3 performance baseline**, reproducible and recorded as raw data before P4-002: cold and warm startup, time to first frame, time to editable document, time to semantic readiness, total process-tree memory, idle and active CPU, typing and interaction latency, large and polyglot workspaces, language-service resource use, memory reclamation and long-session stability. Measured on the native workbench (the default desktop IDE) and the headless core with the existing harnesses (`tools/native-frontend/kit.py`, `tools/perf`, the WebView scripts) and the corpus runner; environment labelled (VM, CI runner or physical machine). Later Phase 4 packages compare against it.
