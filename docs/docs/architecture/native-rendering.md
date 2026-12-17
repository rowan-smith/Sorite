---
title: Native rendering
sidebar_label: Native rendering
---

# Native rendering

How the native application puts the editor on screen. It covers the presenters, the window renderer, how the renderer is chosen, and the caret. The decision and its evidence are in [ADR 0045](../adr/0045-initial-renderer-and-caret.md) (proposed). The defaults are provisional until they are measured on hardware.

```mermaid
flowchart LR
  V[View paint] --> S[Scene: rectangles, glyph quads, carets]
  S --> P{Presenter}
  P -->|mesh, default| M[one textured mesh per view]
  P -->|retained| R[software surface per view, changed bands uploaded]
  M --> E[egui]
  R --> E
  E --> W{Window renderer}
  W -->|Linux default| G[glow: OpenGL]
  W -->|Windows and macOS default| U[wgpu: Direct3D 12, Metal, Vulkan]
```

## Presenters

The view knows nothing about the renderer. It paints a `Scene` in physical pixels: rectangles below the text, glyph quads over its glyph atlas, rectangles above, and the carets. A host hands each visible view's scene to one `Presenter` (`apps/desktop/src/present.rs`), along with a `Target`: the view's origin and size in pixels, the scale, and a slot (the pane).

- **Mesh presenter** (default). It builds one textured mesh per view. Solid rectangles use the atlas's white texel. The atlas texture is uploaded again only for the rows that changed.
- **Retained presenter.** It keeps the editor view's `raster::Retained` surface for each pane (at most four) and uploads only the damaged rectangles to a texture. The surface is cut into 16-pixel bands, and a band is redrawn only when the primitives touching it change. A caret blink costs the caret's rectangle.

Both presenters draw the same pixels. `presenters_draw_the_same_scene` rasterises their egui output on the CPU and compares it with `testing::rasterize`, at scales 1, 1.5 and 2, with translucent tints and a caret. No colour channel of any pixel may differ by more than 2 (all of them match exactly today).

:::note[Why the mesh is the default]

egui repaints the whole window on any change. So the retained surface saves no CPU inside it, and it holds two CPU copies of the editor area plus a texture: about 10 MiB at 1280 × 800 and 100 MiB at 4K on the measured machine. It stays as the test reference, the damage-tracking implementation, and the basis for a CPU window path if a platform ever has no working renderer.

:::

## Window renderer and how it is chosen

eframe draws the window with `glow` (OpenGL) or `wgpu`. Both are built in (`sorite-desktop` feature `wgpu`, on by default). The choice is made before the first window (`apps/desktop/src/renderer.rs`). The first source that gives a valid value wins:

1. `--renderer auto|glow|wgpu` and `--presenter mesh|retained` on the command line.
2. The `SORITE_RENDERER` and `SORITE_PRESENTER` environment variables.
3. `[native] renderer` in `settings.toml`.
4. The automatic choice: glow on Linux, wgpu on Windows and macOS.

Unknown values are ignored, and the reason line says so. If the chosen renderer cannot start (no OpenGL context, no wgpu adapter), the application tries the other one once. One line records the decision, for example `renderer glow (auto: Linux, no GPU device (software rendering)), presenter mesh (default), caret Steady [running: glow]`. It is logged at `RUST_LOG=sorite=info` and included in the `--perf-*` reports.

On Linux the host checks for a GPU device without opening a window. It looks for a DRM render node this user can open, ignoring software-only drivers, or for WSL's `/dev/dxg`. Without one, OpenGL and Vulkan are software rasterisers.

## Caret

`[native] caret` is `auto` (default), `blink` or `steady`. `--caret` and `SORITE_CARET` override it.

- **blink**: the caret blinks for 10 s after the last input or focus change (500 ms on, 500 ms off), then stays on, as the WebView's editor does (Phase 2.5H). The host asks egui for a repaint only at the next phase change, and for none once the blink has ended.
- **steady**: always on, never a repaint for the caret.
- **auto**: steady where the window is drawn in software (Linux without a GPU device), blink otherwise. A blink repaints the whole window. In software that cost 0.36 s of CPU per 9 s at 1280 × 800 and 2.3 to 3.1 s at 4K, against a budget of 0.05 s per 10 s.

At rest, focused or not, the editor uses no CPU with any renderer or presenter.

## Bounds

| What | Bound | When full |
|---|---|---|
| Retained surfaces | 4 (one per pane) | A further pane shares the last surface, which then redraws in full |
| Retained surface memory | 2 × width × height × 4 bytes per pane, plus one texture | Freed with the presenter |
| Glyph atlas | As before (`ide-editor-view`): cleared and rebuilt when full | The texture is uploaded again in full |
| Caret repaints | Two per second for 10 s after input, then none | — |
