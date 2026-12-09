# PF-003: Executable runtime evaluation, SDK requirements and licensing questions (written)

**Task identifier:** PF-003. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage A (before Phase 3 013D). **Size:** M (estimate). **Audit recommendations:** R-03 (part one), R-15, R-28. **Decisions:** ADR 0055 (direction approved); informs P4-036.

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Produce the written half of the executable-extension runtime evaluation now, so that contracts written during Phase 3 and 4 are shaped for whichever runtime is later chosen. This package selects nothing. The measured prototypes and the decision stay in P4-036.

## Prerequisites

- PF-001 complete. Independent of PF-002.
- The owner's or counsel's answers to the licensing questions are an input if available; the package proceeds without them and records which conclusions depend on them.

## Scope and affected components

- New page /docs/docs/roadmap/extension-runtime-evaluation.md.
- Updates: /docs/docs/architecture/platform/extension-platform.md (candidate table), security-model.md (licensing questions, sandbox mechanisms), /docs/docs/development/dependencies.md (candidate dependency review, no additions).
- Read: ADR 0005, ADR 0012, ADR 0013, `ide-process`, `ide-extensions`, the audit's document 02.
- No product code and no dependency added.

## Architectural changes

None in code. The output is a set of constraints that every contract must satisfy to remain runtime-neutral (owned serialisable data, coarse asynchronous calls, cancellation, generation checks, access class, proposals for writes), confirmed or corrected against each candidate.

## Implementation requirements

- Evaluate at least: declarative only; declared protocol adapters; WebAssembly components with host calls; supervised external processes with a versioned protocol; an embedded restricted scripting engine; a JavaScript runtime (embedded or as a subprocess); script in a WebView; native dynamic libraries (already rejected by ADR 0005 and ADR 0042, recorded for completeness).
- For each: security (what is isolated, by what, on which platform; fault isolation distinguished from sandboxing), performance and memory (what must be measured, with a plan, and no invented numbers), start-up and idle cost, portability across Linux, macOS and Windows on x86_64 and arm64, language reach for authors, debugging and tooling, maintenance burden, dependency size, and licences of the runtime and of anything an SDK would ship.
- Verify every factual claim about a third-party project against its current documentation or source at the time of writing, with the date and version; label anything unverified.
- Write the SDK requirements: what an author needs (manifest schema, validation command, test harness with a synthetic host, local install, diagnostics, version compatibility report), independent of runtime.
- Write the measurement plan P4-036 will execute: workloads, hostile cases, per-extension memory and start-up, and the pass criteria the owner will be asked to set.
- Evaluate how third-party grammars could be supported safely (R-28) and what form untrusted grammar code would need.
- Evaluate the OS sandbox mechanisms available per platform for a preview host or an extension process, since the candidates share them.
- Record all seven licensing questions for the owner or counsel precisely, with what each answer changes. Make no licensing commitment.
- Design objective (owner, 2026-12-10): the ecosystem should accommodate both open-source and proprietary third-party extensions and a separately usable SDK where legally appropriate. Evaluate each candidate against that objective (what an extension must link or embed, what an SDK would have to ship, and under which candidate a proprietary extension is technically possible without linking core code). State findings as technical facts and open legal questions, never as a commitment.

## Migration and compatibility

- No change to shipped behaviour or to P4-036's file; the roadmap text for P4-036 is amended only with the owner's approval.

## Security and performance requirements

- The document states for each candidate exactly what it does not protect.
- No candidate is described as secure on a platform where the mechanism was not verified.
- Performance statements are plans or cited third-party figures labelled as such.

## Required tests and benchmarks

- Docs build passes; links resolve.
- A checklist in the ledger maps each evaluation criterion to the section that answers it.

## Acceptance criteria

- The evaluation page exists, makes no selection, and ends with the constraints on contract design and the open decisions.
- The shape rules in ADR 0051 are confirmed, or amendments are proposed to the owner.
- SDK requirements and the P4-036 measurement plan are written.
- Licensing questions are listed with their consequences.

## Explicit non-goals

- No prototype, no dependency, no runtime selection, no SDK, no protocol selection.
- No licensing commitment and no SDK licence.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, security, extensions-and-theming, documentation.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-003 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(003): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
