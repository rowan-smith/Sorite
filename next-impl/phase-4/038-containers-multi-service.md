# P4-038 — Containers, development containers and multi-service execution

**Task identifier:** P4-038. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P2.

## Objective

Support container-based workflows through a modular provider: run and inspect containers, recognise development container definitions, and run multi-service applications.

## Relevant architectural context

Phase 4 spec 17, medium priority; must not delay indexing and language intelligence. Compound run configurations exist from Phase 3 018.

## Dependencies and prerequisites

Phase 3 018; P4-037.

## Existing implementation to inspect or reuse

Run configuration model; ide-process; toolchain service (container CLI as a discovered tool).

## Functional requirements

- A container provider contract over the user's installed container CLI (Docker or Podman compatible), discovered through the toolchain service.
- Compose-style multi-service run configurations with per-service logs, readiness and stop.
- Recognition of development container definitions with schema support and an explicit action to build and start; attaching the IDE's toolchains to a container is assessed here and delivered only if P4-039's contract supports it.
- Environment-specific execution profiles.

## Architectural and integration requirements

- Provider module; no container assumptions in the core.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Building or running containers executes workspace-defined content and needs the execution permission; image pulls need network consent naming the registry.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No bundled container runtime.
- No Kubernetes management.

## Required automated and manual tests

- Fake CLI in the fast tier; real engine in the extended tier on Linux.

## Measurable acceptance criteria

- A two-service fixture starts, reports readiness, streams logs and stops cleanly, leaving no containers.

## Required documentation and ADR updates

- guides.
- limitations.md.

## Known risks and limitations

- Engine availability on CI for macOS and Windows.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-038 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(038): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Containers are execution targets (ADR 0057, PF-006A, PF-011): a parameter of existing services, not a parallel implementation. Container definitions from the workspace are untrusted until the root is trusted.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: a registered tool window for containers and services, contextual visibility; container targets as run-configuration types (U11, U15).**

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). **Re-scoped (decision D6).** Docker and Compose management, the container provider over the user's CLI and Compose multi-service run configurations move to the Docker services queue (DS-007 to DS-016); this package's two-service acceptance criterion is carried by DS-011. This package keeps: recognition of development container definitions with schema support and an explicit build-and-start action, the assessment of containers as execution targets for the IDE's own tools (delivered only if P4-039's contract supports it), environment-specific execution profiles, and an assessment of other Docker-compatible engines (for example Podman) as further providers. Development containers and additional engine providers remain separately scoped; anything it delivers reuses Services connections and permissions.

## Blocker note 2026-12-25

Delivered: recognition, schema and the assessments (/docs/docs/roadmap/phase-4-validation.md#p4-038). **Still open: the explicit action to build and start a development container.** It needs the Docker provider (DS-007), which waits for the owner's answers on DS-006 and ADR 0116. When DS-007 is done, add the action as a Services operation with the questions listed in /docs/docs/architecture/platform/remote.md#containers, then delete this file. P4-039 does not wait for it.
