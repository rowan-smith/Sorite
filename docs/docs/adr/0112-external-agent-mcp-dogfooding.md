# 0112: External-agent MCP dogfooding through the existing agent architecture

- Status: Accepted (2026-12-24) as a bounded, development-only pilot within its documented implementation limitations; no production MCP exposure, public protocol or expanded execution authority.
- Date: 2026-12-24
- Builds on [0056](./0056-ai-platform-and-interoperability.md), [0053](./0053-caller-identity-and-access-classes.md), [0076](./0076-bounded-agent-sessions.md), [0081](./0081-conversations-agent-runs-and-execution-authority.md), [0082](./0082-sorite-ai-bundled-extension.md), [0092](./0092-ai-adapter-isolation-and-workflows.md), [0093](./0093-out-of-process-ai-adapter-host.md), [0102](./0102-agent-process-containment.md). Specification: [external-agent dogfooding](../architecture/platform/external-agent-dogfooding.md).

## Context

The owner requests Claude dogfooding through an optional MCP interface using Sorite's existing AI integration. The external-agent seam exists but has synthetic evidence only; the AG and AW implementations now supply stronger charter and lifecycle checks. A second automation registry or user-equivalent command bridge would duplicate maintenance and undermine the accepted boundary.

## Decision proposed for the pilot

Use a first-party development-only MCP stdio adapter outside the core, translating to the existing external-agent seam and host-owned run/session, tool registry, schemas, access check, charter, proposals, evidence, audit and lifecycle. Inspect and close parity gaps before real calls. Reuse private bounded process transport; no network listener, normal user session attachment, general command dispatch, UI approval automation or duplicated intelligence. Reuse native view observations only through narrowly classified, authorised capabilities. Prefer existing tool results; CLI fallback uses the identical path. Validate actual Claude registration and protocol/version support rather than assuming it. No Sorite model provider needed for external inference; enablement and platform gates remain. Development pilot explicitly enabled in isolated fixture profile, with ordinary host approvals; disabled by default, absent from standard product distribution. Verify real transport and cleanup, and record exact evidence and residual risks for owner review.

## Alternatives considered

- New automation API or MCP tool registry: rejected; duplicates capabilities, access and lifecycle.
- Route through the human frontend command dispatcher: rejected; confused-deputy and approval-bypass risk.
- Reuse only the headless corpus: retains valuable independent tests but misses real interactive integration; keep it alongside pilot.
- General production external adapter host: deferred under ADR 0093, not selected by this pilot.

## Consequences and validation

P4-034A implements the minimal dev-only slice and reports owner review of actual transport, authority and client support. Existing production restrictions and separate gates remain. Schema/dispatch parity, hostile client inputs, scoped permissions, cancellation, disable, isolation and whole-tree overhead are tested as specified. No protocol dependency in shared core or new unsafe boundary without separate approval. If blocked, retain the safe seam and document the exact blocker and fallback. ADR 0093 remains proposed; neither this pilot nor MCP's existence establishes production readiness.

## Implementation decisions and measurements (P4-034A)

The pilot was returned for owner review and accepted (see Owner decision below). Recorded in the [specification](../architecture/platform/external-agent-dogfooding.md#p4-034a-implementation) and the [Phase 4 ledger](../roadmap/phase-4-validation.md#p4-034a).

- **Boundary.** A separate dev-only process (`sorite-dev-mcp`, `serde_json` only) plus a cargo-feature bridge in the desktop app (`dev-agent-bridge`, off by default and absent from default builds). No MCP code or dependency in `ide-core` or `ide-ai`. Private inherited pipes; no listener. No new unsafe code.
- **One path.** External calls go through `call_capability`, the same `ToolSession` and handlers as internal agents; the tool list is projected from the registry. Parity is tested (`the_catalogue_is_the_registrys_query_tools_and_calls_reach_the_same_handlers`).
- **Closed gaps found by the seam audit and dogfooding:** external runs ignored the AI setting; default sharing let an external agent read without the operator's explicit grant (now refused); external runs held no writer ownership and showed nowhere in the Agents window; a run waiting on its agent was polled every 50 ms, costing 44% of a CPU on a software-rendered window (now woken by the adapter thread, 0.1%); a run ending at its limit told the client only that it ended (the reason is now relayed); `diagnostics` answered "No problems." for a file no language server had checked.
- **Not changed.** External agents stay capped at the built-in agent's limits (24 tool calls, 10 minutes a run). Raising that for dogfooding would widen authority and needs a separate decision.
- **Claude.** Claude Code 2.1.357 registered the server (`claude mcp add --scope local`), reported it connected, discovered it over MCP 2026-07-28 and listed its 12 tools. A model session could not run in this container (Claude Code is not signed in there), so tool calls ran through the CLI fallback on the same dispatch.
- **Cost (release build, Linux VM, Xvfb, llvmpipe).** Adapter 1.2 MiB PSS and 4 threads; the bridge adds 2 threads to Sorite and no measurable PSS (169.8 vs 168.6 MiB, within run-to-run spread); idle CPU 0.1% with a run open; first tool list 75 ms after connecting; `read_range` 15 ms median (p95 40 ms), `search_text` 16 ms median; Sorite exits 66 ms after disconnect and the temporary folder is removed. Advisory figures.

## Owner decision (2026-12-24) {#owner-decision}

The owner (Rowan, 2026-12-24 07:58Z) **accepted the bounded development-only pilot and this ADR** within the documented implementation limitations.

- **Evidence.** Claude-driven MCP tool execution remains unverified. The handshake and the same-dispatch CLI execution are accepted as preliminary interoperability evidence. Dogfooding continues through the CLI fallback until a properly authenticated Claude session can use MCP directly.
- **Shared open-for-analysis capability (approved).** It reuses the existing document, language-service and semantic-readiness architecture. Internal and external agents acquire bounded analysis leases without opening visible editor tabs. Workspace trust, sharing permissions and execution restrictions are preserved, and existing language-server instances are reused. Leases support cancellation, expiry and resource reclamation. There is no AI-specific document store or semantic backend. Queued as P4-034B.
- **Development-session operation limits.** Evaluate configurable, bounded limits for development sessions, so that realistic dogfooding is not needlessly restricted by the current 24-call cap. Hard ceilings, deadlines, cancellation and resource budgets stay (P4-034B).
- **Still gated.** Production MCP exposure and expanded execution authority remain separately gated.
