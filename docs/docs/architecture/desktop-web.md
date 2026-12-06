---
title: WebView frontend bridge (candidate)
---

# WebView frontend bridge (candidate)

:::info[Feasibility candidate]

This page describes `apps/desktop-web`, the Phase 2.5 candidate frontend ([ADR 0027](../adr/0027-webview-frontend-candidate.md)). The egui app in `apps/desktop` remains the product frontend until the owner approves a migration.

:::

The candidate is a Tauri 2 window whose WebView runs React and CodeMirror 6. The WebView never touches files, processes or the network. It sends typed commands to the Tauri host, which forwards them to one thread that owns the `Ide` session.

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

`Ide` has a single-owner `&mut` API. The host starts one owner thread that holds it and processes commands from a bounded channel in arrival order; each command carries a reply slot. Background work in the core wakes the owner through `IdeOptions::waker`; the owner calls `Ide::poll` and emits events. A full channel answers `busy` instead of queueing without limit.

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
| `changes` | Undo or redo ran; these are its changes | Applies them, restores the core's selection |
| `resync` | The feed no longer reaches the base | Replaces the text; local edits that could not be rebased are kept and shown |
| `saving` | A save of the base revision started | Waits for the `saved` event, whose state says whether the text is still dirty |

- **One request in flight per document.** Edits made meanwhile wait as unconfirmed updates (`@codemirror/collab` tracks and rebases them) and go in the next request, at most 512 updates or 4 MiB per request. Typing never waits for IPC.
- **Updates** are lists of `{from, to, insert}` in UTF-16 offsets of the text before that update, an undo hint from the CodeMirror user event (`typing`, `deleting`, `standalone`), a `seal` flag when the caret moved since the previous edit (a new undo step, as in the egui editor), and the selection after the last update.
- **Validation before change.** The core checks every update on a structure-sharing clone of the rope: ascending, non-overlapping ranges inside the text, no offset inside a surrogate pair, at most 1 024 updates, 16 384 changes and 16 MiB of text per request. One bad update refuses the whole request.
- **Change feed.** `after_changes` records every change (user, undo, redo, reload, proposals, AI) with its UTF-16 range in a per-document feed bounded to 4 096 entries and 4 MiB. Older revisions fall off and get `resync`.
- **Backend-originated edits** need nothing special: they change the document through the core as before, the host notices the revision moved and sends `documentChanged`, and the client pulls with an empty sync.
- **Undo and redo** queue behind unconfirmed edits and run in the core; CodeMirror's history extension is not loaded. Typing groups are the core's (words, as in the egui editor).
- **Divergence check.** Every answer carries the core's UTF-16 length; once nothing is unconfirmed the replica must have the same length, or the client resyncs from a snapshot.
- **Bounded backlog.** Above 5 000 unconfirmed updates (the core unreachable or very slow) typing pauses until the backlog drains; nothing is dropped. Failed requests retry with backoff up to 2 s.
- **WebView reload.** Unconfirmed edits are journaled in `sessionStorage` (per session generation and path, up to 1 MiB) as one composed change set with its base revision. After a reload the client asks for the changes since that base, rebases the journal over them and sends it.

## Coordinates

CodeMirror counts UTF-16 code units and treats every line break as one character. The core counts Unicode scalars and stores LF only (CRLF and BOM restored on save, see [text](./text.md)). The editor is configured with `lineSeparator: "\n"`, so a lone `\r` stays an ordinary character on both sides. Conversions use ropey's UTF-16 index; offsets inside a surrogate pair are rejected, never clamped.

## Security

- Tauri capabilities list only the app's own commands; no plugins are enabled. The CSP allows only bundled scripts.
- Paths from the WebView are workspace-relative and resolved by the core's workspace checks.
- The WebView cannot change trust, sharing or AI approvals. Those decisions need confirmation outside the WebView (task 005).
- Payloads are bounded: request size, updates per request, inserted bytes, snapshot size (the core's document limit).
