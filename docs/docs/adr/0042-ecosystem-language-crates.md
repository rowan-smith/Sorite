# 0042: Language ecosystems move into their own crates, statically linked

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint. Before: Proposed (direction endorsed by the owner on 2026-12-09; confirmed or amended at the 013E checkpoint)
- Date: 2026-12-09
- Builds on [0015](./0015-language-provider-contracts.md), [0033](./0033-capability-and-command-contracts.md) and the shared toolchain service (Phase 3 013A to 013C); Phase 3 tasks 013D, 013E and 014 to 017

## Context

`ide-languages` has grown to about 25,000 lines and holds unrelated responsibilities:

- language registration and the capability and provider contracts;
- Tree-sitter grammars and highlighting;
- the LSP client, inbox and server lifecycle;
- the Rust, C# and .NET, and Python project systems, toolchain lookup, tasks, debug plans and predictive debugging;
- structured documents (JSON, YAML, TOML) and JSON Schema validation and completion.

Java, JavaScript and TypeScript, and C and C++ (014 to 016) would add three more large ecosystems to the same crate. Ecosystem code would keep mixing with shared infrastructure, every change would rebuild and retest everything, and nothing in Cargo would stop one language from reaching into another.

What the current code already gives us:

- The provider contract in `ide_languages::provider` (ADR 0015) and the bundled registry (`bundled_providers`) are a natural seam: the core talks to providers only through it.
- The Rust, .NET and Python providers use only `crate::language`, `crate::capability`, `crate::predict` and `crate::lsp::ServerConfig` from the rest of the crate. They do not use the LSP client or the syntax service.
- The contract itself refers to `lsp::ServerConfig` and the prediction types. These are the shared types that couple it to LSP; they are plain data and can move with the contract.
- `ide-schemas` depends on `ide-languages` only for `structured` (the format model and `join_url`).

## Decision

Split by **ecosystem**, not by individual language, as an **extraction, not a rewrite**. C# and the rest of .NET share infrastructure, as do JavaScript and TypeScript, and C and C++.

```mermaid
flowchart TD
  FE[Desktop frontends] --> CORE[ide-core]
  CORE --> LANGS[ide-languages<br/>registry and bundled composition]
  LANGS --> RUST[ide-lang-rust]
  LANGS --> NET[ide-lang-dotnet]
  LANGS --> PY[ide-lang-python]
  LANGS -.-> JAVA[ide-lang-java]
  LANGS -.-> JS[ide-lang-javascript]
  LANGS -.-> CPP[ide-lang-cpp]
  RUST & NET & PY --> API[ide-language-api<br/>contracts and shared models]
  RUST & NET & PY --> INFRA[shared infrastructure:<br/>toolchains, process, debug contracts]
```

Dashed crates arrive with 014 to 016. Shared infrastructure is used through explicit dependencies.

### Crates

| Crate | Responsibility | When |
|---|---|---|
| `ide-language-api` | Language ids and definitions, capability types, the provider contract and its models (projects, toolchain status, semantic config, task plans and parsers, launch plans, prediction input and output, the server launch description now in `lsp::ServerConfig`), `ProviderId`, `CancelToken`, `WorkspaceSnapshot` | 013D, required |
| `ide-languages` | The registry, bundled provider composition and, until extracted, the LSP client, syntax service and structured documents | stays |
| `ide-lang-rust`, `ide-lang-dotnet`, `ide-lang-python` | Everything ecosystem-specific: projects, toolchain probes and requirement readers, semantic config, tasks and output parsers, debug launch plans, prediction, and their tests | 013D, required |
| `ide-lang-java`, `ide-lang-javascript`, `ide-lang-cpp` | The new ecosystems, written directly in their own crates | 014 to 016 |
| `ide-toolchains` | Discovery, resolution and managed installs | 013A, already planned |
| `ide-lsp`, `ide-syntax`, `ide-structured` | Shared LSP transport and lifecycle; Tree-sitter infrastructure; structured documents | only when justified (below) |

`ide-schemas` already exists. The final crate names may change during extraction; the boundaries may not.

### Dependency rules

- `ide-language-api` depends on no Sorite crate except, if needed, `ide-text`. It never depends on `ide-languages`, `ide-core`, a provider crate or an LSP or Tree-sitter implementation.
- An `ide-lang-*` crate depends on `ide-language-api` and on the shared infrastructure it uses (`ide-toolchains`, `ide-process`, and later the debug and test contracts). It never depends on another `ide-lang-*` crate, `ide-languages`, `ide-core`, a frontend or a UI toolkit.
- `ide-toolchains` never depends on `ide-languages`, `ide-language-api` or a provider crate. Provider crates contribute probes and requirement readers to it.
- `ide-languages` composes the provider crates, one Cargo feature per ecosystem, all on by default. It keeps re-exporting the moved public items, so `ide-core` and the frontends need no change beyond imports.
- An automated check (a test over `cargo metadata`) enforces these rules in CI.

### Optional infrastructure crates

`ide-lsp`, `ide-syntax` and `ide-structured` are extracted only when the dependency graph justifies it, not as a mandatory reshuffle. A crate is justified when:

- a provider crate or another shared crate needs the code but must not depend on `ide-languages` (for example, a provider that needs the LSP client itself, not only a server description); or
- a consumer that needs only this part would otherwise pull in all ecosystems. `ide-schemas` needing `structured` is the first such case once `ide-languages` composes the provider crates; 013D decides between extracting `ide-structured` and accepting the extra dependency, and records the measurement.

### What this does not do

- **No dynamic loading.** No DLL or shared-library loading, no custom Rust plugin ABI and no runtime unloading. All crates are statically linked into the executables as today. Third-party language support stays in the extension model (ADR 0015 manifests now, the extension runtime later).
- **No runtime gain by itself.** Splitting crates does not lower memory or speed up startup. Those come from lazy provider activation, bounded caches, on-demand language services and process cleanup, which stay required.
- **No behaviour change.** The extraction moves code and tests; provider ids, manifests, settings and the provider contract version stay the same.

## Consequences

| Benefit | Expected |
|---|---|
| Maintainability, independent testing, dependency isolation | High |
| Parallel and incremental compilation | Possible; measured in 013D and 013E |
| Smaller builds with ecosystems turned off | Possible through Cargo features |
| Lower runtime memory, faster startup, unloading | Not from this change |

- The contract becomes a crate boundary, so changing it is visible and reviewed; `PROVIDER_CONTRACT_VERSION` keeps its meaning.
- CI test selection gains one crate per ecosystem, so a change to Python tests only Python and its dependants.
- More `Cargo.toml` files to keep in step; workspace dependencies and lints keep this small.
- The fake language server binary stays with the LSP code it tests.

## Alternatives considered

- **Keep one crate and use modules.** Cheapest now, but nothing stops cross-language coupling, and every change rebuilds and retests all ecosystems.
- **One crate per language** (separate C# and F#, JavaScript and TypeScript, C and C++). Duplicates shared project, SDK and debugging code.
- **Split all infrastructure at once** (`ide-lsp`, `ide-syntax`, `ide-structured` in 013D). A large move with no consumer that needs it yet; it would delay 014.
- **Dynamically loaded language modules or a Rust plugin ABI.** Rust has no stable ABI; this adds unsafe loading, versioning and signing problems for no current need.
- **Split after 014 to 016.** The three new ecosystems would be written into the old crate and then moved, doing the work twice.

## Implementation

- **013D step 1 (extraction of the contract).** `crates/ide-language-api` holds `LanguageId`, `PLAIN_TEXT`, `DefinitionSource`, the capability types, the whole provider contract (`LanguageProvider`, `ProviderId`, `ProviderRole`, `ProviderError`, the shared `CancelToken`, descriptors, `RootMarker` and `project_root_for`, `LanguageProviders`, `PROVIDER_CONTRACT_VERSION`), `snapshot`, `task`, `predict` and `ServerConfig`. It depends only on `ide-contracts` (plus `serde_json` and `thiserror`). The Tree-sitter helpers the prediction interpreters share (`parse`, `node_at_line`, `line_of`, `last_line_of`, `operator`) are behind the `tree-sitter` feature, which pulls in the runtime and no grammar; interpreter test helpers are behind `testing`. `LanguageDefinition` and `LanguageRegistry` stay in `ide-languages`, because a definition names a built-in grammar; `ProviderRegistry`, `discover_all`, `discover_tasks` and `DiscoveryReport` stay there too, because they are composition. `ide-languages` re-exports every moved item at its old path (`ide_languages::provider::*`, `ide_languages::predict`, `ide_languages::lsp::ServerConfig`, `ide_languages::{Capability, LanguageId, ...}`), so no caller changed. `crates/ide-language-api/tests/dependencies.rs` checks the rules over `cargo metadata`.
- **013D step 2 (ecosystem crates).** `ide-lang-rust`, `ide-lang-dotnet` and `ide-lang-python` hold each ecosystem's providers, prediction interpreter, probe file and named `ServerConfig` (`rust_analyzer()`, `csharp_ls()`, `pyright()`), moved without behaviour changes; each exports `providers()` and `PROBES`. `ide-languages` composes them in `bundled_providers()` and `PROBE_FILES` under the features `rust`, `dotnet` and `python` (default on). Shared helpers went down, not sideways: `find_on_path` and `find_versioned_on_path` to `ide-toolchains::path_search` (an explicit `PATH` value, never the process environment); `builtin_id`, `read_small_file` and the plain `ServerProvider` to `ide-language-api::support`. CI builds `ide-languages` with no ecosystem and with each one alone.
- **014 (Java).** `ide-lang-java` is the first ecosystem written directly in its own crate: providers, `jdtls()`, `jvm` launch plans, its probe file and the Java requirement readers (moved out of `ide-languages`), under the default feature `java`. The Tree-sitter Java grammar stays in `ide-languages`, because the shared syntax service highlights Java before any provider is active. Two contract additions it needed are generic: `LanguageProvider::task_home_variables` (a task gets `JAVA_HOME` for the JDK the project resolved) and a minimum version on a server runtime (`java>=25`).
- **015 (JavaScript and TypeScript).** `ide-lang-javascript` holds the providers, `typescript_language_server()`, source maps, Node and browser launch plans, its probe file and the Node requirement readers (moved out of `ide-languages`, with `semver_range`), under the default feature `javascript`. JavaScript and TypeScript stopped being built-in languages and became the bundled extension `axiom.javascript`, like the other ecosystems. The grammars stay in `ide-languages`: the syntax service highlights before activation, and Markdown fences and HTML use them.
- **016 (C and C++).** `ide-lang-cpp` holds the providers (projects, compiler selection, clangd, tasks, LLDB and GDB launch plans), `clangd()`, its probe file (moved out of `ide-languages`, with meson, make and clang-tidy added) and the `CMakePresets.json` requirement reader, under the default feature `cpp`; the shared native-debug probes stay in `ide-languages`. C and C++ are the bundled extension `axiom.cpp`. The `tree-sitter-c` and `tree-sitter-cpp` grammars live in `ide-languages` for the same reason as Java's and JavaScript's. Two generic core changes: a language server's root also matches projects of languages that share the project provider (a C file in a C++ project), and a provider restore task that succeeds (a configure, `meson setup`, an install) makes discovery run again, because what it writes often lives in an unwatched build folder.

- **013D step 3 (discovery through the shared service).** Requirement readers moved into the ecosystem crates (shared reading helpers in `ide_toolchains::requirements::read`). The provider contract gained `manifest_files`, `client_lens_commands`, `debugs_single_files` and `selection_tool` (default methods; contract version unchanged), replacing hard-coded lists in the core and both frontends. `ServerConfig` gained `inherit_env` (ecosystem variable prefixes, out of `ide-process`) and `runtimes`/`env` (a server's own runtime, resolved by the host). `ToolchainRequest` and `DebugConfig` carry `ResolvedTools` instead of a `PATH` value; `find_on_path` is no longer re-exported by `ide-languages`, and `tests/path_lookups.rs` in `ide-toolchains` forbids new `PATH` lookups elsewhere.
- **013D step 4 (`ide-structured`).** Not extracted. `ide-schemas`, the only crate that needs structured formats without the rest, now depends on `ide-languages` with no ecosystem feature, which removes every `ide-lang-*` crate from its dependency tree (142 → 133 packages); the remaining weight is the grammars and the LSP client, which a further split could move later if a build-time measurement asks for it. `ide-lsp` and `ide-syntax` were not extracted either: no ecosystem crate needs the LSP client or syntax internals.

## Validation

The 013D and 013E sections of the [Phase 3 validation ledger](../roadmap/phase-3-validation.md) record the dependency check, unchanged test results, and build-time, binary-size, startup and memory comparisons.

## Owner decision at the 013E checkpoint (2026-12-10)

Accepted as implemented in 013D: `ide-language-api` plus one statically linked crate per ecosystem, no infrastructure crate extracted, no dynamic loading, no plugin ABI and no runtime unloading.
