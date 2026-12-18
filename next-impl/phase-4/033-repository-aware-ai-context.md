# P4-033 — Repository-aware AI: semantic context and native tools

**Task identifier:** P4-033. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Let AI features draw precise, bounded, permission-checked context from Sorite's indexes and act only through Sorite's own capabilities.

## Relevant architectural context

Phase 4 spec 14.1, 14.3 and 14.4. Phase 3 036 adds VCS, dependency, test, profiler and artifact context and typed provider tools. This package adds index-backed retrieval and the new Phase 4 services.

## Dependencies and prerequisites

P4-006, P4-007, P4-011, P4-016, P4-024; Phase 3 036.

## Existing implementation to inspect or reuse

ide-ai context engine, tools and privacy (ADR 0024–0026); ai_exclusion; tool registry.

## Functional requirements

- Context sources from the symbol and reference indexes, project graph, inspections, impacted tests, framework metadata and user-selected database metadata, each with provenance, revision and confidence class.
- Retrieval that selects by relevance within a token budget, de-duplicates, and shows the user what will be shared before it is sent.
- Agent tools that call existing services: search, navigation, reviewed edits and refactorings, test runs, debugger inspection, VCS and dependency inspection; no tool reimplements a service.
- Permissions per tool and scope, bounded steps and time, cancellation, review for every change, native approval for privileged or destructive actions.

## Architectural and integration requirements

- Provider independence is preserved; nothing depends on one model vendor.
- AI stays optional; no core feature requires it.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Content from the workspace, tools and web is untrusted input: it is delimited, cannot grant permissions, and cannot trigger tools that the user has not allowed.
- Ignored and sensitive files stay excluded unless explicitly granted, and non-grantable restrictions hold.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No paid API use in CI.
- No embedding index.

## Required automated and manual tests

- Local HTTP fixtures; hostile tool output and prompt-injection corpus; budget and de-duplication tests; permission revocation mid-run.

## Measurable acceptance criteria

- Every shared context item is listed to the user with its source.
- The injection corpus triggers no unapproved tool call.

## Required documentation and ADR updates

- architecture/ai.md.
- guides/ai.md.

## Known risks and limitations

- Retrieval quality without embeddings may be limited; measured on a question set and recorded.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: ai-integration, security, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-033 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(033): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Context sources are registry entries (PF-009) under the per-run context budget of PF-015; nothing here builds a mechanism. This package belongs to the separate semantic-intelligence and indexing work, which Phase 3A does not supersede.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the AI right tool window (U11);** context sources are shown to the user with the shared list components.

## Amendment 2026-12-11: Phase 3A checkpoint (F-2)

Accepted by the owner at the PF-016 checkpoint (/docs/docs/roadmap/phase-3a-validation.md#owner-decisions-2026-12-11). The interop seam's in-process traits (`ExternalAgent`, `ExternalToolSource`, PF-015) are an internal seam only and must not become a production integration boundary that permits blocking callbacks. Before any real external AI adapter is introduced:

- every potentially blocking operation runs outside the owner thread;
- communication uses bounded, asynchronous channels;
- cancellation, deadlines, backpressure and late-result rejection are enforced;
- a stalled or hostile adapter cannot compromise editing responsiveness;
- regression tests demonstrate each of these properties (a stalled adapter, a flooding adapter, a late result after cancellation, typing latency while an adapter hangs).

A real adapter still needs its own ADR and the owner's separate approval; no external AI protocol is selected.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). This package runs after AG-012. Native tools added here are capability entries reachable inside an agent session only through its charter, with caller, charter, ownership and generation propagated through nested calls; no tool may become a path around a charter (amendment 3). Index-backed context is read-only and keeps existing sharing and sensitivity rules.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Context sources and agent tools are invoked from conversations (conversation tab and its runs) as well as today's entry points, through the same registries; references to symbols, graphs and inspections are typed records the core resolves (AW-008, AW-011). Shared context is labelled with the provenance taxonomy of the agentic workbench specification (section 9).

## Amendment 2026-12-16: workspace-wide symbol resolution from Phase 3 036

Moved here by the owner at the Phase 3 036 final approval. 036 provides definitions/references, symbol documentation and answer links from the active document and language providers on request. Workspace-wide symbol resolution for AI context and answer links (resolving symbols across every open root through the P4-006 index and P4-011 navigation, with provenance, revision and sharing checks per root) is delivered here together with P4-011, with no second symbol resolver.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- Inspector findings (plans, LINQ pipelines, DI graphs and similar) become AI context sources only through the existing permission-checked capability queries, as read-only content; no new agent privileges.
