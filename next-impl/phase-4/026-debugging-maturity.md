# P4-026 — Debugging maturity

**Task identifier:** P4-026. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Complete advanced debugging: tracepoints, multi-process and remote attach, visualisers, and debugging through generated and decompiled sources.

## Relevant architectural context

Phase 4 spec 12. Phase 3 019 delivers conditional, function and data breakpoints, logpoints, attach, watches, concurrent sessions and native views. Deliver only the remainder found by P4-001.

## Dependencies and prerequisites

Phase 3 019, 021–025; P4-001.

## Existing implementation to inspect or reuse

ide-debug; debug providers; artifact virtual documents.

## Functional requirements

- Tracepoints and richer logpoints.
- Multi-process sessions and child-process following where adapters support it.
- Remote attach over an explicit, user-configured endpoint with a clear security notice.
- Runtime-specific visualisers contributed as data (collections, strings, dates, common framework types) using non-side-effecting inspection only.
- Stepping into dependency, generated and decompiled sources with mappings and a label for inferred source.
- Thread and task inspection, async stacks where supported.

## Architectural and integration requirements

- All features negotiated per adapter; unsupported ones are hidden with a reason.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Remote endpoints are never taken from workspace files without confirmation; expression evaluation stays explicit and separate from prediction.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new debug adapters written by Sorite.

## Required automated and manual tests

- Fake adapter for every capability.
- Real sessions in six ecosystems.
- Remote attach against a local loopback target.

## Measurable acceptance criteria

- The matrices list each capability per ecosystem with evidence.

## Required documentation and ADR updates

- architecture/debugging.md.
- guides/debugging.md.

## Known risks and limitations

- Adapter differences are large; no parity claim.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-026 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(026): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Debug visualisers and similar contributions are provider contracts under ADR 0051 (audit R-34). AI control of the debugger stays excluded.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the Debugger workspace of the bottom dock (U14),** keeping one state across gutter, inline values, toolbar and dock; multi-process sessions use the session chooser of the run controls.
