# P4H-013 — Security hardening of outstanding limitations

**Task identifier:** P4H-013. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P0.

## Objective

Close or explicitly accept the outstanding security limitations in version control, trust, process isolation and credential handling.

## Relevant architectural context

Owner brief section 7. Known items: concurrent VCS mutations (index writes are serialised inside Sorite only), repository-controlled Git configuration (hardened CLI and filter discovery, residual windows recorded at the 010 checkpoint), trust is not a sandbox, keys from environment variables only.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

ide-vcs git/command.rs and the 010 checkpoint findings; trust and permission epochs (ADR 0011); ide-process; credential paths in VCS, AI, databases and toolchains.

## Functional requirements

- Concurrent mutation by external Git processes and tools: detection, safe retry and clear reporting.
- A complete review of repository-controlled configuration that can execute code (hooks, filters, aliases, `core.fsmonitor`, `core.sshCommand`, includes, credential helpers, pagers, editors) against the hardened invocation, with tests per item.
- Workspace trust review across all Phase 3 and 4 features.
- Process isolation options per OS for tools Sorite starts (for example job objects, process groups, namespaces), evaluated and adopted where they do not break tools.
- Unified secure credential storage through the OS store for AI keys, hosted Git tokens and other secrets, with migration from environment variables as an option.

## Architectural and integration requirements

- One credential service; no feature keeps its own secret store.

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

- No claim of sandboxing workspace tools.

## Required automated and manual tests

- Hostile repository fixtures per configuration item.
- External concurrent Git stress.
- Secret leakage scans of logs and AI context.

## Measurable acceptance criteria

- Every reviewed configuration item has a test showing it cannot execute without the execution permission.
- No secret appears in logs or shared context in the scans.

## Required documentation and ADR updates

- architecture/security.md and version-control.md.
- limitations.md.

## Known risks and limitations

- Isolation mechanisms can break legitimate tools; adoption is per tool with evidence.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: security, fuzz-testing, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-013 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(013): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Includes OS-level sandboxing for the isolated preview host and for any extension runtime the owner has approved by then. Containment is never weakened to fit a platform's embedding limitation.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- The residual risks of P4-041 (#p4-041-residual).
- One request to the owner for the Windows calls: names of child processes, the owner of a pipe, an access list of its own for the audit and conversations. Nothing is added before it is approved.
- Ask again about removing the experimental window hosts that hold the last four dependency alerts; the owner has not answered.

## Carried over from DS-016 (owner, 2026-12-27)

See /docs/docs/roadmap/docker-services-validation.md#ds-016-owner.

- `docker info` starts CLI plugins that are installed for all users, before any permission: decide between a call that starts none and saying so.

## Also

- Look again at the accepted advisory RUSTSEC-2026-0724 (/docs/docs/development/dependencies.md#rustsec-2026-0724), due 2027-01-26.
