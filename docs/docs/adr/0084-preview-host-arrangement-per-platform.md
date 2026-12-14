# 0084: Preview host arrangement per platform

- Status: Proposed (2026-12-14), implemented in NF-021, for the owner's review at checkpoint C (NF-026).
- Date: 2026-12-14
- Builds on [0044 §5](./0044-native-workbench-and-editor.md#5-webviews-on-demand) (WebViews on demand) and [0028](./0028-rendering-runtime-independence.md) (the pinned Wry sandbox patch); design: [Preview host](../architecture/preview-host.md)

## Context

ADR 0044 asks for one `PreviewHost` interface and lets each platform choose its arrangement by measurement: an isolated host or, for first-party content where the memory comes back, an in-process control. The Stage C experiment measured only Linux: an in-process WebKitGTK kept 93 MiB after closing, and an isolated host returned everything for about 170 ms more per open. NF-021 had to build the host, deliver the Markdown preview on it, and record an arrangement per platform without claiming one that was not exercised. Containment is never weakened to fit an embedding limit (platform amendment, 2026-12-10).

## Decision

1. **Linux, X11: isolated host, embedded.** `axiom-preview-host` is a separate package (WebKitGTK never enters the `axiom` process). The workbench starts it through the process supervisor, without secrets in its environment, and embeds its window in the workbench window by reparenting. The host checks the WebKitGTK sandbox (bubblewrap and seccomp, or the Flatpak sub-sandbox) before anything loads and refuses with a reason when it is missing.
2. **Linux, Wayland: isolated host, separate window.** The same host; Wayland has no embedding of another process's surface, so the preview opens in its own window, the accepted presentation fallback. The boundary is unchanged.
3. **Windows and macOS: unavailable for now.** The host greets with a refusal ("not available on this system yet") and the tab explains it. An in-process control (allowed for first-party content by ADR 0044 rule 4) or a WebView2 or WKWebView isolated host is chosen only after reclamation has been measured there, in a later package, with this ADR amended.
4. **One channel for every arrangement.** Crate `ide-preview-channel`, version 1: typed JSON lines, size, rate and queue bounds, a host that breaks a rule is ended. The workbench side (`apps/desktop/src/preview_host.rs`) knows nothing about the arrangement beyond the parent window it passes in `Place`.
5. **Lifecycle as ADR 0044 rule 5.** Created on first show, ended on close or after 60 s hidden, never warm; ping every 2 s while shown, 5 s without an answer ends a hung host, and the tab offers Reload.
6. **Extension web panels (amended in NF-022).** An extension's page runs in the same host program started with `--panel <extension id>`: one process per extension, never the preview's host or another extension's, its own origin (`sorite-panel://<extension id>`), incognito data, its own scheme and content policy (inline script and style only), and `window.sorite.post` as its only way out. Channel version 2 adds `Panel` and `PanelMessage`. On macOS the arrangement for panels is an **isolated host in its own window**, not an in-process WKWebView: extension content is third-party (ADR 0044 rule 4), the embedding-side code would otherwise run beside the core, and the per-extension data split should rest on a process boundary. The written review is in [Extension user interface](../architecture/extension-ui.md#macos-arrangement-for-panels-security-review). Until it is built and verified on a Mac, the macOS host refuses. No manifest field declares a panel before the Tier 3 page contract (owner decision, NF-022).

## Consequences

- Linux gets the Markdown preview with all of the engine's memory returned when the tab closes, for one extra process start per open. Measured on a Linux VM under Xvfb: an open preview adds about 160 MiB (host and web processes); 30 s after closing, the process tree is 0.7 to 1.6 MiB above where it started, after 1, 20 and 100 cycles alike; a preview opens in about 300 ms (median; slowest of 99 opens 470 ms). Details in the [NF-021 ledger](../roadmap/native-frontend-validation.md#nf-021-preview-host).
- Windows and macOS users of the native workbench have no Markdown preview until the next measurement; the WebView workbench (the default) still has it everywhere.
- The Wayland window and the X11 focus hand-over (keys are withheld from the embedded window while the workbench has the keyboard) are platform-specific code inside the host, not in the workbench.
- The host serves only its page; images and other resources need a core-served, trust-checked resource route, added when a preview needs one.

## Alternatives considered

- **In-process WebKitGTK on Linux.** Rejected: measured to keep 93 MiB after close, and it would load WebKitGTK into the workbench.
- **Keep one warm host for all previews.** Rejected by ADR 0044 rule 5 (never warm); the open cost is accepted.
- **XEmbed or GtkSocket.** Not used: GTK 3's socket needs a GTK parent; the workbench is a winit window, so the host reparents its own X11 window instead.
- **Ship Windows and macOS with an unmeasured arrangement.** Rejected: the task requires the arrangement to follow measurement, and unmeasured behaviour is not claimed.

## Validation

Channel fuzzing and limit tests (`ide-preview-channel`), window tests with a fake host (life, hidden end, refusal, crash, hang, rule breaking, clicks and links), the real host under Xvfb in CI (sandbox namespaces and seccomp of the web process, no page scripts, clean end), and the reclamation workload (`tools/perf/preview_reclamation.py`). Panels: a hostile-page test on the real host (network, files, other schemes, workers, frames, navigation, storage across extensions, flooding) and fake-host tests of one process per extension. Pending: Wayland, Windows, macOS, physical hardware and a screen reader (ledger PV-12, PV-13).
