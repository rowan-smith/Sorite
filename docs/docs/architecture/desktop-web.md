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

Revisions are the core's `Revision` counter (one step per primitive change) and travel as decimal strings so JavaScript never rounds them.

```mermaid
sequenceDiagram
  participant C as CodeMirror
  participant B as bridge client
  participant R as Rust owner
  C->>C: local transaction (shown at once)
  B->>R: sync(base = confirmed, updates)
  alt base is current
    R->>R: validate all, apply each update via Document::apply
    R-->>B: applied(revision, length)
    B->>C: confirm own updates
  else core changed since base
    R-->>B: behind(changes since base)
    B->>C: apply backend changes, rebase unconfirmed edits
    B->>R: sync(base = new confirmed, rebased updates)
  end
```

- **One request in flight per document.** Edits made meanwhile wait as unconfirmed updates and go in the next request. Typing is never blocked on IPC.
- **Updates** are lists of `{fromUtf16, toUtf16, insert}` in the coordinates of the document before that update (CodeMirror `ChangeSet` order), plus an undo hint (`typing`, `deleting`, `standalone`), whether a caret move sealed the undo group first, and the selection after.
- **Validation before change.** The owner converts and checks every update against a scratch copy of the rope (structure-sharing clone): ranges ascending and non-overlapping, inside the document, not splitting a surrogate pair, limited count and bytes. One bad update rejects the request and changes nothing.
- **Backend-originated changes** (undo, redo, reload, proposals, AI edits) go through the core as before. The core keeps a bounded **change feed** per document (revision, UTF-16 range, inserted text). A `behind` answer carries the feed since the client's base. When the feed no longer reaches back that far, the answer is `resync` with a snapshot.
- **Unconfirmed edits are never dropped silently.** On `resync` with local edits, the client keeps them aside and shows a reconciliation banner instead of discarding them.
- **Undo and redo** are requests like any other: the client flushes its unconfirmed edits first, then asks the core, and applies the result as backend changes. CodeMirror's history is not loaded.
- **Save** waits for the queue to drain, then saves the confirmed revision through the existing safe-save path. The answer names the revision written; the client reports *saved* only if nothing was typed since.

## Coordinates

CodeMirror counts UTF-16 code units and treats every line break as one character. The core counts Unicode scalars and stores LF only (CRLF and BOM restored on save, see [text](./text.md)). The editor is configured with `lineSeparator: "\n"`, so a lone `\r` stays an ordinary character on both sides. Conversions use ropey's UTF-16 index; offsets inside a surrogate pair are rejected, never clamped.

## Security

- Tauri capabilities list only the app's own commands; no plugins are enabled. The CSP allows only bundled scripts.
- Paths from the WebView are workspace-relative and resolved by the core's workspace checks.
- The WebView cannot change trust, sharing or AI approvals. Those decisions need confirmation outside the WebView (task 005).
- Payloads are bounded: request size, updates per request, inserted bytes, snapshot size (the core's document limit).
