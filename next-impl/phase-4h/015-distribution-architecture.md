# P4H-015 — Distribution architecture assessment

**Task identifier:** P4H-015. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P2 (design only).

## Objective

Document a production distribution strategy for the owner's decision, without acquiring credentials or publishing anything.

## Relevant architectural context

Phase 4H spec 6, deferred pending separate approval. ADR 0029 gates installers, signing and public releases. Development archives are run artefacts only.

## Dependencies and prerequisites

P4H-012.

## Existing implementation to inspect or reuse

dev-build workflow; third-party notices; Phase 3 038 packaging plan.

## Functional requirements

- A design covering Windows installers and code signing, macOS bundles, signing and notarisation, Linux formats, install and uninstall, update delivery and rollback, release channels, crash reporting and symbolication, supply-chain integrity, third-party licence notices, software bills of materials, checksums and artefact verification.
- Options with costs and operational duties for each.
- Redistribution findings for any bundled tool.

## Architectural and integration requirements

- Development archives, installers and published releases are three distinct things with separate approvals.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- No credentials are requested, created or stored.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No signing, notarisation, publication or paid infrastructure.

## Required automated and manual tests

- Non-publishing build of an SBOM and notices as evidence the design is workable.

## Measurable acceptance criteria

- A decision document the owner can approve item by item.

## Required documentation and ADR updates

- Proposed ADR: distribution architecture.
- release documentation draft.

## Known risks and limitations

- Costs and accounts are the owner's decisions.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: release-engineering, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-015 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(015): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Extension identity, signing, updates, revocation and any registry are deferred by the owner and need separate approval; this package may assess them and must not build or commit to them.

## Amendment 2026-12-18: defects carried from Phase 3 (P4-001 triage)

On Linux without `libxkbcommon-x11`, the native build prints a raw panic before its own message; packaging declares the dependency and the app reports it cleanly.

## Amendment 2026-12-23: optional tooling and launched application monitor

Assess minimal standard installer (shared IDE/native capabilities/integrations, external analysers/debuggers/profilers/SDKs discovery or on-demand by default) versus optional verified offline tool packs. Document essential bundled exceptions only with compatibility, platform, licence/redistribution/transitive payload, SBOM, size/startup, provenance/checksums, offline updates/rollback, managed-store migration and uninstall/cleanup impacts. No pack publishing, signing, catalogue network refresh or release without separate approval; existing source opt-in and verification remain.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- Ask again whether the Roslyn extension file ships with Sorite (ADR 0108); the owner has not answered.
