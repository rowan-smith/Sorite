# 0082: Sorite AI as a bundled first-party extension

- Status: **Accepted** by the owner on 2026-12-19 at the AW-010 checkpoint ([ledger](../roadmap/agentic-workbench-validation.md#aw-010)), including all previously approved decisions and security requirements. Before: accepted in principle (2026-12-12, decisions D1 to D11), proposed (2026-12-12). Implemented in AW-004 and AW-009.
- Date: 2026-12-12
- Builds on [0056](./0056-ai-platform-and-interoperability.md), [0069](./0069-hosting-first-party-executable-providers.md), [0070](./0070-extension-metadata-classification-and-discovery.md), [0071](./0071-first-party-functionality-as-bundled-extensions.md), [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md), [0074](./0074-declarative-extension-settings.md), [0078](./0078-extension-source-layout.md), [0080](./0080-workbench-tab-types-and-generic-surface-contributions.md) and [0081](./0081-conversations-agent-runs-and-execution-authority.md); specification: [Unified agentic workbench, section 7](../architecture/platform/agentic-workbench.md#7-extension-boundary-adr-0082)

## Context

The owner asked to evaluate delivering the user-facing AI functionality as a first-party bundled extension, provisionally "Sorite AI", while generic infrastructure and security stay authoritative outside it, model provider extensions stay independently manageable, no new runtime is introduced, and disabling AI leaves a complete traditional IDE with no AI activity. ADR 0071 already plans each model provider kind as a bundled extension binding `sorite.ai.models` (EM-011). ADR 0078 forbids extension crates from depending on `ide-ai` or `ide-core`.

## Decision

1. **`sorite.ai` is a bundled extension** (category `ai`, provenance bundled, can be disabled, never uninstalled) whose manifest contributes the Sessions view, the Agents view, the conversation tab type, AI commands and context actions, AI settings (ADR 0074) and an agent activity status item.
2. **Compiled-in code stays where it is.** The AI engine stays in `ide-ai`; the AI host, conversation store and agent session subsystem stay in the core; view models in `ide-workbench`; renderers in `apps/desktop`. They are reachable only while `sorite.ai` is enabled and active (ADR 0071 decision 3). Moving code under `/extensions/ai/` waits for public contracts (P4-035) and is not decided here.
3. **Authoritative services stay outside the extension**: access checks, charters and agent sessions, budgets, audit, cleanup, proposals, trust, sharing grants, credentials, process supervision, resource attribution, and every piece of approval chrome (reserved presentation ids).
4. **Model providers stay separate bundled extensions** binding `sorite.ai.models`, each depending on `sorite.ai`, independently enabled and disabled; their credentials survive disable.
5. **One switch.** At EM-011 the existing AI-off setting becomes `sorite.ai`'s enablement (a one-time idempotent migration, like the rainbow brackets setting in ADR 0073). Disabling follows the ADR 0072 disable plan: runs cancelled, agent sessions drained by AG-005 cleanup, contributions unregistered, conversation files kept.
6. **No runtime.** No executable extension runtime, process boundary or protocol is introduced; P4-036 remains the only place that is decided.

## Alternatives considered

- **AI as core features with a setting** (today). Works; leaves AI outside the Extensions view and the disable contract the owner wants for first-party functionality.
- **Move the AI engine into an extension crate now.** Requires public contracts for runs, tools, context sources and the store, and breaks ADR 0078's boundary until they exist; large churn for no behaviour.
- **One extension containing the model providers too.** Simpler manifest; loses independent provider management (owner requirement).

## Consequences

- The Extensions view lists Sorite AI and each model provider; disabling Sorite AI is genuine and measured.
- The functional views can ship before EM-011 as first-party contributions registered by the AI host when AI is enabled, then move under the `sorite.ai` record at EM-011 without changing ids.

## Validation

EM-011 amendment and AW-004: disabled-is-dead tests (no thread, timer, registry entry, cache, file handle or process; no network), dependency tests (provider disable leaves views working; `sorite.ai` disable lists providers), migration tests for the AI-off setting, and AW-013 measurements of start-up, idle memory and typing latency with Sorite AI disabled, enabled-idle and in use.

## Owner decision (2026-12-12)

Accepted in principle with the [agentic workbench plan](../roadmap/agentic-workbench.md#owner-decision-2026-12-12), approved as recommended (decisions D1 to D11). Formal acceptance at the AW-010 checkpoint.
