# 01. Crate architecture and dependency analysis

- Audit: Platform Architecture and Extensibility Audit, workstream A
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`, "phase3(013): Markdown preview view in the WebView")
- Method: read-only inspection of manifests and source. Line counts are `wc -l` over `*.rs`. Nothing was built or benchmarked for this audit; where a number comes from the repository's own measurements, the source page is named.

## Answer first

The crate graph is sound: it is acyclic, the UI-free rule holds, `unsafe` is forbidden everywhere, and the small leaf crates are well shaped. The problems are not in the number of crates. They are:

1. `ide-core` is one 36,000-line crate built around one `Ide` struct with about 70 fields and roughly 390 public methods. It is the place every feature lands.
2. `ide-languages` mixes shared infrastructure with three ecosystems. Proposed ADR 0042 already addresses this, and this audit supports it with amendments.
3. There is no home for shared contract types, so each crate has grown its own (four cancellation types, two id schemes, LSP types used as the core's edit model).
4. Language-specific knowledge has leaked into six places outside the provider modules.

More crates would not fix items 1, 3 or 4. Ownership inside the core and one small contracts home would.

## The workspace at the pinned commit

| Crate | Source lines | Test-folder lines | Sorite dependencies | Notable external dependencies |
|---|---|---|---|---|
| `ide-text` | 2,434 | 164 | none | `ropey` |
| `ide-process` | 1,901 | 288 | none | `rustix`, `win32job`, `regex` |
| `ide-extensions` | 2,037 | 0 (inline tests) | none | `toml`, `semver`, `regex` |
| `ide-ai` | 8,767 | 3,168 | none | `ureq`, `serde_json` |
| `ide-terminal` | 825 | 287 | `ide-process` | `portable-pty`, `vt100` |
| `ide-debug` | 2,414 | 525 | `ide-process` | `serde_json` |
| `ide-vcs` | 9,189 | 2,996 | `ide-process` | `ignore`, `tempfile` |
| `ide-languages` | 24,383 | 1,659 | `ide-text`, `ide-process` | nine Tree-sitter grammars, `lsp-types`, `pulldown-cmark`, `saphyr-parser`, `toml_edit`, `roxmltree` |
| `ide-schemas` | 1,075 | 163 | `ide-languages` | `ureq`, `globset` |
| `ide-core` | 36,222 | 17,690 | all nine above | `notify`, `ignore`, `toml`, `tempfile` |
| `apps/desktop` (egui, binary `axiom`) | 11,622 | inline | `ide-core`, `ide-ai` | `eframe`, `rfd` |
| `tools/perf` | 1,215 | none | `ide-core` | |
| `apps/desktop-web/session-host` (own workspace) | 11,649 | via `src-tauri` | `ide-core`, `ide-vcs`, `ide-ai` | `tokio` (sync only), `ts-rs` (tests) |
| `apps/desktop-web/src-tauri` (own workspace) | 5,384 | 7,985 | `ide-core`, session host | `tauri`, patched `wry` |
| WebView page (`apps/desktop-web/src`) | 19,330 TypeScript | | | React, CodeMirror 6 |

```mermaid
flowchart TD
  web[src-tauri + session-host] --> core[ide-core]
  egui[apps/desktop] --> core
  core --> lang[ide-languages]
  core --> schemas[ide-schemas]
  core --> vcs[ide-vcs]
  core --> debug[ide-debug]
  core --> term[ide-terminal]
  core --> ext[ide-extensions]
  core --> ai[ide-ai]
  core --> text[ide-text]
  schemas --> lang
  lang --> text
  lang --> proc[ide-process]
  vcs --> proc
  debug --> proc
  term --> proc
```

The graph has four layers and no cycles. Every leaf is usable without the core.

## Findings

### A-1. The dependency direction is correct and the core is frontend-independent (strength)

- No crate under `crates/` depends on egui, Tauri, Wry or a WebView. `apps/desktop-web/session-host/Cargo.toml` states "No Tauri or WebView dependency" and holds to it.
- Both frontends consume the same `ide_core::Ide`. The session host adds a wire contract (`session-host/src/contract.rs`, `protocol.rs`) with a generated TypeScript mirror and a digest check ([ADR 0033](../../docs/adr/0033-capability-and-command-contracts.md)).
- `[workspace.lints.rust] unsafe_code = "forbid"` in the root `Cargo.toml`, repeated in both WebView workspaces.
- There is no async runtime in the core. Concurrency is explicit threads plus channels plus a waker callback (`IdeOptions::waker`, `crates/ide-core/src/session.rs:251`).

This is the property the frontend feasibility experiment (branch `claude/project-thread-hkfn62`) depends on, and it is intact. One qualification is in A-7.

### A-2. `ide-core` is a monolith by ownership, not only by size (P1)

Evidence:

- `pub struct Ide` at `crates/ide-core/src/session.rs:417` has about 70 fields covering settings, profiles, languages, providers, extensions, themes, commands, trust, roots, documents, language services, semantics, tasks, terminals, debugging, prediction, exclusions, watching, version control, symbols, history, resources, syntax, structured documents, schemas, background jobs, recovery, search, keymap and agent scans.
- 27 separate `impl Ide` blocks across the crate's files. The feature files (`vcs_diff.rs`, `tasks.rs`, `debug.rs`, `semantics.rs` and others) are included as child modules of `session.rs` with `#[path]`, so every one of them can read and write every private field.
- About 390 `pub fn` items across the session and its child modules. `session.rs` alone is 3,560 lines and `semantics.rs` 3,196.

Why it matters for this audit:

- There is no boundary inside the core that an extension, an AI tool or a second team could be confined to. "The core API" is whatever `Ide` exposes, which is everything.
- Each new Phase 3 and Phase 4 feature adds fields and methods to the same struct. The [remaining roadmap](../../docs/roadmap/remaining-roadmap.md) queues about 25 more Phase 3 packages and 43 Phase 4 packages into this shape.
- Any change in any leaf crate rebuilds `ide-core` and both applications. Build times were not measured for this audit; see A-9.

What it does not mean: the core should not be cut into a dozen crates. The subsystems share documents, trust epochs, the background pool and the waker, and splitting them by crate today would produce a web of crates passing `&mut` context around. The fix is ownership first (06 and 07 describe it): subsystem structs that own their state and receive a narrow context, so that a later crate boundary, if a dependency reason appears, is a move and not a redesign.

### A-3. `ide-languages` holds three unrelated kinds of code (P1, covered by proposed ADR 0042)

`crates/ide-languages/src` contains:

- shared contracts: `language.rs`, `capability.rs`, `provider/mod.rs` (the `LanguageProvider` trait), `predict.rs`;
- shared infrastructure: `syntax.rs` and `syntax_service.rs` (Tree-sitter), `lsp/` (client, inbox, manager, 4,700 lines), `structured/` (JSON, YAML, TOML, Markdown and schema validation, 5,000 lines);
- three ecosystems: `provider/rust.rs`, `rust_predict.rs`, `dotnet.rs`, `csharp_predict.rs`, `python.rs`, `python_predict.rs` and their tests (about 8,500 lines).

[ADR 0042](../../docs/adr/0042-ecosystem-language-crates.md) (proposed) splits this by ecosystem into `ide-language-api` plus `ide-lang-*` crates, statically linked. The audit agrees with its shape and its "extraction, not rewrite" rule, and with its refusal to split `ide-lsp`, `ide-syntax` and `ide-structured` until a consumer needs them. Per-ecosystem crates are justified here; per-language crates are not, for the reasons the ADR gives.

Amendments the audit recommends before 013D (details in 07):

1. Do not carry the leaks in A-4 across the boundary. The extraction is the cheapest moment to remove them.
2. Decide where shared contract types live (A-5) at the same time as `ide-language-api`, because `CancelToken` and the id types are about to be moved into a language-named crate that version control, AI and extensions will also need.
3. Keep `lsp::ServerConfig` as plain data in the API crate as the ADR says, but move the named constructors out (A-4, first row).

### A-4. Language-specific knowledge outside the providers (P1)

[AGENTS.md](../../../AGENTS.md) requires: "Keep language-specific semantics out of the shared core." Six leaks exist at the pinned commit:

| Where | What | Why it is a leak |
|---|---|---|
| `crates/ide-languages/src/lsp/mod.rs:42-65` | `ServerConfig::rust_analyzer()`, `pyright()`, `csharp_ls()` | Named servers live in the shared LSP module, not in their providers. |
| `crates/ide-core/src/watch.rs:599-616` | `is_manifest` hardcodes `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`, `CMakeLists.txt`, `.csproj` and others | The core decides which files change project discovery. Providers already declare `root_markers()` (`provider/mod.rs:358`); this list duplicates and will drift from it. |
| `crates/ide-core/src/semantics.rs:149-156` | `CLIENT_LENS_COMMANDS` includes `rust-analyzer.showReferences`, `java.show.references`, `java.show.implementations` | Per-server command names in the shared semantics module; Java is listed before a Java provider exists. |
| `crates/ide-process/src/output.rs:65` | `ALLOWED_PREFIXES = ["LC_", "CARGO_", "RUSTUP_", "RUST", "DOTNET_", "NUGET_"]` | The process supervisor's environment allowlist names two ecosystems. Python, Java and Node will need entries in a crate that should know no language. |
| `apps/desktop-web/session-host/src/debug.rs:418` and `apps/desktop/src/debug_ui.rs:80` | `p.language.as_str() == "python"` when choosing debug targets | A language test in frontend adapters, written twice. |
| `crates/ide-languages/src/syntax.rs:68-73` and `GrammarId` | A closed enum of compiled grammars | Acceptable for bundled grammars, but it is the reason a manifest can only name `rust`, `typescript`, `tsx` or `javascript` style built-ins (see 02, B-5). |

None of these is large. Together they show the pattern that will repeat for each of the three ecosystems queued in 014 to 016 unless the provider contract gains the missing questions (watched manifest names, client-side lens commands, environment prefixes, "can debug a single file").

### A-5. No home for shared contract types, so they are duplicated (P1)

| Concept | Copies | Locations |
|---|---|---|
| Cancellation | 4 | `ide_languages::provider::CancelToken` (`provider/mod.rs:161`), `ide_ai::CancelToken` (`ide-ai/src/lib.rs:199`, with hooks), `ide_vcs::Cancel` (`ide-vcs/src/provider.rs:23`), bare `Arc<AtomicBool>` in `ide-core` (`background.rs:196`, `search.rs:285`, `supporting.rs:67`, `ai_tools.rs:804`) |
| Qualified ids | 3 validators | `ProviderId::parse` (`provider/mod.rs:57`), `valid_extension_id` and `valid_local_id` (`ide-extensions/src/manifest.rs`), `AiProviderId::new` (`ide-ai/src/registry.rs:60`); tool ids use a fourth convention (`axiom.read_range@1`) |
| Capability sets | 3 | `ide_languages::capability::CapabilitySet`, `ide_vcs::Capability` plus `Offer` (`ide-vcs/src/model.rs:18`), `ide_ai::model::ModelCapabilities` |
| Contract versions | 2 kept in step by a test | `PROVIDER_CONTRACT_VERSION` in `ide-languages` and `LANGUAGE_CONTRACT_VERSION` in `ide-extensions/src/contracts.rs:55` (the comment says a test in `ide-core` keeps them equal) |
| Workspace edits | LSP types | `crates/ide-core/src/transaction.rs` imports `ide_languages::lsp::lsp_types`; `lsp_types` or `lsp::` appears in ten `ide-core` files |

The leaf crates are independent of each other by design, which is good, but the price was paid in duplicated primitives. An out-of-process or sandboxed extension would need exactly these primitives on the wire. This is the main argument for one small leaf crate of shared contract types. It is discussed in 04; the audit does not prescribe its name or exact contents.

### A-6. Documentation disagrees with the manifests (P2)

- [components.md](../../docs/architecture/components.md) says `ide-core` must not "depend on egui or on `ide-ai`". `crates/ide-core/Cargo.toml` depends on `ide-ai`, `lib.rs` re-exports it as `ide_core::ai`, and `ai_session.rs`, `ai_host.rs`, `ai_tools.rs` and `ai_edit.rs` (3,550 lines) are core modules. The direction is reasonable (`ide-ai` defines `AiHost`, the core implements it); the page is stale.
- The same page lists neither `ide-schemas`, `ide-terminal` nor the WebView crates, and its diagram omits `ide-ai` and `ide-schemas` edges.
- The egui application is still named `axiom-desktop` with binary `axiom`, the perf tool `axiom-perf`, bundled extension ids are `axiom.*` and AI tool ids are `axiom.read_range@1`. The product is Sorite and contract ids are `sorite.*`. Ids that third parties will reference need one namespace before any public API.
- 39 of 42 ADRs are "Proposed" although most are implemented (`grep '^- Status' docs/docs/adr/*.md`). Only 0027, 0028 and 0029 are accepted. Third parties and later audits cannot tell which decisions are settled.

### A-7. The frontend boundary is thin in the right place but derives state it should be given (P1, detail in 04)

The core emits a six-variant `IdeEvent` whose main member is an unqualified `Changed` (`session.rs:162-179`). The session host turns that into about 25 typed events by recomputing fingerprints after every job: `Owner::pump` (`session-host/src/owner.rs:595-632`) calls sixteen `report_*_changes` functions, and for diagnostics it hashes every message of every open document (`session-host/src/diagnostics.rs:239`).

Consequences:

- The knowledge of "what changed" lives in a frontend adapter. The egui app does not have it; a native workbench would need to rebuild it; an extension or AI subscriber has nothing to subscribe to.
- The core is frontend-independent for commands and queries, but not yet for notifications.

### A-8. Concurrency boundaries are explicit but not uniform (P2)

- Bounded pools exist and are well specified: `Background` in `crates/ide-core/src/background.rs` (two file workers, one scan worker, byte and job caps).
- Version control work bypasses them. `vcs_diff.rs`, `vcs_history.rs`, `vcs_ops.rs`, `vcs_merge.rs` and `vcs.rs` contain 14 direct `std::thread::Builder::spawn` calls (for example `vcs_diff.rs:512`, `:727`, `:869`, `:928`), each a named one-shot thread. Their concurrency is limited by per-repository guards, not by a pool.
- `SyntaxService::new` and `StructuredService::new` each start a worker thread at session construction (`syntax_service.rs:127-135`, `structured/service.rs:70-78`), before any document needs them.
- All state lives on the owner thread (`session-host/src/owner.rs`), so there is no shared mutable state to audit, which is a strength. The cost is that every query, including read-only ones from future AI tools or extensions, queues behind the same thread (see 06).

### A-9. Compile times and transitive dependencies (P2, not measured)

- The root `Cargo.lock` has 517 packages and `apps/desktop-web/src-tauri/Cargo.lock` 503. They are separate workspaces with separate target directories, so the core and all leaf crates compile twice for a developer who builds both frontends. The project memory of the implementing thread records a 35 GB root target directory.
- `[profile.dev.package."*"] opt-level = 2` optimises every dependency in debug builds. This helps runtime in development and lengthens clean builds.
- Cargo features are almost unused: no Sorite crate defines a feature except `session-host`'s `ts`. Nine Tree-sitter grammars and all three ecosystems compile unconditionally. ADR 0042 proposes one feature per ecosystem, which is the right first use.
- Each of `ide-languages`, `ide-debug` and `ide-process` ships a fake server binary from the library crate (`ide-fake-lsp`, `ide-fake-dap`, `ide-fake-proc`). They are test tools and are built with the workspace by default.
- The audit did not run `cargo build --timings`. The 013D and 013E validation steps of ADR 0042 already plan build-time measurements; those are the right place, and they should include the WebView workspace.

### A-10. Crates that are the right size (no action)

`ide-text`, `ide-process`, `ide-terminal`, `ide-debug`, `ide-extensions` and `ide-vcs` each own one thing, have no upward dependencies and have their own tests. `ide-vcs` in particular is the model to copy: a provider trait, a capability `Offer`, a registry, a synthetic second provider in tests, and Git-only concepts kept inside `git/` ([ADR 0034](../../docs/adr/0034-provider-neutral-version-control.md)). No crate in the workspace is fragmented too finely. `ide-schemas` (1,075 lines) is the smallest and is justified by its network policy and bundled data, although its dependency on all of `ide-languages` for the `structured` module is the first case ADR 0042 names for a possible `ide-structured`.

## Should each language have its own crate?

No. One crate per ecosystem, as ADR 0042 proposes, is the right grain:

- C# shares the .NET SDK, project system and debugger with F# and Visual Basic; JavaScript shares everything with TypeScript; C shares with C++.
- A crate boundary stops one ecosystem reaching into another, which modules cannot.
- Static linking keeps today's startup and memory behaviour. The ADR is right that the split gives no runtime gain by itself.

What the split does not give is third-party languages. That needs the extension decisions in 02, and the two should not be confused: `ide-lang-*` crates are first-party code organisation.

## Summary of findings

| Id | Finding | Priority |
|---|---|---|
| A-1 | Acyclic graph, UI-free core, no unsafe | Strength |
| A-2 | `Ide` owns everything; no internal boundaries | P1 |
| A-3 | `ide-languages` mixes contracts, infrastructure and ecosystems | P1 (ADR 0042) |
| A-4 | Six language leaks outside providers | P1 |
| A-5 | Shared contract types duplicated across leaves | P1 |
| A-6 | Stale component docs, mixed `axiom`/`sorite` ids, 39 ADRs still proposed | P2 |
| A-7 | Change notification derived in the frontend adapter | P1 (P0 as a design decision, see 04) |
| A-8 | Ad-hoc threads beside bounded pools; eager workers | P2 |
| A-9 | Double builds, no features, unmeasured compile times | P2 |
| A-10 | Leaf crates are well sized | None |
