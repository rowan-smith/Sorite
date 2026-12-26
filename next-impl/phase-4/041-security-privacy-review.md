# P4-041 — Security and privacy review of Phase 4

**Task identifier:** P4-041. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Review every capability added in Phase 4 against the security boundaries and fix what the review confirms.

## Relevant architectural context

Phase 4 spec 19. Boundaries: workspace trust and per-root permissions, native confirmations, bridge validation, sandbox and CSP, process supervision, AI sharing controls.

## Dependencies and prerequisites

P4-040 (done 2026-12-26).

## Existing implementation to inspect or reuse

architecture/security.md; all Phase 4 ADRs; bridge command list and contract digest; deny.toml and advisories.

## Functional requirements

- A threat review per subsystem: index store, evaluation hosts, analysis hosts, refactoring transactions, extensions, toolchain downloads, database credentials, remote and container execution, AI context and tools.
- Audit of every new bridge command for validation and bounds; IPC fuzzing extended to them.
- Path, symlink and junction handling for every new file access.
- Dependency audit and licence check.
- Resource-exhaustion review of every new parser and cache.
- Fixes with regression tests for confirmed findings; residual risks listed for the owner.

## Architectural and integration requirements

- No boundary is weakened to pass a test or meet a number.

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

- No external audit procurement.

## Required automated and manual tests

- Extended fuzzing runs; hostile fixtures per subsystem; permission-revocation tests.

## Measurable acceptance criteria

- Every finding has a disposition.
- No open critical or high finding remains without an explicit owner decision.

## Required documentation and ADR updates

- architecture/security.md.
- Ledger security section.

## Known risks and limitations

- Self-review has blind spots; recommend an independent review before any public release.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: security, fuzz-testing, code-review.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-041 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(041): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Reviews the access model against the threats in /docs/docs/architecture/platform/security-model.md together with NF-025: host-established identity, delegation, confused-deputy and privilege-escalation cases, installation identity and grants, Tier 1 adapter consent and reauthorisation, and the boundary for untrusted extension content.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The review covers the unified-UI surfaces added in Phase 4: notification actions, contributed tool windows and settings pages, database credentials entry, Search Everywhere over indexes.

## Amendment 2026-12-11: run configuration secrets (ADR 0063)

Approved by the owner with ADR 0063. The review verifies, before production acceptance: secret storage permissions on Linux, Windows and macOS (credential store from Phase 3 036, private-file fallback); that secret values never appear in logs, previews, diagnostics, notifications or shared configuration files, at any length; and that a compound's Stop ends only processes its session owns.

## Amendment 2026-12-11: debugger transports and attach (ADR 0066)

Approved by the owner at the Phase 3 019 checkpoint. The review checks, on every platform: debug adapters that are servers listen on loopback only (and are refused otherwise); loopback is treated as reachable by every local process, so adapters run only for trusted folders, for the session's life, and with the adapter's own token where it has one; child sessions never widen what the parent was allowed to run; `runInTerminal` stays refused until an authorised, supervised implementation exists; and the attach policy (`ide_core::attach`) refuses other users', elevated and reused processes.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). The threat review covers the Services subsystem and the Docker provider: effect-based permission classes, effective-endpoint validation, redirection by environment, CLI configuration, plugins or workspace programs, elevated container options, destructive confirmations, revocation, credential handling, sensitive logs and metadata, and that third parties and AI have no engine or execution access.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Include the appearance pipeline: exact-bytes integrity, the SVG allow-list and bounds, worker containment, the hostile-pack corpus, reserved safety icons and colour roles and their backing, and the rule that workspaces cannot set appearance.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). Review agentic operation against /docs/docs/roadmap/agentic-operation-security.md (threats T1 to T23, mandatory tests 1 to 18): the charter rule, the DAP allow-list, the verified adapter inspection policy, breakpoint evaluation exclusions, alternative paths through existing agent tools, effective fingerprints, aggregate budgets, audit storage and fail-closed behaviour, HTTP destination binding and Docker ownership.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). The security review includes the agentic workbench threats W1 to W14 (/docs/docs/roadmap/agentic-workbench-assessment.md) and the privacy of persisted conversations (decision D5).

## Amendment 2026-12-23: contextual extension profiles and recommendations

Review P4-035 profiles: untrusted repository/imported/third-party metadata is bounded and advisory, with no implicit install, enablement, execution, grants, credentials, network or privileged action. Validate provenance, compatibility, dependencies, suppression and preference precedence; include hostile metadata and activation-cycle regressions.

## Amendment 2026-12-23: verified hybrid intelligence

Audit routing/comparison boundaries against ADR 0099 and /docs/docs/architecture/adaptive-hybrid-intelligence.md: confidence not raised by agreement, no mutations from approximate/stale/inadequate context, no cross-root/generation leakage, reviewed trusted fixtures only, no customer source/secrets exported, bounded input/results, no extra production provider or implicit execution. Add negative regressions for confirmed flaws.

## Amendment 2026-12-23: launched application monitoring and profiler integration

Review launch-plan redaction and environment provenance, no raw secrets through monitor/export/history/log/AI, typed ownership/PID-reuse checks, no arbitrary attachment/elevation, capture privacy/limits and collector cleanup. Audit managed-tool catalogue/consent/hashes/archives, durable storage migration and leases, no workspace-controlled URL/executable bypass or implicit network, fallback retains semantic authority. Record residual limitations and regression tests.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Review P4-034A's outward adapter boundary, private IPC, host-established external caller, sharing and charter, schema/class validation and approvals; no generic dispatch, input simulation of approvals, remote exposure, unapproved root/secret access or production packaging. Test confused deputy, spoofed identity, stale grant, replay, malicious content, screenshots containing secrets, disconnect and disable. ADR 0093 production host remains a separate decision.

## Amendment 2026-12-25: EM-016 follow-up

Review P4-034B analysis leases and the optional shared disposable trial root: canonical identity, aliases/escapes, per-root sharing and trust, lease ownership, no stale results after revocation, no wider execution permissions, bounded waits and budgets, and cleanup of only owned resources. The benchmark harness must not grant access to hidden checks, harness code, credentials, canonical checkout or live user session. Verify the isolated evaluator does not trust agent-modified tests or configuration as proof of correctness. Real model runs still require separate owner consent, authenticated access and cost approval. No production MCP, new unsafe exception or runtime decision.

## Amendment 2026-12-25: agent, skill and capability management

Review P4-035A instruction and configuration trust: hostile metadata, scope/alias/secret exclusion, bounded parsing, context preview and sharing, source revision and revocation, no script/hook/import execution or tool/grant widening. Effective capability projections must use host policy without invocation or fabricated caller. Inspect MCP direction/state and redacted config/error metadata; no network/process launch on inspection, no production/inbound/runtime approval.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- Review who holds the converter of a recording and what limits it has, also when it starts or goes on after the session ended (`profiling.rs` `conversion`, ledger #ag-019-fix).
- On Windows the audit and the stored conversations have the permissions of their folder and no list of their own.

## Amendment 2026-12-26: agent builds and chosen files in agent runs

AG-020 and AW-015 are built for test builds. Review both independently of their author's tests, close the gaps marked in bold in /docs/docs/roadmap/agentic-operation-validation.md#ag-020-built and /docs/docs/roadmap/agentic-workbench-validation.md#aw-015-built, then ask the owner about each activation separately.
