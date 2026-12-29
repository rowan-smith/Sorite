# AG-021 — A clean verification mode for agent test runs

**Task identifier:** AG-021. **Queue:** agentic operation. **Priority:** P2. **Checkpoint: stop for the owner after the evaluation, before anything is built into product builds.**

## Objective

Requested by the owner on 2026-12-29 (/docs/docs/roadmap/agentic-operation-validation.md#ag-020-on). An ordinary agent test run reuses what was built before, so it does not show that a reviewed correction is in the tested program. Evaluate a second way to run tests that does, chosen separately.

## Scope

A bounded evaluation: a design, a trial for Cargo in test builds, and measurements. Not a new build system.

## Requirements of the owner

- It is selected separately. Ordinary agent test runs keep reusing results, and nothing about them changes silently.
- It reuses the isolated build infrastructure of AG-020 (`build_outputs.rs`, `build_records.rs`, `build_fingerprint.rs`, the approval, the supervisor and the task runner).
- It needs the execution approval that fits: the person approves the build plan as for `build.run`; `tests.run` alone does not imply it.
- It establishes where the built parts come from and that the relevant sources are fresh.
- Compilation and test results are reported separately.
- It refuses to claim verification when evidence is incomplete.
- Its extra time, storage and use of the processor and memory are measured.

## To work out

- Tests need programs that `cargo build` does not make (test programs, examples, benches, documentation tests). Which of them can be accounted for file by file, and what is said of the others.
- How ordinary results are worded in the tools, the evidence and the Agents window, so that nobody takes one for a verified correction.
- The bound on room and time, with the limit of one agent build at a time and two folders.
- Languages other than Rust: what would be missing. No implementation for them here.

## Boundaries

- No other build system, no general shell, no implied authority to build, no installation of dependencies.
- macOS stays restricted.
- Not before Phase 4H's own packages: worked after P4H-017 or while a checkpoint waits.

## Tests

- The failures of ADR 0118 (`experiments/agent-builds/try.py`) with a test run in place of a build: an exchanged script, library and macro, a linked library that changed, a source changed during the run.
- A compilation that fails, tests that fail, and a run that is stopped are three different results.
- A run whose evidence is incomplete names no proposal.

## Completion

- Ledger section #ag-021 with the measurements, an amendment to ADR 0118 marked proposed, a decision card. This file stays until the decision.
