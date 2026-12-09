# 013E — Language compatibility matrices and toolchain checkpoint

**Task identifier:** 013E. **Phase:** Phase 3 (amendment). **Priority:** P0.

## Objective

Establish the compatibility matrices as a maintained, evidence-linked record for every supported language, and review the toolchain subsystem before the remaining language work builds on it.

## Relevant architectural context

docs/docs/roadmap/language-compatibility.md was created during planning from the known limitations. It must become a record where each cell links to a test or ledger entry, so that support is never claimed from completion and diagnostics alone.

## Dependencies and prerequisites

013A–013D.

## Existing implementation to inspect or reuse

docs/docs/roadmap/language-compatibility.md; limitations.md; phase-3-validation.md; extensions/*/extension.toml; tools/ci/test-tiers.toml.

## Functional requirements

- A machine-readable source (one data file per language under docs/docs/roadmap/data/) rendered into the matrices page, with the status values implemented, verified, partial, unsupported and planned, and an evidence link for implemented and verified.
- Dimensions per language: syntax and grammar, language versions, SDK and compiler versions, target frameworks and runtimes, project and build systems, semantic capabilities, refactoring and inspections, debugging and testing, profiling and coverage, package management, framework intelligence, OS and architecture limits, toolchain discovery and provisioning class.
- Rust, .NET and Python rows filled from actual evidence; Java, JS/TS, C and C++ rows marked planned with their package ids.
- A CI check that fails when a verified cell has no evidence link or the data does not match its schema.
- Checkpoint review of 013A–013D: security assessment of acquisition, cross-platform results, performance comparison, open findings.

## Architectural and integration requirements

- The data files are documentation sources, not runtime configuration.
- Every later language package updates its data file in the same commit; the queue READMEs require it.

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

- No new language features.

## Required automated and manual tests

- Schema validation and link check in the docs build.
- Extended CI on all three OSes for the toolchain suites.
- Manual clean-machine and existing-environment setup on at least one OS, recorded honestly as VM or physical.

## Measurable acceptance criteria

- No cell says verified without a link.
- The checkpoint section in the ledger lists findings, fixes, residual risks and owner decisions.
- Experimental archives from the checkpoint commit are available as run artefacts.

## Required documentation and ADR updates

- language-compatibility.md and data files.
- phase-3-validation.md checkpoint section.
- limitations.md.

## Known risks and limitations

- Matrices drift from reality unless the CI check and the commit rule hold.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-3.md. Load only the skills named here: documentation, ci-cd, code-review, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for 013E to the ledger /docs/docs/roadmap/phase-3-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase3(013E): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Toolchain subsystem and compatibility matrices are reviewed here, before 014–017 consume them. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-09 (b): review the crate split

The checkpoint also reviews the ecosystem crate extraction from 013D (proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md) before 014–016 build new crates on it:

- **Dependency boundaries:** the `cargo metadata` rule test passes; no `ide-lang-*` depends on another, on `ide-languages`, `ide-core` or UI code; `ide-language-api` and `ide-toolchains` depend on no provider crate. List any re-export or shim kept for compatibility and when it can go.
- **Compatibility:** provider ids, manifests, settings and the contract version unchanged; the egui fallback and the WebView build both pass their suites.
- **CI:** all three OSes green; test selection runs only the changed ecosystem and its dependants (show one example run).
- **Performance (advisory):** clean and incremental build time, binary size, warm startup and idle memory compared with the pre-split numbers. No runtime improvement is expected; any regression is explained.
- **Decisions for the owner:** whether ADR 0042 moves to Accepted, and the outcome for `ide-structured`, `ide-lsp` and `ide-syntax`.

Load the architecture skill in addition to those named above.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This checkpoint additionally: reviews Phase 3A Stage A (PF-001 baseline, PF-002 `ide-contracts`, PF-003 written runtime evaluation); presents ADRs 0055, 0056 and 0057 for formal acceptance (their direction is approved; record the owner's decision and correct the dependent PF packages first if any ADR changes); includes an owner pass over the status of every proposed ADR; and reports build times before and after the ADR 0042 extraction. After the owner accepts this checkpoint the worker continues with Phase 3A Stage B (PF-004 to PF-010 with PF-006A) before 014. This is also the WebView parity freeze already recorded.
