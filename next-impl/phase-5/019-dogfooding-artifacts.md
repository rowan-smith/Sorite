# P5-019 — Daily-driver dogfooding and experimental artefacts

**Task identifier:** P5-019. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P0.

## Objective

Use Sorite for real work across the corpus and on real machines, and keep experimental archives flowing for hands-on testing.

## Relevant architectural context

Owner brief section 9. Development archives are built after passing pushes as run artefacts; they are distinct from installers and published releases, which need separate approval.

## Dependencies and prerequisites

P5-018.

## Existing implementation to inspect or reuse

dev-build workflow; dogfooding corpus and runner; development/dogfooding.md.

## Functional requirements

- Scripted and manual daily-driver trials: small, medium and large repositories, multi-root and polyglot workspaces, clean-machine setup, existing environments, missing and incompatible toolchains, offline, restricted and trusted workspaces, corrupted configuration, real servers, compilers, build systems and adapters, sessions of a working day.
- A findings log triaged into fixes now, tickets, and backlog.
- Archives for Windows x64, macOS arm64 and x64 and Linux x64 from the trial commits, with notices, checksums and plain labelling as experimental.

## Architectural and integration requirements

- Trials use the product as shipped in the archives, not development builds with extra switches.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- No signing, notarisation, automatic update or publication.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No installers.

## Required automated and manual tests

- The trials are the tests; results recorded per platform and labelled CI, VM or physical.

## Measurable acceptance criteria

- Every trial scenario has a recorded result or is listed as not run with the reason.
- No open critical correctness, security or data-loss finding.

## Required documentation and ADR updates

- development/dogfooding.md.
- development/web-dev-builds.md.

## Known risks and limitations

- Manual effort and hardware; the owner's participation is assumed and stated.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, release-engineering.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-019 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(019): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Dogfooding uses the unified UI on the corpus and reports workflow friction against U23.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Use development pilot findings and reproducible workflows as inputs to shipped-product trials. The development-only bridge must not be required or silently packaged in normal artifacts; exercise real product capabilities through supported product interfaces. Public external agent integration needs its own owner decision. Continue real-machine trials and existing corpus evidence.
