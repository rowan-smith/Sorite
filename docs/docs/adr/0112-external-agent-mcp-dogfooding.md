# 0112: External-agent MCP dogfooding through the existing agent architecture

- Status: Proposed implementation decision (owner-requested bounded development pilot, 2026-12-24); no production adapter-host or public protocol approval.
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
