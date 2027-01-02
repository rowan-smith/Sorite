# P4E-031 — Sorite React Explorer (`sorite.react`)

**Task identifier:** P4E-031. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** Sorite project conversation, 2026-12-19: owner asked to spec and add all editor-enhancement, project-tooling and framework-productivity candidates following the colour gutter, debug timings, gitignore, Minecraft and React discussion. Detailed implementation choices below are *Proposed*, subject to owner review.

> **State (2027-01-02):** the static part is done: components, props, hooks, contexts, routes, stories, references and the diagram, with the shared contract (ADR 0128). Left: the preview and the runtime inspector, which run code of the project and wait for the owner. See the ledger, `#p4e-031-left`.

## Objective

Component explorer, isolated preview and runtime render inspector, integrated with the existing Sorite workbench and intelligence.

## Extension identity

- Id: `sorite.react`; display name: Sorite React Explorer; category: `frameworks` (proposed). Proposed directory: `/extensions/frameworks/react/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Relevant component view or explicitly launched preview/inspection. No automatic external execution, connection or collection.

## Owner requirements

Component explorer, isolated preview and runtime render inspector. The owner approved recording these ideas in P4E; this is planning only. The detailed scope, proposed provider ordering and open decisions do not authorise early execution.

## Relevant architectural context

Approved extension platform and registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078), unified native UI, appearance roles (ADR 0065), credentials and AI isolation (ADRs 0091/0092). Decorations through existing `sorite.decorations` with revision-aware ranges and shared budgets. Use host-mediated contributions and capability negotiation.

## Dependencies and prerequisites

P4E-001; P4-021/023/025/026; P4E-039 scaffolding; optional P4E-002/044/046. Confirm delivery against code and ledgers; optional integrations must not force activation or direct crate dependencies. Existing gates remain in force.

## Existing implementation to inspect or reuse

Inspect the named prerequisites, existing native presentation/document/command services, and current extension registry. Reuse the authoritative feature and state owner rather than implementing another backend. 

## Functional requirements (*Proposed*)

- Static component/usage tree, props/types, hooks, context, routes, references and dependency relationships from TypeScript/framework provider. Handle aliases, HOCs, lazy/conditional components with evidence and incomplete labels; navigate source/definitions and Storybook stories.
- Component preview with user-supplied editable props, fixtures, viewport/theme controls and error boundary; reuse existing preview host and approved Storybook/dev tooling. Run app code only after explicit execution approval, isolated owned process and reviewed loopback origin; no automatic install or remote exposure.
- Runtime Inspector / Render Inspector: actual committed component tree, props/state/context only via supported runtime tooling; render/commit counts and timings, profiler snapshots and supported rerender reasons. Distinguish static tree vs observed instance, development StrictMode and instrumentation overhead; no fabricated exact causal claims, no state mutation by default.
- Preview/runtime data opt-in; sensitive props redacted, no secret forwarding or arbitrary JS bridge. Stop owned preview on disable; never stop externally owned browser/server. Use same runtime/graph contracts, not duplicate TS engine.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, decorations, settings, providers as applicable | `sorite.react.*` | Register only required contributions through host contracts; final identifiers follow existing conventions. Use existing editor, project wizard, tool window or editor tab as appropriate; no duplicate navigation rail. |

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
- Static component/props/navigation fixtures, conditional/HOC/alias cases, Storybook fixtures, malicious app/preview messages, runtime-vs-static tree, profiling semantics, stale builds, disabled extension cleanup. Preview cannot execute before consent.

## Measurable acceptance criteria

- Feature-specific tests above pass with requirement-to-evidence trace and honest limitations; actual provider capabilities verified rather than assumed.
- Existing functionality and state preserved; no exclusive resource survives disable. Boundary test passes; resource measurements and unsupported capabilities recorded.
- Screenshots demonstrate populated native feature, accessible alternative where applicable and error/unsupported states.

## Required documentation and ADR updates

- Product guide with real light/dark native screenshots, workflows, settings, shortcuts and limits, per product-documentation.md.
- Phase 4E validation ledger and roadmap status; compatibility matrices and proposed ADRs for significant contract/provider/security choices.
- Follow queue README checks and commit protocol; do not begin before Phase 4E is authorised.

## Open owner decisions

Enabled; supported React/Storybook versions, preview isolation and runtime bridge choice; owner review before executable preview/runtime slice.

**Proposed checkpoint:** review shared contracts and/or execution/security evidence with owner before dependent slices proceed; confirm at P4E-001.

## Integration amendment — shared component exploration (2026-12-19)

Owner selected Angular, Vue and Blazor explorers (P4E-066–068). *Proposed:* establish smallest neutral component/preview presentation contract as part of this package's initial slice, with static/observed provenance, typed props, source locations and explicit preview lifecycle. React remains provider-specific; other frameworks contribute through their language providers and consume common host presentation/preview infrastructure. No direct extension dependencies, no automatic launch and no mandatory React activation for other frameworks. Review contract before dependents use it. Existing preview/security gates unchanged.
