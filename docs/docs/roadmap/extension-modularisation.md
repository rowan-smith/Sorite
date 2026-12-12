---
title: Extension modularisation
---

# Extension modularisation: audit and migration plan

Status: **proposed (2026-12-12), awaiting the owner's review. Nothing has moved yet.** The owner chose (2026-12-12 00:27 UTC) to plan now and move after Phase 3 026 is complete, before 027. Decision record: [ADR 0078](../adr/0078-extension-source-layout.md) (proposed).

The owner's brief ("Architectural Refactor — Extension Modularisation") asks to:

- co-locate each first-party extension's manifest, crate, resources and tests under `/extensions/<category>/<name>`;
- take the Git implementation out of `ide-vcs`;
- enforce the boundary between extensions and the host automatically;

all with no change to behaviour, identifiers, the single workspace or packaging. Audited at `claude/project-thread-yyz7ay` cc85329.

## Summary

- **Moves:** the six language crates and Git can move cleanly. No extension crate depends on `ide-core`, `ide-languages` or another extension today. Only `ide-core` references the Git module.
- **Small moves:** the data-only extensions (themes, keymap, TODO highlights) and the rainbow decoration crate are path-only moves.
- **Deferred:** AI model providers, native listings, and Git's "disabled is dead" behaviour. Each waits for a contract or a Stage B package that is already scheduled.
- **Categories created:** `languages`, `version-control`, `editor`, `themes`, `keymaps`. No implementations exist yet for databases, frameworks, productivity, build tools, testing, debuggers or AI, so those categories are not created.

## 1. Audit

### Today

```mermaid
flowchart LR
  subgraph crates
    core[ide-core] --> languages[ide-languages]
    core --> vcs[ide-vcs incl. git/]
    core --> deco[ide-editor-decorations]
    core --> ai[ide-ai incl. anthropic, openai]
    core --> an[ide-artifacts-native]
    languages --> lang[ide-lang-rust, -dotnet, -python, -java, -javascript, -cpp]
  end
  subgraph extensions
    m[11 extension.toml files, data only]
  end
  core -. include_str .-> m
```

The ecosystem crates already follow ADR 0042. Each depends only on `ide-language-api`, `ide-toolchains` and sometimes `ide-artifacts`. The existing test `crates/ide-language-api/tests/dependencies.rs` checks this. The 11 bundled manifests are embedded by `include_str!` in `crates/ide-core/src/session.rs`.

### Extraction candidates

| Component | Today | Extension | Verdict |
|---|---|---|---|
| Rust, .NET, Python, Java, JavaScript, C/C++ support | `crates/ide-lang-*` (3.7k to 7.3k lines each) + `extensions/*-language/extension.toml` | `sorite.rust`, `sorite.csharp`, ... | **Move** to `extensions/languages/<ecosystem>/`. Build, run, debug, test and listing providers stay inside each ecosystem crate. They are that ecosystem's knowledge, so a separate build-tools or testing extension would split one tool's support in two. |
| Git provider | `crates/ide-vcs/src/git/` (about 6.5k lines). Constructed in `session.rs`, also used by `exclusions.rs` and `tool_discovery.rs` | none yet. EM-009 adds `sorite.git` | **Extract** to a new crate at `extensions/version-control/git/`. The shared modules (`provider`, `registry`, `model`, `diff`, `merge`, `history`, `operation`) never reference `git::`, so the split is clean. |
| Rainbow brackets and indents | `crates/ide-editor-decorations` (1.4k lines, shared lexer) + 2 manifests | `sorite.rainbow-brackets`, `sorite.rainbow-indents` | **Move** to `extensions/editor/rainbow/`: one crate (they share `lexical.rs`) with the two manifests in `brackets/` and `indents/` below it. |
| TODO highlights | manifest only | `sorite.todo-highlights` | **Move** to `extensions/editor/todo-highlights/`. |
| Solarized themes | manifest only | `sorite.solarized-themes` | **Move** to `extensions/themes/solarized/`. |
| IntelliJ keymap | manifest only | `sorite.keymap-intellij` | **Move** to `extensions/keymaps/intellij/`. |
| AI model providers (Anthropic, OpenAI-compatible) | `crates/ide-ai/src/{anthropic,openai}.rs`, registered by `ModelProviders::built_in` | none yet | **Defer**: the `sorite.ai.models` contract does not exist yet (EM-011, ADR 0071 item 4). Moving the files first would make an extension crate that depends on `ide-ai`, which breaks the boundary. |
| Native listings (`sorite.artifacts/compiler`, native disassembly) | `crates/ide-artifacts-native` | none | **Defer**: a host-registered provider with no extension record. It becomes an extension only when artifact and listing providers are bound through manifests (EM-011 debug and test bindings, ADR 0075). |
| Computed decorations contract, VCS registry, test explorer, debugger, tasks, toolchains, themes engine, keymap engine | `crates/` | none | **Stay**: infrastructure under ADR 0071 item 1. |
| Databases, frameworks, Services (Docker) | not implemented | not implemented | **No category yet**: created when P4-028 or DS-007 lands. |

## 2. Target layout

```text
extensions/
  languages/
    rust/        extension.toml  Cargo.toml (ide-lang-rust)        src/ tests/
    dotnet/      extension.toml  Cargo.toml (ide-lang-dotnet)      src/ tests/
    python/      ...             (ide-lang-python)
    java/        ...             (ide-lang-java)
    javascript/  ...             (ide-lang-javascript)
    cpp/         ...             (ide-lang-cpp)
  version-control/
    git/         Cargo.toml (ide-vcs-git, new)  src/ tests/   (extension.toml arrives with EM-009)
  editor/
    rainbow/     Cargo.toml (ide-editor-decorations)  src/ tests/  brackets/extension.toml  indents/extension.toml
    todo-highlights/  extension.toml
  themes/
    solarized/   extension.toml
  keymaps/
    intellij/    extension.toml
```

The directory names an extension's place in the tree. Its id, package name and provider ids stay as they are: for example `extensions/languages/dotnet` still contains `sorite.csharp` and `ide-lang-dotnet`.

### Boundary rule

| Package | May depend on |
|---|---|
| under `/extensions` | `ide-contracts`, `ide-language-api`, `ide-toolchains`, `ide-process`, `ide-text`, `ide-artifacts`, plus `ide-vcs` for `version-control/*`, plus third-party crates |
| `ide-languages` | language ecosystem crates (its Cargo features select them) |
| `ide-core` | `ide-languages`, `ide-vcs-git`, `ide-editor-decorations` (until EM-009 and EM-011 bind them through the registry) |
| anything else in `/crates`, `/apps`, `/tools` | no extension crate |

The test also refuses:

- any dependency between two extension crates;
- an extension crate that depends on `ide-core`, `ide-languages`, `ide-extensions`, `ide-ai`, an app or a frontend crate, with dev-dependencies included;
- an `extension.toml` under `/extensions` that is not embedded as a bundled manifest;
- an extension directory outside a known category from `ide_extensions::categories::CATEGORIES`.

It lives in `crates/ide-extensions/tests/source_layout.rs`, reads `cargo metadata` the way the ADR 0042 test does, and replaces that test. Cargo itself already refuses cycles between normal dependencies.

## 3. Migration plan

Each step is its own commit, builds on its own, and runs the checks listed in its row. Move commits contain only `git mv` and the minimum path edits needed to build, so that other branches merge through rename detection.

| Step | Change | Checks |
|---|---|---|
| M0 | **Baseline** on the commit before M1 (section 5) | measurements only |
| M1 | Boundary test added against today's layout (the ecosystem rules of ADR 0042 plus the new no-core rules), with a seeded failing case in its own unit test | `cargo test -p ide-extensions` |
| M2 | Data-only manifests move (`editor/todo-highlights`, `themes/solarized`, `keymaps/intellij`). Updated with them: the `include_str!` paths and the manifest tests in `ide-extensions`, which then walk `extensions/` recursively | workspace build, `ide-extensions` and `ide-core` suites |
| M3 | Language crates move, one commit each, manifests moved into the crate directories. Also updated: the root `Cargo.toml` members, default-members and `workspace.dependencies` paths, `include_str!`, `.gitattributes`, the CI cache keys in `ci.yml` and `tools/perf/build_times.sh` | workspace build and tests, that ecosystem's real-toolchain suite in extended CI, WebView workspaces `cargo check` |
| M4 | Rainbow crate moves with its two manifests | `ide-editor-decorations`, `rainbow_lexical`, decorations workload |
| M5 | Git extraction: create `ide-vcs-git` at `extensions/version-control/git/`. Move `crates/ide-vcs/src/git/**` there together with the Git and mixed-provider tests (`tests/{git,conflicts,history,modules,operations,staging,synthetic}.rs`). Keep the synthetic-only cases in `ide-vcs` | `ide-vcs`, `ide-vcs-git`, `ide-core` VCS suites, real Git suites, exclusions and tool discovery tests |
| M6 | Tooling and docs. Updated: `tools/ci` test tiers and selection tests (package names unchanged, so mostly expected lists), WebView and experiment lockfiles, `docs/getting-started/building.md`, the architecture pages, the skills, and the paths in the `next-impl` queue files | `tools/ci` unit tests, check-tiers, docs build |
| M7 | Validation (section 5), ledger section, extended CI with dev builds, report to the owner | extended CI |

## 4. Preserved and deferred

**Preserved by construction.** Nothing in this list is edited by the moves:

- package names, extension ids, provider ids and aliases, configuration keys, permissions and capability registration;
- lazy activation, the ecosystem Cargo features and the `editor-decorations` feature;
- resource limits, process supervision, workspace trust, operation approval, repository-controlled-code protection, and AI access to contributed capabilities.

**Deferred explicitly:**

| Item | Why | Where it lands |
|---|---|---|
| Disabling Git deactivates its provider, watcher and caches while shared VCS infrastructure keeps working | This is behaviour, not layout. It needs the generic disable contract (EM-008) and registry-admitted VCS providers. The physical split in M5 makes EM-009 smaller but does not deliver it. Until then Git stays bundled, first-party, enabled and, as today, not disableable. | EM-009 (Stage B), unchanged position |
| Git `extension.toml` | Adding a manifest creates a new registry record, which changes behaviour | EM-009 |
| AI model provider extensions | `sorite.ai.models` contract not yet designed | EM-011 |
| Native listings as an extension | No manifest binding for artifact and listing providers | EM-011 / P4-035 |
| Database, framework and Services extensions | Not implemented | P4-028, DS-007 |

## 5. Validation

- **Functional:** the full workspace suite, the `ide-vcs` and `ide-vcs-git` suites, the WebView workspaces' checks, the docs build, and extended CI (Rust and WebView on three OSes, real toolchains, dev builds).
- **Disabling:** the existing tests that disable bundled extensions (the rainbow extensions, the extension host's enablement tests) must still pass after the move. Git's own test arrives with EM-009.
- **Measurements:** these are advisory and use the same harness and machine before (M0) and after (M7):
  - startup: `axiom-perf --extension-baseline`, cold and warm;
  - idle process-tree PSS and idle CPU;
  - typing latency: the decorations workload;
  - clean and incremental build times: `tools/perf/build_times.sh`.

  A path-only move should change none of these beyond noise. Any difference is reported as measured, with no claim of an improvement.

## 6. Coordination

The native frontend branch (`i1tcbp`) merges this branch. It rarely edits the moved crates; its own crates (`ide-workbench`, `apps/desktop`) do not move. To keep its merge clean:

- each move commit is announced to that thread before it is pushed;
- the native frontend thread merges straight after M3 and again after M5;
- after each merge, `git diff HEAD~1 --stat` is checked for files deleted by rename detection.

## 7. Owner decisions

| # | Decision | Recommendation |
|---|---|---|
| D1 | Name of the new Git crate | `ide-vcs-git`: it follows the existing `ide-*` naming and says what it plugs into |
| D2 | Git "disabled is dead": keep in EM-009 (Stage B), or pull EM-008/009 forward into this refactor | Keep in EM-009. Pulling them forward brings the whole disable contract into a layout change |
| D3 | Rainbow layout: one crate with two manifests below it, or split into two crates | One crate: the two share the lexer, and splitting would duplicate it or create a third shared crate |
| D4 | Deferrals in section 4 (AI providers, native listings) | Accept as listed |
| D5 | Update the paths in `next-impl` queue files mechanically in M6 | Yes, so packages are not written against stale paths |
