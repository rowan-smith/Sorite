# P4E-011 — Sorite Observability (`sorite.observability`)

**Task identifier:** P4E-011. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Observability", supplied by the owner on 2026-12-19 03:33 UTC in the thread "Plan first-party extensions phase". Everything marked *Proposed* is the planner's.

## Objective

An integrated runtime investigation environment for logs, traces and exceptions from the services a developer runs locally, particularly powerful alongside the Docker extension, the debugger and API Studio.

## Extension identity

- Id: `sorite.observability`. Display name: Sorite Observability. Category (ADR 0070): *Proposed* a run or tools category. Directory (ADR 0078): `/extensions/run/observability/` (*Proposed*).
- Default enablement: *Proposed* enabled with **no collection configured**; collection starts only when the person configures a source. Workspace enablement: yes.
- Activation: lazy, on opening the Observability view, a log file, or a configured source starting.

## Owner requirements

- Structured JSON log viewer.
- Log filtering, grouping and search.
- OpenTelemetry trace exploration.
- Request correlation.
- Stack trace navigation.
- Exception grouping.
- Correlation with debugger sessions.
- Local service and container log aggregation.
- **Collection explicitly configured, resource-bounded and disabled when unused** (owner).

## Relevant architectural context (reuse, never duplicate)

- Docker services (DS queue, DS-009 container logs): container logs come from the DS provider, never a second Docker client.
- Run configurations and the Run window (ADR 0063) already capture process output; the extension reads that output through a host contract rather than spawning processes again.
- Debugger (ADR 0066) sessions: correlate log lines and spans with stop events, threads and time.
- API Studio (P4E-003): correlate a sent request with the logs and trace it produced (trace context headers).
- Terminal output link detection and stack-trace navigation already exist for some languages; reuse the parsers.
- Listening sockets are new for Sorite: an OTLP receiver needs the same rules ADR 0066 set for debugging (loopback-only binding).

## Functional requirements

- **Sources (explicitly configured):** log files (tail with rotation), run configuration output, container logs (via DS), and an **OTLP receiver** for traces and logs (gRPC and HTTP), loopback only, off until enabled per workspace. *Proposed* later: reading Jaeger or Zipkin exports from files.
- **Log viewer:** JSON lines and common structured formats (logfmt, Serilog compact, Bunyan or Pino, ECS), plus plain text with patterns; columns from fields; filtering by level, field values and time range; free-text and field search; grouping by field (service, logger, trace id); live tail with pause.
- **Traces:** trace list and waterfall view of spans with attributes, events and status; service map for the trace (*Proposed*); links from spans to logs with the same trace and span id.
- **Request correlation:** follow a trace or correlation id across services, logs and spans; from an API Studio exchange to its trace.
- **Stack traces:** parse .NET, Java, Python, JavaScript, Rust panics and C++ backtraces in log entries and exceptions; navigate to workspace source; map to the right project.
- **Exception grouping:** group identical exceptions by type and normalised stack, with counts, first and last seen, and example entries.
- **Debugger correlation:** while debugging, show log lines and spans emitted around a breakpoint stop; from a log line, set a breakpoint at its source location (*Proposed*).
- **Aggregation:** one timeline across selected local services and containers.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Process output and container logs through host contracts (run subsystem, DS provider). OTLP decoding library reviewed in dependencies.md.
- Native views on the unified UI components; settings declared (ADR 0074).

## Performance and resource requirements

- Every source has a bounded in-memory ring buffer (size and age), with optional bounded on-disk spill in the user cache (*Proposed*); overload drops the oldest entries and says so.
- Nothing collects, tails or listens unless configured and the view or a session needs it; stopping sources and closing the view releases buffers; disabled means the receiver is closed and buffers freed.
- Parsing and indexing off the UI and session owner threads; search bounded and cancellable.

## Security and data-integrity requirements

- OTLP receiver binds to loopback only, on a configured port, with the listening state visible; never exposed to the network.
- Logs can contain secrets and personal data: kept locally, never sent to AI or external services without an explicit choice; masked patterns configurable; exports to a picked path with a disclosure.
- Container log access follows DS permissions; remote sources wait for P4-039.

## Exclusions and scope boundaries

- No hosted observability backend, no metrics dashboards in the first delivery (*Proposed* later), no remote or production log collection, no agents installed in services.

## Required automated and manual tests

- Activation, disable-is-dead (receiver closed, tails stopped, buffers freed), workspace enablement, settings round trip.
- Fixture logs in each format; rotation; buffer overflow behaviour reported; search and grouping.
- OTLP fixture traces from an instrumented sample service in the docs example workspaces; trace-to-log correlation.
- Stack trace parsing per language with navigation; exception grouping fixtures.
- Debugger correlation on the Rust and .NET examples; API Studio request-to-trace correlation.

## Measurable acceptance criteria

- With no source configured: no listeners, tails, timers or buffers.
- A local multi-service fixture shows one correlated timeline of logs and traces for a request.
- Memory stays within the configured buffer bounds under a high-volume log fixture (advisory measurement recorded).

## Required documentation and ADR updates

- Product guide "Observability" with real screenshots, light and dark.
- Proposed ADR (next free number) for local listeners (OTLP receiver) and log buffering bounds.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- OTLP receiver in the first delivery (it is Sorite's first general listening socket outside debugging).
- On-disk spill of logs, and retention.
