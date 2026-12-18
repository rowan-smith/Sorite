# P4-026 — Debugging maturity

**Task identifier:** P4-026. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Complete advanced debugging: tracepoints, multi-process and remote attach, visualisers, and debugging through generated and decompiled sources.

## Relevant architectural context

Phase 4 spec 12. Phase 3 019 delivers conditional, function and data breakpoints, logpoints, attach, watches, concurrent sessions and native views. Deliver only the remainder found by P4-001.

## Dependencies and prerequisites

Phase 3 019, 021–025; P4-001.

## Existing implementation to inspect or reuse

ide-debug; debug providers; artifact virtual documents.

## Functional requirements

- Tracepoints and richer logpoints.
- Multi-process sessions and child-process following where adapters support it.
- Remote attach over an explicit, user-configured endpoint with a clear security notice.
- Runtime-specific visualisers contributed as data (collections, strings, dates, common framework types) using non-side-effecting inspection only.
- Stepping into dependency, generated and decompiled sources with mappings and a label for inferred source.
- Thread and task inspection, async stacks where supported.

## Architectural and integration requirements

- All features negotiated per adapter; unsupported ones are hidden with a reason.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Remote endpoints are never taken from workspace files without confirmation; expression evaluation stays explicit and separate from prediction.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new debug adapters written by Sorite.

## Required automated and manual tests

- Fake adapter for every capability.
- Real sessions in six ecosystems.
- Remote attach against a local loopback target.

## Measurable acceptance criteria

- The matrices list each capability per ecosystem with evidence.

## Required documentation and ADR updates

- architecture/debugging.md.
- guides/debugging.md.

## Known risks and limitations

- Adapter differences are large; no parity claim.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-026 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(026): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Debug visualisers and similar contributions are provider contracts under ADR 0051 (audit R-34). AI control of the debugger stays excluded.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the Debugger workspace of the bottom dock (U14),** keeping one state across gutter, inline values, toolbar and dock; multi-process sessions use the session chooser of the run controls.

## Amendment 2026-12-11: 019 checkpoint (ADR 0066)

Approved by the owner at the Phase 3 019 checkpoint. These were left out of 019 on purpose; they stay on the roadmap, are not counted as implemented, and are delivered here:

- **Hot reload and hot swap (approved P2 deferral).** .NET Hot Reload, JVM HotSwap (class redefinition) and JavaScript live editing, each as an optional, capability-negotiated feature of that language's debug provider, never as an invented universal DAP request. A runtime or adapter that cannot do it says so plainly; nothing pretends to apply a change it did not.
- **Java attach** (to a JVM listening for JDWP on loopback) and **Node.js attach** (to a process's inspector), under the same attach policy as the other languages (`ide_core::attach`: the person's own, not elevated, still the process they picked).
- **Browser debugging** through js-debug (`pwa-chrome`/`pwa-msedge`), with the existing loopback, temporary-profile launch plan.
- **Python module launch** (`python -m <module>`) for debug and run configurations.
- **java-debug's token handshake** (releases after 0.53.1): the host already sends the token from `{host, port, authToken}`; verify it against the first release that has it, and confirm Java debugging works again (0.53.1 listens on every interface and is refused).
- **Platform verification** of the 019 security checks on Windows and macOS hardware: loopback-only listeners, the attach policy (`tasklist` owner on Windows, `ps` user ids on macOS) and that detaching (or ending an adapter that is attached) never ends the attached process, including Windows native debugging, where a debugger's exit can end its debuggee.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). This package runs after AG-012. Build on the session-addressed debugger operations, ownership tags and agent breakpoint layer (AG-002, AG-007) rather than the focused-session API; new debugger features (tracepoints, multi-process and remote attach, visualisers) declare whether agents may use them. None is agent-reachable without its own class in ADR 0077's vocabulary and the owner's approval; attach, expression and function evaluation and memory reads stay person-only. The person's debugging behaviour must not change for agent support.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- **Async Inspector (runtime):** tasks and awaiter chains, blocking waits and starvation from debug adapters that expose them (for example .NET parallel tasks), separate from P4-016 static findings.
- **Concurrency Inspector (runtime):** threads, held and awaited locks, channels and observed contention, built on the existing debugger and profiler; no independent instrumentation. Static lock-ordering and deadlock prediction is research only (owner decision D-7).

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-7:** runtime concurrency views report what the debugger and profiler observed. General deadlock prediction is research only.

## Amendment 2026-12-16: hot reload destination confirmed

At the Phase 3 037 final approval the owner retained this package as the destination of hot reload and hot swap (the 2026-12-11 amendment above, unchanged). **Dependencies:** each runtime's debug provider (Phase 3 019). **Acceptance:** for each runtime that supports it, a real session applies a source change without restarting and the change is observed; unsupported runtimes and adapters say so; a refused or partial apply is reported as such, never as applied.

## Amendment 2026-12-16: real Java debugging deferred here (owner decision D2)

Source: [Independent acceptance review](../../docs/docs/roadmap/phase-3-independent-review.md), owner decision D2, 2026-12-16. Phase 3 never ran a real Java debug session: java-debug 0.53.1, still the newest release, listens on every interface and is refused (019 amendments). The owner approved an explicit deferral of **real Java debugging and stepped Java prediction** to this package. Phase 3's matrices, ledger and acceptance trace say so.

- **Investigate:** a newer upstream java-debug release with the token handshake; a reviewed, pinned source build (recorded provenance, loopback binding, the token handshake); or an alternative adapter whose containment is verified.
- **Do not weaken:** network isolation (loopback only), adapter authentication, or any other debugger security requirement of ADR 0066 and its amendments. An adapter that cannot meet them stays refused.
- **Acceptance:** a real Java session (Maven and Gradle projects) stops at a breakpoint, inspects locals, steps and ends, with no process left; stepped Java prediction is compared with the real steps, as Phase 3 020 does for the other ecosystems; both run in the real-toolchains CI with the adapter required.

## Amendment 2026-12-18: P4-001 reconciliation

Carried from Phase 3: real Java debugging and stepped Java prediction. java-debug listens on every interface and Sorite refuses it (loopback-only binding, ADR 0066); a loopback-bound launch is required before it can be enabled. Phase 3 019 already delivers logpoints, conditional, function and data breakpoints, attach and concurrent sessions.
