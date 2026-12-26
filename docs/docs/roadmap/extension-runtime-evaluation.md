---
title: Extension runtime evaluation (written)
sidebar_label: Extension runtime evaluation
---

# Executable extension runtime: written evaluation

:::info[Status]

Phase 3A package PF-003, written 2026-12-09. **This page selects nothing.** It compares the candidates for running extension logic (Tier 2 in the [extension platform](../architecture/platform/extension-platform.md)), records what each one does not protect, and sets out the SDK requirements, the measurement plan for P4-036, and the licensing questions. The measured prototypes and the decision stay in P4-036. No dependency was added and no product code changed.

:::

## Answer first

- **Tiers 0 and 1 need no runtime.** Declarative data and declared adapters (a user-installed language server or debug adapter, started through the toolchain service) cover most language, debugger and theme extensions. Both already have most of what they need: the manifest, the LSP and DAP clients, `ide-process` supervision and the toolchain service.
- **Two candidates remain for executable logic:** WebAssembly components run by an embedded runtime, and supervised external processes speaking a versioned protocol. Each one could also host the other's language support (a process can embed a WebAssembly runtime; a JavaScript engine can be compiled to a component). P4-036 should prototype both against the same two contracts.
- **Three candidates are poor fits as the general runtime** for reasons this page states: an embedded scripting engine in the core process, a JavaScript runtime as the general host, and scripts in a WebView page. Native dynamic libraries stay rejected (ADR 0005, ADR 0042).
- **Fault isolation and sandboxing are different claims.** Only an operating-system mechanism stops code that has taken over its process from reaching the user's files and network. A WebAssembly runtime limits what a module can reach. It does not protect against a bug in the runtime itself, which runs inside Sorite's process. No candidate is called secure on a platform where its mechanism has not been verified, and none has been verified for Sorite yet.
- **The contract shape rules of ADR 0051 hold for every candidate.** This page proposes four additions to the owner: bounded sizes, no host callbacks across the boundary, explicit streaming, and errors as data.
- **Licensing:** the seven questions are listed with what each answer would change. No conclusion here depends on an answer, except where marked.

## Method and sources

Every claim about a third-party project was checked on 2026-12-09 against the project's current documentation, its crates.io record or its source. Each source is listed with its version and date in [Sources](#sources). A claim that could not be checked is labelled *unverified*. None of the candidates was measured, so this page gives no performance or memory numbers of its own. Where a figure is quoted, it is a third-party figure and is labelled as one.

Inputs from this repository:

- ADR 0005 (extension execution model);
- ADR 0012 (process supervision);
- ADR 0013 (bounded transports);
- ADR 0042 (ecosystem crates, no DLLs and no plugin ABI);
- ADR 0051 (registries and shape rules);
- ADR 0055 (extension platform);
- the [security model](../architecture/platform/security-model.md);
- `ide-process`: process-group and job-object ownership of trees, bounded output, redaction;
- `ide-extensions`: manifest formats 1 to 3 and the contract table;
- audit document 02 (extension architecture).

## Criteria

The requirements X-1 to X-12 are in the [extension platform](../architecture/platform/extension-platform.md#requirements). The criteria below are the ones PF-003 asks for. Each candidate section answers them in this order:

| Criterion | What is asked | Requirement |
|---|---|---|
| Security | What is isolated, by what, on which platform. Fault isolation is kept apart from sandboxing. What it does **not** protect. | X-1, X-4, X-6 |
| Performance and memory | What must be measured, and how (no invented numbers) | X-2, X-3, X-5 |
| Start-up and idle cost | What exists when no extension is active | X-2 |
| Portability | Linux, macOS and Windows on x86_64 and arm64 | X-7 |
| Author reach | Which languages authors can use | |
| Debugging and tooling | Whether ordinary tools work | X-11 |
| Maintenance burden | What Sorite must keep up with | X-9 |
| Dependency size | What enters Sorite's build or ships beside it | X-9 |
| Licences | Of the runtime and of anything an SDK would ship | X-10 |
| Proprietary extensions | What an extension must link or embed. Whether a proprietary extension is technically possible without linking core code. | Ecosystem objective |
| Remote workspaces | Where logic runs when the workspace is remote | X-8 |
| Contract descriptions | Whether bindings can be generated from `ide-contracts` | X-12 |

## Candidates

### 1. Declarative only (Tier 0)

**What it is.** The host interprets data from the manifest. Formats 1 to 3 exist today: themes, language mappings, regex decorations, commands with fixed actions, contract capabilities and menus. Toolchain probes became data with 013A.

- **Security.** No extension code runs. The risks are in the host's interpreters: regex cost (bounded today), large files, and paths that escape a root. **It does not protect** against a host interpreter bug that a crafted data file triggers; that is ordinary input validation.
- **Performance.** Registration costs a manifest parse and table inserts. Measure registration time and memory with 0, 10 and 100 installed extensions (the PF-001 driver already has `sorite-perf --extensions N`).
- **Start-up and idle.** Only the parsed data stays in memory.
- **Portability.** Everywhere the host runs.
- **Author reach.** Anyone who can write TOML or JSON. There is no logic.
- **Debugging.** The validator and diagnostics view only.
- **Maintenance.** Each new declarative feature is host code. There is pressure to add special-case actions instead of logic.
- **Dependencies, licences.** None new.
- **Proprietary extensions.** A data package links nothing. Licensing questions 2 and 3 still apply to schemas and samples.
- **Remote.** Data is read where the host runs.

**Fits:** themes, icons, keymaps, snippets, language and file mappings, settings schemas, menus, declarative views, workflows, probes and schema associations.

### 2. Declared protocol adapters (Tier 1)

**What it is.** A manifest names a tool and arguments. The toolchain service resolves the tool, and Sorite starts it under `ide-process` supervision. It speaks a protocol Sorite already implements: LSP or DAP, and later test or formatter protocols. The owner approved this tier with four rules (resolution only through the toolchain service, structured arguments, consent and trust, reconsent on material change).

- **Security.** **Fault isolation by process:** a crash, hang or memory growth is contained, and the supervisor restarts with backoff (ADR 0012). Process trees are owned: a process group on Unix; a kill-on-close job object on Windows (`ide-process` `platform.rs`). **It does not protect** the user's files, credentials or network. The tool runs with the user's full privileges and is not sandboxed. The consent prompt says so, as the approved rules require. An operating-system sandbox could be added per platform later (see [Operating-system mechanisms](#operating-system-mechanisms)), but most real language servers need to read the whole project, run build tools and fetch dependencies. A sandbox would therefore be opt-in per tool, not a default.
- **Performance.** One process per active adapter, the same as language servers today. Measure activation time to first response and the whole process tree's memory with the adapter idle. The existing fake language server and debug adapter are the drivers.
- **Start-up and idle.** Nothing until activation. An idle adapter is stopped after the grace period (the existing language-service policy).
- **Portability.** Wherever the user's tool runs. Sorite ships nothing.
- **Author reach.** Any language, because the author writes a standard server.
- **Debugging.** The author debugs their server with their own tools. Sorite's protocol log helps.
- **Maintenance.** It reuses the LSP and DAP clients. The new parts are manifest validation, the consent record and the diagnostics view.
- **Dependencies, licences.** None new in Sorite. The tool's own licence is the user's affair, because the user installed it.
- **Proprietary extensions.** Technically straightforward. The extension is a manifest, and the tool is a separate program that talks a public protocol. Licensing question 1 asks counsel to confirm the usual reading.
- **Remote.** The tool runs where the workspace is (`runs_on = "workspace"`), as language servers would.

### 3. WebAssembly components with host calls

**What it is.** The extension is a WebAssembly component. A runtime embedded in Sorite (or in a host process, see below) instantiates it. The only things it can reach are the host functions Sorite imports into it, described in WIT (the component model's interface language).

**Verified facts.**

- [Wasmtime](https://github.com/bytecodealliance/wasmtime) 51.0.1 is licensed Apache-2.0 WITH LLVM-exception.
- Its Tier 1 ("production ready") targets are x86_64 Linux, x86_64 macOS and x86_64 Windows (MSVC). `aarch64-apple-darwin` and `aarch64-unknown-linux-gnu` are Tier 2 ("almost production ready"). `aarch64-pc-windows-msvc` is Tier 3 ("not production ready").
- The component model and component-model async are Tier 1 proposals.
- `Config` has `consume_fuel` (execution "consumes fuel" to halt or yield) and `epoch_interruption`. Its documentation recommends a `ResourceLimiter` to bound a store's heap.
- Zed runs its extensions as components in Wasmtime with WIT bindings (`wasmtime::component::bindgen!` on the host, `wit_bindgen::generate!` in the guest). The host calls extensions asynchronously. Zed compiles Tree-sitter grammars to WebAssembly.
- Alternatives:
  - [Wasmer](https://github.com/wasmerio/wasmer) 7.6.0 is MIT;
  - [wasmi](https://github.com/wasmi-labs/wasmi) 2.0.5, an interpreter, is MIT/Apache-2.0;
  - `wit-bindgen` 0.64.0 is Apache-2.0 WITH LLVM-exception, Apache-2.0 or MIT.

Evaluation:

- **Security.** Capability-based reach: a module touches only its own linear memory and the functions it imports. This limits what *correct* runtime code lets a module do. **It does not protect** against a bug in the runtime or its code generator, because those run inside the trusted process with the user's full privileges. In-process placement puts tens of thousands of lines of compiler and runtime code into the trusted computing base. Host functions are part of the boundary too: a host call that reads a file is only as safe as its own checks. Combining it with a process (candidate 4) gives a second layer: the runtime runs in a supervised process, and an OS sandbox can be applied to that process.
- **Performance and memory.** To measure:
  - per-instance memory (linear memory plus runtime structures);
  - compile time per module, cold and with a code cache;
  - host-call round trip for a small value and for a 64 KiB buffer (copied across the boundary);
  - the runtime's effect on Sorite's binary size and start-up when no extension is loaded.

  ADR 0005 says the runtime "adds tens of MB". That is an estimate written in this repository, not a measurement, and P4-036 must replace it.
- **Start-up and idle.** Nothing should be instantiated at idle. The runtime's code is in the binary either way, unless it lives in a separate host process. Fuel and epoch interruption bound CPU time. A `ResourceLimiter` bounds memory.
- **Portability.** One module runs on every platform. Wasmtime's tier table leaves macOS arm64 and Linux arm64 at Tier 2 and Windows arm64 at Tier 3. That matters for X-7 (macOS arm64 is required), and P4-036 must confirm the status again on the day it decides.
- **Author reach.** Rust, C and C++ are mature. Other languages depend on componentisation toolchains, whose maturity varies and is *unverified* here: JavaScript through an embedded engine, Python, .NET and Go. Authors need a build step.
- **Debugging.** Weaker than native. Wasmtime has debugging support, but its state per platform is *unverified* here. Logging through a host function and the contract test kit are the dependable path.
- **Maintenance.** Wasmtime releases often: 51.0.1 is current, and crates.io showed an update on 2026-12-05. Following releases is ongoing work. WIT files would be generated from `ide-contracts`.
- **Dependency size.** The `wasmtime` 51.0.1 crate lists 58 direct dependency entries on crates.io (many optional and feature-gated). The full tree for a minimal configuration must be counted in P4-036 with `cargo tree`.
- **Licences.** Apache-2.0 WITH LLVM-exception is on `deny.toml`'s allow list (corrected on 2026-12-26; this page said otherwise). Whether it is acceptable for the runtime stays the owner's decision (licensing question 4). Wasmer and wasmi are MIT or MIT/Apache-2.0.
- **Proprietary extensions.** The extension is a separate binary module and links no Sorite code. It links its own guest bindings, generated from WIT. Whether a module loaded into Sorite's process is a separate work is licensing question 1. A permissive licence for the WIT files and guest bindings is licensing question 2.
- **Remote.** The module is portable, so it can run on either side. Host calls that touch files must run where the workspace is.
- **Unsafe code.** The runtime uses `unsafe` internally. `unsafe_code = "forbid"` applies to Sorite's own crates (outside the registered exceptions of [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)), and the dependency is reviewed like `rustix` (X-9).

### 4. Supervised external processes with a versioned protocol

**What it is.** This is the ADR 0005 direction. Each extension, or a shared extension host, is a separate process that speaks a versioned, framed protocol over its standard streams. `ide-process` supervises it like a language server.

- **Security.** **Fault isolation by process**, proven in Sorite for language servers and debug adapters. **It does not protect** files, credentials or network unless an OS sandbox is applied (see [Operating-system mechanisms](#operating-system-mechanisms)). Without one, an extension process has the user's privileges, the same as any program the user runs. With one, the protection depends on the platform's mechanism and must be verified per platform before it is claimed. A shared host for several extensions isolates them from Sorite but not from each other.
- **Performance and memory.** To measure:
  - process start and first-response time;
  - the whole tree's memory per active extension, including the language runtime's baseline;
  - round trip for small and 64 KiB messages over the framed transport, whose bounds are in ADR 0013.

  A chatty contract becomes slow here first, which is why the shape rules require coarse calls.
- **Start-up and idle.** No process until activation. Stop when idle. Restart with backoff. All of this is the existing language-service policy.
- **Portability.** The protocol is the same everywhere. The author ships a binary per platform or requires a runtime (Node.js, .NET, Python, the JVM), which raises the distribution and verification questions in the [extension platform](../architecture/platform/extension-platform.md#distribution).
- **Author reach.** Any language that can read and write framed JSON. An SDK library per language is optional convenience.
- **Debugging.** The best of the candidates. The author attaches their usual debugger to their own process.
- **Maintenance.** Sorite maintains the protocol definition, compatibility across versions and one reference SDK. Process supervision already exists.
- **Dependency size.** None in Sorite. The extension brings its own runtime.
- **Licences.** Nothing new in Sorite. For the SDK, see licensing question 2.
- **Proprietary extensions.** Technically the clearest separation. The extension links nothing from Sorite and may use no Sorite library at all. A generated SDK is optional. Whether that separation has the legal effect it is usually assumed to have is licensing question 1, for counsel.
- **Remote.** The process runs where `runs_on` says. The protocol already crosses a process boundary, so a remote transport changes the carrier, not the contract. Any remote transport needs separate approval.

### 5. Embedded restricted scripting engine

**What it is.** A small interpreter, such as Lua, Luau or Rhai, embedded in the core process. Host functions are exposed to it.

**Verified facts.**

- [mlua](https://github.com/mlua-rs/mlua) 0.12.3 is MIT. [Rhai](https://github.com/rhaiscript/rhai) 1.27.0 is MIT or Apache-2.0.
- Luau's sandbox documentation (luau.org/sandbox, read 2026-12-09):
  - It removes `io`, `package`, `dofile` and `loadfile`, and bytecode loading.
  - It makes built-in globals read-only and gives each script its own global table.
  - Interrupts are called "eventually". By default, "no memory limits are imposed".
  - The sandbox "isn't formally proven".
  - Trusted and untrusted code should be loaded into separate VMs.
  - Memory exhaustion "can still crash the host process".
- Rhai's safety chapter says the language is "designed to not bring down the host system". Its limits can all be turned off by the `unchecked` feature.

Evaluation:

- **Security.** Language-level restriction only. **It does not protect** against an interpreter bug, against memory exhaustion taking down Sorite (Luau states this), or against a long-running native host function. It provides no fault isolation: a crash in the interpreter is a crash of the core.
- **Performance.** Cheap to start. An interpreter is slower per operation. Measure instance memory and call cost.
- **Start-up and idle.** Small, but in process.
- **Portability.** Good. These are portable C, C++ or Rust.
- **Author reach.** Lua is well known to editor users (Neovim). Rhai is niche. These are not the languages of most language tooling.
- **Debugging.** Limited: logging and line errors.
- **Maintenance.** Sorite becomes responsible for a scripting API, its standard library surface and its sandbox configuration.
- **Dependency size, licences.** Small. MIT or MIT/Apache-2.0.
- **Proprietary extensions.** The extension is source text interpreted in process. Distributing it closed means obfuscation, not separation. Licensing question 1 applies.
- **Remote.** Runs where the core runs. This conflicts with `runs_on = "workspace"` when the core is on the UI side.

**Finding.** It conflicts with X-4 (no fault isolation) in the core process. Placed in a supervised process, it becomes a variant of candidate 4 with a fixed language, and there it is a reasonable option for small automation, not the general runtime.

### 6. JavaScript runtime (embedded or as a subprocess)

**What it is.** An embedded engine (V8 through `deno_core`, QuickJS through `rquickjs`, or Boa), or a separate Node.js, Deno or Bun process hosting extension code. VS Code works the second way: its documentation describes a local Node.js extension host, a web extension host and a remote Node.js host.

**Verified facts.**

- Licences on crates.io:
  - `deno_core` 0.414.0 is MIT;
  - the `v8` binding crate 158.1.0 is MIT (V8 itself is under its own licence, *unverified* here);
  - `rquickjs` 0.15.0 is MIT;
  - `boa_engine` 0.22.0 is Unlicense or MIT.
- Node.js's permission model is Stable since v23.5.0 and v22.13.0. It restricts fs, network, child processes, workers, addons, WASI and the inspector.
- The Node.js documentation says it "does not protect against malicious code" and is a "seat belt approach". It lists bypasses: existing file descriptors, `node:sqlite`, symbolic links, and workers not inheriting it.

Evaluation:

- **Security.**
  - *Embedded:* as candidate 5, with a much larger engine in the trusted process. **It does not protect** against engine bugs, which are a large historical attack surface, or against memory exhaustion of the core.
  - *Subprocess:* as candidate 4. The runtime's own permission flags are a seat belt by their maintainers' statement, not a sandbox. **It does not protect** against malicious code unless an OS mechanism is added.
- **Performance and memory.** A JavaScript runtime has a substantial memory baseline per process or isolate. The platform audit (`docs/audits/platform/02-extension-architecture.md`) notes Sorite has no idle headroom against the 150 MiB objective. Measure per-isolate and per-process baselines and start time. A second engine beside the WebView's is a cost of its own.
- **Start-up and idle.** Acceptable only if started on demand and stopped when idle.
- **Portability.** Good for Node.js and Deno binaries. Embedded V8 needs prebuilt libraries per target.
- **Author reach.** The largest pool of editor-extension authors (VS Code's ecosystem). This is the main argument for this candidate. Compatibility with VS Code's API is a separate, much larger question, and it is not proposed.
- **Debugging.** Good with a subprocess (the inspector protocol). Weaker embedded.
- **Maintenance.** Embedded V8 is heavy to build and update. A subprocess runtime would be user-installed, or Sorite-managed through the toolchain service (013C).
- **Dependency size, licences.** Embedded V8 is large; it must be measured, and no figure is given here. The subprocess option adds nothing to Sorite.
- **Proprietary extensions.** In a subprocess, as candidate 4. Embedded, as candidate 5.
- **Remote.** A subprocess runs where `runs_on` says.

**Finding.** Embedding is a poor fit (X-4, memory). A JavaScript subprocess is a language choice inside candidate 4, not a separate architecture. A JavaScript engine compiled to a component is a language choice inside candidate 3. P4-036 decides language reach after the architecture.

### 7. Script in a WebView

**What it is.** Extension code runs in the workbench page or in frames of it.

- **Security.** The workbench page can call every bridge command, and ADR 0033 already treats the page as untrusted for permission decisions. Per-extension frames or workers would need a new policy, and the boundary would be the engine's, not Sorite's (see the [security model](../architecture/platform/security-model.md#custom-content-and-preview-surfaces)). **It does not protect** the bridge from extension code in the same page.
- **Performance.** No extra process while a WebView frontend exists. Extension work competes with typing on the page's thread.
- **Portability.** It is tied to a WebView frontend, which ADR 0044 removes from the default path.
- **Author reach.** Web developers.
- **Proprietary extensions.** Script source is shipped to the page.
- **Remote.** UI side only.

**Finding.** Not suitable for extension logic. It stays the basis of Tier 3 *isolated* views, which run in a separate preview host and never in the workbench page.

### 8. Native dynamic libraries

Rejected by ADR 0005 and ADR 0042: no stable Rust ABI, no fault isolation, full process privileges. It is recorded here for completeness. **It protects nothing.** Nothing in this evaluation reopens it.

## Comparison

| | Fault isolation | Sandbox possible | Idle cost | Author reach | New dependency in Sorite | Proprietary extension links Sorite code? |
|---|---|---|---|---|---|---|
| 1 Declarative | n/a (no code) | n/a | data only | data | none | no |
| 2 Adapters | process | OS mechanism, opt-in per tool | none | any | none | no |
| 3 WebAssembly | runtime bounds; the runtime itself is in process unless hosted in a process | OS mechanism on a host process | none if not instantiated; runtime in binary | Rust, C, C++ mature; others vary | runtime (review needed) | no; links generated guest bindings |
| 4 Processes | process | OS mechanism per platform | none | any | none | no; optional SDK |
| 5 Embedded scripting | none in process | none in process | small, in process | Lua, Rhai | small | no; source shipped |
| 6 JavaScript | none embedded; process as 4 | as 4 for a subprocess | runtime baseline per process | largest | large if embedded, none as a subprocess | no |
| 7 WebView script | none from the bridge | engine's, not Sorite's | none while a WebView exists | web | none | no; source shipped |
| 8 Native libraries | none | none | none | Rust only (ABI) | none | **yes** (rejected) |

## Operating-system mechanisms

Candidates 2, 3 (hosted in a process), 4 and 6 (as a subprocess), and the Tier 3 preview host, all rely on the same per-platform mechanisms. Nothing below has been verified *for Sorite*. Each line says what the platform offers and what Sorite has proven so far.

| Platform | Mechanism | What it restricts | Notes and status |
|---|---|---|---|
| Linux | **Landlock** (no root needed: a process "including unprivileged ones" can restrict itself; enforcing needs `no_new_privs` or `CAP_SYS_ADMIN`) | Filesystem access (ABI 1 from Linux 5.13). Later ABIs add file truncation, TCP bind and connect (ABI 4), device ioctl, scoping of abstract sockets and signals (ABI 6), and UDP (ABI 10) | The kernel releases for ABIs after 1 are *unverified* here. Availability depends on the kernel version and on whether Landlock is enabled. The `landlock` crate 0.4.8 is MIT/Apache-2.0. |
| Linux | **seccomp-bpf** | System calls | `seccompiler` 0.5.0 is Apache-2.0 or BSD-3-Clause. A filter must be written per architecture. |
| Linux | **Namespaces through bubblewrap** | Filesystem view, network, PID, IPC | **Existing evidence:** WebKitGTK runs Sorite's web processes this way (bubblewrap plus a seccomp filter), with a preflight in `src-tauri/src/sandbox.rs`. Ubuntu 23.10 and 24.04 added AppArmor restrictions on unprivileged user namespaces. Whether they are on by default per release is *unverified* (Ubuntu's own guide says they "will be enabled by default in future releases"), so bubblewrap may need an AppArmor profile there. bubblewrap is a separate system program, not linked. |
| Linux | **cgroups v2** (through systemd or directly) | Memory and CPU of a process tree | *Unverified* for unprivileged desktop use without systemd. The `setrlimit` limits are weaker (per process, virtual memory). |
| macOS | **App Sandbox** (entitlements) | Files, network, devices, by entitlement | Apple DTS (2022): a child "always inherits its sandbox from the parent". A helper with `com.apple.security.inherit` crashes if the parent is not sandboxed. A child signed with `app-sandbox` but without `inherit` runs in its own sandbox. Sorite's app is not sandboxed today, so a separately signed, sandboxed helper is the likely shape. *Unverified* for Sorite. Needs signing, which is gated on the owner. |
| macOS | `sandbox_init` and Seatbelt profiles | As above, by profile | Status of the API (deprecated or private parts) is *unverified* here. Not proposed without verification. |
| Windows | **AppContainer** | Files and registry (granted explicitly), network (granted for internet, intranet or server roles), devices, impersonation | Microsoft Learn describes isolation "as the primary goal". Using it for an unpackaged desktop helper ("AppContainer for legacy apps") is *unverified* for Sorite. |
| Windows | **Job objects** | Process tree lifetime (used today: kill on close), working-set and other limits | **Existing:** `ide-process` owns trees with kill-on-close jobs through `win32job` 2.1.0, which also exposes `limit_working_memory`. Job objects limit resources; they are not a sandbox. |
| Windows | Restricted tokens, integrity levels | Access to objects at higher integrity | *Unverified* for Sorite. |
| All | **No mechanism** | — | Where no enforceable mechanism is available, untrusted Tier 3 content is unavailable on that platform (security-model rule 3). Tier 2 extensions run with user privileges and the product says so (X-6). |

Consequences for design:

1. Sandboxing is a property of a **process**. Candidates that keep extension code in Sorite's process (3 in process, 5, 6 embedded) cannot get it.
2. The three platforms differ enough that "sandboxed" must be stated per platform in the extension diagnostics view and in the consent prompt.
3. The mechanisms limit *reach*, not *resource use*. Memory and CPU limits come from the runtime (fuel, epochs, limiter) or the OS (job objects, cgroups), and need separate verification.

## Third-party grammars (R-28)

Today grammars are compiled into Sorite (Tree-sitter C parsers). A Tree-sitter grammar is generated C code plus optional hand-written external scanners in C or C++. Loading one from an extension would mean loading native code, which ADR 0005 and ADR 0042 reject.

Options:

| Form | Safety | Notes |
|---|---|---|
| Bundled grammars only (today) | Reviewed at build time | Adding a language means a Sorite release. Provenance and licence are recorded as for schemas (licensing question 7). |
| **Tree-sitter grammar compiled to WebAssembly** | The grammar runs in a WebAssembly runtime with no imports beyond the parser's. A malicious grammar can waste CPU and memory within limits; it cannot reach files. | Verified: the `tree-sitter` crate 0.27.2 has a `wasm` feature (`std`, `wasmtime-c-api`), and Zed ships grammars as `.wasm`. It brings a WebAssembly runtime (candidate 3's dependency) even if extensions never use Tier 2. Parsing cost compared with native must be measured. |
| Declarative grammars (TextMate-style regex rules) | Data, but regex engines need bounded matching | A second highlighting system beside Tree-sitter. Weaker structure (no syntax tree for folding or outline). |
| Grammar in an extension process | Process isolation | Parsing on every edit across a process boundary conflicts with the typing budget. Not suitable for incremental highlighting. |

**Form that untrusted grammar code would need:**

- a WebAssembly module with no host imports except memory;
- parsing on a worker, never on the typing path;
- fuel or epoch limits per parse;
- a memory limit per instance;
- revision-bound results (the existing rule);
- the query files (`.scm`) treated as data, with a size limit.

If P4-036 does not choose WebAssembly for Tier 2, the same runtime could still be adopted narrowly for grammars. That is a separate decision with its own dependency review.

## SDK requirements (independent of the runtime)

An author needs the following. Everything in this list can be built before the runtime is chosen, except where marked.

1. **Manifest schema.** A JSON Schema for formats 1 to 4, generated from the Rust types, bundled with `ide-schemas`, so editors complete and validate manifests. Unknown fields are errors, matching the host.
2. **Validation command** (`sorite-ext validate`). Validates the same way the host does: one implementation, called from the command and the host. Reports each problem with a file location. Checks ids, version ranges, permissions, activation events and contract ranges against a given host version.
3. **Version compatibility report.** For a manifest and a host version: which contracts and ranges bind, which are Incompatible and why, and which permissions would be asked. Uses the same data the extension diagnostics view shows.
4. **Local install for development** (`sorite-ext install --dev`, or `--extension-dir`). Loads an extension from a folder. Reload on change for data, and for Tier 2 once it exists. Grants are still asked: development mode does not bypass consent.
5. **Test harness with a synthetic host.** A fake host drives an extension through each contract it binds. It checks the shape rules: deadlines respected, cancellation honoured, stale generations dropped, size limits, proposals instead of writes. This works the way Sorite tests its own providers with the fake language server and the synthetic VCS provider. The transport part depends on the runtime.
6. **Diagnostics.** State, permissions, contributions, calls, failures and time per extension (P4-035). The same information is available to the test harness as data.
7. **Contract descriptions.** Machine-readable, versioned descriptions generated from `ide-contracts` and the provider contracts, as the TypeScript bridge types are today. Language bindings (WIT or a protocol schema) are generated from them once the runtime is chosen.
8. **Packaging** (`sorite-ext package`). A deterministic archive with a manifest, content hashes and an empty signature field (P4-035).
9. **Samples and documentation.** The bundled extensions are the Tier 0 and Tier 1 samples. There is one Tier 2 sample per contract after the decision.

**Licensing.** No SDK licence is chosen (licensing question 2). The SDK pieces above are runtime-independent, so they can be designed now and licensed later without a technical change.

## Measurement plan for P4-036

**Prototypes.** Build two minimal prototypes against the same two contracts:

- a **capability query** (for example "symbols in this file", read-only);
- a **proposal** (for example "organise these lines"), returning an edit.

The two prototypes are:

- **A.** A WebAssembly component in an embedded runtime.
- **B.** A supervised process with a framed protocol, with the extension written in Rust and in one runtime language (for example JavaScript on Node.js).

An optional **A′** hosts the component runtime in a separate process, to measure the two-layer variant.

**Environment.** Use physical hardware where available, and otherwise the PF-001 VM class with the environment recorded as the ledger requires. Use the existing drivers: `sorite-perf --extensions N`, `session-host/examples/owner_turns.rs` and the WebView workloads.

| # | Workload | Metric | Samples |
|---|---|---|---|
| M-1 | 0, 1, 10 trivial extensions installed, inactive | Whole process-tree PSS; Sorite start-up to ready | 5 runs, median and spread |
| M-2 | Same, all active and then idle past the grace period | PSS active; PSS after release (X-2) | 5 runs |
| M-3 | Activation | Cold and warm time to first response; compile or cache time (A) | 20 activations |
| M-4 | Small call and 64 KiB payload | Round trip p50, p95, p99, max | 1,000 calls |
| M-5 | Typing while an extension computes decorations for the visible range | Typing to next frame p95 versus no extension (B-1 driver) | The WebView typing workload |
| M-6 | Binary size and start-up with the runtime compiled in and unused | Size delta; start-up delta | 5 runs |
| M-7 | Dependency review | `cargo tree` count, licences against `deny.toml`, `unsafe` audit summary, advisories | Once |

**Hostile suite.** Each case must be contained, and the IDE must stay responsive (typing p95 within the normal spread) and report the extension once:

| Case | Expected containment |
|---|---|
| Infinite loop in a call | Deadline expires; A interrupts by fuel or epoch; B kills and restarts with backoff |
| Memory growth | A: limiter refuses growth; B: process killed at the limit (job object or cgroup) or when the host notices; reported |
| Crash (trap or abort) | Typed error to the caller; restart within the limit; core state unchanged |
| Malformed or oversized messages | Refused at the framing layer with bounded buffers (ADR 0013) |
| Forbidden access: a file outside its grant, network without permission, a command it does not hold | Refused by the host's access check; A: no import exists; B: refused by the host, and by the OS mechanism if applied |
| Stale answers after cancellation | Dropped by generation or revision |
| Flood of calls or proposals | Rate limit; queue bound; reported |
| Slow host call | The extension waits; the host never blocks typing |

**Pass criteria the owner will be asked to set** (no values are proposed here):

- the idle-memory increment allowed per installed and per active extension;
- the maximum activation time;
- the maximum round trip at p95;
- the allowed typing-latency change;
- the binary-size budget for a runtime;
- which hostile cases must be contained on which platforms before Tier 2 ships;
- the minimum set of platforms where an OS sandbox must be verified before Tier 2 extensions are called "sandboxed" anywhere in the product.

## Licensing questions and what each answer changes

The questions are the seven in the [security model](../architecture/platform/security-model.md#licensing-questions-for-the-owner-or-counsel). This page adds what each answer would change technically. **No answer is assumed.**

| # | Question (short) | If the answer is restrictive | If permissive | Conclusions here that depend on it |
|---|---|---|---|---|
| 1 | Separate work or derivative, per execution model and for a linked SDK | Candidates where the extension loads in Sorite's process (3, 5) may be unsuitable for proprietary extensions; candidate 4 becomes the only route for them | All of 2, 3, 4 serve the ecosystem objective | The "proprietary extension" rows of candidates 3 and 5 |
| 2 | Licence of the SDK, contract descriptions, schema, samples | Authors may need to publish source; generated guest bindings (WIT, protocol schema) inherit the question | Proprietary extensions can use the generated bindings | Whether the SDK of candidate 3 (generated guest code compiled into the module) is usable by proprietary authors |
| 3 | May extensions be proprietary; may they ship with Sorite | Bundling third-party extensions limited to compatible licences | Bundled partner extensions possible | None technical; affects distribution |
| 4 | Acceptable runtime licences | Wasmtime (Apache-2.0 WITH LLVM-exception) needs an explicit exception or is excluded; wasmi or Wasmer (MIT or MIT/Apache) remain | Nothing changes: `deny.toml` allows it already (corrected 2026-12-26) | The dependency row of candidate 3; the grammar option |
| 5 | Contributor terms for extensions in the main repository vs elsewhere | Bundled first-party extensions stay under the CLA | Third-party extensions can live in the repository | Where sample extensions live |
| 6 | Registry terms (not planned) | — | — | The package format keeps a signature field and identity record; nothing else prejudged |
| 7 | Provenance and licence recording for bundled grammars, schemas and adapters | A recording step is needed for every bundled grammar, as for schemas | Same | The grammar options (bundled or WebAssembly) |

## Shape rules (ADR 0051) against the candidates

**Confirmed.** The six rules hold for every remaining candidate. Owned serialisable data crosses a WIT boundary and a protocol equally well. Asynchronous calls with cancellation and deadlines map to Wasmtime's async calls and fuel or epochs, and to the protocol's request ids and cancel messages. Coarse calls matter most for candidate 4. Revision-bound results and proposals are host rules, independent of the runtime. A declared access class is checked by the host before the call.

**Proposed additions, for the owner's decision.** They are not applied to ADR 0051 here:

1. **Bounded sizes are part of the contract.** Every input and output has a declared maximum (bytes and items). The host enforces it on both sides of the boundary. Today the shared contracts have limits per call in prose. Making them part of each contract's description lets the generated bindings and the test harness check them.
2. **No host callbacks or handles across the boundary.** An extension never receives a function, closure or object handle from the host. It receives data and ids, and calls the host back only through declared imports or messages. This already follows from rule 1, but in-process candidates make it tempting, and the audit found one case (`VcsProvider` receiving a `Supervisor`).
3. **Streaming is explicit.** A contract that returns progressively (AI output, search results) declares a stream of bounded items with an end and a cancellation, not callback streaming (the audit found callback streaming in `AiProvider`). Both candidates can carry it as repeated messages or as a component-model stream.
4. **Errors are data.** Failure is a typed `ContractError` (`ide-contracts`, PF-002), never a panic or trap that the host must interpret. A trap or crash maps to one generic error at the boundary.

## Constraints on contract design (runtime-neutral)

Every contract written in Phases 3 and 4 satisfies all of the following, whichever runtime P4-036 chooses:

1. Owned, serialisable data, with no references, closures, handles or library types from a server protocol.
2. Asynchronous from the core's side, with a cancellation token and a deadline. The core never waits for an extension on the typing or rendering path.
3. One call per user-visible operation or visible range.
4. Results tied to a revision or generation; late results are dropped.
5. Changes returned as proposals for the transaction engine.
6. A declared access class, checked by the host.
7. Declared size limits per input and output (proposed addition 1).
8. No host callbacks or handles (proposed addition 2).
9. Explicit bounded streams where results are progressive (proposed addition 3).
10. Typed errors (proposed addition 4).
11. Versioned with `ContractVersion`, and describable by the generator that will produce WIT or a protocol schema.

## Open decisions

| Decision | Owner | When |
|---|---|---|
| Accept, amend or reject the four proposed shape-rule additions | Owner | 013E checkpoint (with ADR 0055 acceptance) |
| Pass criteria for M-1 to M-7 and the hostile suite | Owner | Before P4-036 starts |
| Which candidates P4-036 prototypes (this page suggests A, B and optionally A′) | Owner | P4-036 start; the roadmap text changes only with approval |
| Answers to the seven licensing questions | Owner or counsel | Before any SDK licence, runtime dependency or proprietary-extension statement |
| Whether a WebAssembly runtime may be adopted for grammars alone | Owner | With P4-036 or separately |
| Which platforms must have a verified OS sandbox before anything is called sandboxed | Owner | Before Tier 2 ships (P4-041 security review) |
| Signing (needed for a sandboxed macOS helper) | Owner | Gated; not planned |

## Sources

All sources were read on 2026-12-09 unless a date is given.

| Source | Version or date | Used for |
|---|---|---|
| crates.io API, `wasmtime` | 51.0.1, updated 2026-12-05 | Licence, version, direct dependency count |
| docs.wasmtime.dev, "Stability tiers" | current page | Platform and proposal tiers |
| docs.rs `wasmtime::Config` | 51.0.1 | `consume_fuel`, `epoch_interruption`, `ResourceLimiter` reference |
| zed.dev blog, "Life of a Zed Extension: Rust, WIT, Wasm" | current page | Zed's use of Wasmtime, WIT, async calls, grammars as Wasm |
| crates.io API: `wasmer` 7.6.0, `wasmi` 2.0.5, `wit-bindgen` 0.64.0, `mlua` 0.12.3, `rhai` 1.27.0, `boa_engine` 0.22.0, `rquickjs` 0.15.0, `deno_core` 0.414.0, `v8` 158.1.0, `landlock` 0.4.8, `seccompiler` 0.5.0, `tree-sitter` 0.27.2 (features) | as listed | Licences and versions |
| luau.org/sandbox | current page | Luau sandbox guarantees and caveats |
| rhai.rs book, Safety | current page | Rhai safety statements |
| nodejs.org, Permissions (latest v25.x docs) | v25 docs | Permission model stability and "seat belt" statement |
| code.visualstudio.com, Extension Host | current page | VS Code host kinds |
| docs.kernel.org 7.2, Landlock | kernel 7.2 docs | ABI list, privilege requirements |
| discourse.ubuntu.com, "Understanding AppArmor User Namespace Restriction" | undated stored copy | Ubuntu user-namespace restriction |
| developer.apple.com forums 706390 (Apple DTS) | 2022-05-20 | App Sandbox inheritance |
| learn.microsoft.com, AppContainer isolation | current page | AppContainer scope |
| `win32job` 2.1.0 source (local registry) | 2.1.0 | Job object limits |
