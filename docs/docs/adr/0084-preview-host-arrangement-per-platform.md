# 0084: Preview host arrangement per platform

- Status: Proposed (2026-12-14), implemented in NF-021, for the owner's review at checkpoint C (NF-026). **Amended 2026-12-16** after the NF-027 checkpoint review: Windows and macOS arrangements chosen on measured evidence ([below](#amendment-2026-12-16-windows-and-macos)). **Accepted by the owner on 2026-12-16** with the amendment ([owner decision](#owner-decision-2026-12-16)). **Amended 2026-12-17:** physical-machine checks deferred to the end of Phase 5 ([below](#amendment-2026-12-17-checks-deferred)).
- Date: 2026-12-14
- Builds on [0044 §5](./0044-native-workbench-and-editor.md#5-webviews-on-demand) (WebViews on demand) and [0028](./0028-rendering-runtime-independence.md) (the pinned Wry sandbox patch); design: [Preview host](../architecture/preview-host.md)

## Context

ADR 0044 asks for one `PreviewHost` interface and lets each platform choose its arrangement by measurement: an isolated host or, for first-party content where the memory comes back, an in-process control. The Stage C experiment measured only Linux: an in-process WebKitGTK kept 93 MiB after closing, and an isolated host returned everything for about 170 ms more per open. NF-021 had to build the host, deliver the Markdown preview on it, and record an arrangement per platform without claiming one that was not exercised. Containment is never weakened to fit an embedding limit (platform amendment, 2026-12-10).

## Decision

1. **Linux, X11: isolated host, embedded.** `axiom-preview-host` is a separate package (WebKitGTK never enters the `axiom` process). The workbench starts it through the process supervisor, without secrets in its environment, and embeds its window in the workbench window by reparenting. The host checks the WebKitGTK sandbox (bubblewrap and seccomp, or the Flatpak sub-sandbox) before anything loads and refuses with a reason when it is missing.
2. **Linux, Wayland: isolated host, separate window.** The same host; Wayland has no embedding of another process's surface, so the preview opens in its own window, the accepted presentation fallback. The boundary is unchanged.
3. **Windows and macOS: unavailable for now** (replaced by the [2026-12-16 amendment](#amendment-2026-12-16-windows-and-macos): isolated host in its own window for the preview; extension panels refused). The host greets with a refusal ("not available on this system yet") and the tab explains it. An in-process control (allowed for first-party content by ADR 0044 rule 4) or a WebView2 or WKWebView isolated host is chosen only after reclamation has been measured there, in a later package, with this ADR amended.
4. **One channel for every arrangement.** Crate `ide-preview-channel`, version 1: typed JSON lines, size, rate and queue bounds, a host that breaks a rule is ended. The workbench side (`apps/desktop/src/preview_host.rs`) knows nothing about the arrangement beyond the parent window it passes in `Place`.
5. **Lifecycle as ADR 0044 rule 5.** Created on first show, ended on close or after 60 s hidden, never warm; ping every 2 s while shown, 5 s without an answer ends a hung host, and the tab offers Reload.
6. **Extension web panels (amended in NF-022).** An extension's page runs in the same host program started with `--panel <extension id>`: one process per extension, never the preview's host or another extension's, its own origin (`sorite-panel://<extension id>`), incognito data, its own scheme and content policy (inline script and style only), and `window.sorite.post` as its only way out. Channel version 2 adds `Panel` and `PanelMessage`. On macOS the arrangement for panels is an **isolated host in its own window**, not an in-process WKWebView: extension content is third-party (ADR 0044 rule 4), the embedding-side code would otherwise run beside the core, and the per-extension data split should rest on a process boundary. The written review is in [Extension user interface](../architecture/extension-ui.md#macos-arrangement-for-panels-security-review). Until it is built and verified on a Mac, the macOS host refuses. No manifest field declares a panel before the Tier 3 page contract (owner decision, NF-022).

## Consequences

- Linux gets the Markdown preview with all of the engine's memory returned when the tab closes, for one extra process start per open. Measured on a Linux VM under Xvfb: an open preview adds about 160 MiB (host and web processes); 30 s after closing, the process tree is 0.7 to 1.6 MiB above where it started, after 1, 20 and 100 cycles alike; a preview opens in about 300 ms (median; slowest of 99 opens 470 ms). Details in the [NF-021 ledger](../roadmap/native-frontend-validation.md#nf-021-preview-host).
- ~~Windows and macOS users of the native workbench have no Markdown preview until the next measurement.~~ Since 2026-12-16 they have it in a separate window; extension panels stay refused there (amendment below).
- The Wayland window and the X11 focus hand-over (keys are withheld from the embedded window while the workbench has the keyboard) are platform-specific code inside the host, not in the workbench.
- The host serves only its page; images and other resources need a core-served, trust-checked resource route, added when a preview needs one.

## Alternatives considered

- **In-process WebKitGTK on Linux.** Rejected: measured to keep 93 MiB after close, and it would load WebKitGTK into the workbench.
- **Keep one warm host for all previews.** Rejected by ADR 0044 rule 5 (never warm); the open cost is accepted.
- **XEmbed or GtkSocket.** Not used: GTK 3's socket needs a GTK parent; the workbench is a winit window, so the host reparents its own X11 window instead.
- **Ship Windows and macOS with an unmeasured arrangement.** Rejected: the task requires the arrangement to follow measurement, and unmeasured behaviour is not claimed.

## Validation

Channel fuzzing and limit tests (`ide-preview-channel`), window tests with a fake host (life, hidden end, refusal, crash, hang, rule breaking, clicks and links), the real host under Xvfb in CI (sandbox namespaces and seccomp of the web process, no page scripts, clean end), and the reclamation workload (`tools/perf/preview_reclamation.py`). Panels: a hostile-page test on the real host (network, files, other schemes, workers, frames, navigation, storage across extensions, flooding) and fake-host tests of one process per extension. Pending: Wayland, Windows, macOS, physical hardware and a screen reader (ledger PV-12, PV-13).

## Amendment 2026-12-16: Windows and macOS

The owner's NF-027 checkpoint review asked for the Windows and macOS hosts to be completed under this ADR, with arrangements chosen by measured memory reclamation, start-up cost and containment, process isolation kept for third-party content, and separate windows accepted.

### Arrangement

| Platform | Markdown preview | Extension panels |
|---|---|---|
| Windows | **Isolated host, its own window.** `axiom-preview-host` with WebView2 through Tao and the pinned Wry. One WebView2 browser process per host, with its own user-data folder (`%TEMP%\sorite-webview\<pid>`, removed after the host ends), incognito, no developer tools. Every request that leaves the browser goes to a proxy that is never there (`--proxy-server=http://127.0.0.1:9 --proxy-bypass-list=<-loopback>`), WebRTC may use no UDP outside it, SmartScreen, out-of-process UI and pings are off. A `WEBVIEW2_*` variable in the environment (which could change how WebView2 runs) makes the host refuse. A GUI-subsystem program, so no console host starts beside it | **Refused with a reason.** A panel page's script reached a loopback UDP listener through WebRTC (a STUN request) despite the content policy, the dead proxy and `--force-webrtc-ip-handling-policy=disable_non_proxied_udp` |
| macOS | **Isolated host, its own window.** The same host with WKWebView: incognito (non-persistent data store), no developer tools; WebKit's WebContent processes run under WebKit's own sandbox as system services | **Refused with a reason.** The same finding: the hostile page's WebRTC STUN request reached the loopback UDP listener; WebKit has no public switch that disables WebRTC and the content policy does not cover it |
| Linux | Unchanged (embedded on X11, own window on Wayland) | Unchanged: the hostile-panel test, now including WebRTC, passes |

No in-process control was chosen on either system. The preview is first-party, so ADR 0044 rule 4 would allow one, but the isolated host returns the engine's memory on close (below), and it keeps WebView2 and WebKit out of the workbench process. Embedding the host's window inside the workbench window was not attempted on Windows or macOS: a separate window is accepted, and it keeps the boundary simple.

The preview runs no page script, so the WebRTC finding does not apply to it: the real-host test checks on all three systems that a script in the previewed page does not run and that a remote image, frame and refresh leave the page in place. On Windows the dead proxy also stops any request that would leave the browser. Panels can be offered on Windows or macOS once a mechanism that stops WebRTC is found and passes the hostile-page test there (for example an engine switch or a policy that turns it off). That needs a new decision; nothing in the host loosens to get there.

### Evidence

All of it comes from GitHub-hosted CI runners (virtual machines). It is engineering evidence, not hardware evidence; the hardware rows of the [owner-run kit](../testing/owner-run-kit.md) stay pending.

| | Windows (`windows-latest`; runs 49701330656 and 49706027646) | macOS (`macos-latest`; real host run 49706027646, reclamation run 49709857600) |
|---|---|---|
| Real host: preview served, page script refused, page stays in place, clean end | Pass in both. First page 2.5 s and 8.0 s in the test (cold start of WebView2 on a fresh runner), 7 WebView2 processes with 2 renderers (no `--no-sandbox`, `--disable-gpu-sandbox` or remote debugging), host ends 297 and 339 ms after its input closes, web processes gone 2.6 and 2.8 s later | Pass. First page 3.3 s in the test (4.4 to 4.5 s in earlier runs), host ends 51 to 84 ms after its input closes; WebContent processes gone 57 ms later in this run, about 10 and 13.7 s later in two earlier runs (launchd ends them; the test allows 30 s on macOS) |
| Panels | Refused with the WebRTC reason (test) | Refused with the WebRTC reason (test) |
| Workbench tree before any preview | 56.2 and 55.3 MiB (USS) | 126.6 MiB (RSS) |
| While a preview is open (above before) | +122.2 / +119.1 MiB (cycle 1), +122.9 / +124.6 (20), +108.6 / +110.3 (100) | +161.3 MiB (cycle 1), +152.2 (20), +152.0 (100): host, WebContent, Networking and GPU processes |
| 30 s after closing (above before) | +0.7 / +1.1 MiB (cycle 1), +0.8 / +1.6 (20), −19.8 / −20.8 (100) | +0.3 MiB (cycle 1), +1.8 (20), +1.8 (100) |
| Open time in the workbench (`preview` workload) | first 1258 / 1509 ms; later opens median 1097 / 1145 ms, p95 1331 / 1515 ms, slowest 1625 / 2346 ms (99 opens each) | first 3198 / 1477 ms; later opens median 1486 / 1341 ms, p95 2119 / 1517 ms, slowest 2434 / 1615 ms (99 opens each; runs 49706027646 and 49709857600) |

Memory is USS of the workbench, the preview host and every engine process it started; on macOS the WebKit processes started after the workbench are counted with its tree because launchd, not the host, is their parent. In the first Windows run the open tree also held `conhost.exe` (the host was a console program); as a GUI-subsystem program it starts none, and the second run's tree has no console host (8 processes: workbench, host, 6 WebView2). The first macOS run read no memory at all: psutil is refused USS for another process on macOS without root, and the script then reported zeros as a pass. The script now uses RSS on macOS and reports `ok: false` for any mark it could not read; the second run read every mark. RSS counts shared pages in each process, so macOS figures are not comparable with the USS and PSS of the other systems; the difference from `before` is what shows reclamation.

On both systems the memory comes back within the 15 MiB limit the Linux task set (at most 1.8 MiB above the start after 100 cycles), at the cost of about 1.1 to 1.5 s per open on these runners. That is the trade ADR 0044 rule 5 accepts (never warm). Open time on hardware is a pending row.

## Owner decision, 2026-12-16

The owner accepted the completed work, the automated validation and this amended record:

- The isolated, on-demand preview host is accepted on Linux, Windows and macOS, with separate windows where required.
- Refusing third-party extension panels on Windows and macOS is accepted as a **deliberate security limitation**. They stay disabled until a properly reviewed containment mechanism passes the hostile-content tests. That work is scheduled with the Phase 4 executable extension runtime (P4-036; it proposed no containment for panels, [ledger](../roadmap/phase-4-validation.md#p4-036)). PV-13 stays an outstanding requirement and is not marked verified.
- **The dead proxy is not a general-purpose security boundary.** It closes the one observed leak (a refused navigation requested before the refusal) for a page that runs no script; nothing else may rely on it.
- Preview start-up optimisation is a Phase 4H follow-up (P4H-004). No permanently warm preview processes.

## Amendment 2026-12-17: checks deferred {#amendment-2026-12-17-checks-deferred}

Under the owner's standing verification policy of 2026-12-17 ([ADR 0098](./0098-verification-policy-and-frontend-roles.md)), the physical-machine parts of this decision are no longer a gate before the end of Phase 5. They are run in the final Phase 5 production qualification checkpoint (FINAL-000):

- the Markdown preview in a real window on Wayland, Windows and macOS (PV-12);
- memory reclamation and start-up measured on physical machines.

The arrangement itself is unchanged: an isolated host on every platform, with CI-runner measurements recorded above.

These are **not** deferred:

- **Extension web panels on Windows and macOS stay refused.** Enabling them still needs a reviewed containment that passes the hostile-page test (PV-13). That is a security requirement, not a hardware check, and stays scheduled with the Phase 4 executable extension runtime.
- **The dead proxy is still not a general security boundary.**
