---
title: Native frontend structure
---

# Native frontend structure

:::info[In progress]

The native workbench and editor ([ADR 0044](../adr/0044-native-workbench-and-editor.md)) are being built by the [native frontend migration](../roadmap/native-frontend-migration.md); evidence is in the [validation ledger](../roadmap/native-frontend-validation.md). Since 2026-12-17 the native workbench is Sorite's default desktop IDE; the WebView workbench ([desktop-web](./desktop-web.md)) is the foundation for the browser and cloud IDE ([ADR 0029 amendment](../adr/0029-frontend-roles-after-phase-2-5h.md#amendment-2026-12-17-native-default)).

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

## Editor in the application

Since NF-003 the egui application (`sorite`) edits through the editor view. Its own editor widget is gone.

```mermaid
sequenceDiagram
  participant E as egui input
  participant H as apps/desktop editor_host
  participant V as View (ide-editor-view)
  participant A as doc adapter (ide-workbench)
  participant C as core document
  E->>H: keys, text, IME, pointer, AccessKit requests
  H->>V: Action
  V-->>H: Intent (or a move)
  H->>A: apply / push selections
  A->>C: one transaction, or selections only
  A-->>V: selections of record
  H->>V: paint
  V-->>H: Scene
  H->>H: presenter (mesh or retained surface)
```

- **One transaction per intent.** Typing, deleting and pasting with one caret go through the core's own typing rules. Several carets go as one replica update, so undo takes them back in one step.
- **Selections of record.** The core holds the selections. A move or a click in the view goes to the core at once, so features that read the caret (hover, completion, go to definition, commands) agree with what is on screen. When something else moves them (find, a command, undo), the view takes them back in the next frame and scrolls to the caret.
- **What the application adds to the text.** Syntax colours from the theme, the core's decorations (tinted ranges and wavy underlines with tooltips), breakpoints and the debugger's position in the gutter, and the debugger's predictions: notes after a line, struck-through code that cannot run, and marks for the next step and a failure. The view draws these from `LineDeco` and `LineMarks` and knows nothing of what they mean.
- **One presenter.** `present.rs` puts each shown pane's scene on the window: by default as one egui mesh over the view's glyph atlas, or through the retained software surface. See [native rendering](./native-rendering.md).
- **Popups** (completion, signature help, keyboard hover) and the further lines of an inline suggestion are egui overlays placed at points the view reports.
- **Split.** The tab bar's Split button shows the active document in two panes, each with its own view (scroll position and carets). An edit in one pane carries the other pane's carets through it.
- **Accessibility and input method.** The editor is one AccessKit text input named "Editor: *file*" whose text runs carry the document's own text at document positions ([accessibility model](#accessibility-model)). Status notices are live regions. Pre-edit text is shown inline at the caret; only a commit reaches the document.
- **Bounds and idle cost.** The caret blinks for 10 s after input, and not at all with software rendering ([native rendering](./native-rendering.md#caret)), so an idle editor draws nothing. Only shown panes build a scene. Core decorations are read per 64-line block and kept for one frame only. Layout and atlas caches are bounded as before.

## Input

Keys, text and the clipboard reach the core along one path on every host.

```mermaid
flowchart LR
  ev[Platform key event] --> km[ide_workbench::keys::route]
  km -- command id --> reg[Core command registry]
  km -- none: the widget keeps it --> w[Focused widget]
  txt[Text, IME commit, paste, drop] --> view[ide-editor-view Action] --> intent[Intent] --> core[Core edit]
```

- **Key map.** Chords and user overrides come from the core (`ide_core::keybindings`); conflicts are notices when the map is built. `ide_workbench::keys` matches a press with the platform's primary modifier (Command on macOS, Control elsewhere), using the physical key so shortcuts do not move with the layout, and decides by when-context: an editor gets every command; a text field keeps its keys except the palette; the find bar also keeps find and replace; a terminal keeps Ctrl+letter; a dialog keeps every key. No view matches raw keys for commands. The [keyboard reference](../guides/keyboard.md) is generated from the same map.
- **Input methods.** Pre-edit text is drawn underlined at every caret and is not in the document; the caret rectangle goes to the platform each frame; a commit replaces the selection, or is typed at each caret, as one undo step.
- **Clipboard.** As the WebView editor: copy takes every non-empty selection joined by line breaks, or the carets' whole lines when all are empty; pasting that line-wise text puts it above the caret's line; text with one line per selection is spread over the selections. Line breaks are `\r\n` on the Windows clipboard and `\n` elsewhere. A paste that would take the document over 64 MiB is refused with a notice. On Linux the selection is offered as the primary selection (at most 1 MiB) and a middle click pastes it.
- **Drag and drop.** Selected text dragged with the mouse moves (Ctrl, or Option on macOS, copies), as one undo step, and stays selected. Files dropped on the window open in tabs, at most 32 per drop; a folder opens as the workspace only when none is open.

## Accessibility model

Screen readers get the document's text, not the drawn text, at positions that mean the same thing however much of the document is exposed.

- **Runs.** The editor node's children are text runs. A run is part of one line, identified by (line, start byte), so its identity and offsets survive scrolling and edits elsewhere. A run holds at most 250 characters (AccessKit counts word starts in a byte). The line break counts as the last character of a line's last run.
- **Characters.** A character is a grapheme cluster (a cluster longer than 255 bytes is cut at character boundaries). Word starts follow a change of class between white space, word characters and punctuation.
- **Display text and document text.** Inlay hints, inline AI suggestions and pre-edit text are drawn but not exposed. A tab's padding is part of the tab's character width. Folded lines stay in the tree (their text is in the document). `ide_editor_view::View::a11y_position` turns a run and character index back into a document position; selection requests use it.
- **Rectangles.** Runs on screen carry character positions and widths, measured from the laid-out clusters (right to left from the right edge). A client asking to scroll an off-screen run into view gets the view scrolled there; the run then has rectangles.
- **Notifications.** Caret, selection, text and focus changes reach clients as tree updates. Notices are live regions: errors assertive, others polite.

```mermaid
flowchart LR
  doc[Document in the core] -- read per frame, bounded --> tree[View::a11y_tree]
  tree -- runs, selection --> host[editor_host]
  host -- AccessKit nodes --> at[AT-SPI / UI Automation / AX]
  at -- SetTextSelection, ScrollIntoView --> host
  host -- a11y_position --> doc
```

### Bounds

Nothing is kept between frames: the description is read from the document each frame while an assistive client is connected, and not at all otherwise.

| What | Exposed | Default limit (`A11yLimits`) |
|---|---|---|
| Small document | Whole text | At most 5,000 lines and 256 KiB |
| Larger document | Visible lines, 200 lines either side of the caret, the selection anchor's line | `margin` 200 |
| The caret's line | Whole; beyond the limit, a window around the caret in 64 KiB blocks | 64 KiB |
| Other lines of a larger document | Their first bytes | 4,096 bytes |

Cost (release, VM, `cargo run --release -p ide-editor-view --example a11y_cost`): about 3 ms for 4,999 lines of ASCII, 7.5 ms for 2,000 mixed-script lines, under 0.5 ms for the window of a 100,000-line document or a 1 MB line.

### A platform text provider

AccessKit is a push interface: the application sends nodes, and the platform adapters answer screen readers from them. The platforms' own text interfaces (UI Automation's `TextPattern`, AT-SPI `Text`, NSAccessibility text attributes) pull ranges on demand. A provider backed by the document would answer any range of any size without a window. It would mean an adapter of our own beside AccessKit's on each platform (three implementations, each with its own threading and event rules), kept in step with AccessKit's tree for the rest of the window. That is a large, platform-specific piece of work, so it is **not built**. The specification builds it only where a real screen reader shows the window approach is unacceptable; the manual [screen-reader protocol](../testing/screen-reader-protocol.md) is where that is decided (pending verification PV-5).

## Workbench model

Everything the workbench decides, apart from drawing, is a toolkit-free model in `ide_workbench::model`. A host draws its state and forwards input. It keeps none of this state, so the behaviour is tested without a window. The core says what exists (commands now, and views and status items once the presentation registry of PF-010 lands); the model says where it is.

```mermaid
flowchart LR
  core[Core: commands, invalidations, WorkbenchState] --> model[ide_workbench::model]
  model -- views to build or refresh, menus, focus, tabs --> host[Host: egui]
  host -- clicks, keys, drags --> model
  model -- command id + where invoked --> core
```

| Module | What it holds | Bounds |
|---|---|---|
| `views` | The view table, the three docks (move, reorder, hide, reset, distraction-free) over the core's `WorkbenchLayout`, and `ViewSet`: a view is built only when first shown, and a change while it is hidden marks it stale once | One flag per view; a never-shown view does nothing |
| `layouts` | The layout per workspace, loaded and saved through the core's `WorkbenchState`. This is the same file and the same view ids as the WebView workbench, so a layout carries over between the two | The core's limits (64 views, 20 folders, clamped sizes) |
| `tabs` | Editor groups: pinned tabs first, reorder, drag between groups, split, cycle, reopen closed | 8 groups, 20 closed files |
| `commands` | The one run path: every surface lists from the core's registry and runs through `execute_command_in`. The core checks the workspace, trust and editor itself and answers `Frontend` for commands the workbench carries out | — |
| `menus` | The open menu (bar, context or caret popup), the highlighted item, the anchor and placement (flipped and clamped into the window), and keyboard walking | — |
| `focus` | Focus regions (docks, editor groups, status bar), F6 cycling over visible regions, focus history, and one modal (menu, palette or dialog) that traps focus and returns it | 16 history entries |
| `events` | Routes the core's typed invalidations (PF-004) to views and to the shell (command list, status, closed documents) | The core's coalesced batch |

Every view has a core event except References, which shows the result of its own request (`events::WITHOUT_EVENTS`; a test fails if a view has neither an event nor a listed reason). Development Environment follows `Toolchains`, and Output follows `Output { channel }` and the output-channel registry (PF-011). The core marks `DocumentClosed`, and the shell forgets the tabs of a document the core closed on its own (PF-010). These were the NF-R3 requests in the [ledger](../roadmap/native-frontend-validation.md#requests-for-shared-crate-changes); the polling adapters are gone.

## Shell

The native application draws the shell from the model (NF-011). `ide_workbench::model::shell::Shell` owns everything the frame decides: the layout of the open workspace, the editor groups, the closed-file list, focus, the set of built views and the open picker. `apps/desktop/src/shell_ui.rs` draws it with egui and forwards input. egui keeps no state that the model does not also own: panel sizes are copied back into the layout after a drag, and a size egui remembers from another layout is dropped.

```mermaid
flowchart TB
  subgraph frame[Window]
    top[Toolbar: menu, project, branch, Search Everywhere, run controls, settings]
    lr[Left activity bar: tools at the top, dock tools at the foot] --- ld[Left tool window]
    ld --- groups[Editor groups: tab strip and editor per group]
    groups --- rd[Right dock]
    rd --- rr[Right activity bar]
    groups --- bd[Bottom dock: panel tabs]
    status[Status bar]
  end
  shell[model::shell::Shell] --> frame
  pal[model::palette] --> frame
  st[model::status] --> status
  out[model::output] --> bd
```

| Part | Model | Notes |
|---|---|---|
| Activity bars and docks | `views` and `layouts` through `Shell` | Two activity bars (UI-004): the left one lists the left tool window's tools at the top and the bottom dock's at its foot, the right one the right tool window's. Only views that are offered and on their bar have an entry (`views::activity_bars`, the user's choice in the layout's `bar`); the shown view of a dock always has one. The bars' own menu puts tools on or takes them off. Three docks with splitters; in a small window the tool windows give way before the editor (`components::fit_sides`, `fit_dock`) without changing the stored sizes. Every tool window has a command (`view.toggle*`). Show, hide, move, reorder, reset and distraction-free run as commands (`view.*`), so the palette, menus and keys share one path. A view is offered only when the core's presentation registry says its conditions hold (`shell::offered`). The layout is saved per workspace in the core's `workbench.toml` (the same file and view ids as the WebView workbench), after the pointer is released |
| Editor groups | `tabs::Groups<TabKey>` | Pin, reorder, drag within and between groups, close, reopen closed (20), split (8 groups), next and previous. Closing a tab closes the document in the core only when no other group shows it. A tab strip's overflow menu lists every tab. Contributed tabs (`TabKey::Contributed`, `model::contributed_tabs`, [ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-002)) take every one of these operations; their title, icon and unsaved state come from the owning service, and an unresolved, refused or removed type draws a placeholder with the reason. Closing one never cancels its work |
| Pickers | `palette::Palette` | Search Everywhere (UI-005) is the one picker for actions, files and workspace symbols: categories All, Files, Symbols and Actions (Tab moves between them), and a last row that hands the query to Find in Files. The command palette and quick open keys open it on Actions and Files. Symbols are asked 150 ms after the last key; each query replaces the last, which the core cancels. At most 50 rows a category, 8 each in All; a query is cut at 512 bytes. Partial symbol results say so. A category whose provider is absent is not shown (no workspace: Actions only). Choosers (tasks, themes) use the same picker. It traps focus and returns it to the editor |
| Status bar | `status::entries` | The core's presentation registry orders the items (side, priority, id). Each built-in item is filled from the core: trust, sharing, profile (only when not the generic one), version control (the same repository view as the toolbar's branch selector), caret, language, language service, generated file, editing settings, schema, and the folder's target connection; saved state and the revision are not shown (unified UI U17). The shell adds the file's encoding and line endings. The bar is 24 points high Items with a command run it through the core. Items whose text comes from a capability wait for NF-022 |
| Badges | `badges::Badges` | A count on a view's activity bar entry from its badge query ([ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-003)), coloured by level; asked for views on a bar, again after their invalidations, never polled. Problems has one. Notifications keeps its own unread count |
| Output | `output::OutputView` | Reads the core's output channels incrementally (`Ide::output_since`, at most four pages a pull, trimmed to the core's line bound) and adds a Workbench channel for this window's own messages (200 lines) |
| Toolbar | `toolbar`, `run`, `vcs_form`, `keymap` | 44 high (UI-005). Every item runs a registered command, and popups open from their command too, so a key or Search Everywhere reaches each one. Items exist only for what they act on (no project selector without a workspace, no branch selector without a repository, Stop and Restart only while something runs) and give way by priority in a narrow window, into a menu (`components::overflow`). The run selector lists the tasks the language modules found (interim until Phase 3 018). The branch selector reads the core's repository views and lists the provider's operations, branches and remotes first; an operation opens a form, then the core's plan for review, then runs (the review is the confirmation the core asks the host for) |
| Notifications | `notifications::Centre` | UI-006. The Notifications tool window on the right bar, its unread badge, transient notifications (errors and awaited outcomes only) and the status bar's progress, all from the core's notification service; see [Notifications](./notifications.md) |
| Key map | `keymap::NativeKeymap` | A per-frame copy of the core's key map: its defaults, the defaults the shell's commands bring (`FRONTEND_DEFAULTS`, NF-R6) and the user's overrides. Every shortcut shown or answered comes from it, written the platform's way (`keys::label`, `keys::key_title`). Keyboard Shortcuts edits it through `Ide::set_keybinding` |

User text in the shell (tab titles, the path in a tab's tooltip, status bar text) is laid out by the editor view's layout (`ide_editor_view::Shared::label`), not by egui's text engine, so it has the editor's shaping, font fallback, emoji and bidirectional text. A label is one row, at most 1,024 characters are shaped, control characters show as spaces, and text wider than its room ends in an ellipsis. Labels share the layout cache and its bound. Fixed interface words (menu names, view titles) stay with the toolkit.

Showing, hiding, collapsing, moving or resizing a tool window never builds the editor's view again (each view state carries a serial number the tests compare) and never closes a document, task, terminal or debug session. A damaged layout file gives the default layout and a notice.

Accessibility: every control has a role and a name. Editor and panel tabs report `selected`, activity-bar buttons and status items are buttons, the picker is a combo box with list-box options, and tabs have a named close button. `apps/desktop/src/shell_tests.rs` walks the tree, drives the shell from the keyboard and pointer, and keeps scene snapshots (the tree and the large filled areas) in a dark and a light theme: the default layout with the dock open, everything collapsed, and a small window.


## Shared components and interaction rules

Views are assembled from shared components (UI-003) instead of drawing their own controls. Behaviour that needs no window is in `ide_workbench::model::components`; `apps/desktop/src/components.rs` draws it from the [design tokens](../development/design-tokens.md). Components hold no service logic: a control returns what the person did, and the view runs the command through the registry.

| Component | Model | Keyboard and accessibility |
|---|---|---|
| Tool window header with a compact toolbar | | Title, then icon buttons with names and tooltips |
| Activity-bar button, with selected state and count badge | `badge` (`99+`) | Tab role, `selected`, the count in its name; Shift+F10 opens its menu |
| Icon button, icon toggle, text toggle (`Aa`, `W`, `.*`) | | Toggle state reported to screen readers; Space or Enter flips it |
| Toolbar that overflows by priority | `overflow` | Items that do not fit move into a *More* menu; nothing overlaps |
| Search input with option toggles | | A search field role, named; the toggles named in full |
| Loading, empty, error and unavailable states | `ViewState` | Announced with their kind (*Error: …* as an alert); offer a command as a way forward |
| Progress, determinate or not, cancellable | `Progress` | Progress role with its percentage |
| Notification item | | Level icon, message as status or alert, actions, a named dismiss button |
| Modal dialog with header, body and footer | | Focus stays inside; Escape closes; `DialogFocus` gives focus back where it was |
| Settings controls: switch, choice, number, text, path, list, key binding | `binding` | Each named by its label; a key binding captures the next key, Delete clears, Escape keeps it |
| Splitter | `Splitter`, `SPLIT_STEP` | Arrows move 16 points, Shift+arrows 64, Home and End to the limits; a dock's handle is egui's own, named after its tool |
| Virtualised list, tree and grid | `visible`, `GridWindow` | Only what is in view is built, at most 512 rows or columns a frame, at any size (tested at a million rows); the grid's current cell moves with the arrows |
| Context menu | | Secondary click at the pointer; Shift+F10 and the menu key below the focused control |

The interaction rules are listed at the top of `components.rs` and in the [keyboard reference](../guides/keyboard.md#moving-around-the-native-workbench). A developer build shows every component in both themes with `sorite --gallery`; the gallery's snapshots (both themes, 100 and 200 per cent) and component tests are in `apps/desktop/src/components_tests.rs`.

## Explorer, file operations and local history

The Explorer, file operations and Local History (NF-012) follow the same split: state and behaviour in `ide_workbench::model::{explorer, files, history}`, drawing in `apps/desktop/src/{explorer.rs, history_ui.rs}`.

| Part | Model | Notes |
|---|---|---|
| Tree | `explorer::Explorer` | Rows are the core's trees flattened in display order. A row is named by `Key { root, rel }` (a workspace folder and a `/` path inside it), never a local path. Folders are read when first expanded (`Ide::expand_root_directory`); a folder being read shows *Loading…* and never blocks a frame. Rows are flattened again only when a tree, the folder set or the expansion changes, and a frame draws only the rows on screen. Several folders are top-level rows with their label, trust and sharing badge and their own menu |
| File operations | `files` | Duplicate, Move To…, Copy To… and Copy Path, plus New, Rename and Delete. Move and Copy show the core's preview (`preview_resources`) of every step before anything runs; the run, its partial failure (*Step 2 of 3 failed*) and undo are the core's resource transactions. At most 50 steps and 10 conflicts are shown |
| Workspace folders | Commands | Add Folder, Open Workspace and Save Workspace As are frontend commands with native file choosers; remove and reorder are on a folder's menu. Granting trust or sharing to one folder asks first, Cancel first, and checks that the folder is unchanged when confirmed |
| Local History | `history::HistoryView` | The active file's copies (opt-in per folder), Compare beside the buffer, Restore as a reviewed change, Clear History after a confirmation, deleted files with copies (at most 500), and recent file operations with Undo. A copy is read in the background; one read waits at a time |

Accessibility: the tree is a list of `TreeItem` nodes with level, expanded and selected state, and its name says the change mark and whether the file is modified. One row is a tab stop; arrows, Home, End, Page Up and Page Down move within the tree, Enter opens, and Shift+F10 opens the row's menu.

Scale: `cargo run --release -p ide-workbench --example explorer_scale` lists and expands a million entries. Drawing a screen of rows stays at about 0.014 ms, a key 0.001 ms; flattening every row after a change takes about 70 ms at a million rows ([measurements](../roadmap/native-frontend-validation.md#nf-012-explorer-file-operations-local-history)).

## Workspace service boundary

Views never touch a local path, file or process. Everything about the workspace goes through the core and is named by a resource id. That way a workspace on WSL, an SSH host or a container can be added later without changing views ([ADR 0044](../adr/0044-native-workbench-and-editor.md) section 7, [remote readiness](./platform/remote.md#remote-readiness-required-of-every-contract)). No transport or remote feature is built.

```mermaid
flowchart LR
  view[View] -- ResourceId, revision --> res[model::resources]
  view -- Request: start, finish, cancel, tick --> svc[model::service]
  svc -- ticket --> core[Core services]
  core -- later, in poll --> svc
  res -- from_local / to_local, the only crossing --> core
  core -- Target, Resync invalidations --> ev[model::events]
```

- **Resource identity.** `model::resources` names files by `ResourceId`, a target plus a place. A place is a root and a relative path, a loose-file token, or an application file; these are PF-002's contract types. Display, comparison, joining, parents and relative paths happen here and nowhere else. Each root records how its host spells paths: a Windows-form root on a Unix host shows `C:\…` and compares without case. The core still works on local paths. `from_local` and `to_local` are the one crossing, and they go when the core speaks resource ids (P4-039).
- **Documents** are named by `DocumentId`, never by path, so two targets can hold the same path.
- **Service calls.** `model::service::Request` is the pattern every view uses. It starts with the document revision it is about, then goes pending, then gives a result or a typed error. It can be cancelled, and it times out (30 s by default). An answer for a superseded request, or about an older revision, is dropped and counted. The last good result stays on screen while a new one is pending.
- **Connection state** per target is connected, degraded (a request pending over 1 s), disconnected or resynchronising. It comes from the core's target state (PF-006A). On `Resync` every built view pulls again.
- **Saving** is asynchronous (`Ide::save_async`). `service::Saves` shows per document whether a save is running, slow or failed. The core keeps the buffer dirty until the written revision is confirmed. When the target is disconnected, saving fails with a typed error, and the unsaved text stays local and editable.
- **The check.** `ide_workbench::lint` fails a fast test when the workbench crate or the application's views use `std::fs`, `std::process::Command`, `canonicalize` or path-separator handling directly. It lists the remaining exceptions, each with the package that removes it. It also fails when an exception is no longer needed.

### Local-workspace assumptions

This table lists what in the core and the application assumes a workspace on this machine today. It is input to the remote development assessment (P4-039). The native frontend changes none of it.

| Where | Assumption |
|---|---|
| Documents (`ide-core` documents) | A document's identity in the core is its local `PathBuf`; disk state, fingerprints and recovery copies are local files |
| Roots (`ide-core` roots, workspace) | A root is a local folder; ownership is a local path prefix (`owner_root`, respelling of local aliases) |
| File I/O and watching (`fsio`, `workspace_fs`, `watch`) | Reads, writes and `notify` watches run on local files; the synthetic target wraps them, so its paths stay local |
| Search, exclusions, history | Walk and read local folders; local history lives in the local configuration folder |
| Language servers (`ide-languages`) | Spawned locally; documents are `file://` URIs of local paths |
| Tasks, terminals, debugging (`ide-process`) | Processes and pseudo-terminals start on this machine (launch specifications carry a target; only `Local` is implemented) |
| Version control (`ide-vcs`) | The Git command line runs locally against local repositories |
| Toolchains | Discovery runs on a replaceable `Host`; only the local host exists |
| Application | `ai_ui.rs` checks AI answer links against the folder on disk (an exception, removed by NF-020); the experiment's slice reads folders directly (an exception, removed by NF-011 and NF-012) |

## What is not yet here

The Explorer and Local History are the model's (NF-012). The other views inside the shell (Search, Problems, Tasks, Terminal, Debug, AI) are still the egui application's own, and draw names with the toolkit; they move to the model and to editor-view labels in NF-013 to NF-017. There is no native macOS menu bar, popups stay inside the window, and nothing in the native application talks to a preview host (NF-021). See [known limitations](../roadmap/limitations.md#native-workbench-in-progress).
