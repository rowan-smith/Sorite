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
| `zip` (`ide-toolchains`) | MIT | Read `.zip` tool archives (Windows builds), Deflate only, default features off. |
| `object`, `gimli`, `addr2line` (`ide-artifacts-native`) | MIT OR Apache-2.0 | Read ELF, PE/COFF and Mach-O files and their DWARF line tables for the native inspector (Phase 3 024). The gimli-rs readers used by the Rust standard library's backtraces; read-only features, default features off. |
| `iced-x86` (`ide-artifacts-native`) | MIT | x86 and x86-64 instruction decoder (decoder and Intel formatter only). Complete and maintained; safe Rust. |
| `yaxpeax-arm`, `yaxpeax-arch` (`ide-artifacts-native`) | 0BSD | AArch64 instruction decoder. 0BSD is a public-domain-equivalent permissive licence. |
| `rustc-demangle`, `cpp_demangle` (`ide-artifacts-native`) | MIT OR Apache-2.0 | Demangle Rust (legacy and v0) and Itanium C++ symbol names; `cpp_demangle` with default features off. |
| `rustix` (`ide-core`, `ide-process`, Unix only) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Safe wrappers for `O_NOFOLLOW`/`O_NONBLOCK` opens, Linux `renameat2` exchange, process-group signals and `waitid(WNOWAIT)`, so the workspace keeps `unsafe_code = "forbid"`. Already in the tree through `tempfile`. |
| `keyring-core`, `windows-native-keyring-store` (Windows), `apple-native-keyring-store` with `keychain` (macOS), `zbus-secret-service-keyring-store` with `rt-async-io-crypto-rust` (other Unix) (`ide-credentials`) | MIT OR Apache-2.0 | The operating system's credential store for the shared credential service ([ADR 0091](../adr/0091-credential-store.md), Phase 3 036): Credential Manager, the Keychain and the Secret Service, maintained together by the `keyring` project. Replaces the Windows access-list file and its `unsafe` exception E-01, so no Sorite crate needs `unsafe` for secrets. The Secret Service store uses `zbus` (already in the tree) and pure-Rust crypto, so no OpenSSL or libdbus. `secret-service` and `zbus` are also named directly (other Unix, default features off, the versions already in the tree) only to read why the Secret Service could not be opened: a missing bus or provider may use the private file, a locked or stalled one may not. |
| `zeroize` (`ide-credentials`) | MIT OR Apache-2.0 | Clears secret values from memory when dropped. RustCrypto project; already in the tree. |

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
| `wasmtime` | 51.0.1 | Apache-2.0 WITH LLVM-exception | No: needs an exception (licensing question 4) | WebAssembly component runtime; also `tree-sitter`'s `wasm` feature |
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

## Adding or updating a dependency

1. Check licence, maintenance activity, transitive dependencies and `unsafe` use. Vendored or patched code in this repository is first-party for the [unsafe policy](../adr/0064-unsafe-rust-exception-policy.md): a patch may not add `unsafe` unless it is in the [register](./unsafe-exceptions.md).
2. Add the version to `[workspace.dependencies]` in the root `Cargo.toml`.
3. Commit `Cargo.lock` (and `docs/package-lock.json` for documentation dependencies).
4. Run `cargo deny check` and the full test suite.
5. Explain the choice in the pull request; significant ones get an ADR.

Duplicate versions of transitive crates (mostly from the windowing stack) are reported as warnings, not errors.
