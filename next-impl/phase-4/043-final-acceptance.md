# P4-043 — Independent Phase 4 acceptance

**Task identifier:** P4-043. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Independently trace every Phase 4 requirement to evidence and report what is complete, partial or deferred, then stop for owner review before Phase 4H.

## Relevant architectural context

Phase 4 spec 24 and 26.

## Dependencies and prerequisites

All Phase 4 packages complete or explicitly deferred by the owner.

## Existing implementation to inspect or reuse

phase-4.md; phase-4-validation.md; matrices; limitations; all Phase 4 ADRs.

## Functional requirements

- A requirement-by-requirement traceability report produced without relying on earlier claims: rerun or inspect the evidence.
- Representative advisory measurements listed in spec section 20, recorded with environment.
- Updated architecture documentation, capability matrices and known limitations.
- A list of remaining decisions and recommended follow-up, and input for Phase 4H: observed bottlenecks with data.
- Experimental archives from the acceptance commit.

## Architectural and integration requirements

- No feature work in this package beyond fixes for acceptance failures.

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

- No optimisation work (Phase 4H).

## Required automated and manual tests

- Full applicable CI on all platforms; corpus run; docs build.

## Measurable acceptance criteria

- No requirement lacks a status.
- No critical correctness, security or data-loss issue is open.

## Required documentation and ADR updates

- Acceptance report in the ledger.
- remaining-roadmap.md status.

## Known risks and limitations

- Acceptance by the implementer is weaker than a separate reviewer; the report must be evidence-first.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: code-review, testing, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-043 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(043): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** End of Phase 4. Phase 4H does not start without the owner's approval. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The acceptance trace includes the unified-UI amendments of this queue and the inventory status: every Phase 4 capability is reachable from the unified shell or listed as unavailable with its reason.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). Final acceptance records the Docker services queue's status: DS-022 outcome, deferred DS packages and where they move, and that ADR 0069 hosting remains interim (install, uninstall and runtime containment not claimed until DS-023).

## Amendment 2026-12-17: physical-hardware parts deferred (ADR 0098)

Standing owner decision ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). The physical-machine and owner-run parts of this package's acceptance move to the final Phase 5 production qualification checkpoint (FINAL-000). This package closes on its automated and CI evidence (CI runners and virtual machines, labelled as such). The deferred parts are deferred, not waived.

## Amendment 2026-12-20: Windows dev-build preview timeout (owner decision at the P4-010 checkpoint)

The intermittent Windows native dev-build Markdown preview timeout (preview reclamation workload, first open; ledger phase-4-validation.md#p4-010-checkpoint) is a tracked reliability issue. Before P4-043 is accepted it must be resolved, or the owner must decide on it from evidence. Keep the diagnostic logging (the driver prints the app's log; the workload reports each preview tab's stage), and investigate each new occurrence. Do not raise timeouts or weaken verification to get green CI.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Trace P4-035 recommendations to implementation, tests and user documentation, including all supported language matrices, Minecraft/EF Core detection fixtures, polyglot behaviour, explicit review/application and trust. Mark Phase 4E entries unavailable until delivered; carry workload to Phase 4H.

## Amendment 2026-12-23: verified hybrid intelligence

Trace /docs/docs/architecture/adaptive-hybrid-intelligence.md to delivered comparative evidence and independent oracles. P4-040 must cover deterministic discrepancy, incremental/failure/stale regressions; P4-041 reviews permissions/provenance/privacy and no false authority; P4-042 records real-tool cross-platform results and supported/unsupported/unverified scopes. Review unresolved discrepancies, exclusions, fallback and proposed native promotions; unresolved correctness blocks affected promotion and required evidence cannot be silently waived. Verify csharp-ls default and Roslyn opt-in unless separately changed. No new feature work or bypassed gates.

## Amendment 2026-12-23: launched application monitoring and profiler integration

Independently trace P4-037/037A: discovery-first optional tooling, version compatibility/fallback, opt-in catalogue and migration/lease safety, run CPU/memory/ownership, redacted launch environment, one sampler/hidden-no-work, live attachment lifecycle and real-tool support. Record partial/unsupported metrics and collectors, unverified platforms, remaining carried profiler items; no automatic bundling/download, new runtime or release authorised. No silent waiver of required evidence.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Trace the P4-034A bounded pilot and development adoption to real tool calls, native workflow evidence, shared-dispatch parity, permissions and teardown; verify no normal-product listener/adapter, no second registry/IDE session or unapproved production capability. Review unresolved blockers and findings, record deferred features explicitly. P5-019 still validates shipped artifacts.

## Amendment 2026-12-24: repeated verification (owner)

Source: ledger extension-management-validation.md#em-016-owner. Before acceptance: repeated extended runs on Linux, Windows and macOS with every first-attempt failure listed and classed, and the review of timing-dependent tests from P4-040 complete.

## Amendment 2026-12-25: follow-up trace

Trace P4-040/042 unresolved findings to evidence or explicit owner disposition, not successful reruns alone. Verify P4-034B lease/wait correctness and same-dispatch dogfooding; shared trial workspace freshness and independent evaluator isolation remain prerequisites to model comparisons. Carry matched EM-015/016 memory/startup workloads to Phase 4H without declaring optimisation or imposing a numeric gate. P4H-018 is advisory, real model runs separately gated.

## Amendment 2026-12-25: agent, skill and capability management

Trace P4-035A management specification, proposed decisions, real native user guide/screenshots, AW-013/014 and P4-040/041/042 evidence. Review unsupported formats and conditional/unknown capabilities honestly; no new production MCP, inbound execution or runtime implied. Verify existing Agents/Sessions and basic editing remain intact.
