# P4-032 — Code evolution and historical context

**Task identifier:** P4-032. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P2.

## Objective

Bring history to the point of use: who changed a symbol and why, how often it changes, and what tends to change with it.

## Relevant architectural context

Owner brief section 6; assessed in differentiation.md. Shared history and annotations exist (ADR 0038).

## Dependencies and prerequisites

Phase 3 009; P4-006.

## Existing implementation to inspect or reuse

ide-core vcs_history.rs; annotations; symbol index.

## Functional requirements

- Symbol-level history: revisions that touched a declaration's range, tracked across moves within a file where the provider supports line-range history.
- Change frequency and recency indicators per file and symbol, computed on demand and cached within bounds.
- Co-change suggestions: files that historically change together with the current one, with counts as evidence.
- Links from history entries to hosted review items where Phase 3 037 provides them.
- Optional overlay combining change frequency with profiler hotspots or coverage where those exist.

## Architectural and integration requirements

- Provider-neutral through the VCS contracts; Git supplies the first implementation.
- No background mining; computed for visible items.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Author data stays local; AI use needs explicit selection.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No team analytics or ranking of people.

## Required automated and manual tests

- Fixture repository with known history.
- Large history bounds and cancellation.
- Synthetic non-Git provider.

## Measurable acceptance criteria

- Symbol history matches a hand-verified fixture.
- No Git process runs while the views are closed.

## Required documentation and ADR updates

- architecture/version-control.md.
- guides.

## Known risks and limitations

- History mining cost on very large repositories; bounded depth with a visible limit.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-032 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(032): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: inline in the editor and the history section of the version-control tool window (U8, U10).**

## Amendment 2026-12-16: hosted Git follow-up (ADR 0094 decisions)

The owner accepted [ADR 0094](../../docs/docs/adr/0094-hosted-git-services.md) at the Phase 3 037 final approval and scheduled its follow-up in Phase 4; it is carried by this package (history and review in context). The Phase 3 layer stays: explicit reads only, outbound restrictions, credential redaction, reviewed operations, no background polling.

**Requirements**

1. **D3 provider-neutral filters:** Open, Merged, Closed without merge, and All, the same on every provider (GitLab `merged` and `closed` mapped; GitHub `closed` split by merge state). Provider-specific state labels kept; pagination, ordering and incomplete results reported.
2. **D4 checks:** GitHub legacy commit statuses read alongside check runs, each with its own identity and its revision; incomplete lists reported; read only when asked.
3. **D2 review operations:** submit a review, approve, request changes, and resolve or reopen a thread, each through an explicit single-use preview and confirmation bound to the exact repository, signed-in account, change request and head revision; a changed head or account voids the preview. No automatic remote change; merge, close and push stay separately governed and are not in this package.
4. **D1 OAuth sign-in:** only after a separate authentication design approved by the owner (registered Sorite application per service, minimum scopes, token expiry and refresh, revocation on sign-out); tokens stay in the OS credential store; personal access tokens remain supported.

**Dependencies:** Phase 3 037 (`ide-hosting`, `hosting` subsystem, native Pull/Merge Requests section); the authentication design (item 4); P4-041 security review.

**Acceptance:** local API fixtures without personal credentials for every new query and action; filters give the same results for equivalent states on both providers; a preview is refused after a head or account change and works once; no request without a person's action; tokens never in logs, previews or errors.
