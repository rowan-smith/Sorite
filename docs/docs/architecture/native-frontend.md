---
title: Native frontend structure
---

# Native frontend structure

:::info[In progress]

The native workbench and editor ([ADR 0044](../adr/0044-native-workbench-and-editor.md)) are being built by the [native frontend migration](../roadmap/native-frontend-migration.md); evidence is in the [validation ledger](../roadmap/native-frontend-validation.md). The WebView workbench ([desktop-web](./desktop-web.md)) stays the production default until the owner approves the switch.

:::

## Crates and dependency direction

```mermaid
flowchart TB
  app[apps/desktop: native application, egui, windowing]
  wb[ide-workbench: toolkit-free model]
  ev[ide-editor-view: layout, scene, input, accessibility text]
  core[ide-core and the crates below it]
  app --> wb
  app --> ev
  wb --> ev
  wb --> core
```

| Crate | Owns | Depends on | Never depends on |
|---|---|---|---|
| `ide-editor-view` | Text layout (Parley), glyph rasterisation and atlas (swash), the scene of rectangles and glyph quads, caret movement, input intents, accessibility lines, a retained software surface | Parley, swash, `unicode-bidi`, `unicode-segmentation` | Any UI toolkit, `ide-core` |
| `ide-workbench` | The core adapter (`doc`: reads the core's document through the view's `Source`, applies intents as core commands), the editing session, the workbench model (docks, menus, focus, popup), the lazily listed file tree, the terminal source | `ide-core`, `ide-vcs`, `ide-editor-view` | Any UI toolkit |
| `apps/desktop` | Windows, toolkit widgets, painting the scene | the two above, `ide-core`, egui | — |

The editor view owns no document. The core stays the only copy of the text, transactions and undo; the view keeps bounded, revision-aware caches only. Everything a host needs that is not drawing lives in `ide-workbench`, so a second toolkit (Slint, the conditional alternative) would reuse it unchanged.

## Where the code came from

Both crates were promoted unchanged in behaviour from the feasibility experiment (`experiments/native-frontend`, now a frozen record) in NF-001. The experiment's Iced, Slint and direct hosts stay there as records and are not product code.

## What is not yet here

As of NF-001 the egui application does not use the editor view yet (NF-003), the workbench model is the experiment's slice model (NF-007 grows it from the core's layout and the WebView's models), and nothing in the native application talks to a preview host (NF-021). See [known limitations](../roadmap/limitations.md#native-workbench-in-progress).
