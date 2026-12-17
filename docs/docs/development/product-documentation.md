---
title: Phase-end product documentation
---

# Phase-end product documentation

Every phase (3, 4, 4H, 5 and later) ends with user documentation for what it delivered. A phase is not accepted until its features are documented the way this page describes and its acceptance trace says so. This is a standing owner requirement (2026-12-17). Validation ledgers, ADRs and acceptance traces record evidence; they do not count as product documentation.

:::info[Who does it]

The thread that leads a phase's acceptance owns its documentation pass. A thread that delivers a feature writes or updates that feature's page in the same change, so the phase-end pass checks and completes rather than starts from nothing.

:::

## What each user-facing feature needs

| Topic | Answer |
|---|---|
| What and why | What the feature does, and when a developer would use it |
| Where | How to reach it in the native workbench: menu, command palette name, activity bar, panel |
| How | Numbered steps for the common tasks |
| Shortcuts | Default key bindings, from the key binding registry |
| Configuration | Settings with their defaults, and where they are set |
| Examples | Small, runnable, from the example workspaces |
| Support | Languages and platforms it works with |
| Limits | Prerequisites (tools the user installs, trust), known limitations, and unsupported cases |
| Screenshots | Real screenshots of the native app (below) |

Mark planned and unimplemented features as such. Never describe a feature as working on a platform where it has not been verified.

## Screenshots

- Taken from the **native application**, never mocked or edited to show something it does not do.
- Produced by the existing screenshot infrastructure (the native app's headless harness rendering offscreen), from **reproducible example workspaces** checked into the repository, so they can be regenerated after a UI change.
- Show populated states: open files, real diagnostics, a stopped debugger, test results.
- Light and dark theme where the difference matters; annotate (numbered callouts) where it helps.
- Stored under `docs/static/img/` in a folder per feature, with descriptive alt text on every image.

## Organisation

Organise by developer workflow, not by implementation:

```mermaid
flowchart LR
  A[Getting started] --> B[Feature guides]
  B --> C[Language guides]
  C --> D[Customisation]
  D --> E[Troubleshooting]
  E --> F[Engineering docs]
```

1. **Getting started:** install, first folder, trust, first build and run.
2. **Feature guides:** editor, search, run and debug, tests, version control, AI, and the rest.
3. **Language guides:** one page per ecosystem: what works, what to install, examples.
4. **Customisation:** settings, themes and icon packs, key bindings, extensions.
5. **Troubleshooting:** symptoms, causes and fixes.
6. **Engineering docs:** architecture, ADRs, roadmap, testing, development.

## Checks before acceptance

- The docs site builds, with no broken links or anchors.
- Every screenshot file is referenced, and every reference resolves.
- Commands, settings keys, shortcuts and examples are checked against the code (registries, settings catalogue) or by running them.
- The phase's acceptance trace has a **Documentation** row listing the pages written or updated and how they were verified.

The Phase 3 pass is retrospective: it covers Phases 1 to 3, including the native workbench.
