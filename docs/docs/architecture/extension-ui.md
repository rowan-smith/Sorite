---
title: Extension user interface
---

# Extension user interface

Where do an extension's pixels come from? In the native workbench, almost never from the extension. An extension **describes** what it wants (a command, a view's rows, a status item's text) and the workbench draws it with its own components, tokens and accessibility. The one exception, a web panel, runs in a separate sandboxed process that cannot reach the core. There is no in-process extension drawing code, no dynamic library and no plugin ABI ([ADR 0044 §6](../adr/0044-native-workbench-and-editor.md)).

```mermaid
flowchart LR
    M[Manifest and registrations] --> C[Core registries<br/>commands, presentation, capabilities]
    C -->|descriptors and data| W[Native workbench<br/>own components]
    C -. no path .-> P
    W -->|typed channel| P[Panel host process<br/>one per extension, sandboxed]
```

## What an extension can contribute

| Contribution | Comes from | Drawn by | Where |
|---|---|---|---|
| Commands, menus, keys | Manifest (`commands`, `menus`, `key`) | The workbench's own menus and buttons | Command palette, editor menu, toolbar (one **Extension Commands** button), Explorer menu, tab menu |
| Declared view | Presentation registry, `Declarative { model, source }` | The workbench's tree component | Its dock, as any tool window |
| Workspace tab type | Presentation registry, `TabTypeDescriptor` (no manifest field until P4-035) | A first-party renderer chosen by type id, or the declared-view tree | The editor area, as a tab that splits, moves, pins and reopens like a file tab |
| View badge | Presentation registry, `ViewDescriptor::badge` (a registered query) | The activity bar's entry for the view | A count on the view's entry, info, warning or error |
| Status item | Presentation registry, `StatusText::Capability` | The status bar's own items | Status bar, hideable from its menu |
| Web panel | Nothing yet: no manifest field until the Tier 3 page contract | The extension's page, in a panel host | Not reachable from the window yet |

The main menu takes no extension entries, as in the WebView workbench.

## Declared views

A declared view names a capability that answers rows (`TreePage`: rows, cells, actions, next page). The rules:

- **Data only while shown.** Nothing is asked until the view is shown; a hidden view gives its data back. The view asks again when the registry changes or an invalidation in its `refresh_on` list arrives.
- **Run as the contributor.** The core calls the capability with the contributing extension's grants only; an extension's view without a grant shows the core's reason.
- **Bounded.** At most 500 rows a page, 8 levels, 8 cells, 4 actions a row, 256 characters a text; more arrives through **Load More**.
- **Plain text.** Labels, cells and the contributor line are laid out as text. Markup in them is shown, never interpreted.
- **No special cases.** Placement follows the registry: a view may not take a first-party view's id, and the window has no per-view code for contributed views.

Only the tree model is drawn natively so far; the other models show "not available".

## Workspace tab types

A tab type ([ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-002)) puts non-file tabs in the editor area: a report, an inspector, a console. The rules:

- **Instances belong to the service.** Each open tab names an instance by an opaque key of at most 128 bytes. The type's `describe` query, run as the contributor, gives its title, icon, unsaved state and the reason to ask before closing.
- **Closing never cancels work.** When the service gives a close reason the window asks once and says that closing does not stop the work.
- **Bounded.** At most 32 open tabs a type (or one, for a single-instance type); describe answers at most 4 KiB; content pages follow the declared-view bounds.
- **Placeholders.** A tab whose type is not answering yet, is refused, or is gone (its extension disabled) shows the reason and stays inert.

## View badges and subject menus

A view may name a badge query ([ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-003)) answering `{count, level}`. It runs as the contributor, only while the view is on an activity bar, and again after the view's `refresh_on` invalidations. Levels are info, warning and error; an answer that names trust, sharing, approval or attribution is refused, so a badge cannot look like reserved chrome.

Subject menus (a test's, a problem's, a stack frame's) list built-in commands only for now: a manifest that puts a command there is refused until P4-035.

## Commands and status items

Contributed commands go through the one command path (`Ide::execute_command_in`): the core checks the surface's context (an editor, a file or folder in the Explorer) and runs the command as its contributor. Status item text is asked for once when the item is registered and again when the registry changes. The answer is plain, bounded text (at most 4 KiB), and the tooltip names the contributor.

## Web panels

A web panel is the [preview host](./preview-host.md) started with `--panel <extension id>`:

- **One process per extension.** An extension's panels share its host; two extensions never do. A panel host is never the Markdown preview's host. At most four panel hosts run at once.
- **Own origin and data, not kept.** Each extension's page has its own origin (`sorite-panel://<extension id>`), and the engine runs incognito: storage and cookies live in that process's memory and end with it.
- **Typed channel only.** The page talks through `window.sorite.post(text)` (at most 3 KiB a message, 60 a second, bursts of 120; the rest is dropped). It hears the workbench through `message` events. What it says reaches its own extension as opaque text; it cannot call the core, run a command or reach another panel.
- **Content policy.** Inline script and style run; nothing else loads: no fetch, XHR, WebSocket, worker, frame, form, plugin or remote image. A page's own policy can only narrow this. Navigation away and new windows are refused.
- **Sandbox first.** As with previews, the host checks the web process sandbox before loading anything and refuses with a reason if it is missing.

:::info Tested with a hostile page
`apps/preview-host/tests/real_host.rs` runs the real host under Xvfb with a page that tries file, loopback and preview URLs, sockets, workers, frames, beacons, navigation, replacing `window.sorite`, reading another panel's storage, and flooding. Every attempt is refused, a listener on loopback hears nothing, and a second extension's panel (and a fresh host for the same one) finds no stored data. Results: [NF-022 ledger](../roadmap/native-frontend-validation.md#nf-022-extension-ui).
:::

### Confirmations stay on top

Contributions cannot draw into or over a confirmation. Declared views, menu entries and status items are drawn by the workbench beneath its modal dialogs, and a contributed row's action does not run while a confirmation is open (tested). The preview's window is hidden while a dialog, popup or the palette is open; a panel's window will follow the same rule once panels can be shown.

## macOS arrangement for panels: security review

ADR 0044 leaves the macOS arrangement for extension panels to a written review: an in-process WKWebView with its own configuration, or an isolated host in its own window.

| Question | In-process WKWebView | Isolated host, own window |
|---|---|---|
| Page content compromised | Contained by WebKit's WebContent process sandbox | The same, plus the host process holds nothing of the workbench |
| Embedding-side attack surface (script message handlers, navigation delegates) | Runs in the workbench process, beside the core, open documents and credentials | Runs in the host, which has only the page |
| Data separation between extensions | One non-persistent data store per extension, kept apart by configuration in one process | Separate processes, each with a non-persistent store |
| Memory after close | WebKit frameworks stay loaded in the workbench | Returned when the host ends (measured on Linux) |
| ADR 0044 rule 4 | In-process controls are allowed only for first-party content | Fits |
| Presentation | Inside the window | Its own window: macOS has no public cross-process view embedding (the Wayland fallback) |

**Decision (proposed, ADR 0084 §6): isolated host in its own window.** Extension content is third-party, so rule 4 already rules out the in-process control. The review adds two reasons: the embedding-side code would otherwise run in the process that holds the core, and the per-extension data split would rest on configuration rather than on a process boundary.

**Outcome (2026-12-16, [ADR 0084 amendment](../adr/0084-preview-host-arrangement-per-platform.md#amendment-2026-12-16-windows-and-macos)).** The isolated host was built for macOS and Windows and the hostile-page test was run on CI runners. On both, the page could fetch, frame, store and open nothing, but its WebRTC STUN request reached a loopback UDP listener: neither the content policy nor (on Windows) the dead proxy and WebRTC IP-handling switch stop it, and WebKit has no public switch that disables WebRTC. So **the Windows and macOS hosts refuse extension panels** with that reason, and no extension page loads there. The Markdown preview, which runs no page script, is available on both. Panels there need a mechanism that stops WebRTC and passes the hostile-page test; nothing is loosened to get there. Hardware verification stays a pending row.

Sources for the WebKit facts used: Apple's [`WKWebsiteDataStore`](https://developer.apple.com/documentation/webkit/wkwebsitedatastore) and [`WKProcessPool`](https://developer.apple.com/documentation/webkit/wkprocesspool) documentation.
