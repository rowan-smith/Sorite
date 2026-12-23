# P5-010 — Languages and SDKs, extensions, themes and run configuration sections

**Task identifier:** P5-010. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Integrate toolchain, extension, theme and run-configuration management into the hub using the existing services and permission flows.

## Relevant architectural context

Phase 5 spec 7; owner brief on a unified, language-neutral toolchain interface.

## Dependencies and prerequisites

P5-009; Phase 3 013D; P4-035, P4-037.

## Existing implementation to inspect or reuse

Development Environment view; extension management and diagnostics; run configuration editor.

## Functional requirements

- Languages and SDKs: the toolchain summary per project and ecosystem with select, override, install, update, repair, remove and rediscover, in one layout for all ecosystems.
- Extensions: installed list, enable and disable, permissions, diagnostics, install from file.
- Themes: list, preview, apply.
- Run Configurations: the existing editor in the hub with the toolbar selector linked.
- AI and Models, Terminal, Performance (resource budgets and service policies) and Privacy and Trust sections bound to their real settings.

## Architectural and integration requirements

- No ecosystem-specific pages.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No marketplace.

## Required automated and manual tests

- Workflow tests for each section against real services and the local install fixture.

## Measurable acceptance criteria

- Installing a tool, enabling an extension and editing a run configuration all work from the hub with the same confirmations as before.

## Required documentation and ADR updates

- guides/setup-and-capabilities.md.

## Known risks and limitations

- Long lists; virtualised.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-010 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(010): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: language, toolchain, extension, theme and run-configuration pages (NF-022, NF-023, Phase 3 018, P4-035, P4-037). Remaining here: consistency across contributed pages and gaps found on the corpus.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. **Appearance page** on P5-003's harness: selectors per slot with live previews of real views, bundles, install, remove, enable and disable through extension management, icon size, density and high contrast, restore defaults, each pack's attribution and licence, and diagnostics of incomplete or degraded packs. **Importer** (`sorite pack import`): converts a VS Code file icon theme into an ordinary validated format 5 package per the specification, section 11, preserving parent-qualified names, compound extensions, expanded folders and light and high-contrast variants; reports every unsupported or lossy conversion with a coverage count and never claims full compatibility otherwise; records source, licence and attribution; marks the result as imported for personal use, never redistributed. Add this page's golden scenes.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

Polish existing Development Environment and analyser settings into common feature ownership controls (Auto, Prefer external, Native-only where supported, Off for optional features) with per-provider advanced validated config, requested/applied/verified status, dependency warnings, preview/reset, scope and restart indications. Present interpreter/SDK/toolchain selector with real version, implementation, env/manager, origin/path, architecture and health. Python versions and Conda/uv/Poetry/venv/pyenv selection; equivalent other language contexts. Use existing contracts, permission flows, persistence and accessibility; no new runtime manager or unverified resource promises. See /docs/docs/architecture/adaptive-hybrid-intelligence.md.

## Amendment 2026-12-23: optional tooling and launched application monitor

Polish shared discovery-first tool management: installed vs managed vs missing/optional, version/ABI/OS compatibility and source, project versus service runtime, review/skip download plans, offline use, update/pin/repair/remove, usage/lease-safe cleanup. Minimal distribution policy and verified language-version fallback surfaced honestly. Use existing toolchain and consent mechanisms; no background downloads or global PATH changes.
