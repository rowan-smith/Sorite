---
title: Preview host
---

# Preview host

The native workbench draws no web content itself. Content that needs a browser engine, starting with the Markdown preview, is shown by a **preview host**: a separate Sorite process (`sorite-preview-host`) that owns one WebView, talks to the workbench over a small typed channel, and is ended when its tab closes. Design: [ADR 0044 §5](../adr/0044-native-workbench-and-editor.md#5-webviews-on-demand) and, per platform, [ADR 0084](../adr/0084-preview-host-arrangement-per-platform.md) (proposed).

## Four different things

The code and these pages keep four terms apart. Only the last one limits what hostile page content can do.

| Term | In Sorite | Gives | Does not give |
|---|---|---|---|
| In-process WebView control | Not used by the native workbench. WebKitGTK is never loaded into the `sorite` process | | |
| Browser subprocess | WebKitGTK's `WebKitWebProcess` and `WebKitNetworkProcess`, children of the preview host | Crash containment for page content | A boundary by itself |
| Isolated preview host | `sorite-preview-host`, started by the workbench through the process supervisor without secrets in its environment | All of the engine's memory back when it ends; the engine's embedding code out of the workbench process | A sandbox: it runs as the user |
| Enforceable sandbox | bubblewrap and seccomp around every web process (the pinned Wry patch), or the Flatpak portal's sub-sandbox | The only limit on compromised page content | Anything when it is missing: the host then refuses and loads nothing |

## Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Starting: tab first shown
    Starting --> Refused: sandbox missing / other system
    Starting --> Shown: Hello Enforced, page Ready
    Shown --> Hidden: tab not drawn
    Hidden --> Shown: drawn again
    Hidden --> Ended: hidden 60 s
    Shown --> Failed: crash, no Pong in 5 s, rule broken
    Failed --> Starting: Reload
    Shown --> Ended: tab closed
    Ended --> Starting: shown again
    Refused --> [*]
```

- **Created on first show, never kept warm.** Opening the tab starts the host; closing the tab ends it (stdin closed, then killed after 500 ms).
- **Hidden.** A tab that is not drawn hides its window at the end of the frame. After 60 s hidden the host is ended; showing the tab starts a new one.
- **Crash and hang.** Until its first page the host is starting: it builds its window and web engine before it reads messages, so it is not pinged then, and it must show that page within 25 s (the Hello and Ready limits together). Once it has shown a page the workbench pings every 2 s while shown; no answer within 5 s, an exit, or a broken channel rule ends the host, and the tab offers **Reload**. (Pinging a host still building its engine took a slow start for a hang: the Windows `first_open` failures closed at the P4-022 checkpoint.)
- **Nothing polls while hidden.** The ping stops while the window is hidden, and the page is not rebuilt.

## The channel

Crate `ide-preview-channel`: one JSON message per line on the host's stdin and stdout, version 2 (version 2 added the panel messages). The host greets first with its sandbox state; nothing is sent to a host that did not report `Enforced`.

| Direction | Messages |
|---|---|
| Workbench → host | `Show` (page HTML, theme as data, block to reveal), `Reveal`, `Place` (parent window and rectangle), `Visible`, `Focus`, `Ping` |
| Host → workbench | `Hello` (version, sandbox), `Ready`, `Clicked` (source block), `Link` (destination), `NoAnchor`, `FocusReturn`, `Pong` |
| Panel hosts only | `Panel` (the extension's document) and `PanelMessage` both ways; see [Extension user interface](./extension-ui.md#web-panels) |

Bounds, each with its overload behaviour:

- **Size.** A page is at most 2 MiB (longer documents show their start, with a note), a line from the host 4 KiB, a link 2 KiB. A longer line is a violation.
- **Rate.** At most 60 messages a second from the host, bursts of 120. Faster is a violation.
- **Queue.** At most 9 messages wait for the host, one per kind; a newer one of the same kind replaces the older (latest page, latest place).
- **Shape.** Unknown fields, kinds or versions, control characters and out-of-range placements or colours are violations. A violation ends the host and the tab says which rule was broken.

## The page

- Served by a custom scheme (`sorite-preview://page/index.html`) that serves only that page, with `Cache-Control: no-store` and the content policy below. Nothing else is reachable: there is no resource route yet, so images show a placeholder as in the WebView workbench.
- **Content policy:** `default-src 'none'; style-src 'unsafe-inline'; img-src 'none'; script-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'`. Scripts in the Markdown never run.
- **Navigation** is refused for everything but the served page; new windows are denied. A clicked link is reported to the workbench, which opens files in the workspace through the core (`follow_markdown_link`) and only notes web addresses.
- The theme arrives as data (colours and font size from the tokens), so the page follows light and dark themes.
- The engine runs incognito with developer tools, zoom, clipboard access and hardware acceleration off.

## Focus and keyboard

The keyboard stays with the workbench. The host's window does not take focus on a click, and on X11 its window does not receive key events while the workbench has the keyboard (X11 sends a key to the window under the pointer). Tab into the preview hands the keyboard over (`Focus`); Escape or a click back in the workbench returns it (`FocusReturn`). While a dialog, popup or the command palette is open, the preview is hidden, so it is never focusable under a confirmation and never covers one. Transient notifications shrink the preview so they stay visible.

## Markdown preview

The Markdown preview is the first user. The second is an extension's web panel: the same program started with `--panel <extension id>`, one process per extension, with its own scheme, content policy and data ([Extension user interface](./extension-ui.md#web-panels)).

The Markdown preview `Open Markdown Preview` opens it beside the document. The page follows the caret (the block under it is marked and revealed), a click in the page moves the caret to that block, and edits refresh the page after a 150 ms pause. The model (`ide_workbench::model::markdown_preview`) decides what to send and what each answer means; `markdown_preview_ui.rs` draws the frame with tokens and drives the host.

## Per platform

| Platform | Arrangement | State |
|---|---|---|
| Linux, X11 | Isolated host, window embedded by reparenting | Built and tested |
| Linux, Wayland | Isolated host, its own window beside the workbench | Built, not exercised |
| Windows | Isolated host (WebView2 through Tao and Wry), its own window; per-host data folder, dead proxy, GUI-subsystem program | Built; tested and measured on CI runners. Extension panels refused (WebRTC) |
| macOS | Isolated host (WKWebView through Tao and Wry), its own window; non-persistent data store | Built; tested on CI runners. Extension panels refused (WebRTC) |

Measurements and the reasons are in [ADR 0084](../adr/0084-preview-host-arrangement-per-platform.md) and the [NF-021 ledger](../roadmap/native-frontend-validation.md#nf-021-preview-host).
