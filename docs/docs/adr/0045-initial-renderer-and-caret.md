# 0045: Initial renderer, editor presenters and caret default for the native application

- Status: **Proposed** (NF-004, 2026-12-10). For the owner's review at checkpoint A (NF-010). Provisional by rule: no physical hardware was available, so every figure behind it comes from a virtual machine with software rendering. Reviewed at checkpoint A (NF-010): confirmed unchanged, awaiting the owner's decision ([ledger](../roadmap/native-frontend-validation.md#renderer-and-caret-decisions-adr-0045)).
- Date: 2026-12-10
- Builds on [0044](./0044-native-workbench-and-editor.md) (native workbench, egui first; NF-004 chooses the initial renderer on evidence, wgpu is not irreversible, the retained software surface with damage tracking stays)
- Evidence: [validation ledger, NF-004](../roadmap/native-frontend-validation.md#nf-004-rendering-presenters-renderer-choice-retained-surface-caret); raw data `docs/docs/roadmap/data/native-frontend-nf004.json`; how it works: [native rendering](../architecture/native-rendering.md)

## Context

The native application draws its window with eframe, which offers two renderers: `glow` (OpenGL) and `wgpu` (Vulkan, Direct3D 12, Metal, or OpenGL ES). The editor view produces a scene (rectangles and glyph quads in physical pixels) that some code must put on screen. ADR 0044 asked NF-004 to put that behind one interface, keep the retained software surface, choose the initial renderer per platform from measurements, select it before the first window with overrides, and decide the caret blink from measured idle CPU against the budget of 0.05 s per 10 s.

What was measured (virtual machine, 4 vCPU, no GPU device, Mesa llvmpipe for OpenGL and lavapipe for Vulkan, Xvfb, scale 1; medians of 3 runs):

| Candidate | Idle PSS, small file (1280 × 800 / 3840 × 2160) | Text shown after start | Key to pixels, 900 K file, p95 | Frame CPU while typing (1920 × 1080 / 3840 × 2160) | CPU while the caret blinks, per 9 s (1280 × 800 / 3840 × 2160) |
|---|---|---|---|---|---|
| glow, mesh presenter | 95.7 / 122.1 MiB | 137 ms | 14.1 ms | 1.7 / 3.0 ms | 0.36 / 2.30 s |
| glow, retained presenter | 105.2 / 222.8 MiB | 144 ms | 14.7 ms | 1.7 / 3.7 ms | 0.35 / 2.59 s |
| wgpu, mesh presenter | 135.7 / 227.9 MiB | 165 ms | 17.8 ms | 6.0 / 14.7 ms | 0.44 / 2.76 s |
| wgpu, retained presenter | 148.4 / 361.6 MiB | 177 ms | 18.3 ms | 6.1 / 15.7 ms | 0.42 / 3.06 s |

At rest (unfocused, or focused after the blink has stopped) every candidate used no CPU. Windows CI runners have no OpenGL 2 driver: the application could not start there with glow (recorded in CI since Phase 2.5).

## Decision

1. **Presenters.** All drawing of the editor goes through one `Presenter` interface (scene in, pixels on the window out) in `apps/desktop/src/present.rs`, with two implementations: the **mesh presenter** (one textured mesh per view over the glyph atlas) and the **retained presenter** (the editor view's `raster::Retained` surface, uploaded to one texture per view where bands changed or the caret blinked). No view or model code names a renderer. **The mesh presenter is the default everywhere.** The retained presenter is the reference for tests (both draw the same pixels as the reference rasteriser) and an opt-in (`--presenter retained`). It does not lower CPU inside egui, which repaints the whole window on any change, and it costs two CPU copies of the editor area plus a texture: about 10 MiB at 1280 × 800 and 100 MiB at 4K.
2. **Renderers.** Both are built in (`axiom-desktop` feature `wgpu`, on by default; about 5 MiB of stripped binary). **Linux: glow** (on the measured machine it held about 40 MiB less at 1280 × 800 and 100 MiB less at 4K, started about 30 ms sooner, and had lower key-to-pixels latency). **Windows and macOS: wgpu** (Direct3D 12 or Metal). Machines without an OpenGL 2 driver cannot start glow at all; OpenGL is deprecated on macOS. In every case the other renderer is the fallback when the first cannot start.
3. **Selection before the first window.** The command line (`--renderer auto|glow|wgpu`, `--presenter mesh|retained`) wins, then the environment (`SORITE_RENDERER`, `SORITE_PRESENTER`), then `[native] renderer` in `settings.toml`, then the automatic choice. Unknown values are ignored and reported. The decision and its reason are logged on one line (`RUST_LOG=axiom=info`) and included in the performance reports.
4. **Caret.** `[native] caret = "auto"` (the default), `"blink"` or `"steady"`; `--caret` and `SORITE_CARET` override. **Auto is steady where the window is drawn in software, and blinks for 10 s after input then stays on where a GPU draws it.** A blink repaints the whole window. In software that cost 0.36 s per 9 s at 1280 × 800 and 2.3 to 3.1 s at 4K, 7 to 60 times the budget, whatever the presenter. Software rendering is known before the window only on Linux (no GPU device this user can open); elsewhere auto blinks.
5. **Revisable.** Changing a default is a one-line change in `renderer::auto` or `caret::auto`. At checkpoint A or later, hardware measurements may change it; the design does not.

## Alternatives considered

- **wgpu everywhere.** One renderer on all platforms and the path egui's authors favour. On the measured machine it cost about 40 MiB more memory and 30 ms more start-up on Linux, and three to five times the frame CPU in software. It stays the Linux fallback and becomes the Linux default if hardware measurements reverse the memory gap or glow is retired upstream.
- **Glow everywhere.** It cannot start on machines without OpenGL 2 (Windows CI runners, some virtual machines and remote sessions), and OpenGL is deprecated on macOS.
- **The retained surface as default, or as a child surface beside a GPU workbench.** Uploading damaged bands works and is exact, but egui still recomposites the whole window, so it saved no CPU and cost memory. A child surface per platform was not built: the measurements do not require it (ADR 0044's rule). It is the answer only if hardware shows that whole-window repaints are what costs.
- **A whole-window CPU renderer for egui** (third-party). Not adopted: the measured software OpenGL path is already cheaper than the GPU-style path on a machine without a GPU, and no CPU backend for egui 0.38 was shown to be correct and maintained.
- **An unbounded or always-on blink.** It would cost the blink's CPU forever while focused; the 10 s bound keeps the idle cost at zero after input stops.

## Consequences

- The application starts on machines without OpenGL 2 and records which renderer ran.
- Idle CPU at rest is zero on every candidate. With a GPU, the blink's cost for 10 s after input is unmeasured: a pending verification row in the ledger.
- Two renderer stacks are built and tested; CI starts the application with both on Linux (software) and with the automatic choice on the Windows and macOS runners.
- The retained surface stays a maintained presenter, covered by the presenter tolerance test and the damage tests.

## What would change this decision

- Hardware measurements at checkpoint A showing wgpu at or below glow's memory and start-up on Linux, or showing the blink's whole-window repaint within budget in software (then auto may blink everywhere).
- egui or eframe dropping or freezing the glow backend.
- A platform where neither renderer starts: then a child surface or a whole-window CPU path, with the retained surface as its basis.
