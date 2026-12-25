# P4-039 — Remote, SSH and WSL development: contract and assessment

**Task identifier:** P4-039. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P2.

## Objective

Decide how Sorite should support remote toolchains and define the provider contract, with a WSL or SSH vertical slice only if the owner approves the architecture.

## Relevant architectural context

Phase 4 spec 17. Remote development changes the process, filesystem and trust model, so it is a material architectural decision.

## Dependencies and prerequisites

P4-037, P4-038.

## Existing implementation to inspect or reuse

ide-process, workspace_fs, session-host protocol and its transport independence (ADR 0028). The native frontend's workspace service boundary and its list of local-workspace assumptions (NF-008; /docs/docs/architecture/native-frontend.md, sections 'Workspace service boundary' and 'Local-workspace assumptions').

## Functional requirements

- A written architecture assessment: remote execution of tools only (local files) versus a remote core agent (remote files), with security, performance, offline behaviour and maintenance.
- An execution-target contract so tasks, toolchain discovery, language services and debug adapters can run on a named target.
- If approved by the owner: one vertical slice running a task and a language server on a WSL distribution or over SSH with explicit host confirmation.

## Architectural and integration requirements

- The execution target is a parameter of existing services, not a parallel implementation.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Remote hosts are explicit, user-configured and confirmed natively; credentials use agents or the OS store; nothing from a workspace file selects a host silently.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No remote file editing agent without separate approval.

## Required automated and manual tests

- Contract tests with a loopback target.
- Slice tests only if approved.

## Measurable acceptance criteria

- The assessment and a recorded owner decision exist.
- Local behaviour is unchanged, shown by the regression suites.

## Required documentation and ADR updates

- Proposed ADR: execution targets and remote development.

## Known risks and limitations

- Scope growth; the default outcome is a contract and a backlog entry.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: architecture, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-039 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(039): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Uses the roles, `ExecutionTarget`, resource and document identity, typed disconnection errors and resynchronisation of ADR 0057, and the PF-006A test target. Already settled and not reopened: local unsaved editing state is immediately responsive and authoritative for the user's pending edits. This package decides remote persistence, semantic synchronisation, conflict resolution and broader document authority. No remote transport is selected without the owner's separate approval.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. If a slice is approved: the environment is shown in the project selector and as a contextual status item (U5, U17); connection state uses the shared unavailable and reconnecting states.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). The decision also covers remote Docker connection kinds (SSH contexts, TCP with TLS, engines inside WSL without Docker Desktop), which ADR 0068 keeps gated until then (DS-019). A Docker connection's execution target is independent of the workspace's target.

## Amendment 2026-12-19: remote Kubernetes API connections are out of this gate

The owner approved remote Kubernetes cluster connections through explicitly selected and authorised kubeconfig configurations as part of Phase 4E package P4E-018 (/next-impl/phase-4e/018-kubernetes.md, /docs/docs/roadmap/phase-4e.md#owner-decisions). Connecting to a Kubernetes API is remote service connectivity, not remote development, so it does not wait for this package. This package still gates general-purpose remote development, remote workspace hosting, remote language services, SSH infrastructure, a general remote transport and the previously gated remote Docker connections. If this package defines contracts that Kubernetes connections could later reuse, it says so; it does not retroactively gate P4E-018.

## Amendment (owner, 2026-12-23): off-machine debugger attach

Debugger attach to endpoints on other computers was deferred here (P4-026 decision card). Until this package's architecture and security review, only loopback endpoints are accepted (`attach.rs` `parse_endpoint`/`check_endpoint`). The review decides transport, authentication, exposure checks and the security notice for remote endpoints.

## Blocker note 2026-12-25

The assessment, the proposed ADR 0117, the launch rule and its tests are delivered (/docs/docs/roadmap/phase-4-validation.md#p4-039). **Open: the owner's decision on ADR 0117 (R1 to R6).** Record it in the ADR and the ledger, then delete this file. A slice needs a package of its own.
