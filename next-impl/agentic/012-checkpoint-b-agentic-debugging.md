# AG-012 — Checkpoint B: agentic debugging

**Task identifier:** AG-012. **Queue:** agentic operation, Stage B. **Priority:** P1.

## Objective

Stop for the owner's review of agentic debugging.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-007 to AG-011 with green extended CI.

## Existing implementation to inspect or reuse

- Validation ledger

## Functional requirements

- Record evidence, measurements, platform coverage, limitations and open findings.
- Ask the owner to accept agentic debugging for normal sessions; only on acceptance remove the test-only switch, in the same commit (amendment 2).
- Review the provisional default budgets (D9).
- Request approval to continue with Stage C.

## Architectural and integration requirements

- No Stage C work before approval.

## Performance and resource requirements

- Nothing is created, registered, polled or timed while AI is disabled or no agent session exists; no new start-up work.
- Owner-thread work per agent call is bounded bookkeeping; adapters, processes and network run off the owner thread (F-2).
- Every queue, ledger, audit buffer and output has a stated bound and overload behaviour.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Caller, agent session, generation and class are established by the host, never by request data, model output or protocol messages.
- An agent changes only resources its session owns; cleanup never touches a person-owned breakpoint, session, run, terminal, process or file.
- Changes to code are reviewed proposals only; no unreviewed write.
- Caller, charter restrictions, ownership and generation are carried through every nested subsystem call; no existing agent tool (run_task included) is a path around the charter (amendment 3).
- Until AG-012 acceptance, agent debugger access is reachable only from controlled implementation and test paths that release builds cannot enable (amendment 2).
- Values leaving the computer stay governed by the existing sharing grants, sealed previews and redaction.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Process-tree limits and crash cleanup are recorded per platform (ADR 0064 E-02 status).

## Exclusions and scope boundaries

- No UI automation, simulated input, unrestricted command dispatch, shell, or AI-specific backend.
- No expression or function evaluation (including breakpoint conditions, expression hit conditions and interpolated logpoints), attach, sensitive memory reads, or runtime memory modification for agents.
- No implementation before the approved placement (start of Phase 4, after Phase 3 039).
- No external AI protocol, real external adapter or remote target.

## Required automated and manual tests

- Extended CI green on three operating systems.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-012): ...`).


## Owner answer 2026-12-19: accept after closing containment gaps

Keep this file open. Order: (1) containment proposal, ADR 0102 (proposed), reviewed by the owner before any implementation; (2) implement as approved: supervisors (Linux, macOS), E-02 (Windows, under ADR 0064 with an independent soundness review), limits, cleanup paths, takeover transfer, F7 and F9 fixes; (3) adversarial process-lifecycle tests and extended CI on three systems; (4) stop for the final AG-012 acceptance; only then remove the test-only switch (same commit) and ask about Stage C. No widening of the adapter inspection policy. Ledger: /docs/docs/roadmap/agentic-operation-validation.md#ag-012.

## Owner review of ADR 0102 revision 1 (2026-12-19)

Direction approved, including E-02 for every supervised Windows spawn (under ADR 0064 and UP-004, independent soundness review and final owner approval). Requirements added for the implementation, all reflected in ADR 0102 revision 2, which is reviewed again before any code:

- Linux: parent-death signal caught and run through cleanup; control socket and received descriptors close-on-exec and never inherited (tested via /proc fd lists); iterative subreaper cleanup with a bound; bounded health detection (exit, 2 s acknowledgement), recovery and residual records; kernel-backed cleanup through verified cgroups independent of the supervisor.
- macOS: no claim of complete containment; missed-descendant and check-to-signal races documented; normal-session agentic debugging stays unavailable on macOS until separately accepted.
- Windows: agent launches fail closed without E-02 and never fall back to spawn-then-assign; suspended-creation window and portable-pty residuals recorded.
- Limits: provisional 4 GiB, 64 processes, 2 cores, 30 min CPU; machine-aware effective budgets, settings, aggregate across agent sessions; kernel-enforced, monitored or unavailable; affinity is not a quota; exited descendants' CPU counted; cgroup placement and limits read back; never called a sandbox.
- Takeover: liftable versus remaining limits reported; one transfer protocol across debugger, supervisor and run records; crash or delay injected at every boundary.
- F7 and F9 fixes; lazy supervisors, safe Rust, bounded protocol, direct adapter transport, AI-off guarantees, advisory budgets; no new unsafe exception.


## Implementation approval of ADR 0102 revision 2 (2026-12-19)

Approved for implementation, including E-02 for every supervised Windows spawn and `signal-hook` (dependency review applies). Implementation corrections, detailed in ADR 0102 *Implementation approval*:

- Separate `supervisor` and `workload` cgroups inside a delegated scope, so `cgroup.kill` never kills the supervisor.
- Verify placement, controller limits, cleanup permissions, recursive emptiness, the `systemd-run` path, parent identity and descriptor transport.
- Residual records: unique tree ids, file lock held by the owner, persisted takeover and cleanup state, cgroup inode check; never touch another live instance's tree, a transferred tree or a reused cgroup.
- Atomic aggregate reservations: no oversubscription by concurrent launches.
- Monitored limits are best-effort detection at the sampling interval.
- Platform-supported restoration; inherited limits that cannot be lifted are reported.
- Generation checks in the supervisor stop stale cleanup, including commands already in flight.

Then: independent soundness review of E-02, adversarial lifecycle tests, extended CI on all three systems, performance and AI-off measurements, and the final AG-012 acceptance. Test-build only; no Stage C; no adapter widening.
