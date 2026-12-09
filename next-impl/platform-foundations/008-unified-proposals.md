# PF-008: Unified plain-data proposals

**Task identifier:** PF-008. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** M (estimate). **Audit recommendations:** R-12. **Decisions:** ADR 0058 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Give every writer the same reviewed path. The codebase has four proposal shapes: the core `EditProposal` with resource operations, the AI edit proposal, version-control restore proposals and history restore (audit D-5). Extensions and external agents must be able to produce changes as data that the core validates, previews and commits in one transaction, with no way to write around it.

## Prerequisites

- PF-002 (the plain-data `Proposal`) and PF-005 complete.

## Scope and affected components

- `crates/ide-core/src/transaction.rs`, `resources.rs`, `ai_edit.rs`, `history.rs`, `vcs_diff.rs`, `vcs_merge.rs`, `fileops.rs`; `crates/ide-ai/src/edit.rs`.
- Session-host review commands and the WebView diff review; egui review.
- Docs: shared-contracts.md, history-and-file-operations.md.

## Architectural changes

- One `Proposal`: an id, a label, the caller that produced it, base revisions for every document touched, text edits, resource operations (create, move, copy, delete), and optional per-change annotations. It is data only and holds no references into the core.
- One lifecycle: submit, validate, preview, approve, commit, with typed states. Commit is a single transaction that re-checks base revisions, disk stamps, access and epoch, and is undoable as one step.
- Who may approve is decided by access class: user edits and first-party refactors with existing behaviour keep it; agent and extension proposals always need review unless a grant the user gave explicitly covers that exact kind.
- Existing shapes become constructors that produce a `Proposal`.

## Implementation requirements

- Implement conversion from each existing shape and route their apply paths through the one commit function. Keep their public functions.
- Validation: bounded size and count, edits non-overlapping and inside the base revision, paths are root-relative and inside a root with write permission, no path escapes through symlinks (existing anchored checks reused), generated and read-only files flagged.
- Preview produces the same diff model for every source, so one review surface serves all.
- A stale proposal returns `ContractError::Stale` with the current revisions and nothing is applied.
- Mixed text and filesystem proposals follow ADR 0058 as clarified and are **not described as atomic** anywhere in code, messages or documentation. Fixed order: validate all; write the journal entry; create directories and files; moves and copies; text edits to open documents as one undo group; replacements of closed files, each by temporary file and atomic rename; deletions last, into the recovery area where local history is enabled.
- Partial failure: stop at the first failure; roll back completed steps in reverse from the journal where safe; never overwrite content that changed after the step ran; report every operation as applied, not applied, rolled back, or could not be rolled back with the reason. The proposal is never reported as succeeded unless every operation applied.
- Journal: a bounded entry in the session recovery store written and flushed before the first filesystem step, with ordered operations, the prior content or its location for each replaced or deleted file, and a progress marker after each step. Removed on completion or completed rollback.
- Recovery: at the next start an unfinished entry is presented to the user as an interrupted change with per-operation state and the choices finish rolling back, keep the result, or inspect. Nothing is replayed or rolled back without the user.
- Inspect and reuse the existing resource transaction (`resources.rs`: simulated preview, stamps re-checked on the worker, partial failure and undo) and the recovery store (`recovery.rs`) before adding anything; record what already satisfies these rules.
- Proposals awaiting review are bounded in number and size per caller; expiry is explicit.
- Record the caller and outcome in the audit log from PF-005.

## Migration and compatibility

- User-visible behaviour of AI edits, rename, history restore and version-control restore is unchanged; their tests are the oracle.
- Wire types for review stay as they are in this package; the session host maps to them.
- P4-013 (refactoring transactions) builds on this instead of adding a fifth shape.

## Security and performance requirements

- No write to a document or file by an agent or extension exists outside this path; a test enumerates writers.
- Approval cannot be supplied by the proposer; the approving caller is recorded and must be `User` unless a matching grant exists.
- Validation is linear in proposal size and bounded.
- Applying a user's own edit is not a proposal and stays on the direct path (I-1).

## Required tests and benchmarks

- Property tests: text-only proposals commit as one undo group or not at all; undo restores the exact prior state; stale bases never commit.
- Fault injection for mixed proposals: fail at every step index (permission denied, disk full, file changed underneath, target exists); verify the reported per-operation outcome matches the filesystem, rollback never clobbers changed content, and no step is silently lost.
- Crash recovery: kill the process after each journal marker; the next start presents the interrupted change with correct state; each user choice leaves a consistent result.
- Regression: every existing proposal test passes unchanged.
- Negative: escaping paths, overlapping edits, oversized proposals, wrong epoch, self-approval.
- Writer enumeration test.

## Acceptance criteria

- One commit function is used by all four sources.
- The security, fault-injection and crash-recovery tests pass; the extended tier passes on three operating systems (path and rename semantics differ; record any platform where a guarantee is weaker).
- No text in the product or documentation claims atomicity for mixed proposals.
- Documentation updated; duplicated validation code removed or listed.

## Explicit non-goals

- No new refactorings, no multi-step workflows, no conflict auto-merge.
- No change to the review interface.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, security, property-based-testing.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-008 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(008): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
