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

## Long lines

A line of up to 4,096 bytes is laid out whole. A longer line is laid out in pieces of about 2,048 bytes, and only the pieces in view are laid out. Each piece must look and behave as part of the unbroken line (NF-002):

- **Shaping with context.** A piece is shaped with 32 bytes of the line on each side and keeps only its own clusters. A ligature or joined letter across a border is shaped as in the whole line, and belongs to the piece where it starts.
- **Direction.** The line's direction follows the Unicode paragraph rule over the whole line (its first strong character outside isolates). A scan stops there and is cached per revision. Before each piece come the direction controls open at that point (embeddings, overrides, isolates; an isolate opened by U+2068 decided by its own content). They are followed by stand-ins: characters of the same bidi class standing for the context the bidi algorithm needs. That context is the open brackets and the directions they enclose, plus the last strong character and number per level. After the piece come stand-ins for what follows: controls, brackets, and the first strong characters after each. The scan state is kept every piece's length, so the scan to any point is at most a piece long once the line has been seen.
- **Borders without wrap** are grapheme boundaries next to a character at the paragraph's level, from fixed 256-byte blocks analysed with the same context. No reordered run is split, so pieces are placed side by side (right to left in a right-to-left line).
- **Borders with wrap** are row starts. A piece reads 1.5 pieces and keeps the rows that start up to one piece in. The next piece starts where its last row ended, so rows run on across borders and the row count is stable once laid out. Pieces are laid out in order from the line start, so the cost of reaching a point is proportional to its distance. Estimated rows are replaced by measured ones under a scroll anchor, so the view does not jump.
- **Bounds:** copies per piece are fixed (context 32 bytes; a wrapped piece reads 1.5 pieces, or more up to 16,384 bytes for one very long row). Scans lend the text through `Source::scan` without copying: once per revision for direction, then at most a piece each. Lookahead stops at 65,536 bytes or 1,024 stand-ins. A reordered run longer than 16,384 bytes is cut. At most 63 open brackets per level and embedding depth 125, as in UAX #9. Caches are bounded: 256 lines of scan state, 4,096 border blocks, and the layout cache.

Tests compare pieces with the unbroken line: `crates/ide-editor-view/tests/text_correctness.rs`. Limits and the open defect: [validation ledger, NF-002](../roadmap/native-frontend-validation.md#nf-002-editor-view-text-correctness).

## What is not yet here

As of NF-001 the egui application does not use the editor view yet (NF-003), the workbench model is the experiment's slice model (NF-007 grows it from the core's layout and the WebView's models), and nothing in the native application talks to a preview host (NF-021). See [known limitations](../roadmap/limitations.md#native-workbench-in-progress).
