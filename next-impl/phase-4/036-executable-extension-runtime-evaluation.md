# P4-036 — Executable extension runtime: evaluation and isolated prototype

**Task identifier:** P4-036. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P2.

## Objective

Evaluate execution and isolation models for code-running extensions and prototype the preferred one behind a flag, for an owner decision.

## Relevant architectural context

Phase 4 spec 15.1 and 15.2; backlog P2-1. No runtime is committed without evaluation.

## Dependencies and prerequisites

P4-035.

## Existing implementation to inspect or reuse

ADR 0005; ide-process supervision; bounded transports (ADR 0013).

## Functional requirements

- A written comparison of WebAssembly components, supervised external processes with a versioned protocol, and restricted scripting, covering security, performance, memory, licences, language reach, debugging and maintenance.
- A prototype of the preferred model providing one command and one decoration provider, with explicit permission grants, restricted filesystem and network access through host calls only, resource limits, bounded IPC, crash isolation, cancellation and lifecycle management.
- API compatibility validation at load.

## Architectural and integration requirements

- Extensions never link into the core or receive core handles; all access is through capability-checked host calls.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Trust is not a sandbox: the document states exactly what each model isolates and what it does not.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No general availability; the prototype stays off by default until the owner decides.

## Required automated and manual tests

- Hostile extension suite: infinite loop, memory growth, forbidden file and network access, malformed messages, crash.

## Measurable acceptance criteria

- Each hostile case is contained with the IDE responsive.
- The recommendation and its costs are recorded for the owner.

## Required documentation and ADR updates

- Proposed ADR: executable extension runtime.
- architecture/extensions.md.

## Known risks and limitations

- A runtime dependency is large; measured in the evaluation.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: security, architecture, fuzz-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-036 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(036): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). The written comparison in this package is superseded by PF-003 (/docs/docs/roadmap/extension-runtime-evaluation.md). This package becomes: measured prototypes following PF-003's measurement plan and requirements, and a recommendation for the owner. It selects nothing: an executable extension runtime needs the owner's separate approval. Untrusted extension content keeps an enforceable boundary on every platform (security model, custom content and preview surfaces).

## Amendment 2026-12-11: Stage B checkpoint

The owner approved WebAssembly, supervised processes and the optional isolated WebAssembly host as the prototype candidates for this package. Prototype only: no executable runtime is selected or added to the product without separate approval. Untrusted executable extensions need enforceable containment on every platform where they are supported. Runtime licence exceptions stay separately gated, and the licensing questions in the security model stay open.

## Amendment 2026-12-11: Phase 3A checkpoint (F-2)

Accepted by the owner at the PF-016 checkpoint (/docs/docs/roadmap/phase-3a-validation.md#owner-decisions-2026-12-11). The interop seam's in-process traits (`ExternalAgent`, `ExternalToolSource`, PF-015) are an internal seam only and must not become a production integration boundary that permits blocking callbacks. Before any real external AI adapter is introduced:

- every potentially blocking operation runs outside the owner thread;
- communication uses bounded, asynchronous channels;
- cancellation, deadlines, backpressure and late-result rejection are enforced;
- a stalled or hostile adapter cannot compromise editing responsiveness;
- regression tests demonstrate each of these properties (a stalled adapter, a flooding adapter, a late result after cancellation, typing latency while an adapter hangs).

A real adapter still needs its own ADR and the owner's separate approval; no external AI protocol is selected.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). The Services provider contract (ADR 0067) and a reduced Docker provider are offered as one of the measured workloads (event streams, cancellation, bounded output) without making Docker depend on the outcome. Any runtime must serve the brokered execution interface of ADR 0069: an extension asks the host to run a declared operation for a connection and never receives arbitrary process or engine access. If a runtime is approved before DS-007 starts, the Docker provider is built on it (ADR 0069 amendment). Offered on 2026-12-25 (DS-006): `sorite.services.resources` 1.3 and the synthetic provider in `crates/ide-core/src/services/synthetic.rs` (streams, cancellation, bounded output, a program, and a mode that misbehaves). A reduced Docker provider exists only after DS-007.

## Amendment 2026-12-16: extension web panels on Windows and macOS (owner, NF-027 checkpoint)

The native workbench refuses third-party extension web panels on Windows and macOS: a hostile panel page's WebRTC traffic escaped WebView2 and WKWebView ([ADR 0084 amendment](/docs/docs/adr/0084-preview-host-arrangement-per-platform.md#amendment-2026-12-16-windows-and-macos)). The owner scheduled the remaining containment work with this package. Any containment proposed here must be reviewed and must pass the preview host's hostile-content tests (`apps/preview-host/tests/real_host.rs`, including the WebRTC case) on both systems before panels are enabled there; PV-13 in the native frontend ledger stays open until then. The preview host's dead proxy is not a security boundary to build on.

## Amendment 2026-12-11: extension management

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/extension-management.md; ADR 0072). The evaluation adds these criteria for each candidate: real unload of an extension's code and memory on disable; per-extension memory and CPU accounting the manager can show without estimation; cancellation of in-flight host calls with activation generations, so late results are dropped; bounded, idempotent deactivation under rapid enable and disable cycles. The decision this package prepares is what unblocks EM Stage D (EM-017, EM-018). Approval of the extension management plan does not select or require any runtime.

## Amendment 2026-12-18: P4-001 reconciliation

Carried: extension web-panel containment on Windows and macOS (PV-13); third-party panels stay refused there until a reviewed containment exists (ADR 0084 amendment).
