# FINAL-001 — Final integrated acceptance and daily-driver readiness review

**Task identifier:** FINAL-001. **Phase:** Final integrated acceptance. **Priority:** P0.

## Objective

Judge, across Phases 3 to 5 together, whether Sorite is a dependable daily-driver IDE, and hand over to ticket-driven development.

## Relevant architectural context

Owner brief sections 10 and 14. After this, work should move to focused feature requests, fixes, performance work and ticketed releases.

## Dependencies and prerequisites

P5-020 accepted by the owner.

## Existing implementation to inspect or reuse

All phase ledgers, compatibility matrices, limitations, performance assessment, security reviews, dogfooding log, backlog.

## Functional requirements

- An integrated traceability review of the owner's brief (sections 2 to 13) against delivered evidence.
- A readiness assessment per area: language intelligence, toolchains, performance, security, reliability, UX, accessibility, platforms, each rated with evidence and gaps.
- Consolidated known limitations and risks.
- The post-Phase 5 backlog converted into tickets ready to file, each independently mergeable.
- A release-readiness checklist listing the separate approvals still required: installers, signing, notarisation, updates, public distribution, extension publication, paid infrastructure.
- Retirement of the temporary queues under /next-impl with the owner's approval, keeping canonical specifications and ledgers.

## Architectural and integration requirements

- No architectural change is made here; recommendations are recorded for decision.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No release, tag or publication.

## Required automated and manual tests

- Full CI on all platforms; the complete benchmark and visual suites; a final corpus run.

## Measurable acceptance criteria

- Every section of the brief has a status and evidence.
- No unresolved critical correctness, security or data-loss issue.
- The owner has a single document to accept or reject.

## Required documentation and ADR updates

- New docs/docs/roadmap/final-acceptance.md.
- backlog.md, limitations.md, milestones.md, remaining-roadmap.md.

## Known risks and limitations

- Readiness depends on physical-hardware evidence that may still be missing; stated per platform.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/remaining-roadmap.md. Load only the skills named here: code-review, documentation, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for FINAL-001 to the ledger /docs/docs/roadmap/final-acceptance.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `final(001): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** End of the planned programme. Further work is ticket-driven. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The final review includes the unified-UI implementation report of P5-020 (U24) and confirms the U23 acceptance criteria across Phases 3 to 5 together.

## Amendment 2026-12-16: branding cleanup before the first public release

**Superseded 2026-12-17:** the owner brought this forward; the hard rename was done in Phase 3 ([ADR 0097](../../docs/docs/adr/0097-distribution-and-first-launch.md#hard-rename)). Final readiness only confirms that `tools/ci/legacy_branding.py` passes.

The owner scheduled backlog P2-6 here (docs/docs/roadmap/backlog.md#p2-6-migrate-internal-identifiers-to-sorite). Before the first public release, rename the remaining internal executable and application identifiers where appropriate (the native `axiom` binary and `axiom-preview-host`). Change command-line help, packaging, CI, benchmark scripts, preview-host discovery and owner-run tooling in the same change. Keep existing configuration folders and environment variables working. Don't rename internal Rust types and modules only for branding. Until then, the internal name stays unchanged while NF-027 is verified.
