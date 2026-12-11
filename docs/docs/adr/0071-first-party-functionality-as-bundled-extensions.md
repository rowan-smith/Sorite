# 0071: First-party functionality as bundled extensions

- Status: Accepted by the owner on 2026-12-11 with the amendments below. Before: Proposed (2026-12-11).
- Date: 2026-12-11
- Builds on [0042](./0042-ecosystem-language-crates.md), [0043](./0043-supporting-files-in-the-core.md), [0054](./0054-subsystem-ownership.md), [0055](./0055-extension-platform.md), [0056](./0056-ai-platform-and-interoperability.md), 0065 (accepted; not yet merged into this branch) and [0069](./0069-hosting-first-party-executable-providers.md); plan: [Extension management and modularity](../roadmap/extension-management.md)

## Context

Sorite's language support already ships as bundled format 4 extensions whose providers are compiled in and bound through capability contracts. Other first-party features do not: Git is constructed directly by the session, AI model provider kinds are registered unconditionally, first-party themes are not separately manageable and there is no keymap contribution point. The owner wants specialised functionality, including Sorite's own, to be manageable in the same Extensions view, while shared infrastructure stays in the core and no new process boundaries appear.

## Decision

1. **Core owns infrastructure; extensions provide specialised implementations** through established contracts. Core: text editing and rendering, workspace and projects, indexing and search, language service coordination, VCS, Services and database contracts and infrastructure, theme engine, debugging and testing infrastructure, tasks, terminals, extension management, configuration, security and trust, plus the fallbacks (plain text, supporting files, minimal theme, procedural icons, default keymap).
2. **Bundled extensions are ordinary records** in the one registry and the one view, marked bundled by provenance. They can be disabled, never uninstalled.
3. **Three levels stay distinct.** Compiled in (Cargo feature, build time), enabled (registry), active (activated). A provider compiled into the IDE is only reachable through an active extension's binding.
4. **Moves in this plan:** Git becomes `sorite.git`, binding `sorite.vcs.*`; each AI model provider kind becomes a bundled extension binding a new `sorite.ai.models` contract; first-party theme families and icon packs become individual bundled packs (ADR 0065); keymaps gain a `contributes.keymaps` contribution point and alternative keymaps ship as bundled packs; Docker is `sorite.docker` (DS-007). Provider ids keep working through aliases.
5. **No new process boundary and no runtime.** Bundled providers stay in-process native code; ADR 0069 remains the only interim exception.

## Alternatives considered

- **A separate manager or "features" page for built-ins.** Rejected by the brief; two sources of truth.
- **Move infrastructure into extensions** (for example the VCS registry). Duplicates contracts for every provider and adds boundaries.
- **Make supporting languages extensions.** Removes the plain-text fallback guarantee of ADR 0043.

## Consequences

- Disabling Git, an AI provider kind or a theme family is possible and genuine (ADR 0072).
- A build may still omit ecosystems at compile time; the view shows only what the build contains.
- Every bundled extension needs an accurate manifest, which CI validates like user manifests.

## Validation

EM-009 (Git), EM-010 (themes, icon packs, keymaps), EM-011 (AI provider kinds, toolchain probes, debug and test bindings); each with a "disabled is dead" test (ADR 0072).

## Owner decisions (2026-12-11)

Accepted with decisions D1 to D9 of the plan. First-party extensions take part in the same management, activation and deactivation mechanisms as third-party extensions wherever applicable. Approval does not select or require an executable extension runtime; Stage D stays conditional on the separate P4-036 decision.

Amendment after NF-013 (owner request 2026-12-11): rainbow brackets move into the bundled extension `sorite.rainbow-brackets` and rainbow indentation guides are introduced as `sorite.rainbow-indents`, both on the compiled-in first-party contribution model through the decoration provider contract of ADR 0073 (accepted with clarifications; both disabled by default). Generic bracket matching and ordinary indentation guides stay shared editor infrastructure.
