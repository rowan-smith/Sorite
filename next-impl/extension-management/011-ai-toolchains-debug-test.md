# EM-011 — AI provider kinds, toolchain probes, debug and test bindings

**Task identifier:** EM-011. **Queue:** extension management, Stage B. **Priority:** P2.

## Objective

Bring the remaining bypasses under the registry.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-008.

## Existing implementation to inspect or reuse

- ide-ai providers.rs, agents.rs (existing); tool_discovery.rs (existing); debug and testing contracts (existing)

## Functional requirements

- New contract `sorite.ai.models` 1.0; each built-in model provider kind is a bundled extension (category ai); credentials stay in the credential store and survive disable.
- Toolchain probes of an ecosystem run only while an extension binding that ecosystem's toolchain role is enabled (per the EM-001 finding).
- Debug adapter and test framework providers are visible as contributions of their language extensions, with categories debuggers and testing.

## Architectural and integration requirements

- No AI provider protocol is chosen (ADR 0056); no runtime.
- Reuse the one registry, manifest model, contribution contracts and lifecycle; no second extension manager.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Trust, provenance and grants are derived by the Rust host, never from self-declared manifest data or a frontend.
- Workspace trust and per-root permissions are unchanged; disabling never revokes grants or deletes configuration.
- No extension code runs (ADR 0055); untrusted manifest input is size-, depth- and count-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No executable extension runtime; no marketplace, signing, registry or remote catalogue; no new process boundary.

## Required automated and manual tests

- Disabled-is-dead tests for an AI kind and a language's probes; AI settings preserved across disable.

## Measurable acceptance criteria

- No network or process activity from a disabled AI kind or ecosystem.

## Required documentation and ADR updates

- ai.md, toolchains.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(011): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). Disabling AI (or the AI provider kind an agent run uses) ends every agent session through AG-005 cleanup and leaves no agent subsystem, registry entry, thread or timer (the AI-disabled guarantee). Debug and test bindings stay person-owned; agent access to them is decided by ADR 0077 at AG-006 and AG-012, not here.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Adds the bundled extension `sorite.ai` (category `ai`; ADR 0082): it takes over, with unchanged ids, the Sessions view, Agents view, conversation tab type, AI commands, context actions, settings and status item that AW-004 registered through the AI host. The existing AI-off setting becomes `sorite.ai`'s enablement through a one-time idempotent migration. Each model provider extension declares a dependency on `sorite.ai`, and stays independently enabled and disabled. Disabled-is-dead tests also cover the conversation store (closed, files kept), the run set (empty) and the contributed views and tab type (unregistered; open conversation tabs become inert placeholders).

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **SQL acceptance:** bind the bundled artifact providers, `sorite.sql/plan` included, to their extension's enablement (the gap recorded in the extension-management audit). Add a test that a saved plan is not inspected while `sorite.sql` is disabled and is inspected again once re-enabled.
