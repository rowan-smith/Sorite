# 0027: Tauri 2, React and CodeMirror 6 as a candidate frontend over the Rust core

- Status: Proposed (feasibility only; does not supersede [0002](./0002-ui-framework.md) unless approved)
- Date: 2026-12-06

## Context

The egui frontend ([0002](./0002-ui-framework.md)) is small and fast, but every piece of commodity editor behaviour (IME preview, bidirectional text, ligatures, accessibility of the text area, multi-cursor, folding, search UI) has to be written by hand, and the backlog of such items keeps growing (P0-4 accessible editor, P1-4 graphemes, IME). 0002 rejected a WebView because it adds a browser engine and "duplicates document state between Rust and JavaScript".

Phase 2.5 asks whether that second objection can be removed: a WebView frontend where the Rust core stays authoritative and the editor holds only a revision-tagged replica. The core is already independent of egui (`ide-core` has no UI dependency), so a second frontend replaces only the presentation layer.

## Decision (proposed)

Build a separate, reversible candidate in `apps/desktop-web` and decide on migration only after the [feasibility assessment](../roadmap/phase-2-5-feasibility.md):

- **Tauri 2** hosts the window and is the only channel between the WebView and the core. It exposes a small set of typed app commands and no Tauri plugins (no filesystem, shell, dialog or HTTP access from JavaScript).
- **One session-owner thread** holds the `Ide`. Commands reach it through a bounded channel and are processed in order; nothing else touches the session.
- **React** renders the workbench. **CodeMirror 6** renders and edits text as a replica of the Rust document.
- **Document sync**: the editor sends incremental UTF-16 changes against an explicit base revision; Rust validates and applies them through the existing `Document::apply` and history, or answers *behind* with the backend changes since that revision. The client rebases its unconfirmed edits over those changes (`@codemirror/collab`), so typing never waits for IPC. Details: [WebView frontend bridge](../architecture/desktop-web.md).
- **One undo history**: CodeMirror's history extension is not used; undo and redo are core commands whose results arrive as backend changes.
- `apps/desktop-web/src-tauri` is its **own Cargo workspace**, excluded from the root, so the existing CI jobs do not need WebKitGTK and the egui app is untouched.

## Alternatives considered

| Option | Why not (now) |
|---|---|
| Keep egui and build the missing editor features | Remains possible; the assessment compares cost and evidence. Retaining egui is the fallback outcome. |
| Electron | Bundles Chromium and Node per app; larger memory and disk cost, and Node in the privileged process. The specification excludes it as default. |
| Monaco instead of CodeMirror | Owns its own model and undo per editor, heavier bundle, workers; harder to keep a pure replica. |
| Send whole documents or use a CRDT | Whole documents cost O(n) per keystroke; a CRDT duplicates authority and history. Central revision ordering with client-side rebase is enough for one owner. |
| Apply edits synchronously before display | Every keystroke would wait for an IPC round trip. |

## Consequences

- Positive (expected, to be verified): mature IME, bidi, accessibility and editor features from the browser and CodeMirror; faster UI iteration in React; theming through CSS variables.
- Negative: a browser engine adds processes and memory (measured in the assessment, whole process tree); a JavaScript toolchain and npm supply chain join the project; behaviour differs between WebKitGTK, WKWebView and WebView2; the bridge is a new trust boundary that must validate every input.
- Tauri 3 is in alpha (3.0.0-alpha.6, November 2026). The candidate pins Tauri 2.13; an upgrade is a later decision.

## Validation

Tasks 001–004 of the Phase 2.5 queue. Evidence and the recommendation are in [Phase 2.5 feasibility](../roadmap/phase-2-5-feasibility.md#recommendation).

Outcome of task 004: the replica bridge is correct against the real core. On a GPU-less VM the candidate starts 7–8× slower and uses 2.4–3.4× the memory of egui. The recommendation is to measure on desktop hardware and verify IME and accessibility before migrating. This ADR stays Proposed until the owner decides.

Extended feasibility (004A–004J) compared Tauri 3 and Servo as alternative hosts. The runtime choice is proposed separately in [0028](./0028-rendering-runtime-independence.md): Tauri 2 + Wry, Tauri 3 when stable, Servo deferred.
