---
title: Dependency management
---

# Dependency management

The project is AGPL-3.0-or-later, and the draft [CLA](https://github.com/rowan-smith/legendary-rotary-phone/blob/main/CLA.md) would let the owner also license it commercially. Third-party code must therefore be licensed permissively, or under weak copyleft used unmodified. GPL-only or AGPL-only dependencies would block commercial licensing and are not accepted.

`cargo deny check` (run in CI, configured in `deny.toml`) enforces:

- **licences**: MIT, Apache-2.0, BSD, ISC, Zlib, BSL-1.0, Unicode-3.0, Unlicense, 0BSD, CDLA-Permissive-2.0, plus the bundled font licences OFL-1.1 and Ubuntu-font-1.0;
- **advisories**: RustSec vulnerabilities fail the build; yanked crates are rejected;
- **sources**: crates.io only.

Current exceptions and notes:

| Crate | Licence | Why it is acceptable |
|---|---|---|
| `option-ext` (via `dirs`) | MPL-2.0 | File-level copyleft, used unmodified. |
| `notify` (`ide-core`) | CC0-1.0 | Public-domain dedication, used unmodified; also an exception in the WebView app's `deny.toml`. |
| `epaint_default_fonts` | OFL-1.1, Ubuntu-font-1.0 | Fonts may be bundled; their notices must ship with binary releases (packaging ticket). |
| `self_cell` | Apache-2.0 OR GPL-2.0-only | Used under Apache-2.0. |
| `r-efi` | MIT OR Apache-2.0 OR LGPL-2.1-or-later | Used under MIT/Apache-2.0. |

Direct dependencies with a security or platform role:

| Crate | Licence | Why |
|---|---|---|
| `tempfile` (`ide-core`) | MIT OR Apache-2.0 | Exclusively created, randomly named temporary files and atomic publish, including no-clobber creation. Already used by tests. |
| `win32job` (`ide-process`, Windows only) | MIT OR Apache-2.0 | Safe wrapper for job objects (kill-on-close) so whole process trees can be owned on Windows without `unsafe` in this repository. Pulls in the `windows` bindings crate. |
| `unicode-segmentation` (`ide-text`) | MIT OR Apache-2.0 | Extended grapheme clusters for caret movement and deletion (UAX #29), maintained by the unicode-rs project; no `unsafe` needed here. |
| `rfd` (desktop) | MIT | Native open-folder and save dialogs. Built with only the `xdg-portal` backend on Linux, so no GTK dependency; Windows and macOS use the system dialogs. |
| `rfd` (WebView app, macOS and Windows only) | MIT | The same crate for the WebView app's native confirmations and folder chooser where GTK is not used. Linux keeps GTK dialogs, which the app already links through WebKitGTK. |
| `portable-pty` (`ide-terminal`) | MIT | Pseudo-terminals on Unix and Windows (ConPTY) from the WezTerm project, so the terminal is a real one without `unsafe` in this repository. Pulls in `nix`, `filedescriptor`, `serial2` (BSD-2-Clause OR Apache-2.0), `shared_library` and `winapi`/`winreg` on Windows. |
| `vt100` (`ide-terminal`) | MIT | Terminal emulator (screen, scrollback, modes) on top of `vte`; small and maintained. |
| `egui_kittest` (desktop, dev only) | MIT OR Apache-2.0 | Drives the real `eframe` app headlessly through AccessKit for UI tests; not shipped. |
| `notify` (`ide-core`) | CC0-1.0 | The platform file watchers (inotify, FSEvents, ReadDirectoryChangesW) behind one API; used with non-recursive watches only ([ADR 0031](../adr/0031-shared-watcher-and-ignore-service.md)). Pulls in `notify-types`, `inotify` (ISC), `fsevent-sys` (MIT) on macOS. |
| `ignore`, `globset` (`ide-core`) | MIT OR Unlicense | Git's ignore rules and glob matching from ripgrep; used for the shared exclusion service and search scopes rather than a new matcher. |
| `spdx` (`ide-extensions`) | Apache-2.0 | Checks the `license` of manifest format 5 against SPDX expression syntax and the SPDX licence list (EM-002). Evaluated against a bespoke parser and display-only text: a bespoke parser would have to copy and maintain the licence and exception lists, and display-only text could not refuse invalid values. Maintained by Embark Studios and used by `cargo-deny`. Default features off: no licence texts, no detection, and only `smallvec` as a dependency. The cost is the identifier tables (about 125 KB of source). |
| `sha2` (`ide-toolchains`) | MIT OR Apache-2.0 | SHA-256 and SHA-512 for verifying managed tool downloads and recording unpacked files (013C). RustCrypto project. |
| `ureq` (`ide-process`, feature `outbound`) | MIT OR Apache-2.0 | The one outbound HTTP client (PF-012), used only inside `ide_process::outbound`; crates that make requests enable the feature. `deny.toml` bans other client crates (`reqwest`, `hyper` and others), allowing Tauri's own `reqwest` and `hyper` only as Tauri's dependencies. |
| `flate2`, `tar` (`ide-toolchains`) | MIT OR Apache-2.0 | Read `.tar.gz` tool archives. `flate2` was already in the tree through `ureq`. Sorite reads entries itself (it never uses `tar`'s own unpack) to enforce its path, link and size rules. |
| `zip` (`ide-toolchains`, `ide-artifacts`, `ide-extensions`) | MIT | Read `.zip` tool archives (Windows builds) and package artifacts; read and write extension packages (P4-035). Deflate only, default features off. |
| `resvg` 0.51 with `usvg` and `tiny-skia`, `svgtypes` 0.16 (`ide-svg`) | Apache-2.0 OR MIT; `tiny-skia` BSD-3-Clause | Draw the SVG icons of appearance packs (P4-035, [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md) D2). Only in the leaf crate `ide-svg`; see [the record below](#svg-icons). |
| `object`, `gimli`, `addr2line` (`ide-artifacts-native`) | MIT OR Apache-2.0 | Read ELF, PE/COFF and Mach-O files and their DWARF line tables for the native inspector (Phase 3 024). The gimli-rs readers used by the Rust standard library's backtraces; read-only features, default features off. |
| `iced-x86` (`ide-artifacts-native`) | MIT | x86 and x86-64 instruction decoder (decoder and Intel formatter only). Complete and maintained; safe Rust. |
| `redb` (`ide-index-store`) | MIT OR Apache-2.0 | The persistent index store engine (P4-003, [ADR 0100](../adr/0100-index-store-engine-and-layout.md)): an embedded, pure-Rust, copy-on-write B-tree store with atomic commits, a checksummed file format and a single-writer multi-reader mode. Chosen over SQLite (C code, needs a C toolchain on every platform) and purpose-built segment files (more code of ours, the whole key index in memory) on measured corpus workloads. Its only dependency is `libc`. It contains about 40 `unsafe` blocks (file range locks, an optimised file backend, hashing); it is used unmodified, and a damaged file is caught by its integrity check on every open, with engine panics turned into a rebuild. |
| `yaxpeax-arm`, `yaxpeax-arch` (`ide-artifacts-native`) | 0BSD | AArch64 instruction decoder. 0BSD is a public-domain-equivalent permissive licence. |
| `rustc-demangle`, `cpp_demangle` (`ide-artifacts-native`) | MIT OR Apache-2.0 | Demangle Rust (legacy and v0) and Itanium C++ symbol names; `cpp_demangle` with default features off. |
| `msvc-demangler` (`ide-artifacts-native`) | MIT OR NCSA (used under MIT) | Demangles MSVC C++ symbol names (`?name@scope@@…`) in native listings and symbol tables, next to the other two demanglers in `names.rs`. Owner-approved 2026-12-17 (MV-3). Safe Rust (`#![deny(unsafe_code)]`), `no_std` with `alloc`; its dependencies `bitflags` and `itoa` are already in the tree. It recurses without a depth limit (a stack overflow near 200 nested levels), so Sorite parses only names within 4,096 bytes and 64 nesting-opening bytes. A name that is too long, too deep or does not parse is shown as written. |
| `rustix` (`ide-core`, `ide-process`, Unix only) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Safe wrappers for `O_NOFOLLOW`/`O_NONBLOCK` opens, Linux `renameat2` exchange, process-group signals and `waitid(WNOWAIT)`, so the workspace keeps `unsafe_code = "forbid"`. Already in the tree through `tempfile`. |
| `keyring-core`, `windows-native-keyring-store` (Windows), `apple-native-keyring-store` with `keychain` (macOS), `zbus-secret-service-keyring-store` with `rt-async-io-crypto-rust` (other Unix) (`ide-credentials`) | MIT OR Apache-2.0 | The operating system's credential store for the shared credential service ([ADR 0091](../adr/0091-credential-store.md), Phase 3 036): Credential Manager, the Keychain and the Secret Service, maintained together by the `keyring` project. Replaces the Windows access-list file and its `unsafe` exception E-01, so no Sorite crate needs `unsafe` for secrets. The Secret Service store uses `zbus` (already in the tree) and pure-Rust crypto, so no OpenSSL or libdbus. `secret-service` and `zbus` are also named directly (other Unix, default features off, the versions already in the tree) only to read why the Secret Service could not be opened: a missing bus or provider may use the private file, a locked or stalled one may not. |
| `zeroize` (`ide-credentials`) | MIT OR Apache-2.0 | Clears secret values from memory when dropped. RustCrypto project; already in the tree. |

### SVG icons (`ide-svg`) {#svg-icons}

The owner approved `usvg`, `resvg` and `tiny-skia` on 2026-12-11 on the condition that this record exists (ADR 0065, D2).

- **Features.** `resvg` is built with default features off: no text, no system font discovery, no font memory-mapping, no embedded raster images. `usvg` keeps a reader for compressed SVG that cannot be turned off; it is never reached, because `ide-svg` accepts only plain text and hands over a document that is already parsed.
- **Weight.** 18 crates join the root lockfile. All of them carry MIT, Apache-2.0, BSD-2-Clause or BSD-3-Clause licences, which `deny.toml` already allows.
- **Unsafe code.** `ide-svg` forbids it, and `usvg`, `resvg`, `roxmltree` and `svgtypes` have none. By lines that mention `unsafe`: `tiny-skia` 151 (SIMD and pixel casts), `rgb` 75, `arrayref` 12, `strict-num` 8, `tiny-skia-path` 3, `simplecss` 1.
- **Security review.** `ide-svg` parses the document with a strict XML reader (no DTD), accepts a short list of elements and attributes, and bounds elements, depth, path commands, flattened segments, references, transforms, coordinates and the estimated drawing cost before the renderer sees anything. The fuzzer (`crates/ide-svg/tests/svg_fuzz.rs`, two million inputs in the scheduled run) found one hang while this was written: `tiny-skia` did not finish an arc with a radius of 1e38. Numbers beyond 100,000 are refused for that reason.
- **Cancellation.** A drawing cannot be interrupted once it has started. The bounds keep the largest accepted icon under 50 ms in a release build on the development machine (26 ms measured); [the specification](../architecture/appearance-packs.md#pathological-assets-and-cancellation) says what happens if one still takes too long.

### WebView candidate (`apps/desktop-web`)

The Phase 2.5 candidate ([ADR 0027](../adr/0027-webview-frontend-candidate.md)) is a separate Cargo workspace with its own `Cargo.lock` and `deny.toml`, and an npm package with `package-lock.json`. Its review is in [Phase 2.5 feasibility](../roadmap/phase-2-5-feasibility.md#dependency-review). Additional exceptions in its `deny.toml`:

| Crate | Licence | Why it is acceptable |
|---|---|---|
| `cssparser`, `cssparser-macros`, `dtoa-short`, `selectors` (via `tauri-utils`) | MPL-2.0 | Servo's HTML/CSS parsing, used to process the bundled `index.html`; file-level weak copyleft, used unmodified. |

Tauri's `test` feature is enabled for `src-tauri` tests only (`tests/ipc_fuzz.rs`). It adds no crate: it compiles Tauri's mock runtime, so IPC requests can be sent through the app's real handlers and permission checks without a window. Shipped builds never enable it.

`ts-rs` (MIT) is a dev-only dependency of `src-tauri`, and an optional feature of `sorite-session-host` that only those tests enable. It renders the wire types as TypeScript for the contract drift test and is never in a shipped build. It is widely used and small (the crate plus its derive macro), and it understands the serde attributes the wire types already use.

`@codemirror/language` (MIT, pinned 6.13.1) is a direct npm dependency since task 007, for bracket matching and the fold gutter. It was already in the tree at that version through `@codemirror/commands`, so the lockfile gained no packages. Its parser framework (Lezer) is not used: highlighting still comes from the core's Tree-sitter.

`@codemirror/merge` (MIT, pinned 6.13.0, same author and release process as the rest of CodeMirror) is a direct npm dependency since task 007, for the read-only Compare with Saved view. Its dependencies were already in the tree, so the lockfile gained one package. It is loaded only when a comparison opens: a separate 23 kB chunk (8.2 kB gzip) in `npm run build`, not part of the main bundle. Writing our own side-by-side diff was the alternative; it would duplicate the alignment, collapsing of unchanged lines and change highlighting that this package already maintains.

On Linux Tauri links the system WebKitGTK and GTK 3 libraries (LGPL-2.1+, dynamically linked, not bundled).

**Vendored, patched Wry.** `apps/desktop-web/vendor/wry` is Wry 0.58.2 (Apache-2.0 OR MIT, licence files kept) with the Sorite patch (`patches/wry-0.58.2-sorite.patch`). It sets WebKitGTK's sandbox and hardware-acceleration policy before the first web process, which upstream cannot do yet ([ADR 0028](../adr/0028-rendering-runtime-independence.md)). Since Phase 3 it also runs scripts through `evaluate_javascript`, which replaced the deprecated `run_javascript` in WebKitGTK 2.40 (Tauri already requires 2.40), and drops a `v2_42` branch that named a feature no crate defines and could never build; both removed the only compiler warnings in the WebView build. `Cargo.toml` pins `wry = "=0.58.2"` and redirects it with `[patch.crates-io]`. To update: copy the new release from the registry, apply the patch, review the diff, run the isolation and functional checks, and change the pin. Remove the copy once upstream has an option. `gtk`, `webkit2gtk` and `wry` are direct Linux dependencies of the candidate for the startup dialog and the engine options. All three were already in its tree at the same versions.

The experimental hosts under `apps/desktop-web/hosts/` have their own lockfiles and are not part of the product. The Tauri 3 + Wry host passes the same policy. The Servo host does **not**: Servo, Stylo, WebRender and SpiderMonkey bring 76 MPL-2.0 crates that this policy does not allow, plus 3 open advisories. No exception has been added, because the Servo runtime is not selected. See [004I](../roadmap/phase-2-5-feasibility.md#004i--licensing-and-maintenance).

Slint was not chosen as the UI toolkit partly because its open-source licence is GPL-3.0 ([ADR 0002](../adr/0002-ui-framework.md)).

### Candidate dependencies reviewed, not added (PF-003)

The executable-extension evaluation looked at these crates on 2026-12-09. **None is a dependency**; any adoption needs its own review, `cargo deny` and an ADR ([evaluation](../roadmap/extension-runtime-evaluation.md)).

| Crate | Version | Licence (crates.io) | Fits the allow list? | Role it would have |
|---|---|---|---|---|
| `wasmtime` | 51.0.1 | Apache-2.0 WITH LLVM-exception | Yes (corrected 2026-12-26); the owner still decides about it ([plan](../roadmap/extension-runtime-plan.md#exceptions)) | WebAssembly component runtime; also `tree-sitter`'s `wasm` feature |
| `wasmer` | 7.6.0 | MIT | Yes | Alternative WebAssembly runtime |
| `wasmi` | 2.0.5 | MIT/Apache-2.0 | Yes | WebAssembly interpreter |
| `wit-bindgen` | 0.64.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Yes (under MIT or Apache-2.0) | Guest bindings (extension side, not Sorite) |
| `mlua` | 0.12.3 | MIT | Yes | Lua or Luau embedding |
| `rhai` | 1.27.0 | MIT OR Apache-2.0 | Yes | Embedded scripting |
| `deno_core`, `v8` | 0.414.0, 158.1.0 | MIT (binding crates; V8's own licence not checked) | To check | Embedded JavaScript |
| `rquickjs` | 0.15.0 | MIT | Yes | Embedded JavaScript (QuickJS) |
| `boa_engine` | 0.22.0 | Unlicense OR MIT | Yes | Embedded JavaScript in Rust |
| `landlock` | 0.4.8 | MIT OR Apache-2.0 | Yes | Linux self-restriction of an extension process |
| `seccompiler` | 0.5.0 | Apache-2.0 OR BSD-3-Clause | Yes | Linux system-call filters |
| `birdcage` | 0.8.1 | GPL-3.0-or-later | **No** | Cross-platform sandbox; excluded by the licence policy |

## Accepted advisories {#accepted-advisories}

A security notice fails the check. The owner can accept one for a while: by its id, for one version of one crate, in development CI only. `deny.toml` names it, `tools/ci/advisories.toml` records the approval, and `tools/ci/advisories.py` fails in CI when the review is overdue (at most 30 days), when another affected version appears, when the crate is not used any more, or when any policy file leaves out a notice without a record. Accepting a notice corrects nothing. Each is looked at again before anything is given to the public, and one that is still open then needs its own decision of the owner.

### RUSTSEC-2026-0724: `zbus` 5.19.0 {#rustsec-2026-0724}

| | |
|---|---|
| Approved | 2026-12-27 by the owner, for development CI |
| Review by | 2027-01-26, and before any public distribution |
| Affected | `zbus` before 6.9.0; here 5.19.0, on Linux and other Unix systems, not on Windows and macOS |
| Rating | CVSS 5.5: availability only, no secrets read and nothing changed |

**What it is.** `zbus` speaks D-Bus, the message bus of Linux desktops. It ends its connection for good when a message has a flag or a header field that it does not know, although D-Bus asks programs to ignore those. Any program that may send Sorite a message can cause it: every program of the same person on the session bus, unless a sandbox filters the bus. Such a program could end Sorite altogether, so an attack gains little by this. A newer program that sends something new by accident is as likely.

**Where it comes from.**

- `sorite-desktop` → `eframe` 0.38.0 → `egui-winit` 0.38.0 → `accesskit_winit` 0.34.2 → `accesskit_unix` 0.24.1 → `zbus`, and from there also → `atspi` 0.29.0 → `atspi-common` and `atspi-proxies` 0.13.0 → `zbus`: what a screen reader reads.
- `ide-credentials` → `zbus-secret-service-keyring-store` 1.0.1 → `secret-service` 5.2.0 → `zbus`: the Secret Service. The session host of the WebView application has this path too.

**What it does to Sorite** (Ubuntu 24.04, `dbus-daemon` 1.14.10, the real accessibility bus and a real gnome-keyring, one message with an unknown flag; `dbus-daemon` 1.14 does not pass on unknown fields, other buses may):

| Connection cut | Seen |
|---|---|
| None (comparison) | The accessibility tree answers, before and after assistive technology is switched off and on |
| Accessibility bus | **The tree does not answer any more**, and nothing tells the person. Typing and saving go on as before (0.05 s or less until the file is written), Sorite uses no more processor time, does not end and reports nothing. Switching assistive technology off and on connects again |
| Session bus, accessibility | The tree goes on answering. Sorite no longer notices when assistive technology is switched on or off, until it is started again |
| Session bus, credential store | Every use of the store failed until Sorite was started again. **Corrected in Sorite**: a failed call is tried once more on a new connection (`a_lost_connection_to_the_store_is_made_again`, in CI with a real keyring) |

So the editor stays usable, and a person who depends on a screen reader can lose it. What a reader says at that moment was not tried.

**Why there is no upgrade yet.** `accesskit_unix` up to 0.24.2, the newest, and `atspi` up to 0.30.0 ask for `zbus` 5 (crates.io, 2026-12-27), and `atspi`'s main branch does too. Both projects have the move under way ([AccessKit 927](https://github.com/AccessKit/accesskit/issues/927), [atspi 391](https://github.com/odilia-app/atspi/pull/391); found by a search, their discussions could not be read). `egui-winit` has to follow with a release. The `zbus` project gives security corrections to its newest version only, and its branch for version 5 does not have this one.

**The credential store alone could move**: `zbus-secret-service-keyring-store` 2.0.0 and `secret-service` 6.0.0 use `zbus` 6, and `ide-credentials` compiles with them (three errors in its tests only). It was tried and not taken. The notice would stay, because accessibility needs version 5 as well; Sorite would hold two D-Bus libraries and five more packages, among them `zruntime` 0.2 and `zocket` 0.2, which nobody here has reviewed and which would carry secrets. The new connection above covers the same failure today.

**Backport.** 13 added lines in three files of `zbus` 5.19.0 make it ignore unknown flags and fields. A small program with the original loses its connection by either one, and with the change by neither. The change has no `unsafe` and touches no interface. To use it, Sorite would keep a copy of the crate (1.2 MB, 18,500 lines) under `[patch.crates-io]`, compare it with every release and still need this exception, since the notice goes by the version number. It is **not used now**. It is the recommended way if no release exists when the review is due or something is to be given to the public.

**When the exception goes.** When `accesskit_unix` (through `egui-winit`) has a release on `zbus` 6.9.0 or later: upgrade it with the credential store, remove the entry in `deny.toml` and its record. The check fails by itself once 5.19.0 is gone. Accessibility is not switched off to be rid of the dependency.

## Adding or updating a dependency

1. Check licence, maintenance activity, transitive dependencies and `unsafe` use. Vendored or patched code in this repository is first-party for the [unsafe policy](../adr/0064-unsafe-rust-exception-policy.md): a patch may not add `unsafe` unless it is in the [register](./unsafe-exceptions.md).
2. Add the version to `[workspace.dependencies]` in the root `Cargo.toml`.
3. Commit `Cargo.lock` (and `docs/package-lock.json` for documentation dependencies).
4. Run `cargo deny check` and the full test suite.
5. Explain the choice in the pull request; significant ones get an ADR.

Duplicate versions of transitive crates (mostly from the windowing stack) are reported as warnings, not errors.

## Agent process containment

Reviewed for AG-012 on 2026-12-19 ([ADR 0102](../adr/0102-agent-process-containment.md); the owner approved the dependency with revision 2, subject to this review).

| Crate | Used by | Licence | Maintenance | Added to the tree | Why |
|---|---|---|---|---|---|
| `signal-hook` 0.4.6, default features off | `ide-process` on Unix (the agent process supervisor) | MIT OR Apache-2.0 | vorner/signal-hook, widely used; 0.4.6 current at review | `signal-hook` only: `signal-hook-registry` and `libc` were already in the tree | Registers `SIGTERM`, `SIGINT`, `SIGHUP` and `SIGCHLD` to write a byte to a socket (`low_level::pipe::register`) through a safe API, so the supervisor's single `poll` loop handles them. Registering a handler directly would need `unsafe`, which the [policy](../adr/0064-unsafe-rust-exception-policy.md) does not allow in first-party code. Its own `unsafe` (the handler) is third-party code reviewed with the crate: the handler only writes to the descriptor, which is async-signal-safe |

## Allocator on Linux {#allocator}

Reviewed on 2026-12-28 ([ADR 0119](../adr/0119-jemalloc-on-linux.md); approved by the owner on condition of long verification).

| Crate | Used by | Licence | Maintenance | Added to the tree | Why |
|---|---|---|---|---|---|
| `tikv-jemallocator` 0.8, feature `unprefixed_malloc_on_supported_platforms` | `sorite` and `sorite-perf`, Linux only | MIT OR Apache-2.0; the jemalloc in it BSD-2-Clause | tikv/jemallocator, 0.8.0 of December 2026 current at review; brings jemalloc 5.4.0 | Itself and `tikv-jemalloc-sys` (`libc` and `cc` were there) | Gives freed memory back to the system. Needs a C compiler and `make` to build. No `unsafe` in our code |

## Native frontend

Dependencies of the native workbench and editor view ([ADR 0044](../adr/0044-native-workbench-and-editor.md)), reviewed in NF-001 on 2026-12-10. Sizes are of the compressed source package; maintenance is the last release on crates.io at review time.

| Crate | Used by | Licence | Maintenance | Size | Notes |
|---|---|---|---|---|---|
| `parley` 0.14.0 (pinned `=`) | `ide-editor-view` | Apache-2.0 OR MIT | Linebender; 0.14.0 released 2026-12-02 | 140 KiB | Text layout: shaping, bidirectional runs, line breaking, font fallback. Pinned exactly because its layout API changes between minor releases; upgrades are recorded here. 0.12.0 removed its AccessKit feature, so accessibility is built in the view (NF-005). Pulls in `fontique`, `harfrust`, `skrifa`, `read-fonts`, `icu_segmenter` (Unicode-3.0, about 4.3 MiB of segmentation data) |
| `fontique` 0.14.0 | through Parley | Apache-2.0 OR MIT | Same project as Parley | 64 KiB | System font enumeration and fallback. Fonts are never loaded from a workspace. Named directly with `fontconfig-dlopen`: egui's system font provider loads fontconfig at run time, and the shared `yeslogic-fontconfig-sys` cannot be linked for one and loaded for the other in one build |
| `swash` 0.2.10 | `ide-editor-view` | Apache-2.0 OR MIT | Last release 2026-07-17 | 236 KiB | Glyph scaling and rasterisation into the view's atlas, including colour emoji bitmaps (straight alpha) |
| `unicode-bidi` 0.3.18 | `ide-editor-view` | MIT OR Apache-2.0 | Servo project; last release 2024-12-16, stable algorithm | 60 KiB | Bidirectional paragraph levels for caret movement. Its age is acceptable: the Unicode algorithm changes rarely; review at each Unicode version |
| `unicode-segmentation` 1.13 | `ide-editor-view`, `ide-text` | MIT OR Apache-2.0 | unicode-rs | 112 KiB | Grapheme clusters for caret movement (already in the tree) |
| `accesskit` 0.25 | `apps/desktop` through eframe | MIT OR Apache-2.0 | Last release 2026-10-25 | 44 KiB | Platform accessibility trees (AT-SPI, UI Automation, NSAccessibility). Already in the tree through eframe; NF-005 builds the editor's text nodes on it |
| `wgpu` 30.0.2 and `egui-wgpu` 0.38.0 | `apps/desktop` through eframe's `wgpu` feature (NF-004) | MIT OR Apache-2.0 | gfx-rs; egui project | about 5 MiB of stripped binary | The second window renderer ([ADR 0045](../adr/0045-initial-renderer-and-caret.md)): the default on Windows (Direct3D 12) and macOS (Metal), the fallback on Linux. Brings `naga` and the platform graphics bindings. `cargo deny` licences, bans and sources pass |
| `softbuffer` 0.4.8 | Not used | MIT OR Apache-2.0 | rust-windowing; last release 2025-12-13 | — | Presents a CPU-rendered surface to a window. NF-004 kept the egui window and presents the retained surface as a texture inside it, so this stays out of the product unless a platform without any working renderer appears |
| `arboard` 3.7.0 | `apps/desktop` (NF-006 on Linux; every platform since NF-014) | MIT OR Apache-2.0 | 1Password; already in the tree through eframe's clipboard support on every platform, with the same features | none added | The X11 and Wayland primary selection (select to copy, middle click to paste), which egui does not offer, and reading the clipboard for the editor context menu's Paste (egui reads it only for a paste key). Opened on use; a failure turns it off or is reported |
| `winit` 0.30.13 | `apps/desktop` through eframe | Apache-2.0 | rust-windowing | — | Keyboard and input-method events. NF-006 tested dead keys, AltGr and composition on this version (X11 under Xvfb; injected events elsewhere); record the version again when it changes |
| `muda` 0.22.2 | `apps/desktop` on macOS only (`cfg(target_os = "macos")`), default features off | MIT OR Apache-2.0 | Tauri project; already in the WebView app's tree at the same version | 156 KiB | The native macOS menu bar, filled from the shared menu model ([UI-008 polish](../roadmap/unified-ui-validation.md#macos-menu-bar)). Adds two crates to the lockfile, `muda` and `keyboard-types` (MIT OR Apache-2.0); on macOS it also uses `objc2`, `objc2-app-kit`, `objc2-foundation`, `block2`, `crossbeam-channel`, `dpi`, `png` and `thiserror`, which eframe, winit and arboard already bring (with more AppKit features enabled). Not built on Linux or Windows. Binary-size impact on macOS to be read from CI's dev builds |
| `wry` 0.58.2 (vendored, patched), `gtk` 0.19, `gdkx11` 0.19 | `apps/preview-host` on Linux only (NF-021) | Apache-2.0 OR MIT; MIT | The same vendored Wry and the same gtk bindings as the WebView candidate | gdkx11 only (MIT) | The [preview host](../architecture/preview-host.md) is its own package with its own lockfile (outside the workspace, like `apps/desktop-web`), so WebKitGTK never enters the `sorite` process. It uses the vendored Wry with default features off (`os-webview`, `x11`) and the candidate's sandbox preflight. `gdkx11` (the version the gtk 0.19 bindings use; the candidate's Tauri tree has 0.18) embeds the preview's window in the workbench's X11 window |
| `raw-window-handle` 0.6 | `apps/desktop` (NF-021) | MIT OR Apache-2.0 OR Zlib | rust-windowing; already in the tree through winit | none added | Reads the workbench's X11 window id for the preview host |
| `wasmi` 2.0.6, default features off (`std`, `stable`, `auto-dispatch`, `validate`) | `apps/extension-host` only (EM-016B) | MIT/Apache-2.0 | wasmi-labs; no open advisory (`cargo deny`, 2026-12-28) | about 1.7 MB of the program's 2.0 MB, stripped | Interprets an extension's WebAssembly module. It makes and loads no machine code. Adds `wasmi_core`, `wasmi_ir`, `wasmi_collections` (same project and licence), `wasmparser` 0.228 (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT), `spin` (MIT), `libm` (MIT) and `bitflags`. The interpreter contains `unsafe` (the word is on about 310 lines of `wasmi` and 140 of `spin`): counted, not reviewed. That is why it runs in a process of its own and why a second layer follows (EM-016C). The package is outside the workspace, so no other crate can name it; `release_features.py` refuses it in product builds |
| `landlock` 0.4.8, `seccompiler` 0.5.0 | `apps/extension-host` on Linux only (EM-016C) | MIT OR Apache-2.0; Apache-2.0 OR BSD-3-Clause | The Landlock project; rust-vmm, used by Firecracker | small | They take files and system calls away from the process that runs an extension. Safe interfaces, so no exception for `unsafe`. Tried in the prototype first ([plan](../roadmap/extension-runtime-plan.md)). `libc` gives the numbers of the calls, `rustix` sets the limits; both were in the tree |
| `pulldown-cmark`, `toml_edit`, `memmap2` | `apps/extension-host` tests and samples only | MIT; MIT OR Apache-2.0 | Already used by Sorite, except `memmap2`, which comes with other packages | none shipped | Ordinary work for the sample extensions; an attempt to make memory executable |

Design assets (UI-002, reviewed 2026-12-11): the native workbench's icon set and the Sorite mark are the outline icons and the logo of the owner's interface prototype (`docs/static/design/sorite-ui-prototype.html`), supplied by the project owner for Sorite and used under the project's licence. They are SVG path data in `crates/ide-workbench/src/model/icons.rs`, not a package: no crate, font or icon library was added, and nothing is loaded at run time or from a workspace. Icons Sorite needed that the prototype lacks (output, tasks, AI, pin, split, the debugger steps, restart, outline, extensions, problems) were drawn for the project in the same 24-unit grid and stroke. The fonts are unchanged (owner decision 2026-12-11).

Duplicates: egui 0.38's system font provider uses `fontique` 0.13, `skrifa` 0.44 and `harfrust` 0.15, while Parley 0.14 uses `fontique` 0.14, `skrifa` 0.49 and `harfrust` 0.16. `cargo deny` reports them as warnings. They go away when every view's user text is shaped by the editor view's layout and eframe's `system_fonts` feature is dropped, or when egui moves to the same releases. NF-011 moved the shell's tab titles, paths and status text; the remaining views move in NF-012 to NF-017, and `system_fonts` stays until the last of them does.

