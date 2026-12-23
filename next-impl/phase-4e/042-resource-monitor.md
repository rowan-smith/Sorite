# P4E-042 — Sorite Resource Monitor Plus (`sorite.resource-monitor`)

**Task identifier:** P4E-042. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** Sorite project conversation, 2026-12-19: owner asked to spec and add all editor-enhancement, project-tooling and framework-productivity candidates following the colour gutter, debug timings, gitignore, Minecraft and React discussion. Detailed implementation choices below are *Proposed*, subject to owner review.

## Objective

Detailed developer process, CPU/RAM, socket and port diagnostics, integrated with the existing Sorite workbench and intelligence.

## Extension identity

- Id: `sorite.resource-monitor`; display name: Sorite Resource Monitor Plus; category: `productivity` (proposed). Proposed directory: `/extensions/productivity/resource-monitor/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Resources view opened or explicit port query. No automatic external execution, connection or collection.

## Owner requirements

Detailed developer process, CPU/RAM, socket and port diagnostics. The owner approved recording these ideas in P4E; this is planning only. The detailed scope, proposed provider ordering and open decisions do not authorise early execution.

## Relevant architectural context

Approved extension platform and registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078), unified native UI, appearance roles (ADR 0065), credentials and AI isolation (ADRs 0091/0092). Decorations through existing `sorite.decorations` with revision-aware ranges and shared budgets. Use host-mediated contributions and capability negotiation.

## Dependencies and prerequisites

P4E-001; Phase 3 030; P4H-010; EM-015; P4-010; DS shared services. Confirm delivery against code and ledgers; optional integrations must not force activation or direct crate dependencies. Existing gates remain in force.

## Existing implementation to inspect or reuse

Inspect the named prerequisites, existing native presentation/document/command services, and current extension registry. Reuse the authoritative feature and state owner rather than implementing another backend. 

## Functional requirements (*Proposed*)

- Extend existing resource-monitor view/contracts, not a new sampler; expose owned process tree CPU, memory (RSS/PSS where available, explain differences), thread/handle counts, service attribution and active development sockets/ports where OS permits. Separate shared/unknown from exclusive cost.
- Search ports, resolve PID/process identity and corresponding run config/container/workspace only when known; optional bounded history and comparisons; distinguish unrelated host processes, require explicit scope for broad host enumeration.
- User-approved stop/restart through lifecycle owners for owned workloads only; no arbitrary process killing, privileged escalation or automatic cleanup. Read-only diagnostics for external processes.
- Sample only when visible/explicit capture, bounded history, adaptive rate and stop extension-specific subscriptions on disable; preserve foundational P4H accounting and other consumers.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, decorations, settings, providers as applicable | `sorite.resource-monitor.*` | Register only required contributions through host contracts; final identifiers follow existing conventions. Use existing editor, project wizard, tool window or editor tab as appropriate; no duplicate navigation rail. |

## Architectural and integration requirements

- Bundled compiled-in pattern, format 5 manifest, composition-root registration. No new executable runtime, no dependency on ide-core or another extension (ADR 0078 boundary test). For existing declarative extensions preserve the smallest viable implementation rather than requiring a new crate unnecessarily.
- Manifest settings, theme/icon roles, accessible native controls and single command/document/undo path. Reuse existing shared caches, lifecycle, registries and providers; record smallest required contract change and seek review before dependents consume it.
- Optional integration must degrade honestly when unavailable or disabled. Preserve core functionality and existing user data on extension disable.

## Performance and resource requirements

- Disabled: no exclusive registrations, processes, watchers, timers, tasks or caches. Enabled but unused: no active work or polling. Reuse existing shared work, lazy activation and viewport/revision-aware updates.
- Heavy work off UI/session owner threads; cancellable operations; explicit limits and overload behaviour for all queues, caches, inputs, outputs and streams. Honour large-document mode and shared decoration budget.
- Measure disabled/enabled startup, binary size, process-tree memory/CPU, interaction/activation and resource reclamation against Phase 4H baseline; include instrumentation overhead when relevant. Advisory, never CI gate; deterministic resource-safety tests may gate.

## Security and data-integrity requirements

Host-enforced workspace trust, root permissions, explicit network/execution consent, credential service and AI-off isolation. Bound size/depth/time and retention of untrusted input. No automatic installs, remote mutations, uploads or agent-driven external effects. Reviewed writes, revision checks and rollback/undo where applicable; no secrets in ordinary settings/logs/AI. Treat executable config, plugins and preview code as untrusted.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64. Publish actual provider and OS evidence; unsupported features labelled; physical/owner checks recorded in FINAL-000.

## Exclusions and scope boundaries

No duplicate core/language engine, new runtime, general-purpose remote development or automatic external execution. Unsupported operations fail closed. Advanced provider coverage staged with explicit owner deferral if needed.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, native light/dark and accessibility.
- OS-specific fake/real fixtures, PID reuse, unavailable permissions/metrics, shared attribution, owned stop validation, idle CPU and cleanup; compare with OS metrics and label unavailable.

## Measurable acceptance criteria

- Feature-specific tests above pass with requirement-to-evidence trace and honest limitations; actual provider capabilities verified rather than assumed.
- Existing functionality and state preserved; no exclusive resource survives disable. Boundary test passes; resource measurements and unsupported capabilities recorded.
- Screenshots demonstrate populated native feature, accessible alternative where applicable and error/unsupported states.

## Required documentation and ADR updates

- Product guide with real light/dark native screenshots, workflows, settings, shortcuts and limits, per product-documentation.md.
- Phase 4E validation ledger and roadmap status; compatibility matrices and proposed ADRs for significant contract/provider/security choices.
- Follow queue README checks and commit protocol; do not begin before Phase 4E is authorised.

## Open owner decisions

Enabled; whether bind existing view as enhancement or distinct capability, sampler limits and host enumeration permissions.

## Amendment 2026-12-23: optional tooling and launched application monitor

P4-037A now owns foundational Application Monitor, live run CPU/memory/history, redacted launch environment and profiler hooks. Reconcile existing functionality before enhancements: reuse one sampler, owner identity, histories, leases, platform metric semantics, safe redaction and Profiler views. Add only optional advanced diagnostics/port search/comparisons within existing approved scope; no duplicate sampler, ownership registry, arbitrary environment scrape or attach authority.
