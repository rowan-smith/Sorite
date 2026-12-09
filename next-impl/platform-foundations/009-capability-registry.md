# PF-009: Capability registry: queries, tools and context sources

**Task identifier:** PF-009. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** L (estimate). **Audit recommendations:** R-01, R-08, R-22. **Decisions:** ADR 0051, ADR 0053 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Provide one registered, access-checked way to ask the core a question. Today AI tools are a fixed list in `ide-ai/src/tools.rs` and `ide-core/src/ai_tools.rs`, context collection is hard-coded, and semantic queries are methods on `Ide`. A registry of typed capabilities lets first-party features, AI tools, context sources and later extensions use the same definitions, with limits and snapshot reads for background callers.

## Prerequisites

- PF-005, PF-006 and PF-008 complete.

## Scope and affected components

- `crates/ide-ai/src/tools.rs` (`ToolDef`, `tools()`, existing), `context.rs`, `model.rs` (`ToolSpec`); `crates/ide-core/src/ai_tools.rs`, `ai_host.rs`, `semantics.rs`, `search.rs`, `symbols.rs`, `vcs*.rs`.
- Docs: shared-contracts.md, ai-platform.md, contracts.md.

## Architectural changes

- A capability is: qualified id, contract id and version, input and output schema (serde types for native, JSON Schema for description to models), access class, sensitivity, cost hints (may block on a service, expected size), origin, and a handler of the same four kinds as commands.
- Three views over the same entries: queries (any caller with access), AI tools (entries flagged as offered to models, with a model-facing description), context sources (entries that can contribute to a context budget, with a priority and a size estimator).
- Calls are asynchronous: request with caller, scope, cancel token, deadline and budget; result or typed error later, bound to the revision or generation it read.
- Background callers (agents, extensions) read through bounded snapshots and per-caller concurrency and rate limits; they are queued behind user work (I-10).

## Implementation requirements

- Implement the registry and the call path through the access check.
- Migrate the existing AI tools and context sources to registrations with identical names, schemas and behaviour. The tool list sent to a provider is generated from the registry filtered by the run's grants.
- Register the read-only semantic and workspace queries that tools already use (definitions, references, symbols, diagnostics, outline, search, version-control status and diff, toolchain snapshot) so tools and future callers share one implementation.
- Every result is size-bounded and truncated with an explicit marker; every call has a deadline; late results for an old revision are dropped (I-9).
- Tool output returned to a model is labelled as untrusted data in the conversation structure (existing behaviour kept), and redaction is applied through the single module once PF-012 lands; until then the existing redaction is called.
- Per-origin and per-caller counters for calls, denials, time and bytes, exposed for the resource monitor (Phase 3 030).
- Synthetic second registrant test, including a slow and an oversized registrant.

## Migration and compatibility

- The model-visible tool list, schemas and behaviour are unchanged; a snapshot test of the generated tool specifications is the oracle.
- Phase 3 036 adds tools and context as entries and no longer builds a mechanism.
- Existing `Ide` query methods remain as the native handlers.

## Security and performance requirements

- An agent can call only capabilities its run was granted; grants are checked per call, not at list time only.
- No capability with the proposal or privileged class is callable as a plain query.
- No capability handler runs on the typing or rendering path; limits prevent a flood from delaying user jobs. Nested capability calls carry the originating `CallContext`.
- Budgets B-6 and B-7; snapshot reads do not copy whole documents per call beyond the stated bound.

## Required tests and benchmarks

- Snapshot of tool specifications; behaviour tests for each migrated tool pass unchanged.
- Access matrix tests per capability; limit and flood tests (I-10); stale-result drop; cancellation mid-call.
- Synthetic registrant tests; micro-benchmarks for dispatch.

## Acceptance criteria

- No fixed tool list remains in `ide-ai` or `ide-core`; the list is the registry.
- Context collection iterates registered sources under a budget.
- Flood test shows user jobs served first; budgets recorded.

## Explicit non-goals

- No new tools (036, P4-033).
- No external tool protocol (PF-015 defines the seam; adapters are later).
- No extension-provided capabilities executed (needs a runtime or PF-014).
- No debugger control by AI.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, ai-integration, security, rust-engineering.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-009 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(009): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
