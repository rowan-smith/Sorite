# 0093: An out-of-process host for production AI adapters (proposal)

- Status: Proposed (2026-12-16). Architecture proposal only: nothing is implemented, and no external agent protocol is selected, until the owner approves.
- Date: 2026-12-16
- Builds on [0056](./0056-ai-platform-and-interoperability.md) (interoperability seam), [0092](./0092-ai-adapter-isolation-and-workflows.md) amendment 1 (threads are not a sandbox; production adapters need an approved out-of-process host), [0053](./0053-caller-identity-and-access-classes.md) (caller identity), [0091](./0091-credential-store.md) (credentials), [0064](./0064-unsafe-rust-exception-policy.md) (unsafe exceptions); related evaluation: P4-036 (executable extension runtime). Design context: [AI platform](../architecture/platform/ai-platform.md), [Security model](../architecture/platform/security-model.md).

## Context

The interoperability seam (`ExternalAgent`, `ExternalToolSource`) runs each registered adapter on its own thread inside the Sorite process (`ide_ai::isolation`). That bounds what a slow or flooding adapter can queue and keeps it off the owner thread, but it shares the process's memory, files, handles and permissions, and a thread stuck inside an adapter cannot be reclaimed. The owner therefore accepted ADR 0092 on the condition that **production external adapters use a separately approved out-of-process host**; the in-process seam is for built-in and test adapters only.

This ADR proposes that host. It is deliberately separate from two decisions that stay open:

- **Which external agent or tool protocol** Sorite speaks to third parties. Not chosen here.
- **Which executable extension runtime** Sorite adopts (P4-036: WebAssembly components, supervised processes or restricted scripting). Not chosen here. The host should share supervision and transport code with whatever P4-036 selects, but it does not pre-empt that choice.

## Proposal

```mermaid
flowchart LR
  subgraph Sorite[Sorite process]
    O[Owner thread] <-->|try_send / try_recv, bounded| W[Adapter worker]
    C[Core checks: permissions, context policy, review, outbound client]
  end
  W <-->|length-prefixed frames, checked before reading| H[Adapter host process]
  H -.->|seam requests only| C
```

The owner thread keeps its ADR 0092 view of an adapter; only the worker changes, from calling the adapter to reading and writing its pipe.

### 1. One supervised process per adapter

- Each production adapter (agent or tool source) runs in its **own child process**, started through `ide-process` supervision: no shell, resolved executable, scrubbed environment, no inherited handles beyond the pipes, a private working folder, and the same tree containment already used for tasks and language servers (a job object on Windows, a process group on Unix).
- Processes start **lazily** on first use and stop after an idle period (proposed 5 minutes) or when the AI session closes. No adapter process runs while AI is off.
- One process per adapter, not a shared host for all adapters, so one adapter's crash, stall or memory growth cannot affect another's runs.

### 2. The host speaks Sorite's internal seam, not an external protocol

- The wire between Sorite and the host is a **private, versioned framing of the existing seam**: the same operations and payloads as `ExternalAgent` and `ExternalToolSource` (list tools, call tool, start run, poll, cancel, shut down), serialised as length-prefixed JSON frames on stdin and stdout. Stderr is captured, bounded and redacted for diagnostics only.
- A handshake states the seam version and the adapter's declared capabilities; a mismatch is refused with a visible reason.
- This wire is an implementation detail of the host, not a public extension API or SDK, and choosing it selects no external agent protocol. A host may internally translate to a third-party protocol only after that protocol is separately approved.

### 3. Bounds are enforced in the Sorite process, before allocation

- The reader checks each frame's declared length against the ADR 0092 bounds **before reading it** (4 KiB messages, 16 KiB tool arguments, 4 MiB proposals, 32 KiB results, 16 KiB schemas, 64 tools, 16 open calls), and drops the connection and stops the process on a violation.
- The ADR 0092 queues, epochs, cancellation and wall-clock limits apply unchanged. The in-process worker becomes the reader of the pipe, so the owner thread still only does `try_send`/`try_recv`.
- The child process has OS resource limits where the platform provides them without new unsafe code (job object memory and process-count limits through `ide-process` on Windows; address-space or data limits on Unix where supported). Values are proposed in the implementation package, not fixed here.

### 4. Lifecycle and failure

- **Cancellation:** a cancel frame first; if the run has not ended within a short deadline (proposed 2 s), the process tree is stopped. A stuck adapter is therefore reclaimable, which threads are not.
- **Crash or exit:** open runs end with a visible error; late frames are impossible because the pipe is gone. Restart is on the next use only, with backoff and a limit (proposed 3 restarts per 10 minutes), after which the adapter is shown as failed until the person re-enables it.
- **Session close or Sorite exit:** every adapter process tree is stopped (the existing tree containment guarantees this on crash of Sorite as well).

### 5. Authority stays in the core

- The adapter process gets **no core handles** and no direct workspace access. Everything it needs comes through seam operations that the core checks: context through the registered context sources and their sharing policy, edits only as proposals that go through the normal review transaction, tool calls checked against the host's permissions and caller identity (ADR 0053, one identity per adapter).
- **Credentials:** the adapter never reads the credential store. A key the adapter needs is issued for one run by the core, scoped to that adapter's route, never written to the environment, command line or logs, and the adapter is told to treat it as secret. (Alternative under decision D2: the adapter never sees a key at all because the core performs its network calls.)
- **Network:** outbound network policy and endpoint validation stay in the core. Two options are put to the owner (D2): (a) **brokered**: the adapter has no network of its own and asks the core to send each request through the one outbound client (endpoint validation, redaction, cancellation, bounded responses); or (b) **direct with declaration**: the adapter declares its endpoints, the core shows them at consent, and enforcement depends on the platform sandbox (D1). Brokered is recommended because it keeps one enforcement point on every platform.

### 6. Containment is stated honestly

Process separation is **fault isolation, not a sandbox** ([Security model](../architecture/platform/security-model.md#fault-isolation-is-not-sandboxing)). Without an OS sandbox the adapter process has the person's privileges, and consent says so. An OS sandbox per platform (D1) would add security isolation:

| Platform | Candidate mechanism | Notes |
|---|---|---|
| Linux | Landlock (filesystem), seccomp (syscalls), or a namespace sandbox | Kernel support varies; must degrade visibly, never silently |
| macOS | App Sandbox profile for a helper, or the deprecated `sandbox-exec` | Packaging and signing dependent (ADR 0029 gates signing) |
| Windows | AppContainer or a restricted token, inside the existing job object | Needs FFI; would be a new ADR 0064 exception |

Any mechanism that needs `unsafe` FFI requires its own ADR 0064 exception and review. None is part of this proposal's approval.

## Decisions requested from the owner

- **D1 Sandbox:** whether production adapters require an OS sandbox before release, per platform, or may ship as fault-isolated processes with "runs with your permissions" consent (as declared language-server adapters do).
- **D2 Network and credentials:** brokered through the core (recommended) or direct with declared endpoints.
- **D3 First adapters:** first-party adapters only (built from this repository, compiled into a separate host binary) until an external protocol is approved (recommended), or also person-declared executables under Tier 1 manifest rules.
- **D4 External protocol:** remains a separate decision; this host does not need one for first-party adapters.
- **D5 Placement:** implement as a Phase 4 package after P4-033 and alongside P4-036 (sharing supervision and framing), or earlier if a production adapter is needed sooner.

## Alternatives considered

- **Keep adapters in process on threads.** Already rejected for production adapters by ADR 0092 amendment 1: no memory or permission separation, and a stuck thread cannot be reclaimed.
- **One shared host process for all adapters.** Fewer processes, but one adapter's fault or memory growth reaches the others, and per-adapter limits and identity become cooperative.
- **WebAssembly components in process.** Strong isolation without a process per adapter, but it is a runtime choice that belongs to P4-036 and would restrict adapters to WebAssembly targets; it remains an option there.
- **Adopt an external agent protocol as the wire.** Couples the host to a protocol decision the owner has not made; the private seam framing keeps that decision open.

## Consequences

- Production adapters gain fault isolation and reclaimable cancellation; built-in and test adapters can stay in process.
- One process per active adapter costs a runtime baseline each (to be measured, advisory only) and a pipe round trip per operation.
- The seam types must stay serialisable and bounded, which they already are.
- Until this ADR and D1 to D5 are decided, no production external adapter is offered.

## Validation (for the implementation package, once approved)

- A fake adapter binary that floods, stalls, sends oversized and malformed frames, exits mid-run and ignores cancel: the owner thread stays responsive, bounds are enforced before allocation, the process is stopped after the cancel deadline, and the run ends with a visible error.
- Restart limit and backoff; no adapter process while AI is off; every process stopped on session close and when Sorite is killed (all three platforms).
- No credential in the environment, arguments, stderr capture or logs; network attempts refused or brokered per D2.
- Handshake version mismatch refused visibly. No paid API in CI; local fixtures only.
