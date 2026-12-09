# PF-011: Provider header, supervised services and execution targets

**Task identifier:** PF-011. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** M (estimate). **Audit recommendations:** R-01, R-17, R-19. **Decisions:** ADR 0051, ADR 0057 (proposed).

**Status:** proposed. Not started. Requires the owner's approval of the Phase 3A plan and of the ADRs named above before any work begins.

## Objective and rationale

Give every provider family the same registration header, extract the service lifecycle policy that language servers already implement so that debug adapters and later declared adapters share it, and introduce the execution target as a parameter. Also provide the test target that proves remote readiness without building a remote feature.

## Prerequisites

- PF-002 and PF-006 complete; Phase 3 013D complete (language providers extracted, `ide-language-api` on `ide-contracts`).
- ADR 0051 and ADR 0057 accepted.

## Scope and affected components

- `crates/ide-languages/src/lsp` (service manager: start, restart with backoff, crash handling, idle shutdown, existing), `crates/ide-debug/src/session.rs` and `connection.rs`, `crates/ide-process` (launch specifications, environment allowlist, `output.rs`), `crates/ide-vcs/src/registry.rs`, `crates/ide-toolchains/src/host.rs` and `launch.rs`.
- `crates/ide-core` provider registries.
- Docs: remote.md, shared-contracts.md, languages.md.

## Architectural changes

- `ProviderHeader` (id, contract, version, origin, target) is carried by every provider registration: languages, version control, toolchain probes, and each family added later.
- A supervised-service policy, as a small module in `ide-process` or beside it: states, start on demand, restart with capped backoff, crash budget, idle shutdown, memory and output bounds, cancellation, and a typed status. Language servers are its first user (behaviour unchanged); debug adapters are its second.
- `ExecutionTarget` is a field of the process launch specification and of the service key. `Local` is the only value implemented for real use.
- The environment allowlist for a launch is a generic base plus what the launching provider declares; ecosystem-specific prefixes leave `ide-process` (the part of R-19 that 013D did not complete).
- A test-only target wraps local services with injected latency, dropped replies and forced disconnection.

## Implementation requirements

- Extract the policy from the language-server manager without changing its behaviour; convert debug adapters to it.
- Add the header to existing registries; reject registration of an unsupported contract version with a typed error; expose the merged list for diagnostics.
- Thread `ExecutionTarget` through launch specifications and service keys; every place that assumes local is listed in the ledger, not silently changed.
- Implement `ContractError::Disconnected` and `Interrupted`, `Invalidation::Target` and `Resync` handling in the core for the test target: epoch advance on reconnection, old results dropped, one resynchronisation per subsystem.
- A disconnected document keeps its unsaved text and stays editable; saving returns a typed error.
- No workspace service call has a synchronous form reachable from a frontend.

## Migration and compatibility

- Language and debug behaviour unchanged; their suites are the oracle.
- The test target is compiled only for tests.
- NF-008 uses the same typed errors and invalidations; shapes are agreed with it before coding.

## Security and performance requirements

- A workspace file can never select or add a target.
- Supervision bounds: restart storms are capped; a crashing service cannot consume unbounded memory or CPU; output is bounded and redacted.
- Trust is per root and per target in the type, even while only `Local` exists.
- Under injected latency the editing workloads hold B-1 (the local editor never waits on a workspace service).

## Required tests and benchmarks

- Policy state-machine tests; crash-loop and backoff tests with the fake language server and fake debug adapter.
- Test target: latency, dropped replies, disconnect and reconnect; unsaved text preserved; exactly one resynchronisation per subsystem; stale results dropped.
- Keystroke workload under 200 ms injected service latency.
- Existing language and debug suites.

## Acceptance criteria

- Two service kinds use one policy with behaviour unchanged.
- All provider registries carry the header.
- The remote-readiness tests pass; places that still assume local are listed.
- Extended tier passes on three operating systems.

## Explicit non-goals

- No remote transport, agent, WSL, SSH or container support.
- No decision on where documents live with a remote workspace (P4-039).
- No new provider families.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, security, language-intelligence, concurrency-testing.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-011 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(011): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
