# 0013: Bounded transports for language servers and AI

- Status: Proposed (implemented in Phase 2, task 004)
- Date: 2026-12-05

## Context

The LSP client used unbounded channels in both directions and an unbounded pending-request map, and `poll` drained every event in one frame. The `lsp-server` reader trusts `Content-Length`. AI jobs used an unbounded channel, and the SSE reader read lines of any length. One misbehaving server or provider could exhaust memory or freeze the UI.

## Decision

- A shared, dependency-free **framing module** in `ide-process` bounds header bytes, header count and body size before allocating, and rejects duplicate, invalid or truncated frames. A framing error closes the connection.
- **Every queue has a limit** with an explicit default (`TransportLimits`, `ResourcePolicy`, `AiLimits`). Inbound queues apply back-pressure per server. Outbound overflow **restarts and resynchronises** the server rather than dropping an edit.
- The manager polls servers **round-robin with a count and time budget** and requests a repaint when work remains.
- Lifecycle control stays **out of band** through the process supervisor. The AI outcome is kept in a separate slot, so a full queue never hides it.

## Alternatives considered

- **Dropping events when full:** loses document sync or diagnostics silently.
- **Unbounded queues with monitoring:** detects the problem only after memory is gone.
- **A third-party framing crate:** none audited for these limits; the format is small.

## Consequences

- A flooding server slows only itself, and the UI frame cost of `poll` is bounded.
- A server that stops reading is restarted, which costs a re-initialisation.
- Limits are functional safety bounds, not performance gates.

## Validation

Fake-server tests for malformed and oversized frames, floods, full outbound queues, timeouts and unknown IDs; local-HTTP tests for long SSE lines and endless streams; AI slow-consumer and cancellation tests. See [Phase 2 validation](../roadmap/phase-2-validation.md#004-bounded-lsp-and-ai-transport).
