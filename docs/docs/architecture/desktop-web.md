---
title: WebView frontend bridge
---

# WebView frontend bridge

:::info[Foundation of the browser and cloud IDE]

This page describes `apps/desktop-web`. It was Sorite's default desktop frontend from 2026-12-09 to 2026-12-17 (introduced by [ADR 0027](../adr/0027-webview-frontend-candidate.md)). Since 2026-12-17 the native workbench in `apps/desktop` is the default desktop IDE, and this frontend is the architectural foundation for the future browser-based and cloud-hosted IDE ([ADR 0029 amendment](../adr/0029-frontend-roles-after-phase-2-5h.md#amendment-2026-12-17-native-default)).

It stays maintained, buildable and tested over the same core. A browser or cloud IDE will reuse its components over a browser-compatible transport and remote workspace services. The Tauri app described here is a local desktop process and is **not** cloud-ready: authentication, workspace isolation and permissions for remote use are still to be designed (P4-039).

:::

The app is a Tauri window whose WebView runs React and CodeMirror 6. The WebView never touches files, processes or the network. It sends typed commands to the Tauri host, which forwards them to one thread that owns the `Ide` session. The owner thread, document bridge and wire types are the `sorite-session-host` crate (`apps/desktop-web/session-host`), which has no Tauri dependency; the Tauri 2, Tauri 3 and Servo hosts all reuse it.

```mermaid
flowchart LR
  subgraph WebView
    R[React workbench] --> B[bridge client]
    C[CodeMirror replica] --> B
  end
  B -- "invoke (typed commands)" --> H[Tauri host]
  H -- "events (generation-tagged)" --> B
  H -- "bounded channel" --> O[session owner thread]
  O --> I["ide-core::Ide"]
```

## Ownership

| State | Owner |
|---|---|
| Text, revision, undo/redo, dirty state, selection of record | Rust (`ide-text::Document` inside `ide-core::Ide`) |
| Persistence, recovery, trust, AI approvals, processes | Rust core |
| Replica text, caret drawing, scroll, viewport, IME composition | CodeMirror |
| Layout, tabs, dialogs, temporary UI state | React |

## Session owner

`Ide` has a single-owner `&mut` API. The host starts one owner thread that holds it and processes commands from a bounded channel in arrival order; each command carries a reply slot. Background work in the core wakes the owner through `IdeOptions::waker`; the owner calls `Ide::poll`, drains the core's invalidations (`Ide::take_invalidations`) and maps each to its wire event (`tasksChanged`, `semanticChanged`, `vcsChanged` and so on). The host does not hash state to find out what changed; a new area adds an invalidation in the core, never a fingerprint in the host. A full channel answers `busy` instead of queueing without limit.

Requests are bounded in bytes as well as in number:

- **Per request.** The host refuses a request larger than its command's limit with `invalid` ("request too large") before the command runs: 1 MiB by default, 4 MiB for terminal input, 64 MiB for document edits.
- **Across queued edits.** Edits waiting for the owner share a 64 MiB budget (`MAX_QUEUED_PAYLOAD_BYTES`). A request that would exceed it gets `busy`, and the page retries with backoff. Each reservation is released exactly once, when its job has run or is dropped unrun.

If a command panics on the owner thread, the session is not used again. The owner tells the page in an error notice, stops child processes and ends. Later requests answer `sessionEnded`. Unsaved changes stay in the recovery store for the next start.

Each host start gets a random **session generation**. Every command must carry it; a reloaded or stale frontend gets `stale-session` and must reinitialise.

## Document sync

Revisions are the core's `Revision` counter (one step per primitive change) and travel as decimal strings so JavaScript never rounds them. The core side is `ide_core::replica` (`Ide::sync_replica`, `replica_changes_since`, `replica_snapshot`); the client is `apps/desktop-web/src/editor/sync.ts`.

```mermaid
sequenceDiagram
  participant C as CodeMirror
  participant B as sync client
  participant R as Rust owner
  C->>C: local transaction (shown at once)
  B->>R: sync(base = confirmed, updates)
  alt base is current
    R->>R: validate all, apply each update via Document::apply
    R-->>B: applied(state)
    B->>C: confirm own updates
  else core changed since base
    R-->>B: behind(changes since base)
    B->>C: apply backend changes, rebase unconfirmed edits
    B->>R: sync(base = new confirmed, rebased updates)
  end
```

| Answer | Meaning | Client does |
|---|---|---|
| `applied` | Every update in the request was applied | Confirms them; new base |
| `behind` | The document moved since the base; nothing was done | Applies the changes, rebases its edits, retries (also for undo, redo and save) |
| `changes` | Undo or redo ran; these are its changes | Applies them, restores the core's selections (every cursor) |
| `resync` | The feed no longer reaches the base | Replaces the text; local edits that could not be rebased are kept and shown |
| `saving` | A save of the base revision started | Waits for the `saved` event, whose state says whether the text is still dirty |
| `duplicate` | This transaction id was already applied (its reply was lost); `applied` is the revision it produced, `changes` came after it | Confirms its own updates at `applied`, then applies `changes` (or resyncs if the feed lost them) |

- **One request in flight per document.** Edits made meanwhile wait as unconfirmed updates (`@codemirror/collab` tracks and rebases them) and go in the next request, at most 512 updates or 4 MiB per request. Typing never waits for IPC.
- **Transaction ids.** Every sync, undo, redo and save carries an id (`<random client id>:<sequence>`). The core remembers the last 64 per document. A request whose reply was lost (IPC error, timeout) is sent again unchanged before anything else; the core answers the repeat from its record (`duplicate`, or the same undo changes), so nothing is applied twice. Failed operations stay at the head of the queue until a reply arrives.
- **Updates** are lists of `{from, to, insert}` in UTF-16 offsets of the text before that update, an undo hint from the CodeMirror user event (`typing`, `deleting`, `standalone`), a `seal` flag when the caret moved since the previous edit (a new undo step, as in the egui editor), and the selection after the last update: the main range plus `secondary` ranges for several cursors. When the caret moved before an edit, the client first sends a selection-only update with the selections before it, so undo restores where the user was.
- **Validation before change.** The core checks every update on a structure-sharing clone of the rope: ascending, non-overlapping ranges inside the text, no offset inside a surrogate pair, at most 1 024 updates, 16 384 changes and 16 MiB of text per request. One bad update refuses the whole request.
- **Change feed.** `after_changes` records every change (user, undo, redo, reload, proposals, AI) with its UTF-16 range in a per-document feed bounded to 4 096 entries and 4 MiB (inserted text plus 64 bytes per entry). All feeds together stay under 16 MiB: the largest feeds lose their oldest entries first. A replica behind the trimmed part gets `resync`, never a partial history.
- **Backend-originated edits** need nothing special: they change the document through the core as before, the host notices the revision moved and sends `documentChanged`, and the client pulls with an empty sync.
- **Undo and redo** queue behind unconfirmed edits and run in the core; CodeMirror's history extension is not loaded. Typing groups are the core's (words, as in the egui editor).
- **Divergence check.** Every answer carries the core's UTF-16 length; once nothing is unconfirmed the replica must have the same length, or the client resyncs from a snapshot. One second after the sync goes idle, the client also compares a content digest (64-bit FNV-1a over UTF-16 code units, `document_digest`) for documents up to 32 Mi code units; a mismatch resyncs.
- **Bounded backlog.** Above 5 000 unconfirmed updates or 8 Mi inserted code units (the core unreachable or very slow) typing pauses until the backlog drains; nothing is dropped. A single edit inserting more than 4 Mi code units is refused before it reaches the editor (it could never fit a request). Failed requests retry with backoff up to 2 s.
- **Conflicts stay.** Local text that could not be reconciled (a refused request, a journal that cannot be rebased or read) is kept as a conflict, stored next to the journal, shown until the user copies or discards it, and never replaced by ordinary sync status.
- **WebView reload.** Unconfirmed edits are journaled in `sessionStorage` (per session generation and path, up to 1 MiB) as the in-flight request (with its transaction id) and the edits after it, against the confirmed base. After a reload the client asks the core whether the in-flight id was applied (`probe_transaction`; an unknown id is marked abandoned, so a late copy of the old page's request is refused), rebases what is still local over the changes since and sends it. A journal too large to write removes the previous one (and the UI says reloads would lose the edits); an unreadable or other-session journal becomes a conflict.
- **Opening** reads the file on the core's background reader; the owner keeps serving other requests and answers the open when the document arrives (at most 16 opens at once).
- **Several views of one document.** Opening a document that is already open returns the same document id and counts one more view on the host; `close_document` only closes the core document when its last view closes. Each view is its own sync client with its own transaction ids, so the views reconcile through the core exactly as two clients would: one view's confirmed edit reaches the other as a `documentChanged` pull. The workbench routes `documentChanged` to every view of the document (`SyncRegistry`), and each view journals under its own key (path plus `#slot`).
- **Reconciling a conflict.** The conflict banner offers Compare (the first differing block of lines between the core's text and the kept local text, up to 200 lines each side), Copy, Discard and, for a conflict left by a resync, Keep my version. Keep my version replaces the document with the local text as one ordinary edit, so it syncs, undoes and journals like typing; it is not offered for refused requests, which would only be refused again.

## Document lifecycle

The core decides about unsaved changes; the workbench flushes first, so the core judges the text the user sees.

| Action | Command | With unsaved changes |
|---|---|---|
| Save | `save_document` (queued behind pending edits) | Writes the text at the base revision |
| Save As | `save_document_as` (queued like save) | Writes a new file inside the workspace, never over an existing one; the document, its language and its journal move there; other views get `documentRenamed`. A repeated transaction answers from the record |
| Reload | `reload_document` | Refused unless `force` (the user chose Discard and reload); the new text reaches every view as `documentChanged` |
| Close | `close_document` | The last view's close is refused unless `force`; the workbench offers Save and close, Close without saving, Cancel |
| Open another folder | `switch_workspace` | Unsaved documents are listed before the chooser appears; `force` discards them. Opens still reading answer `cancelled`; the workbench resets on `workspaceChanged` |
| Open a workspace file | `open_workspace_file` | As for another folder; the file is chosen natively and read in the background, then `workspaceChanged` (a damaged file changes nothing and gives a notice) |
| Remove a folder | `remove_workspace_folder` | Refused while a document only that folder owns has unsaved changes (`unsaved` lists them); nothing changes |
| Quit | `quit` | Unsaved documents are listed; `saveAll` saves them first (and quits only if every save succeeds), `force` quits without saving |

**Recovery.** While a document has unsaved changes the core keeps a private copy in the recovery store (`ide_core::recovery`, the same store as the egui app). The next session offers the copies for its folder: `list_recoverable`, then `recover_document` (opens the text as unsaved changes, as one more view; the file on disk is never written, and a file that changed since opens as an untitled buffer for Save As) or `discard_recovery`. The workbench shows them in a banner with Recover and Discard. The debounced copy of the last edits is part of `Ide::next_wakeup`, so a host that only polls when woken still writes it.

Before closing, switching or quitting, the workbench waits up to 5 s for every view's unconfirmed edits. If they are still not confirmed, it does not act: quitting then asks whether to quit without them, since the core cannot list edits it never received.

## Several folders

A workspace can hold several folders ([ADR 0030](../adr/0030-multi-root-workspaces.md)). The core decides which folder owns a path and checks each folder's own trust and sharing; the bridge only names them.

- **Paths.** With one folder, wire paths are relative to it, as before. With several, the first segment is the folder's unique label: `app/src/main.rs`. `list_folder("")` then lists the folders. When the number of folders crosses one, open documents get `documentRenamed`.
- **Commands.** `add_workspace_folder` and `open_workspace_file` show native choosers, `save_workspace_file` a native save dialog; the page never names a path outside the workspace. `remove_workspace_folder` and `move_workspace_folder` take a folder id from `WorkspaceInfo.roots`. Adding and opening answer `pending`; `rootsChanged` (or `workspaceChanged`) follows.
- **Permissions.** `set_root_permission` grants or revokes trust or sharing for one folder; a grant is confirmed natively with that folder's real path, and is refused if the id names another folder by then. The status bar shows the active document's folder.

## Workbench

The shell (`src/workbench/App.tsx`) is a CSS grid: toolbar, activity bar, sidebar, editor area with tabs and a bottom panel, and the status bar. Each open document keeps its own CodeMirror view, mounted while its tab is hidden. Commands come from the core's registry (`list_commands`), so titles and shortcuts, including user overrides, match the egui app; the page runs the workbench's own commands and sends core ones to `execute_command`, which runs only extension actions and `language.restartServers`. Layout and recent folders are saved by the host in `workbench.toml` (`ide_core::config::WorkbenchState`), clamped and size-bounded; recent folders are reopened by index, never by a path from the page. Docking is our own split layout; dockview and Radix are not used until a measured need appears.

### Docks, views and tabs (Phase 3 task 011)

Views live in three docks: the **left** and **right** side bars, each with its own icon rail, and the **bottom** panel. By default the left holds Explorer, Search, Run and Debug and Local History; the right holds AI; the bottom holds Problems, References, Tasks, Terminal and Output. Views planned for later tasks (structure, tests, dependencies, documentation, profiling and so on) join this registry when they exist; there are no placeholders. `src/workbench/dock.ts` is the model, with pure functions over the stored layout:

| Action | How |
|---|---|
| Show, collapse | A rail button shows its view, or collapses the dock if that view is already shown; each dock collapses on its own (*Toggle Left Side Bar*, *Toggle Right Side Bar*, *Toggle Bottom Panel*) |
| Move, reorder, hide | Right-click a rail button or panel tab (or press the menu key): *Move to Left Side / Right Side / Bottom Panel*, *Move Up*, *Move Down*, *Hide* |
| Distraction-free | *Toggle Distraction-Free Mode* hides the rails, side bars, panel and run toolbar; showing any view leaves it |
| Reset | *Reset Layout* returns every view to its default place (sizes are kept) |
| Persistence | The core stores the layout globally and per workspace (the 10 most recent), clamped and bounded (`WorkbenchState::set_layout`). Moved views and order are kept by id, so a view an extension removed comes back in its place |

Only the view a dock shows is rendered: hidden views draw nothing and hold no subscriptions (the Problems list is not fetched while hidden). Hiding never stops work: tasks, terminals and debug sessions run in Rust and are shown again as they are. Collapsing the dock that held the keyboard focus returns it to the editor.

Editor tabs can be **pinned** (kept first, skipped by *Close Others*), **dragged** to reorder (never across the pinned boundary), and **reopened** after closing (*Reopen Closed Editor*, the last 20 files, opened again from disk through the core). *Duplicate Line*, *Move Line Up/Down* and *Delete Line* are palette commands as well as keys; their edits go to the core like typing, so undo is the core's. The toolbar's **Run** group (Build, Test, Debug, Stop) runs the same registry commands as the palette and is disabled when they are; run profiles come in task 018.

## Editor

- **Typing conveniences.** The core owns the rules and the user's settings; the editor applies them locally (`conveniences.ts`), so typing never waits for IPC. A table generated from the core (`tests/typing-vectors.json`, Rust test `typing_vectors`) is checked against the TypeScript rules in Vitest.
- **Find and replace** run in the core (`find_in_document`, `replace_in_document`). Matches are tagged with the core revision and drawn only for the text the editor shows; replacements are core edits that reach the editor like any backend change.
- **Diagnostics** come from the core (`document_diagnostics`, `problems`) when the host announces `diagnosticsChanged`; like spans they are tagged with a core revision and drawn only for the text the editor shows.
- **Completion, hover and signature help** are the core's: replica typing runs the same triggers as the egui editor, and the editor draws what `semantic_state` reports after `semanticChanged`, sending keys and clicks back with `semantic_action`. An accepted completion is a core edit.
- **Definition, references and code actions** are core requests too. Navigation arrives as `navigate` (a document the core opened is shown through `attach_document`); location lists through `locations`; a code action's edit is reviewed in a dialog and applied with `Ide::apply_reviewed`, never directly.
- **Split view** shares one replica: the second view mirrors the first, which alone syncs with the core. **Compare with Saved** shows the file and the buffer with `@codemirror/merge`, loaded on demand.
- **Folding** (by indentation) and **bracket matching** are presentation only. Multi-cursor ranges are selections of record in the core.
- **Inline AI suggestions** are the core's, requested after a typing pause where the folder opted in. The editor draws one as ghost text only while it matches the replica's revision and caret; Tab inserts it through the core as one undoable change.
- **Appearance.** The core's theme reaches the page as colours (`appearance`), written as CSS variables; a switch (`set_theme`, `appearanceChanged`) repaints without reopening anything. The core's decoration providers (`document_decorations`) and breakpoints are drawn like spans, by revision; indentation guides are drawn locally for visible lines; Rainbow Brackets arrive from the core as text colours (`foreground`, ADR 0073) and the page computes no nesting.

## Transports

The frontend never imports Tauri outside one adapter. Components and the editor receive a typed `Host` client (`src/bridge/host.ts`). The client sends commands from a closed list (`Commands` in `src/bridge/transport.ts`) through a `Transport`. A Vitest test fails if any other module imports `@tauri-apps` or the Tauri adapter.

```mermaid
flowchart LR
  UI[React + CodeMirror] --> C["Host client (typed commands, events)"]
  C --> T{Transport}
  T --> A1["Tauri IPC adapter (Tauri 2, Tauri 3, Servo runtime)"]
  T --> A2[In-memory adapter: tests]
  T -.-> A3["Socket adapter: future, not built"]
  A1 --> S["sorite-session-host (owner thread, documents, protocol)"]
  A3 -.-> S
  S --> I["ide-core::Ide"]
```

| Concern | Where it lives |
|---|---|
| Typed commands, replies, structured errors | Generated from Rust (see [Typed contract](#typed-contract)); `ClientError` (`transport.ts`) adds client-side failures |
| Events | `Transport.subscribe(generation, onEvent)`: ordered, tagged with the session generation. The owner collects each turn's events and coalesces them before sending: one `changed`, and the latest `documentChanged` per document (the frontend pulls every change since its own revision anyway). At most 64 events go out per turn. Under overload, notices are dropped first and replaced by one summary notice. Save results and document changes are never dropped |
| Document transactions | `sync`/`undo`/`redo`/`save` carry a base revision and a transaction id (see [Document sync](#document-sync)) |
| Session identity | The generation from `hello`, added by the client to every call |
| Capability discovery | `hello` returns `protocol` (version) and `capabilities`; the client refuses an unknown version and checks `host.has(...)` before optional features |
| Cancellation | An `AbortSignal` rejects the caller with `cancelled` at once. Commands that can take long carry a client request id (`open_document` today) and are withdrawn on the host with `cancel_request`. The host then answers `cancelled`, and when the background read finishes it closes the document again unless something else holds it. The core cannot stop a read that has started, so only its result is dropped. Short commands are not withdrawn, and edits are idempotent by transaction id. Opening another file cancels an open that is still loading |
| Streaming | Not built. Long results (search, AI output) should arrive as events on the same subscription, tagged with the request id, under the same per-turn bound |
| Backpressure | Requests: the owner's queue holds 256 jobs and answers `busy` when it is full; at most 16 opens load at once. Events: the per-turn bound above |

**A future local or remote host** would add one adapter on each side and nothing else. The Rust side would be a socket server that owns a `sorite-session-host` `Owner`, exactly as the Tauri shell does, and maps each message to the same owner calls. It would need what Tauri provides today: authentication of the peer, per-command authorisation (the capability files), message size limits and origin checks. None of that exists yet, and no HTTP or WebSocket server is part of the candidate. The core (`ide-core`) and the session owner are not duplicated: they are the same crate for every transport.

### Typed contract

The Rust host is the source of truth for the wire format. Every command takes one argument object (`deny_unknown_fields`, so an extra or misspelt field is refused before the handler runs) and returns one reply type.

- Document command arguments (`OpenArgs`, `SyncArgs`, ...) live in `sorite_session_host::contract`, because every transport uses them. App commands and the command table (`commands!` in `src-tauri/src/contract.rs`) live in the Tauri shell.
- A test renders every wire type and the `Commands` map to TypeScript with [ts-rs](https://github.com/Aleph-Alpha/ts-rs) into `src/bridge/generated/contract.ts`. It fails if the committed file differs, so the frontend's `tsc` check always runs against the host's real types. To regenerate after changing a wire type, run `UPDATE_CONTRACT=1 cargo test contract` in `src-tauri`.
- A second test checks that `build.rs` (permissions) and the invoke handler register exactly the commands in the table.
- The Tauri adapter sends `{ args }`. Other adapters (in memory, a future socket) pass the same object.

## Coordinates

CodeMirror counts UTF-16 code units and treats every line break as one character. The core counts Unicode scalars and stores LF only (CRLF and BOM restored on save, see [text](./text.md)). The editor is configured with `lineSeparator: "\n"`, so a lone `\r` stays an ordinary character on both sides. Conversions use ropey's UTF-16 index; offsets inside a surrogate pair are rejected, never clamped.

## Security

- Tauri capabilities list only the app's own commands; no plugins are enabled. The CSP allows only bundled scripts.
- Paths from the WebView are workspace-relative and resolved by the core's workspace checks.
- **Trust and sharing.** The page can only ask to change them (`set_workspace_permission` with `trust` or `sharing`). A grant needs the user's confirmation in a native dialog that the host words itself, with the folder's real path, so page content cannot dress a grant up as something else. Cancel is the default button, so Enter or Escape alone never grants. If another folder was opened while the dialog was up, nothing changes. Revoking restricts, so it applies at once without a dialog. Changes arrive as `permissionsChanged`. AI follows the same rule: the page sees a preview by id and asks to send it, and the host confirms natively, naming the destination and files, before sending the sealed request it holds. The inline opt-in, debugger-state sharing and the agent's plan and task approvals are native confirmations too, and the page never reads provider settings or contacts a provider.
- **Native dialogs.** Choosing a folder for the core to read, and confirming security-relevant changes, happen in host dialogs (GTK on Linux, modal to the window), never in the page: `Host::ask` in `app.rs`. The page can only request them. Unattended runs (self-test, benchmarks) never show a dialog, so such requests are refused there, which the self-test checks (`switch_workspace`, even with `force`, changes nothing). Only one dialog is open at a time. Windows and macOS have no implementation yet (task 012); there the requests are refused.
- On Linux every WebKit web process runs in WebKit's sandbox (see [Linux engine setup](#linux-engine-setup)). The network process and the X11 connection are not isolated.
- Payloads are bounded: request size, updates per request, inserted bytes, snapshot size (the core's document limit).

## Linux engine setup

Two WebKitGTK choices must be made before the first web process starts, and upstream Wry offers no option for either. The candidate therefore builds against a pinned copy of Wry 0.58.2 with a small reviewed patch (`apps/desktop-web/vendor/wry`, diff in `patches/wry-0.58.2-sorite.patch`) that adds `wry::set_engine_options`. The Tauri 2 host's `main` sets it once:

```mermaid
flowchart LR
  A[main] --> B{sandbox preflight}
  B -- tools or namespaces missing --> X[stop with instructions]
  B -- ok --> C{renderer decision}
  C --> D[wry::set_engine_options]
  D --> E[Tauri creates the WebView]
  E --> F[first paint]
  F -- GPU path kept --> G[check web process holds the render node]
  G -- no --> H[switch view to software, cache for next start]
```

- **Sandbox, on by default.** The preflight checks for bubblewrap and xdg-dbus-proxy and tries the namespaces WebKit needs (a few milliseconds). If anything is missing, the app stops with the cause and the fix, in a dialog and on stderr (stderr only in self-test and benchmark runs). Where AppArmor restricts unprivileged user namespaces (Ubuntu 23.10 and later), the fix it prints is an AppArmor profile for the Sorite executable that allows `userns`. Packages will ship that profile (task 012), and CI installs it for its build instead of lifting the restriction. It never runs unsandboxed on its own: only WebKit's `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1` turns the sandbox off, and the window then says so. Inside Flatpak, WebKit uses the portal's sub-sandbox. If a web process dies before the frontend connects, the app explains and exits. Later crashes reload the view (at most 3 a minute).
- **Renderer, `--renderer auto|gpu|software`.** `auto` turns accelerated compositing off for this view only when no usable GPU render node exists, the node's kernel driver is software-only (`vgem`, `vkms`), or an earlier run found the GPU path unused. Otherwise it keeps WebKit's default (DMA-BUF included) and checks once after the first paint whether the web process holds the render node open. If it does not, the view switches to software compositing and `renderer-probe.json` in the config directory applies the choice before creation from then on. WebGL's renderer string cannot decide: WebKit reports "Apple GPU" everywhere. DMA-BUF is never disabled globally. Under WSL2 (WSLg) the GPU is `/dev/dxg` (Mesa's d3d12 driver), not a DRM render node; it counts as a GPU and the after-paint check accepts it.
- **Renderer diagnostic.** One stderr line at start names the outcome and why: `sorite: renderer GPU|software compositing (reason); GPU device …; display Wayland|X11[, WSL][, GDK_BACKEND=…]`. Render nodes that exist but cannot be opened are named, with the usual fix (membership of the `render` group). The `libEGL warning: …`, `MESA-LOADER` and `ZINK: vkCreateInstance failed` lines that follow come from Mesa probing drivers inside WebKit's processes; they appear even with software compositing (reproduced under a headless Wayland compositor with no GPU) and are not errors in themselves. Sorite does not hide them.

Tests: `scripts/sandbox_check.py --assert` fails unless every web process has its own PID, network and mount namespaces (and user namespace when not root), a seccomp filter, only loopback networking, and no view of the workspace or configuration. CI runs it, the self-test, `input_check.py` and `keyboard_ime_check.py` as the runner's unprivileged user.

Limitations that remain:

- **Network process.** WebKit's network process is not sandboxed by WebKitGTK. The frontend makes no network requests (CSP, bundled assets only), so it handles only the custom protocol, but a compromised web process could still ask it to fetch.
- **X11.** Under X11 WebKit binds the X server socket into the web process sandbox (checked: `/tmp/.X11-unix` and `DISPLAY` are visible inside it). X11 does not isolate clients, so a compromised web process could read input from, or send events to, other windows on the same display. Only Wayland isolates clients from each other.
- **GTK popups on Wayland.** Sorite opens no GTK popups of its own: its menus are HTML, and its native dialogs are GTK dialogs with the main window as their parent. The popups GTK creates belong to WebKit: `<select>` lists, WebKit's own context menu where Sorite shows none, and tooltips for `title` text. GTK 3 on Wayland prints `Tried to map a popup with a non-top most parent` when one of those is shown while another popup is open (for example a tooltip during a `<select>` list); that popup is then not shown. This is a hypothesis from GTK's source and reports, not reproduced here (the headless compositor used has no pointer input).
- **IME pre-edit.** Upstream Wry calls `set_enable_preedit(false)` on the view's input method context, so IBus and fcitx show composition text in their own window instead of inline in the editor. The vendored copy keeps that behaviour unchanged. Whether inline pre-edit works with CodeMirror needs a real CJK input method and is part of task 012.

The patch is temporary. The upstream plan:

1. Propose to Wry an engine options API for WebKitGTK (sandbox and hardware acceleration policy, applied when the web context and view are created), the same shape as `set_engine_options` but per `WebContext`.
2. Propose to Tauri a `linux.webkit` configuration entry that passes it through.
3. Once both are released, drop `vendor/wry` and the `[patch.crates-io]` entry. Until then every Wry update means re-applying the diff and reviewing it again.

