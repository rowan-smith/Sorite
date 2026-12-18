---
title: Phase 3 — Developer productivity and language expansion
---

# Sorite — Phase 3

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

**Final Phase 3 sequence (2026-12-17).** Before final acceptance: finish MV-3, the hard rename to Sorite everywhere (ADR 0097 amendment), a retrospective [phase-end product documentation](../development/product-documentation.md) pass over Phases 1 to 3 including the native workbench, branch reconciliation, a one-time history rewrite to the owner's identity, a new acceptance revision with full extended CI and the 8 dev builds, verification of docs, archives, metadata and checksums, and a focused independent review. Then work stops for the owner's final approval.

:::

Status: **accepted by the owner on 2026-12-18** (final engineering acceptance revision `29b47db9`; [acceptance trace](./phase-3-acceptance.md#owner-final-acceptance), [Phase 4 handoff](./phase-4-handoff.md)). Scope requested by the owner on 2026-12-09. Baseline: `77b2f9398066446c4978b8052d33bad625fdb9dc` (main after Phase 2.5H). This specification consolidates the original Phase 3 scope, supporting-file amendment and application-shell addendum; all prior requirements remain represented. Numbering is normalised to 001–039. Requirements are not claims of implemented functionality.

## Objectives and invariants

Deliver an installable, cohesive daily-driver preview across Rust, .NET/C#, Python, Java, JavaScript/TypeScript, C/C++, with first-class supporting files, Git, debugging, inspections, testing, dependencies, profiling and optional AI. Preserve low startup/memory/CPU/input latency, polyglot lazy activation, modular reusable core and explicit trust. Not full JetBrains parity.

Follow [architecture](../architecture.md), [WebView bridge](../architecture/desktop-web.md), [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md), AGENTS.md, relevant skills and [CI strategy](../testing/ci-strategy.md). Existing implementation is authoritative; inspect before changes. React/CodeMirror/Tauri WebView is production/default; egui lightweight fallback stays buildable/tested, receives shared-core/security fixes only. No duplicate UI, framework rewrite or retiring fallback. One Rust owner thread per Ide session; core owns text/revisions/undo/persistence/trust/processes/AI permissions. CodeMirror replica sends incremental UTF-16 changes with decimal-string revisions; no independent undo history or full document per key. Typed bounded bridge, validate generations/ids/ranges/sizes/paths, no arbitrary FS/shell/network/process bridge, native approval outside WebView. Keep sandbox/CSP and existing renderer policy/hardening. Extend shared services with narrow versioned capability contracts; avoid cycles, duplication and speculative crates. Safe Rust, justify dependencies and check maintenance/security/license/redistribution; AGPL-3.0-or-later and contribution terms. Tool names are candidates, verify current official docs before commitment.

Every subsystem defines ownership, lazy activation/shutdown, bounded queues/cache/jobs/output, backpressure, timeouts/cancellation, stale rejection, isolation and functional resource tests. No expensive work on UI or session owner, no idle polling or unrequested network, shared filesystem events and incremental computation. No automatic workspace code execution, uploads, tool installation, destructive operations or publishing. Trust is not a sandbox. Per-root authorization and revalidation; path/links/junctions, secure filesystem mutations, secrets/redaction, audit, revocation; untrusted provider/schema/artifact/model output; enforce in trusted host, not prompts. Protect private history/captures/cache. AI optional.

P0 foundations/security, P1 mandatory product, P2 advanced scope retained unless explicitly deferred by owner. No silent deferrals. Required functional/build/security checks must pass; performance measurement advisory only, never numerical CI/merge/deploy/release gate. CI fast affected transitive checks on pushes, deep ready PR, bounded extended real tools/native platform tests; classify new integration targets, no paid AI APIs or personal credentials. Use deterministic local fixtures, explicit isolated network tests. No weakened assertions/hidden flakes. Record exact results and limits. Permanent docs under docs/docs, proposed ADRs for significant choices, update existing pages and limitations; Docusaurus build/link check. Temporary queue is operational only. The pending Phase 2.5 handoff 014 and separate approval for installers/signing/public releases remain protected by ADR 0029; this request does not authorise publishing, signing, fallback retirement or changing the frontend.

## Scope and task-level acceptance

## 001 — Phase 2 and 2.5 handoff review

**Priority:** P0. **Dependencies:** current main baseline.

Reconcile Phase 2 acceptance, hardening and Phase 2.5H against actual current code and CI. Preserve ADR 0029: WebView production/default frontend, egui buildable fallback, no duplicate UI and no framework migration. Record handoff evidence and current native validation limits. The pre-existing Phase 2.5 task 014 is separately gated: do not delete or execute it under assumed approval; Phase 3 review may document the already accepted frontend decision and assess technical dependencies. Escalate any unresolved prerequisite or required owner decision. Audit safe saves (concurrent writers, directory handles, metadata/ACLs, symlink/junctions, partial disk failures), trust and nested permission scope, process startup/thread failures, Windows containment, escaped descendants and PTY cleanup, transport aggregate memory, exactly-once completion/wakeup/cancellation, revisions, debugger snapshots, AI transport abort and secrets, owner-thread bridge, hidden panel/cache lifecycle, stale docs and flaky/native tests. Fix confirmed P0 defects or stop with evidence; do not repeat fixes already delivered. Evaluate current WebView accessibility, IME, shaping, docking and measured costs, not a rewrite. Preserve H01–H10 gains and baseline data.

### Acceptance evidence

Trace each audit finding to code/test and disposition; add regression tests for actual defects, verify Linux/macOS/Windows evidence separately from physical-machine checks. Run shared core and both frontend checks as affected; review task 014 gate explicitly. Record no performance claims without measurement.

## 002 — Multi-root workspace ownership and trust

**Priority:** P0/P1. **Dependencies:** 001.

Introduce stable workspace, root, project and document identities; add/remove/reorder roots and persist saved multi-root workspace definitions. Canonical path resolution and deterministic overlapping root ownership, links/case/junction handling; distinguish project owner and root. Per-root execution and sharing decisions, revocation epochs and explicit authorization for crossing roots; unrelated or explicitly denied roots never inherit another root's authority. Route LSP, tasks, debug, version control, search, AI and later providers to actual owner; cancel and unload only removed root resources. Preserve one canonical document per identity. Root changes and saved-workspace loading remain bounded and asynchronous; old single-folder settings migrate.

### Acceptance evidence

Fixture with overlapping/aliased roots, unrelated roots and nested deny, mixed languages, removed root in flight, same document opened twice, corrupt saved workspace and reopening; prove no cross-root execution or sharing.

## 003 — Shared filesystem monitoring, exclusions and incremental search

**Priority:** P0/P1. **Dependencies:** 002.

Single bounded filesystem event service for documents, expanded directories, manifests, Git index/metadata, generated artifacts, dependencies, schemas, EditorConfig and ignore files; coalesce/debounce, overflow/rescan reconciliation, subscription budgets, native watcher plus fallback, don't indiscriminately traverse generated directories or external links. Shared repository-aware ignore and exclusion service: root/nested .gitignore, .git/info/exclude, configured global excludes; ordering/precedence, anchoring, directory patterns, glob/**, negation, escapes/whitespace, case behavior, excluded-parent reinclusion limitation, submodule/worktree boundaries; invalidate on rule changes. Distinguish VCS ignore (Git ignore first), tracked status, indexing exclusions and AI privacy, not a security boundary. Reveal/open ignored files explicitly; tracked matching files remain tracked. Consumer-specific policies and scoped manifest access. Search unsaved canonical documents, include/exclude and include ignored override, cancellable streaming file/symbol navigation, incremental indexing only if justified, reuse provider indexes, artifact/dependency search when available. No vector DB requirement.

### Acceptance evidence

Temporary tree with nested ignore, negation, whitespace, case, tracked ignored path, overflow, rename/delete, external link, dirty buffer and root removal. Compare ignore decisions against real Git in 006; prove consumers share matcher and respect separate privacy controls.

## 004 — Local history and extended document transactions

**Priority:** P1. **Dependencies:** 002, 003.

Bounded local history independent of Git: significant edit/save snapshots, timestamp/label, side-by-side revision comparison, reviewable restore, supported deleted/renamed file recovery, workspace opt-in/retention/size/clear controls; private local storage, default sensitive-file exclusion, no upload. Extend shared transaction model for create/move/copy/duplicate/rename/delete and reviewed semantic resource edits; exact revision and disk version, path/ownership checks, unsaved protection, no silent overwrite, report partial disk failures and recover/undo where possible. Preserve Rust as text/undo authority and existing save semantics.

### Acceptance evidence

Exercise local restore without repository, history bounds/secret exclusion, conflicting disk edit, reviewed multi-file change and undo, rename/delete with unsaved buffers, failure midway and explicit recovery.

## 005 — Versioned capability, schema and command contracts

**Priority:** P0/P1. **Dependencies:** 001, 002.

Extend narrowly scoped capability-specific contracts for advanced semantic features, inspections/refactor, project templates and execution suggestions, debug/prediction, testing/coverage, packages, artifacts, profiler, docs, supporting-file format/embedded regions/schema contribution, AI context and typed tools, theme/decorations and contextual commands. Stable qualified IDs/versioning, explicit Unsupported, old manifest migration, independent activation/disable with resource cleanup; no giant provider trait or unrestricted executable extension runtime. Registry command metadata: label, description, icon, category, default shortcut, selection context, capabilities, availability, permission and handler. One command path for main menu, palette, keys, toolbar, rails and context menus. Validate all registrations and bridge inputs. Candidate ide-vcs/ide-artifacts/ide-test/ide-packages/ide-profiler crates only if justified, no cycles.

### Acceptance evidence

Old/new manifests, unavailable role, duplicate/wrong IDs, extension disable with in-flight work, contributed command context/permissions, contract generation and version skew. Document owner/consumer relationships.

## 006 — Version control foundation; Git discovery, status and ignore integration

**Priority:** P0. **Dependencies:** 002, 003, 005.

Shared, provider-neutral version control subsystem with Git as its first provider. Common layer: versioned provider contract (`sorite.vcs.*` capability contracts, task 005) with capability negotiation, so each provider declares what it offers (status, ignore explanation, content at revision, diff base, history, annotation, conflicts, operations) and consumers hide what it does not; repository registry that discovers repositories per workspace root through every enabled provider, records the owning provider and repository for each path (deepest owner wins, nested boundaries respected across providers) and supports mixed-VCS workspaces; provider-neutral status model (modified, added, deleted, renamed, untracked, ignored, conflicted, plus provider-defined states with labels) and change events; one lazy activation, watcher-driven refresh, bounded cache and cancellation path for all providers. Core, Explorer, status bar, command registry, watcher, exclusions and AI consume only these interfaces. Git-specific concepts (index/staging, HEAD, refs, submodules, worktrees, commit graph) stay in the Git provider and reach the UI as Git capabilities and Git-provider commands. No speculative abstractions: the contract covers what Git and the synthetic test provider need now. Git provider (evaluate Git CLI, gix, alternatives and licenses; hybrid is candidate only): identify root/nested repos, submodules (including uninitialised), linked worktrees, .git directory/pointer, detached HEAD, read-only bare inspection; distinguish working tree/common repo storage/submodule and actual owner. Status staged/unstaged/untracked/ignored/conflicted, renamed/deleted and explorer indicators; explain matching ignore file/pattern, navigate and propose ignore rule; reveal ignored. Real Git semantics including tracked matching patterns and nested repository boundaries. Read-only operations must not execute hooks, external diff/textconv, filters, credential/remote helpers, signing or malicious repo config; document threat model and trusted invocation policy (applies to every provider).

### Acceptance evidence

Real local Git fixtures including nested repo, pointer files, bare repo, submodule and worktree; compare status and git check-ignore with shared matcher; malicious repo config/helper sentinel stays unexecuted during read; close/revoke/root removal cleanup. A lightweight synthetic non-Git provider (tests only, not shipped) validates discovery, ownership in a mixed workspace (Git and synthetic roots, a synthetic repository nested in a Git one and the reverse), status, capability negotiation (no staging or branch UI for it), contract version mismatch and disable/cleanup. No other real VCS integration.

## 007 — Shared diffs and change decorations; Git staging

**Priority:** P0/P1. **Dependencies:** 004, 006.

Provider-neutral diff infrastructure: a provider supplies the base content of a file for a revision (or the working copy's base) and the core computes diffs, gutter indicators, change navigation and inline preview the same way for every provider, unified and side-by-side, binary summary. Clearly distinguish unsaved editor buffer vs on-disk state vs the provider's base. Git provider adds HEAD/index/working tree/branch/commit comparisons and granular staging: stage/unstage file and individual hunks/supported line selections; ensure selected hunk still belongs to exact repo/index/file revision and reject stale patch. Staging is a Git capability, never a common concept; providers without it show no staging UI. Bound large diff computation/output and virtualise rendering. No external diff or arbitrary execution for inspection; mutation permission and review, no accidental staging of unsaved contents.

### Acceptance evidence

Real repository with staged plus unstaged edits, partial hunk and line staging, rename/binary, dirty editor, changed index during preview and diff cancellation; verify exact resulting index and worktree. Synthetic provider shows gutter changes and diffs through the same path with no staging commands.

## 008 — VCS operation framework; Git repository and branch operations

**Priority:** P0/P1. **Dependencies:** 006, 007.

Shared operation framework for every provider: operation descriptors with target repository, arguments, affected objects and network/destructive impact; preview and explicit confirmation of risky operations; ownership/trust recheck at start; dirty-buffer and external-change protection; supervised argv processes with cancellation, progress, bounded output and secret redaction; refresh through the registry afterwards. Providers contribute their operations as registry commands with capability gating. Git provider operations: initialise/clone; commit/amend, fetch/pull/push, remote configuration and tracking; branch create/switch/rename/delete, merge/rebase including interactive rebase, cherry-pick/revert, stash create/inspect/apply/delete, tag create/inspect, reflog, bisect, continue/abort interrupted operations. Branches, rebase, stash and reflog are Git concepts and stay in the Git provider. Handle hooks/helpers/filters/signing and repository-controlled configuration under execution consent. No automatic force push, destructive reset, clean or discard; don't implement a Git clone of Git.

### Acceptance evidence

Local bare remote and temporary repos, branch/stash/amend/rebase/cherry-pick/bisect success and conflicts/abort, rejected destructive action, remote auth failure/cancel, correct selected repo in a mixed workspace and dirty-buffer protection; no personal credentials. Synthetic provider runs one confirmed operation through the shared framework.

## 009 — Shared history and annotations; Git commit graph

**Priority:** P1. **Dependencies:** 006, 007, 008.

Provider-neutral history and annotation: paged revision lists for a repository, file or directory with author/date/message/id, revision details and changed files, comparisons and historical content navigation, repository switching/context commands; per-line annotation (blame) in gutter/inline with author/time/revision/message, link to diff and history, annotation of a selected revision; mark uncommitted/unsaved lines accurately, lazily calculate/cancel and bound caches. Providers declare which of these they support. Git provider adds the interactive commit DAG with branch/merge relationships, local/remote refs and tags, filtering/search; graph lanes preserved across pages; no entire history load. The graph view is a Git capability, not imposed on other providers.

### Acceptance evidence

Real merge DAG, pagination/filter, renamed file history, detached HEAD and multiple repos, blame against Git including unsaved edits and historical revision; accessibility keyboard navigation and bounded large-history fixture. Synthetic provider shows linear history and annotations through the shared views without the graph.

## 010 — Shared three-way merge; Git submodules and worktrees

**Priority:** P1. **Dependencies:** 004, 006, 007, 008, 009.

Provider-neutral conflict model and three-way merge editor: base/ours/theirs labelled by the provider for the operation in progress plus editable result, conflict navigation/accept either or both where meaningful, manual edits/undo, validate before marking resolved through the provider. Git provider labels sides accurately in merge/rebase/cherry-pick. Git-only: submodules first-class: .gitmodules/metadata, initialised/uninitialised, recorded vs checked-out commit, dirty/detached state, init/update/sync/recursive inspection and updates, add/remove with metadata review, parent/submodule navigation and separate status/stage/history/blame (each submodule is its own repository in the registry). Never auto-init/update on open; explicit network/execution/destructive consent. Worktree list/branch, create/open/remove, detect already checked-out branch and shared vs local state. Use shared file safety and permission boundaries.

### Acceptance evidence

Nested submodules with local remotes, uninitialised and dirty/detached states, recursive update refused until approved, parent gitlink vs submodule staging, linked worktree branch conflicts, three-way merge/rebase/cherry-pick and stale/unsaved conflict protection. Synthetic provider conflict resolved through the shared merge editor.

## 011 — Desktop shell, shared commands, editor groups and docking

**Priority:** P0/P1. **Dependencies:** 002, 004, 005.

Extend existing WebView multi-cursor and split features (verify first, no duplicate). Multiple carets/selections, Rust-owned undo/redo, canonical document across views, line duplicate/move/delete, split groups, draggable/pinned tabs and reopen closed. Shell with central editor, top execution toolbar foundation, independent left/right collapsible icon rails and bottom panel; dock/relocate/reorder/pin/hide, resizable widths, toggle active panel, shortcuts, tooltip/accessible labels, focus restore, distraction-free/reset, persistent global/workspace layout. Default left project/search/version control/history/structure/tests/deps; right AI/docs/resources/artifacts/profiling/notifications; bottom terminal/run/debug/problems/test/build/profile. Register panels lazily; no hidden rendering or unnecessary background work, hiding active session doesn't kill it. Shared commands rather than local action logic. Retain egui fallback without new feature parity.

### Acceptance evidence

WebView interaction tests for multi-caret undo, split sync and stale replies, tab move/dirty close, independently collapsed rails, relocated panels, layout restore and keyboard focus; ensure hidden panel no rendering/subscriptions when not needed and active execution survives hiding.

## 012 — Advanced semantic intelligence, refactoring and inspections

**Priority:** P1. **Dependencies:** 004, 005, 011.

Negotiate semantic tokens, inlay hints, CodeLens, document/workspace symbols, outline, breadcrumbs, sticky scroll, folding/bracket matching, all search matches, occurrence and related declarations, call/type hierarchy/implementations/usages. Provider-backed extract variable/function/method/interface, change signature, rename, supported moves/safe delete, imports and unused imports; resource edits through reviewed shared transactions. No fake semantic text replacement. Completion insert/replace ranges, resolve/additional edits, auto imports, linked snippet tabstops/live and surround templates, docs. Language-aware indent/tab width, format on save/range, inspections/severity/profile/suppressions, lint diagnostics, reviewable individual/bulk fixes; bounded background scheduling. Preserve revision/project/service generation and cancellation; commands requested by servers are allowlisted/authorised, never generic execution.

### Acceptance evidence

Fake capability/unsupported tests, Unicode and stale range/refactor cases, resource edit rollback, snippet navigation and undo, semantic token delta/cancel, inspection severity/format on save and real existing providers where advertised. Test no unsupported requests.

## 013 — Supporting files, shared schemas and EditorConfig

**Priority:** P1. **Dependencies:** 003, 005, 012.

First-class YAML/YML, TOML, JSON/JSONC, Markdown, lockfiles, .gitignore/.gitattributes/.gitmodules/.editorconfig. Exact filename/glob/extension/convention/explicit override/bounded content detection; unknown plain text. Lightweight lazy parsing/highlighting independent of schemas/toolchains/AI; diagnostics (duplicate keys where valid), completion/value/enum/hover/required props, outline/folding/breadcrumb/indent/brackets/format/references/reviewable fixes where meaningful. YAML sequences/maps/scalars/multiline/anchors aliases tags/multi-doc/version and anchor nav; no object construction, bound aliases/depth. TOML tables/array tables/dotted keys/inline arrays/types/dates/conflicts; preserve TOML types. Strict JSON vs JSONC comments/trailing comma policy. Markdown headings/lists/tables/quotes/inline/fenced embedded language, links/images, outline/anchor/path completion, broken local links, lint, safe preview and source sync, YAML/TOML frontmatter schema not prose; no active HTML/script or silent remote fetch. Lockfiles by actual format: Cargo.lock, uv.lock, poetry.lock TOML; package-lock.json/npm-shrinkwrap/Pipfile.lock/packages.lock.json JSON; pnpm-lock.yaml YAML; yarn.lock version dialect; gradle.lockfile; conan.lock. Generated warnings, structure/version/source, dependency navigation hook, no automatic regenerate, bounded large files. Git config: pattern/comment/negation/escape highlight, suggestions, explain/navigate matching paths via shared matcher, no false invalid redundant rules; .gitattributes attr docs; .gitmodules nav; EditorConfig hierarchy/precedence and actual indent_style/size, tab_width, EOL, final newline, trailing whitespace without silent unsupported change.
Shared schema registry: exact/glob/project/user/local/document reference associations, version/dialect, bundled/cache offline, explicit refresh/override and provenance. Initial verified schemas GitHub Actions, Cargo, pyproject, Node package/tsconfig/jsconfig, .NET where available, CMake presets, Docker Compose, representative Kubernetes, Sorite settings and manifests. Recognise global.json, appsettings.json, launchSettings.json, compile_commands.json, vcpkg.json, rust-toolchain.toml, .cargo/config.toml. No invented authoritative schema. JSON Schema compatible YAML/TOML validation; distinguish syntax vs schema errors. External retrieval explicit permission, no document upload, safe HTTPS/destination/local path checks, bounded refs/cycles/size/depth/validation time/diagnostics/cache, cancel. Verify upstream schema and grammar redistribution. No unrelated language server activation.

### Acceptance evidence

Real fixtures for GitHub Actions completion, Cargo/pyproject, package/tsconfig JSON/JSONC, Markdown fenced/link/preview/frontmatter, each representative lock dialect, nested ignore with real Git, EditorConfig applied, offline schema and authorised local HTTP fixture, malicious recursive refs/alias/HTML, stale diagnostics, AI off/no programming server. Dependency navigation completed in 028; schema resource accounting in 030.

## 013A to 013E — Shared toolchain management (amendment 2026-12-09)

**Priority:** P0. **Dependencies:** 005, 011, 013. **Blocks:** 014 to 017.

The owner asked for language-independent toolchain management before the remaining language integrations, so that they use one service instead of each searching `PATH`. The design is in [toolchain management](../architecture/toolchains.md); the full requirements are in the queue files of the same ids.

- **013A** (done; [ADR 0059](../adr/0059-shared-toolchain-discovery.md)) — Toolchain model, discovery probes for operating-system, package-manager and version-manager locations, overrides, several versions and architectures, launch-environment handling, uniform diagnostics.
- **013B** (done; [ADR 0060](../adr/0060-requirement-roles-and-resolution.md)) — Requirements read statically from ecosystem version files; resolution with an explanation; the runtime of an IDE service kept separate from the project's SDK.
- **013C** — User-local managed installs from a verified catalogue: consent, checksum and signature checks, staging, progress, cancellation, recovery, offline use, licence review per tool. No system-wide changes, no installer scripts, no workspace-supplied sources. Done: see [ADR 0061](../adr/0061-managed-tool-installations.md); vendor signatures are not yet verified (none of the catalogued vendors signs archives in a scheme Sorite checks).
- **013D** — One Development Environment view; Rust, .NET, Python, Git and the debug adapters moved onto the service; private discovery removed. Also extracts the provider contract into `ide-language-api` and moves Rust, .NET and Python into ecosystem crates ([ADR 0042](../adr/0042-ecosystem-language-crates.md)), as a move without behaviour change.
- **013E** — [Language compatibility](./language-compatibility.md) matrices generated from evidence-linked data; owner checkpoint for the toolchain subsystem and the crate boundaries (dependency rules, compatibility, CI, advisory build and runtime comparison).

### Acceptance evidence

Existing real-tool suites pass with `PATH` reduced to system directories; a .NET 8 project builds with its own SDK while its language server runs on a newer runtime; interrupted installs never leave a tool reported healthy; nothing is downloaded or executed without the stated consent; no verified matrix cell lacks evidence.

## 014 — Java bundled vertical slice

**Priority:** P1. **Dependencies:** 005, 012, 013.

Java standalone, Maven multi-module and Gradle multi-project; JDK discovery/selection/language level, sources/resources/generated files, main classes/targets, dependency navigation. Static discovery first, trusted explicit evaluated build model where needed. Evaluate JDT LS or equivalent, real highlighting/completion/hover/diagnostics/definition/references/format/rename and negotiated advanced features. Maven/Gradle build/run/test, JUnit, structured results, JVM launch/attach plans. Representative Spring Boot recognition/run and available provider intelligence; no full Spring/Jakarta parity. Use contracts for prediction, bytecode/decompile, coverage/packages/profiling in later tasks.

Implemented in its own `ide-lang-java` crate under the dependency rules of [ADR 0042](../adr/0042-ecosystem-language-crates.md).

### Acceptance evidence

Real Maven and representative Gradle projects; multi-module completion and definition, build/run/test structured errors, missing JDK/trust/cancel, launch plan. Record provider/version/license and deferred integration package IDs; don't claim real debugger until 019.

## 015 — JavaScript and TypeScript bundled vertical slice

**Priority:** P1. **Dependencies:** 005, 012, 013.

JS/JSX/TS/TSX, package.json, tsconfig/jsconfig references, monorepo workspaces; Node runtime selection, npm/pnpm/Yarn scripts, development servers, imports/module resolution/dependency declarations; TypeScript language service or adapter evaluated; formatting/lint diagnostics, negotiated semantic features. Build/run/test with Jest/Vitest, structured outputs. Node launch/attach and representative browser debug workflow, source maps and generated output. Recognise React/Angular/Vue and representative run/debug using providers; no bespoke full framework engines. Prediction later must respect coercion/getters/proxies/dynamic dispatch/mutation.

Implemented in its own `ide-lang-javascript` crate under the dependency rules of [ADR 0042](../adr/0042-ecosystem-language-crates.md).

### Acceptance evidence

Real TS monorepo plus representative JS/JSX/TSX; completion and cross-project navigation, build/run/test, npm/pnpm/Yarn invocation fixtures, missing runtime and trust, source-map launch plan; framework workflow acceptance and real debugging 019.

## 016 — C and C++ bundled vertical slice

**Priority:** P1. **Dependencies:** 005, 012, 013.

C/C++ standalone, CMake/presets, Meson, explicit Make targets, compile_commands.json, headers/generated sources, Debug/Release/custom, GCC/Clang/MSVC toolchains, flags/includes/defines/architecture; no fabricated build model. Evaluate clangd, Tree-sitter, real semantics, header/source navigation, macros/templates/preprocessing where supported, clang-format/clang-tidy reviewable fixes, include management. Configure/build/run and GoogleTest/Catch2/CTest, structured compiler errors, GDB/LLDB compatible adapter plans, ASan/UBSan/TSan diagnostics; Conan/vcpkg integration later. Native register/assembly and conservative prediction in later tasks; unknown UB/aliasing/uninitialised memory must stop.

Implemented in its own `ide-lang-cpp` crate under the dependency rules of [ADR 0042](../adr/0042-ecosystem-language-crates.md).

### Acceptance evidence

Real CMake C and C++ fixture, compile database, cross-file completion/navigation, compiler error and sanitizer diagnostic, build/test, Meson/Make explicit workflow, missing toolchain/trust; record MSVC/native platform evidence accurately.

## 017 — Rust, .NET and Python integration improvements

**Priority:** P1. **Dependencies:** 005, 012, 013, 014, 015, 016.

Rust richer Cargo discovery/targets/features, explicit trusted cargo metadata where justified, dependency/source nav, build target/coverage hooks, assembly/LLVM IR/MIR. .NET solution/project selection, trusted MSBuild model and conditional/computed props, SDK/framework/global.json configuration, VSTest and representative Microsoft.Testing.Platform, NuGet, Source Link/PDB navigation where available; evaluate C# provider without gratuitous replacement. Python interpreter discovery venv/uv/conda/pyenv/Poetry where discoverable, project/package metadata, unittest/pytest, coverage and version-aware bytecode. No automatic env creation, installation or project evaluation. Maintain existing 3 real slices; later tasks complete shared capabilities.

### Acceptance evidence

Real Cargo multi-target/features, .NET multi-solution/conditional project and test runner, Python env variants and tests; static discovery executes nothing, explicit richer evaluation gated, missing tools clear. Run existing real fixtures and regressions.

## 018 — Persistent run/debug profiles and global execution toolbar

**Priority:** P1. **Dependencies:** 005, 011, 014, 015, 016, 017.

Separate run/debug configuration from application and language profiles. Named run/debug launch/attach/build/test/benchmark/profile/custom/compound/provider-defined types; description/root/project/provider/target/toolchain/build config/argv/cwd/env/secure secret refs/before tasks/adapter/platform overrides/console/browser/profile/dependencies. CRUD/duplicate/rename/delete/reorder/favourite/default/import supported, private vs shareable config with precedence and migration, no secrets persisted shared. Provider suggestions (Cargo binaries, .NET startup, Python module, Java main, Node scripts, CMake executable) without unauthorised evaluation. Validate at edit and execution boundary, invocation preview; persistent selected config and multiple variants same target. Toolbar active project/target, selector, Run (no debugger), Debug, Stop, Rerun, edit configs, status/session chooser, accessible shortcuts/icons/tooltips; meaningful disabled no workspace/target/tool/permission/capability/limit/invalid config. Compound ordered dependencies, parallel independent components, explicit readiness, cancel owned children, visible partial failure. Shared task/debug lifecycle, never direct commands in frontend. Integrate multiple debug sessions in 019.

### Acceptance evidence

Persist/restart multiple profiles, private override and malformed settings, invalid/untrusted refusal, distinct Run vs Debug, stop/rerun correct session, .NET API + TS frontend compound with failure/cancel, cross-language switching and secret redaction; toolbar and command parity.

**Status:** done in the core; the dialog and toolbar are built natively after UI-008. ADR 0063 was accepted with amendments on 2026-12-11: Run and Debug consistency goes to 019, the shared credential store to 036 (verified in P4-041), the task-limit review to P4H-010; private secrets, masking at every length, per-folder custom commands and readiness timeouts were done in 018. See [Run configurations](../architecture/run-configurations.md), [ADR 0063](../adr/0063-run-configurations.md) and the [validation ledger](./phase-3-validation.md#018--persistent-rundebug-profiles-and-global-execution-toolbar).

## 019 — Advanced shared debugger

**Priority:** P1/P2. **Dependencies:** 005, 014, 015, 016, 017, 018.

Shared DAP capabilities: conditional/hit-count/function/data breakpoints and logpoints, exception filters, launch/attach, evaluation, pin/inline observed vars, expandable collections, watches, threads/processes/async stack traces where supported, persistent breakpoints/configs, concurrent sessions and compound debug, session console, source mapping/dependency navigation. Native P2 registers, bounded read-only memory, disassembly/mixed view, supported hot reload/hot swap and runtime exceptions/async. Per session adapter/tree/state/cancel/budget, no cross-session termination. Negotiate capabilities; explicit eval is side-effect-capable and separate from prediction; trust and attach scope, no fake support. Integrate actual JVM, Node/browser and native adapters plus existing Rust/C#/Python.

### Acceptance evidence

Fake DAP capability and multi-session isolation, late events after resume/stop, conditional/logpoint and attach fixture, bounded memory/read errors, compound cleanup, real representative sessions in six ecosystems; record OS/provider gaps and approved P2 deferrals.

**Status:** done in the core and accepted by the owner on 2026-12-11 with amendments (ADR 0066): loopback-only listeners checked, child sessions kept in their parent's scope, a cross-platform attach policy. The debugger view is built natively after NF-018. Java (java-debug inside JDT LS; needs a release after 0.53.1, which listens on every interface and is refused) and Node.js/TypeScript (js-debug) were added. Hot reload and hot swap, Java and Node.js attach, browser debugging and Python module launch go to P4-026; the session limit is reviewed in P4H-010. See [Debugging](../architecture/debugging.md), [ADR 0066](../adr/0066-debug-adapter-transports-and-child-sessions.md) and the [validation ledger](./phase-3-validation.md#019--advanced-shared-debugger).

## 020 — Predictive debugging across six ecosystems

**Priority:** P1. **Dependencies:** 017, 019.

Maintain deterministic local Rust/C#/Python predictions and add Java, JS/TS and C/C++. Respect runtime type/version, compiler overflow/build flags and semantics; bounded conservative expressions/assignments/branches and safe added operations, unknown at unsupported calls/loops/heap aliasing or uninitialised/undefined/implementation-defined C/C++, JS coercion/getters/proxy/dynamic mutation. No arbitrary evaluation/getter/method/resume/write or model dependence. Verified non-side-effecting runtime inspection only; source revision/suspend generation/session/thread/frame validity, cancel on change, observed vs predicted vs AI hypothesis explicit evidence/unknown.

### Acceptance evidence

Controlled programs each language with known scalars/branches/returns and detectable exceptions where supported; compare predictions to actual stepped execution, unknown unsafe paths, no state change, stale/frame/resume invalidation and AI disabled.

## 021 — Shared compiled artifact inspection and virtual documents

**Priority:** P1. **Dependencies:** 005, 012, 014, 015, 016, 017.

Shared artifact identity, inspection/cancel, read-only virtual documents, metadata trees, symbols/instruction search, source mappings, comparison, bounded caches and rendering/capabilities. Treat binary/archive/metadata/debug info and tool output untrusted: bound input/decompression ratio/archive expansion/nesting/traversal/recursion/memory/output/jobs/time, prevent traversal, never execute/load inspected libraries or import modules. Supervise external tools; compiling or evaluating project requires trust and consent. Label inferred/decompiled source and missing mappings; native arbitrary machine-code decompilation excluded. Reuse shared navigation and AI context hooks.

### Acceptance evidence

Malformed binary/archive, zip traversal/bomb, oversized output/cancel, virtual document read-only and stale artifact invalidation, mapped/unmapped nav and provider failure; demonstrate provider vertical slice before expanding abstraction.

## 022 — .NET IL viewer and C# decompiler

**Priority:** P1. **Dependencies:** 017, 021.

Managed assembly/references metadata tree namespaces/types/methods/fields/properties; CIL opcodes/operands/offsets/tokens/signatures/locals/exception regions; PDB/source maps, navigation source↔IL, decompiled C#, go-to-definition into compiled dependencies and search/nav in decompiled docs. Evaluate existing metadata/decompiler tools, license/redistribution, don't load assemblies or implement full decompiler.

### Acceptance evidence

Compile representative managed fixture with methods/exception/metadata/PDB, inspect actual IL and decompile dependency with navigation, no execution, malformed assembly and cancellation, missing symbol/tool messages.

## 023 — Java bytecode viewer and Java decompiler

**Priority:** P1. **Dependencies:** 014, 021.

Class/JAR packages/classes/methods/fields, constant pool, class metadata, JVM instructions/offsets/locals/exception tables/debug mappings, decompiled Java, dependency source navigation and source↔bytecode. Evaluate mature tools with licensing and version compatibility, no class loading/execution; bound archives.

### Acceptance evidence

Real compiled JAR with multiple classes/exception/debug data; inspect and decompile, dependency navigation, malformed class and oversized JAR, missing source mapping and cancellation.

## 024 — Rust and C/C++ assembly, disassembly and IR

**Priority:** P1. **Dependencies:** 016, 017, 021.

Shared native object/executable/library parser/disassembler where practical; generated assembly for functions/targets, architecture/offset/symbol/demangling/debug source mapping, optimisation/debug-release comparisons, LLVM IR and Rust MIR when toolchain supports. Integrate debugger current instruction view with 019. Explicit trusted compile; no executing inspected binaries, do not claim native source decompilation.

### Acceptance evidence

Real Rust/C/C++ debug/release artifacts, source mappings/symbols, assembly/IR comparisons, stripped/malformed/unsupported architecture gracefully, cancel and no execution.

## 025 — Python bytecode and generated JavaScript viewers

**Priority:** P1. **Dependencies:** 015, 017, 021.

Python source function/module bytecode offsets/operands/constants/code-object/function metadata and source lines, version/implementation aware; use safe compilation/inspection of source or supported bytecode without importing/executing user module. JS/TS generated/transpiled output, source maps original↔generated, comparison and metadata; no requirement for engine-internal bytecode. Bound malformed source maps/bytecode, label inferred mapping.

### Acceptance evidence

Real selected Python version fixture with import sentinel never executed, code metadata/navigation, actual TS transpile/source map with navigation; malformed/oversized maps, unsupported Python version and cancellation.

## 026 — Shared test discovery and explorer

**Priority:** P1. **Dependencies:** 005, 014, 015, 016, 017, 018, 019.

Unified project/suite/test hierarchy, search/filter, run/debug individual/selected/all, rerun failures/cancel, passed/failed/skipped/errored/unknown, messages/stack/source/duration/history bounds, gutter run/debug. Static discovery where possible; dynamic discovery trust/execution. Cargo, .NET, unittest/pytest, JUnit, Jest/Vitest, GoogleTest/Catch2/CTest; reuse task parsers and debugger configs, no inference of results merely from exit status.

### Acceptance evidence

Real tests for each ecosystem including pass/fail/skip, discover/run single/debug representative, cancel/failed rerun, stale source, nested root and trust refusal, bounded history.

## 027 — Coverage and opt-in continuous testing

**Priority:** P1/P2. **Dependencies:** 003, 026.

Shared line/branch/function coverage when reported, covered/uncovered editor markers, project/file summary, run comparison, stale source indicator and standard report import, use existing ecosystem tools. P2 continuous testing opt-in only, relevant file events/debounce/dependency selection/bounded scheduling/cancel, no default background execution.

### Acceptance evidence

Real coverage workflow for six ecosystems with known hit/miss and stale revisions, malformed/large report, no background run without opt-in; continuous test cancellation/debounce and explicit P2 status.

## 028 — Dependency discovery, manifest/lockfile navigation and graphs

**Priority:** P1. **Dependencies:** 005, 013, 014, 015, 016, 017.

Shared direct/transitive graph, requested constraint/resolved version, metadata/source/registry/project owner, duplicate/conflict versions, supported cycle detection, source/docs/artifact inspection, manifest/lockfile navigation both ways. Cargo/NuGet/pip/uv/Maven/Gradle/npm/pnpm/Yarn/Conan/vcpkg. Reuse format parsers and graph from actual native tool output when authorised; do not duplicate incompatible parsers or fake resolution. Static vs resolved/unresolved facts explicit, no automatic execution. Bounded lazy graph/cache/invalidation via watcher.

### Acceptance evidence

Fixtures for each package ecosystem, conflicting versions/cycles, lockfile navigation and supporting-file completion hooks, huge/invalid graph, no network on open, actual graph when authorised.

## 029 — Package management, version browsing and vulnerability information

**Priority:** P1. **Dependencies:** 028.

Package search/available versions, add/update/remove/restore/fetch, outdated, preview supported manifest/lockfile changes, cancellation/output. Native package managers only; Cargo, NuGet, pip/uv, Maven/Gradle, npm/pnpm/Yarn, Conan/vcpkg. Explicit network/execution permission; lifecycle hooks/build scripts, affected targets and previews; no auto installation/resolution/upgrades. Registry credentials protected, redacted from output/AI. Established advisories/audit sources with provenance/severity/affected versions/remediation; unavailable distinct from clean.

### Acceptance evidence

Controlled local registries/offline fixtures and real tool operations per ecosystem, permission denial/hook sentinel/failed mutation/cancel/manifest change, audit unavailable vs finding, no personal creds. Record missing preview capabilities truthfully.

## 030 — IDE resource monitor and service controls

**Priority:** P1. **Dependencies:** 003, 006, 019, 021, 026, 028.

Monitor core/desktop/WebView processes (including web/network/sandbox), language servers, debugger, build/test, terminal descendants, AI/local model, artifact/profiling jobs, indexing/search/watch/schema jobs and cache. CPU, RSS/private/PSS as available, owner/process identity, tree totals, threads, queue/cache sizes, service state, active requests, activation/last use/restarts, AI tokens/cost/latency, budgets; unknown where unmeasurable, avoid double-counting shared memory, document OS differences. Stop/restart/idle unload through lifecycle owners not arbitrary PID. Low-frequency bounded sampling only visible/opt-in; hidden panels no polling. Integrate profiling owner in 031–033.

### Acceptance evidence

Synthetic and actual owned tree accounting, shared memory handling/unknowns, restart/unload correct service, no unrelated kill, hidden panel no sample, measured monitor overhead advisory.

## 031 — Shared profiling, flame graphs and benchmark infrastructure

**Priority:** P1/P2. **Dependencies:** 005, 018, 019, 030.

Profile launch/attach to approved target, start/stop/cancel, owned processes and bounded capture files/time/output/parser memory, CPU samples/hotspots/call tree/flame graph/source nav/history/comparison/import formats, unknown symbols explicit. Runtime/heap/allocations/GC/thread contention/counters P2 where supported. Benchmark execution and comparison with workload/environment/config metadata, established frameworks, no misleading unequal comparison. Captures sensitive private data, retention/delete/sharing and no automatic upload. Shared typed results and lazy presentation.

### Acceptance evidence

Synthetic known call-tree/flame graph weights, malformed/huge capture, real minimal adapter capture, cancel/cleanup, source nav and invalid symbols, comparable vs incompatible benchmark metadata.

## 032 — .NET and JVM profiling

**Priority:** P1/P2. **Dependencies:** 014, 017, 031.

Evaluate EventPipe/dotnet-trace/dotnet-counters and Java Flight Recorder or equivalent. Actual capture, parse, shared CPU hotspots/call trees/flame graph/source navigation and cleanup for both. P2 allocation/heap/GC/thread/counters where supported, mark missing capability; no claims based only on invoking command or opening raw file.

### Acceptance evidence

Run managed fixture with known hot method for each runtime, capture and navigate actual hotspot, cancel and delete capture, unavailable runtime/tool, sensitive capture sharing denied.

## 033 — Rust, C/C++, Python and JS/TS profiling

**Priority:** P1/P2. **Dependencies:** 015, 016, 017, 031.

Evaluate native perf/platform sampling and symbols for Rust/C/C++, py-spy/cProfile for Python, V8 CPU/heap profiles for JS/TS. Real CPU profiling workflow per ecosystem, shared result import/hotspot/flame/source nav; P2 allocations/heap retention/native memory diagnostics/threads where supported. Respect OS attach privileges, no automatic escalation, meaningful unsupported state; bounded captures and cleanup.

### Acceptance evidence

Four real representative hot-function fixtures, sample/capture and map result, permissions/unsupported tooling, cancellation and cleanup, P2 capabilities explicitly assessed.

## 034 — HTTP development client and documentation viewer

**Priority:** P1. **Dependencies:** 005, 013, 028.

Integrated .http requests methods/headers/body, environment/private secret refs, explicit run/cancel, response status/headers/body/timing, JSON/text rendering, bounded history/storage, copy/export. No automatic execution, unsafe redirects/credential forwarding, unintended network destination or secret logging. Documentation local project Markdown/API/signatures/symbol and dependencies, use safe shared Markdown preview, explicitly requested external retrieval, sanitize HTML, no scripts. No full API management.

### Acceptance evidence

Local HTTP fixture GET/POST/error/redirect/large/stall, cancellation and credential redaction, no execution on open; documentation navigation/preview and unsafe active content refused.

## 035 — Welcome, recent projects, context menus and desktop maturity

**Priority:** P1/P2. **Dependencies:** 011, 013, 018, 019, 026, 028, 030, 034.

Welcome/no-workspace screen independent of services: new project via registered templates, open project/folder/saved workspace, clone, add root, new window where supported, settings/toolchains, return from workspace; authorised scaffold/clone/restore. Recent project local canonical ID/name/path or saved ID/languages/time/pin/label/availability, dedup aliases/case, order/search/pin/remove/clear/reopen/new window/copy/reveal/relocate missing paths; removing history never deletes data, no auto scan/index/execute/share. Startup always welcome/reopen last/restore sessions/explicit CLI wins; never restore running tasks/debug/PTY/agents. Branded splash in 038.
Context menus via command registry: editor cut/copy/paste/select/undo/redo/find/definition/implementation/references/docs/refactor/format/imports/fixes/run/debug tests/breakpoint/blame/diff/history/artifact/AI; explorer new file/folder/project item/open split/rename/move/copy/duplicate/delete/path/reveal/terminal/search/build/run/debug/test/version control (provider commands, e.g. Git submodule)/deps/ignore; tabs close variants/unchanged/all/pin/reopen/move group/split/path/reveal/history/compare; recent projects, VCS revisions/annotations and Git branches/commits, tests/deps/debug vars/breakpoints/terminal/artifact/profiler/problems/rails. Selection/capability/state/ownership/permission availability, grouped submenus/shortcuts/keyboard access, recheck invocation, unsaved protection.
Visual searchable settings global/workspace/project/language, keymaps/shortcut editor, profile activation, import/export without secrets, schema associations/cache, EditorConfig precedence and ignore visibility. Persist nonsecret history/startup/last workspace/selected config/window placement/rails/panel sizes/tabs/layout, atomic validated migration and multi-window conflict protection/reset. Terminal ANSI styles, mouse selection/copy, safe hyperlinks, tabs/splits/search bounded scrollback/prefs and process cleanup. Full IME composition, screen reader text/caret/selection, keyboard focus/high contrast/color-independent indicators, grapheme/bidi/shaping/ligatures as supported, DPI. Optional minimap/custom toolbar, no hidden panel work. Status bar clickable branch/trust/lang/line-col/indent/encoding/EOL/activity/AI.

### Acceptance evidence

Restart and recent missing/moved/pinned/dedup/clear workflows, no services on welcome, create/clone authorization, saved multi-root, settings migration and two-window write conflict, context action equivalence with palette/toolbar/keys and dirty tabs, rail layout restore/active session hidden, ANSI/selection/link, native DPI/IME/screen reader evidence; no duplicate egui UI.

## 036 — AI context, tools and workflow expansion

**Status:** done in the core and accepted by the owner on 2026-12-16 with ADRs 0091 and 0092 (accepted with amendments); native screens built by the native frontend thread. Carried forward: Linux perf on a capable runner before final acceptance (039), workspace-wide symbol resolution to P4-011 and P4-033, advanced semantic cross-language refactoring to P4-014 and P4-015, the out-of-process AI adapter host as a separate proposal ([ADR 0093](../adr/0093-out-of-process-ai-adapter-host.md)), and the macOS IPC fuzz timeout (backlog P2-8). See the [validation ledger](./phase-3-validation.md#036-decision).

**Priority:** P1. **Dependencies:** 005, 009, 010, 013, 020, 022, 023, 024, 025, 027, 029, 030, 032, 033, 034, 035.

Authorised bounded version control status/diff/history/annotation through the provider-neutral VCS interfaces (provider, repository and revision recorded in provenance; Git-only context such as staged changes or the commit graph only through Git capabilities), project/dependency graph, definitions/references, inspections, test/coverage, profiler summary, artifact/disassembly, docs, schema/validation/manifest/lock structure and multi-root context with provenance/revision/owner. Shared ignore rules, default ignored/sensitive exclusion; explicit ignored-file grant never overrides non-grantable security restrictions. Generate commit message, review changes, explain merge/conflict (for any provider that supports the operation) and propose reviewed fixes, diagnostic/schema/package/vulnerability/test coverage/profile/artifact/prediction explanation, evidence-based optimisation and cross-language reviewed edits; distinguish hypothesis from measured/observed/proven. Typed provider-contributed read tools via validated registry; existing host permissions and review transactions, no automatic commit/push/rebase/install/publish/security changes/arbitrary shell. Model/provider picker, secure OS credential store where available, persisted explicit inline opt-in, configurable budgets, symbol links/history/usage/routing, network cancellation, no implicit fallback; evaluate Gemini without mandatory provider implementation. AI disabled all IDE functionality works.

### Acceptance evidence

Mock/local HTTP tests for scope/revision/epoch, ignored and secret files, hostile tool output and provider-contributed schema, reviewed VCS/config edits, VCS context from Git and the synthetic provider, cost/usage, revoke/cancel, no destructive tools, model selection/credentials and disabled functionality. No paid API CI.

**Amendment 2026-12-11 (unsafe policy, [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)):** on Windows the credential store replaces the run secrets file and unsafe exception E-01 (`ide-private-file`) retires with it. If the store cannot be used on Windows, secrets are refused with a visible error, never stored in a weaker place. The private-file fallback stays for Unix only (`0600`), and is shown to the person.

## 037 — Hosted Git integration and outstanding advanced features

**Priority:** P2. **Dependencies:** 008, 009, 010, 019, 027, 031, 035, 036.

**Status:** done and accepted by the owner on 2026-12-16: hosted GitHub and GitLab layer ([ADR 0094](../adr/0094-hosted-git-services.md), accepted with decisions D1 to D4; [Hosted Git services](../architecture/hosted-git.md)), native Pull/Merge Requests section, V8 heap profiles as the P2 item implemented now, and the remaining P2 items deferred with approval to P4-025, P4-023 and P4-026 ([P2 coverage matrix](./phase-3-validation.md#037-p2)). Hosted Git follow-up (filters, legacy statuses, review actions, OAuth) in P4-032.

Hosted services are a separate layer over a VCS provider (GitHub/GitLab over the Git provider), not part of the provider contract. Initial GitHub/GitLab pull/merge request browsing, diffs and explicitly authorised interactions, no full hosting client; secure credential storage, endpoint validation, no implicit remote publishing. Audit every P2 item in this spec (native debugger, hot reload, continuous testing, advanced profiler, optional desktop/distribution features) and implement applicable outstanding items or retain explicit maintainer-approved deferral with rationale, dependency and follow-up. Never silently treat P2 as removed; do not rework completed tasks unnecessarily. Distribution-specific options in 038.

### Acceptance evidence

Local API fixture for browse/diff/authorised interactions, no personal credentials, no auto network; coverage matrix of every P2 requirement and actual owner approval for each deferred item.

## 038 — Distribution, branded splash and first launch

**Priority:** P1/P2. **Dependencies:** 001, 018, 035, 036, 037.

Sorite branded splash/logo/version/channel/high-DPI/theme, actual startup stages only, disable option, transition to welcome/restored workspace, skip if ready, no artificial delay or eager services; measure first visible frame and usable interaction separately. First launch setup/toolchain detection/guidance and config migration. Proposed 0.1.0-alpha.1 subject to owner decision; Windows/Linux/macOS installable preview artifacts, architecture labels, SHA-256, third-party notices, licensing, reproducible instructions, release notes/limitations/install-uninstall, downloadable release artifacts. ADR 0029 separately gates installers, signing/notarisation and public releases: prepare packaging plan and nonpublishing build evidence, obtain explicit owner decision before installer/signing/release actions; never publish/tag automatically. WebView default; keep fallback buildable. Verify redistribution for tools, grammar/schema; no silent installation. P2 update notifications, channels, settings import, explicit opt-in crash reporting, no auto update/telemetry default.

### Acceptance evidence

Splash skip/disable/startup restore/CLI precedence, no eager services, DPI/native launch, packaging smoke on actual supported OS and checksum/license validation when approved; unsigned/unverified status honest. Do not delete package on unresolved mandatory approval.

## 039 — Independent final acceptance and advisory performance assessment

**Priority:** P0/P1. **Dependencies:** 001, 002, 003, 004, 005, 006, 007, 008, 009, 010, 011, 012, 013, 014, 015, 016, 017, 018, 019, 020, 021, 022, 023, 024, 025, 026, 027, 028, 029, 030, 031, 032, 033, 034, 035, 036, 037, 038.

Independent requirement-by-requirement audit, no placeholder acceptance. Mixed multi-root fixture Rust Cargo, .NET multi-project, Python venv, Java Maven/Gradle, JS/TS, native C/C++, multiple Git repos including nested/submodule/worktree, YAML/TOML/JSON/JSONC/Markdown/lockfiles/nested ignore/EditorConfig/local+built-in schema. Per ecosystem real discovery/lazy service/edit completion diagnostics nav/advanced features/build-run-test/test explorer coverage/debug and prediction/artifact/dependency and controlled package operation/real profiling/authorised AI and AI-off/cleanup. Shared Git stage/commit/graph/blame/submodule update/worktree/merge, multi-root trust, transaction undo/history, watchers overflow, compound concurrent debug, resource monitor, welcome/history/toolbar/profile/context menus/rails/layout/splash, supporting schema/lock nav/EditorConfig/offline, approved packaged launch. Native runtime/IME/DPI/accessibility checks, fallback builds and security tests. Mandatory functional/build/security checks pass. Compare advisory metrics against Phase 2/2.5H: cold/warm startup first frame/useful, idle/process-tree PSS/RSS/CPU, six-language activation, typing/presentation/large lines/tab switch, watchers/search/Git/graph, schema/lockfile cache, artifacts/debug prediction, test/package/AI cancellation, profiler/monitor overhead/cache cleanup. Reproducible workload/environment, separate tool/inference/network/shared/peak metrics; no invented results or hard performance gates. Record per-language/supporting-format capability matrix (implemented/unsupported/deferred/unverified), approved P2 deferrals, known limits, platform and security evidence, release-readiness recommendation. No publication. Independent owner review required before final deletion.

### Acceptance evidence

Run applicable fast/deep/extended real tools and native workflows; record commands, exact outcomes, environmental limits and open blockers; no deleting task until acceptance and independent approval. Preserve permanent spec/ledger and unrelated Phase 2.5 queue.

## Amendments of 2026-12-09 to later tasks

014 to 017 take discovery, selection and version requirements from the shared toolchain service and update the language compatibility data in the same commit. 018, 029, 030, 035, 038 and 039 carry smaller amendments recorded in their queue files. Deeper project models, indexing, solution-wide operations and the Architect redesign are planned in [Phase 4](./phase-4.md), [Phase 4H](./phase-4h.md) and [Phase 5](./phase-5.md); see the [remaining roadmap](./remaining-roadmap.md).

## Out of scope

Full database IDE, comprehensive Docker/Compose/Kubernetes management (configuration schema support included), remote SSH/WSL development, executable third-party extension runtime/marketplace/sandbox, comprehensive framework intelligence, collaboration, distributed/remote profiling, arbitrary native machine-code decompilation, custom package resolvers, additional primary programming languages, unbounded autonomous AI, automatic publishing/destructive operations, complete JetBrains parity. Preserve all P2 requirements unless expressly deferred; no unrequested framework migration.

## Delivery

Permanent [validation ledger](./phase-3-validation.md) records evidence for every package, not just completion claims. Final acceptance must demonstrate actual supported tools, UI workflows and mandatory checks; independent review and owner approval of remaining limitations before closing the queue. Packaging artifacts only as approved; no release publication without explicit separate permission.
