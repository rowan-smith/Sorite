---
title: Extension management validation
sidebar_label: Extension management validation
---

# Extension management validation

:::info[Stage B in progress]

Evidence for the [extension management queue](./extension-management.md) (`/next-impl/extension-management/`). Stage A was cleared to start by the owner on 2026-12-12, after the Phase 3 025 checkpoint, and stops at EM-006 for review. A package is marked done only with the evidence in its section. Performance figures are advisory and never a CI, merge or release gate.

:::

| Package | Scope | Status |
|---|---|---|
| EM-001 | Reconcile the plan with the repository; baseline | Done |
| EM-002 | Manifest format 5 and trusted classification | Done |
| EM-003 | Categories and the extension query | Done |
| EM-004 | Extensions view model | Done (WebView not changed; see below) |
| EM-004A | Extension settings model | Done |
| EM-005 | Native Extensions view (with NF-022) | Native frontend thread |
| EM-005A | Decoration provider contract v2 | Done |
| EM-005B | Rainbow Brackets and Rainbow Indents | Done (native drawing: native frontend thread) |
| EM-005C | Provider-neutral VCS change markers | Done |
| EM-006 | Checkpoint A | Accepted (see owner review) |
| EM-007 | Status model and lazy activation | Done |
| EM-008 | Disable contract | Done |
| EM-009 | Git as the bundled extension `sorite.git` | Done |
| EM-010 | Themes, icon packs and keymaps as bundled packs | Done |
| EM-011 | AI provider kinds, toolchain probes, debug and test bindings | Done |
| EM-012 | Global and workspace enablement | Done |
| EM-013 | Checkpoint B | Accepted (see owner decision) |
| EM-014 | Activation and failure diagnostics | Done |
| EM-015 | Resource measurement and attribution | Done |
| EM-016 | Checkpoint C | Accepted 2026-12-24 with open findings |

## EM-001 — Reconciliation and baseline

**Result:** done. The audit was re-checked at `2ca4ba4` on `claude/project-thread-yyz7ay` and the plan was corrected where it was out of date. The baseline below is what Stage A and later stages are compared with.

### Inventory corrections

The participation and bypass tables in the [plan](./extension-management.md#3-what-bypasses-the-registry) now say:

- **Keymaps participate.** `contributes.keymaps` (format 4) and the bundled `sorite.keymap-intellij` landed on 2026-12-11, at the owner's request, ahead of EM-010. EM-002 carries the contribution into format 5 unchanged.
- **Artifact inspectors and listing providers bypass enablement.** Phase 3 021 to 025 register `sorite.csharp/assembly`, `sorite.java/bytecode`, `sorite.javascript/generated` and `sorite.python/bytecode` from the bundled language modules when the session starts. They stay registered when their language extension is disabled. This is recorded as a gap for EM-008 and EM-011. The `sorite.artifacts/*` providers (archive, native, compiler) are core built-ins.
- **Appearance classification participates.** The language modules' `classify` rules (NF-R13) are read from the language registry, which only holds active languages. The built-in appearance packs are core, as ADR 0065 requires.

### Toolchain probes of a disabled language

The question from the plan was whether a disabled language extension still lets its ecosystem's probes run. It was checked with a throwaway test (not committed) on a folder with `Cargo.toml` and `pyproject.toml`:

| Rust extension | Projects found | Ecosystems probed |
|---|---|---|
| enabled | python, rust | native-debug, python, rust |
| disabled | python | python |

Discovery only finds projects of active languages, so a disabled language's probes do not run from discovery. Two gaps remain, for EM-008 and EM-011:

- Opening the toolchain list (`Ide::toolchains_activate_all`, used by the WebView Development Environment view) probes every compiled-in ecosystem, including the disabled ones.
- An ecosystem activated before a disable stays active until the session ends.

### Baseline

Environment: Linux x86_64 VM (kernel 6.18, 4 vCPUs, 15 GiB), Xvfb with software rendering, Rust 1.97.0, release builds of `2ca4ba4` plus the new measurement mode. These are CI-class virtual machine numbers, not hardware. macOS and Windows were not measured; they are pending verification and do not block.

Commands:

```sh
cargo build --release -p axiom-perf -p axiom-desktop
target/release/axiom-perf --extension-baseline --iterations 20
AXIOM_CONFIG_DIR=$(mktemp -d) xvfb-run -a target/release/axiom --perf-startup FILE
AXIOM_CONFIG_DIR=$(mktemp -d) xvfb-run -a target/release/axiom --perf-idle-memory 10 FILE
```

`--extension-baseline` is a new mode of `axiom-perf` (`tools/perf/src/extension_baseline.rs`). It builds a corpus with one project per bundled language plus a Git repository, and drives the core as a frontend does. The app numbers come from the egui fallback, which runs the same core. The native workbench is on the native frontend branch and is measured there (NF-018).

**Core (owner thread), two runs, median and p95 in ms:**

| Measurement | Run 1 | Run 2 |
|---|---|---|
| New session and open the corpus | 4.8 / 9.5 | 4.7 / 6.3 |
| First file of each language, until its extension is active | 0.46 to 0.65 / up to 0.79 | 0.40 to 0.60 / up to 1.44 |
| First version control action until the repository is known | 1.8 (one sample) | 1.6 (one sample) |
| Disable `sorite.python` | 1.6 / 2.1 | 1.3 / 1.8 |
| Enable `sorite.python` | 1.3 / 1.8 | 1.4 / 2.3 |
| 100 enable and disable cycles (total) | 345 | 314 |
| Switch to a small folder / back to the corpus (owner-thread part) | 0.03 / 0.05 | 0.04 / 0.07 |
| Extension list data (the registry's records) | under 0.001 | under 0.001 |

- Filtering cannot be measured: no extension query exists yet (EM-003).
- Git cannot be disabled today; it is constructed in the session (EM-009).
- The bundled languages activate at start-up (`onStartup`), so their first-use time is only the file open. EM-007 moves them to lazy activation.
- Workspace switching hands discovery to background workers, so only the owner-thread part is timed here.

**Memory (whole process tree, the measurement process only):** 47.7 MiB RSS / 46.1 MiB PSS with the corpus and one file per language open. That was unchanged after 100 enable and disable cycles (47.8 / 46.1) and after the workspace switches. A second run gave 47.3 / 45.7 both before and after the cycles.

**Idle CPU:** 0.02 s over 10 s with a 100 ms poll loop (clock-tick resolution 0.01 s).

**App (egui fallback with one Rust file open):**

| Measurement | Result |
|---|---|
| Cold start (page cache dropped before each run), first frame | 244 ms and 221 ms; PSS 111 MiB |
| Warm start, first frame, 4 runs | 131 to 150 ms; PSS 117 to 118 MiB |
| First start after the build (binary not yet cached) | 2,603 ms |
| Idle process-tree memory after 10 s, 2 runs | PSS 117.6 and 117.8 MiB (RSS 142 MiB), one process |

### Tests

None beyond the existing suites, as the package specifies. `cargo clippy -p axiom-perf -- -D warnings` and `cargo fmt --check` pass; the docs build passes.

## EM-002 — Manifest format 5 and trusted classification

**Result:** done. Manifest format 5 adds discovery metadata, trust is derived by the host, and every bundled manifest is format 5. Reference: [Extensions, discovery metadata and trust](../architecture/extensions.md#discovery-metadata-and-trust-format-5).

### What was built

- `ide_extensions::metadata`: `authors`, `categories`, `tags`, `license`, `repository`, `homepage` and `[compatibility] platforms`, with the bounds of the specification. A format 5 field in formats 1 to 4 is the existing "needs a newer format" error (`NeedsFormat5`). Formats 4 and 5 share the `[host]` rule.
- `ide_extensions::categories`: the closed vocabulary (18 ids, `editor` included). EM-003 adds derivation and the query.
- **Licence check.** Three options were evaluated: a bespoke parser, display-only text, and the maintained `spdx` crate. The crate was chosen ([dependencies](../development/dependencies.md)): default features off, no licence texts, one small dependency. A bespoke parser would have to copy and maintain the SPDX lists, and display-only text could not refuse invalid values.
- **Platform compatibility:** a mismatch makes the record Incompatible with a reason that names the supported platforms and this one.
- **Trust:** `Trust` (Bundled, Official, ThirdParty) and `ExtensionRecord::trust()`, derived from `Provenance` only. A manifest whose content cannot be read is classified by where it was found. Official is reserved for a future trust anchor, and bundled counts as official. `Trust::is_verified` is always false until signing exists. The manifest has no field that can claim any of these, so a `trust` or `verified` key is an unknown-field error.
- **Install times:** `InstallRecord` gains `first_seen` and `last_changed` (Unix seconds, serde default). Records written before this package load with neither time.
- **Bundled manifests** are format 5, with categories, tags, licence (`AGPL-3.0-or-later`; Solarized `AGPL-3.0-or-later AND MIT` for its palette), repository, home page and Sorite as an organisation author. Their format 4 versions are kept as fixtures in `crates/ide-extensions/tests/corpus4`.
- **IntelliJ keymap:** `sorite.keymap-intellij` is format 5 with category `keymaps`. Its `contributes.keymaps` is unchanged, which the fixture comparison checks.
- **JSON schema** `sorite-extension`: formats 1 to 5, the new fields, and a rule that refuses them in formats 1 to 4.
- **Not consolidated:** `ExtensionSource` (where the host found the manifest) and `Provenance` (the identity it recorded) overlap. Merging them is not a trivial change, so `trust()` reads both and the overlap stays documented here.

### Tests

- `ide-extensions` `tests/metadata.rs` (10 tests):
  - each format 5 field in each of formats 1 to 5;
  - reading every field, with duplicates dropped;
  - `[host]` still required and `engine` refused;
  - 22 hostile or malformed values, including `javascript:`, `http:`, user-info and spaced links, bad and unknown SPDX, upper-case and empty tags, too many categories, empty or unknown platforms, e-mail and control characters in author names, and self-declared `trust` or `verified`;
  - oversized tag and author lists;
  - SPDX special values;
  - unknown categories as warnings;
  - platform mismatch;
  - trust from provenance, including a `sorite.*` id in a user folder that names Sorite as its author;
  - install times, including old records;
  - the format 4 fixtures load with the same ids, version, publisher, permissions, activation and contributions as the bundled format 5 manifests.
- The fuzz dictionary gains format 5 tokens, and the format 4 fixtures are fuzz seeds. `ide-schemas` `real_files` validates the new fixtures and format 5 against the schema.
- Commands, with these results:
  - `cargo test -p ide-extensions`: lib 35, metadata 10, registry 12 and fuzz 1 (one ignored) pass.
  - `cargo test -p ide-schemas --test real_files` passes.
  - The `ide-core` tests extensions, session, languages, foundations, contracts, declared_adapters, capabilities, commands and subsystems pass.
  - `cargo clippy -p ide-extensions -p ide-schemas -p ide-core --all-targets -D warnings` passes, as do `cargo fmt --check`, `selection.py check-tiers`, the `tools/ci` unit tests and the docs build.
- The WebView workspaces (`session-host`, `src-tauri`) were not built locally: their lock files were refreshed and push CI builds them.

## EM-003 — Categories and the extension query

**Result:** done. Pure functions in `ide-extensions`, with no new dependency and no core state. Specification: [Finding extensions](../architecture/platform/extension-management.md#finding-extensions).

### What was built

- `categories::effective` lists the declared categories, or else derives them from contributions. The derivation rules:
  - languages give `languages`;
  - `sorite.vcs.*` bindings give `version-control`;
  - themes give `themes`;
  - a debug role or a declared debug adapter gives `debuggers`;
  - `sorite.testing.*` gives `testing`;
  - `sorite.files.format` gives `formatters`;
  - `sorite.ai.*` gives `ai`;
  - keymaps give `keymaps`;
  - decorations give `editor`;
  - anything else is `other`.
- `ExtensionRecord::status()` is the display status, derived from `ExtensionState` and `Lifecycle` as the specification's table says. Activating and deactivating show as Active, marked transient. This mapping is the one EM-007 builds on.
- `ExtensionQuery`:
  - `parse` never fails. It reports problems and bounds the input to 256 bytes and 16 terms.
  - `matches` and `run` filter and sort the records.
  - `to_text` writes the canonical text back.
  - Every term in the specification is supported, including quoted values and the resource sorts, which are reported as unavailable.

### Tests

- `ide-extensions` `tests/query.rs` (7 tests). The records are the nine bundled extensions, five user extensions in every status (inactive, disabled, incompatible, awaiting permissions, failed) and a format 3 extension:
  - golden queries: `@bundled @tag:languages`, `@author:Sorite`, a quoted author, `@category:languages @category:themes`, every trust and status filter, OR within a key and AND across keys, free words, and `@tag:` matching categories;
  - every sort, including the unavailable resource sorts;
  - reported problems, case, bounds and text round trips;
  - derived categories: for each format 4 fixture they are a subset of what its format 5 successor declares;
  - a 20,000-input no-panic and bound check.
- A query over 256 records took 0.36 to 0.42 ms in three runs of a debug build on the Linux VM. This is advisory and never asserted.
- Commands, with these results: `cargo test -p ide-extensions --test query` passes; `cargo clippy -p ide-extensions --all-targets -D warnings`, `cargo fmt --check` and `selection.py check-tiers` pass, as does the docs build.

## EM-004 — Extensions view model

**Result:** done in the core. Design: [Extension management, frontends](../architecture/platform/extension-management.md#frontends).

### What was built

- `ide_extensions::view`:
  - `ExtensionsView::build` gives rows, chip counts (`Facets`), the parsed query, problems and whether the sort is measured, plus the generation it was built from.
  - `ExtensionDetails::build` gives every section the package lists.
  - `ListState` and `ExtensionsView::restore` bring back the query, selection and scroll anchor after an extension's settings.
- `Grants::granted_everywhere` lists grants per workspace, and `ExtensionRegistry::installations` reads the install times.
- `Ide::extensions_view(query)` and `Ide::extension_details(id)` are thin forwards. They add no `Ide` field and no subsystem, because no state is held: the view is built on request and dropped by the caller, so nothing runs while it is closed. The existing `Invalidation::Extensions` covers every change (enable, disable, consent, grants, adapters), so no new invalidation was needed.
- `has_settings` is true when the extension declares at least one setting, whatever its status. EM-004A refines it for settings hidden by `visible_when`.

### Decision recorded: the WebView list

The package asked for the WebView list to send the query through the bridge. The WebView workbench has been feature-frozen since 013E, and the owner confirmed the freeze at NF-018 ("frozen and buildable"), so the bridge was not changed. Its list does no filtering or sorting of its own, so owner amendment 7 (no separate lifecycle or filtering in a frontend) still holds. No bridge contract test was added, because nothing in the bridge changed. This is stated for the owner's review at EM-006; it is not a silent deferral.

### Tests

- `ide-extensions` `tests/view.rs` (4 tests):
  - rows, chip counts, filters and sorts through the view, and an unavailable sort;
  - every details section, including dependencies (satisfied, then unsatisfied after disabling), reverse dependents, grants in two workspaces with the open one first, folder origin with digest and times, the built-in origin, and activation events;
  - list-state restore, including a selection that is no longer listed;
  - an advisory build over 256 records: 1.3 ms in a debug build on the Linux VM.
- `ide-core` `tests/extensions.rs`: `the_extensions_view_is_built_on_request_and_follows_changes` covers bundled trust, a user extension's derived categories, the `Extensions` invalidation on disable, the disabled filter and details through `Ide`.
- Commands, with these results:
  - `cargo test -p ide-extensions` passes in full: lib 35, metadata 10, query 7, registry 12, view 4, fuzz 1.
  - `cargo test -p ide-core --test extensions` passes.
  - `cargo clippy -p ide-extensions -p ide-core --all-targets -D warnings`, `cargo fmt --check` and `selection.py check-tiers` pass, as does the docs build.

## EM-004A — Extension settings model

**Result:** done in the shared model and the host; the frontends draw it from EM-005. Design: [Extension management, extension settings](../architecture/platform/extension-management.md#extension-settings) and [ADR 0074](../adr/0074-declarative-extension-settings.md).

### What was built

- **Format 5 declarations** (`ide-extensions` manifest): setting groups with order, `group`, `order`, `visible_when` (one equality with a setting of the same extension that is always shown), `scopes`, integer `step` and `slider`, reorderable lists, `colour` and `colour_sequence`. Formats 1 to 4 refuse every one of them. The extension schema has the same additions and gates.
- **Role ownership in the host.** `ide_contracts::colour_roles` lists the role sequences and their owners (`editor.bracketNesting` for `sorite.rainbow-brackets`, `editor.indentNesting` for `sorite.rainbow-indents`, six roles each, dark and light fallbacks). Bound colour settings take their length from the sequence, are user scope only, and cannot name `safety.*`.
- **Credential refusal.** Text and list settings whose id or title names a password, passphrase, secret, token, API key, access key, private key or credential are refused, with a message pointing to the credential store.
- **Values and resolution** (`ide_extensions::settings`): `ExtensionSettingValues` (user, per language, per workspace identity, per workspace and language; bounded at 256 values per layer, 64 workspaces or languages, 512 extensions), `validate` with typed `SettingError` messages, `effective` with the source layer, and `ExtensionSettingsView` with groups in order, search, visibility, writable and stored layers, notes and colour previews.
- **Host** (`ide-core/src/extension_settings.rs`, methods on `Ide`, no field and no state): the view, the provider read API, set, reset one and reset all. Writes save a changed copy atomically before replacing the running settings. `[extensions."<id>"]` and `[appearance.overrides.colours]` are new tables in `settings.toml`, and the settings schema covers both.
- **Invalidation** `ExtensionSettings { extension, keys }` (vocabulary 1.6) names only the changed setting ids (an empty list past 32 keys means all). Role-bound writes also mark `Appearance { slot: None }`.
- **Aliases.** Values stored under an old extension id are read for the new id and moved to it on the next write.
- **The cog.** `has_settings` stays "declares at least one setting". Because a `visible_when` target must itself be unconditional, an extension with settings always has a visible one.

### Not covered here, and where it is

- No provider reads extension settings yet, so "a provider re-reads only the changed keys" is shown only by the invalidation carrying those keys. The rainbow providers in EM-005B are the first readers and get that test.
- Themes do not define the nesting roles yet (EM-005A), so bound colours use the fallbacks. The resolution takes theme colours from the context, so EM-005A only has to supply them.
- The role-bound write is tested through the host with test manifests named after the rainbow extensions (`IdeOptions::extra_extensions`). The real bundled extensions arrive in EM-005B.

### Tests

- `ide-extensions` `tests/settings.rs` (9 tests): format 4 against 5 gates; 15 bad declarations with their messages; ownership and user scope of bound colours; typed value errors; scope precedence (workspace language, workspace, language, user, default) and undeclared scopes; upgrades (out-of-range and retyped values ignored with a note, removed settings listed and kept); group and field order, search over titles, descriptions and ids, `visible_when` following the effective value; bound colours from overrides, theme and fallbacks for a disabled extension; store bounds and a TOML round trip.
- `ide-contracts` `colour_roles` unit test. `ide-schemas` `real_files`: `format_5_settings_validate_in_format_5_only`. The fuzz dictionary has the new value types.
- `ide-core` `tests/extension_settings.rs` (9 tests): a disabled extension read, written and reset with no activation and no `Extensions` invalidation; refused writes leave the file and the marks unchanged; a failed save (the settings path is a directory) changes neither the file nor the running state; a written value survives a restart (a crash after the write); two sessions writing leave one complete file; bound colours write and reset only appearance overrides, user scope only; reset all removes only that extension's values and roles; `safety.*` and unknown roles are refused in `set_appearance`; old-id values are read and moved; an out-of-range stored value is ignored with a note and the file is left alone.
- Commands, with these results:
  - `cargo test -p ide-extensions` and `cargo test -p ide-contracts` pass in full.
  - `cargo test -p ide-schemas --test real_files` passes.
  - `cargo test -p ide-core` for `extension_settings`, `appearance`, `supporting_files`, `extensions`, `contracts`, `session`, `languages`, `subsystems` and `capabilities` passes.
  - `cargo check --workspace --all-targets`, `cargo clippy` with `-D warnings` on the four changed crates, `cargo fmt --check`, `selection.py check-tiers`, the `tools/ci` unit tests and the docs build pass.
  - The WebView workspaces were not built locally. They use no new type, and push CI builds them.

## EM-005 — Native Extensions view

**Result:** done in the native workbench, over the EM-004 and EM-004A models. The native app draws and forwards; the core filters, sorts, tracks lifecycle, validates and stores. There is no second extension manager. Screenshots: `em005-*` in the project's `unified-ui` folder.

### What was built

- **Tool window.** *Manage Extensions* (toolbar settings menu, application menu, palette) shows the Extensions tool window in the left dock. It is the window's own view (`views::WINDOW_VIEWS`), as the core's presentation registry has none. The old checkbox dialog is gone.
- **List page.** A query field (`@filter` text, problems shown beside it), chips for trust, status and categories with their counts (a chip with nothing in it is hidden unless the query holds it), author and publisher pickers and the sort menu (resource sorts are shown as not measured yet), and *Clear filters*, which keeps the typed words. Every chip and picker writes the core's query text. Rows show name, version, trust badge, status and categories; problem states are marked.
- **Details.** Status and its reason, Enable or Disable, *Review Permissions…* for an extension awaiting them, the settings cog (only when the extension declares settings, whatever its status), description, permissions with the reasons given and whether they are granted here, dependencies, contributions, activation and provenance (built in or folder and manifest digest, "not signed" while signing does not exist, licence and links).
- **Consent.** Native only: the prompt (`Allow <name>?`) lists each permission, what it allows and the reason given, and the programs its adapters start. Allowing re-checks the grant key the prompt showed; if the extension or a program changed, nothing is granted and the user is asked again. Declining leaves it waiting.
- **Settings in the same frame.** The cog replaces the list with the extension's settings; the header reads *Extensions > Name > Settings*. The tool window keeps its size and the layout does not change. Returning restores the query, filters, sort, selection and scroll anchor. The page has search, a scope selector (each setting's own scope, or one layer for all), enable and disable, the provider's preview, grouped fields with their source (screen readers hear "set in"), Reset per field, *Reset All Settings…* with a confirmation, refusals beside the field and ignored stored values. Controls: toggle, number and slider (one write when a drag ends), text, choice, reorderable list, colour and colour sequence (swatch with picker, hex entry, Move Up and Move Down buttons for keyboard reordering, Add and Remove within the declared bounds, contrast against the editor background in each swatch's name and tooltip, and a warning below 3:1).
- **Shared frame component.** `ide_workbench::model::frames::FrameStack` and `components::frame_header` are not Extensions-specific: any tool window can show a page over its root with the breadcrumb in its header. Crumbs are links reached with Tab (before the header's toolbar) and followed with Enter, Space or a click; long crumbs are truncated, the middle ones first.

### Tests

- `ide-workbench` `tests/extensions_view.rs` (3, real core): chips, pickers and sort filter through the core; settings replace the list and returning restores it, with search, a refused write kept beside its field, scope writes and reset, and reset all asking first; permissions granted only through the prompt that was shown (a changed prompt grants nothing). Unit tests for the frame stack (2) and the pane's labels, contrast notes and query editing (2).
- `axiom-desktop`: `the_extensions_view_filters_configures_and_grants_natively` (the whole flow by keyboard and AccessKit names, the width kept, a narrow tool window with every control named), `a_second_tool_window_replaces_its_frame_and_goes_back_by_breadcrumb` (a Run window on the same component, by keyboard and pointer) and `the_extensions_scene_in_both_themes` (list and settings pages, dark and light; text runs left out so wrapping does not depend on fonts).
- Full `axiom-desktop` (150 passed, 4 ignored) and `ide-workbench` suites, clippy on both crates, the docs build.

### Limitations

- **Settings > Extensions** has nowhere to link from yet: the native Settings dialog arrives in NF-023, which adds the link to this view.
- Memory, CPU and activation sorts stay unavailable until the core measures them.
- Native drawing of the rainbow decorations in the editor (EM-005B's native part) followed: see [native rainbow decorations](native-frontend-validation.md#native-rainbow-decorations).
- Hardware, screen reader and high-DPI checks of this view are part of the mandatory verification before NF-027.

## EM-005A — Decoration contract version 2 and nesting roles

**Result:** done in the shared contracts and the core. The two rainbow providers and their extensions are EM-005B. Design: [themes and decorations, computed decorations](../architecture/theming.md#computed-decorations-and-nesting-roles) and [ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md) (implementation notes).

### What was built

- **Contract** `ide_contracts::decorations` (`sorite.decorations` version 2):
  - `ScanProvider` is a pure line scanner: an initial state, then one line at a time.
  - `ComputedKind` is `Foreground(RoleRef)`, `Error` (the theme's error colour, for unmatched brackets) or `Guide { column, level, role, active, style, opacity }`.
  - `ScanState` holds at most 256 bytes. `Unresolved` means "omit from here".
  - `ScanContext` gives the language, the tab size and the extension's effective settings through the EM-004A read API.
  - The contract table entry is now version 2. Version 1 pattern rules are unchanged.
- **Binding.** `contributes.capabilities` with `contract = "sorite.decorations"`, `version = 2` and `provider = "<own extension>/<name>"`. A binding to another extension's provider, or to an unknown one, is reported as unsupported with the reason.
- **Crate** `ide-editor-decorations`:
  - It depends only on `ide-contracts`, and `providers()` is empty until EM-005B.
  - It is compiled into the core by the `editor-decorations` feature, on by default.
  - `IdeOptions::decoration_providers` lets tests supply their own providers.
- **Subsystem** `Decorations` (`ide-core/src/decorations.rs`). It replaces the `decorators` field, and the field allow-list was updated.
  - It holds the pattern providers, the bound computed providers and their caches.
  - Checkpoints are taken every 256 lines. A request scans at most one gap plus the visible lines, and an edit keeps only the checkpoints before it.
  - Lines far from a checkpoint are omitted. Checkpoints are then filled 8 192 lines per owner turn, followed by `Invalidation::Decorations { doc }` (vocabulary 1.7).
  - Bounds: 128 caches (least recently used dropped) and 4 096 checkpoints each.
  - Settings that change scan state drop that provider's caches; other settings do not.
  - Disabling the extension unbinds the provider, drops its caches and marks `Decorations { doc: None }` once.
- **Roles.**
  - The built-in light and dark themes and both Solarized themes define all twelve nesting roles. Contributed themes may set them as `bracketNesting.N` and `indentNesting.N`.
  - `Ide::colour_role` resolves the user override, then the theme, then the fallback.
  - The EM-004A settings view now uses the theme's role colours as defaults.
- **Reports.** `Ide::decoration_providers()` lists the bound providers and `Ide::decoration_caches()` lists the cached checkpoints, for EM-015 resource attribution.

### Decisions for the owner at EM-006

- **Text, not syntax spans.** Providers scan text with their own lexical rules, because syntax highlighting is windowed and asynchronous, so checkpoints built on it would not be a pure function of the text. ADR 0073 decision 5 named syntax spans as an input. This is recorded in the ADR's implementation notes.
- **The owner thread, in bounded steps.** Filling runs on the owner thread in bounded steps (8 192 lines a turn) rather than on a worker. That keeps one copy of the state and needs no cross-thread generation handling. The step size can be revisited after the EM-005B measurements.
- **High contrast.** No high-contrast colour theme is bundled, so the "high-contrast themes define the roles" clause has nothing to apply to yet.

### Tests

- `ide-contracts`: `colour_roles` and `decorations` unit tests (role cycling, state bound).
- `ide-editor-decorations`: provider ids are unique and qualified.
- `ide-core` `tests/decorations.rs` (6 tests), using a synthetic provider that counts bracket depth across multi-line comments:
  - Binding only while the extension is active, with nothing cached while disabled. A provider of another extension and an unknown provider are refused. Disabling drops the provider and its caches, with one mark.
  - A window 30 000 lines into a 40 000-line document is omitted at first, filled over several turns and then exact against a full scan. Rapid scrolling over the whole document gives either exact results or nothing.
  - An edit before the viewport keeps only the earlier checkpoints. Near the edit the result is exact; far from it, nothing is drawn until refilled, and then the result is exact.
  - A state setting drops the caches; an output-only setting does not.
  - Too-deep nesting ends the decorations at the unresolved line.
  - Every bundled theme defines the twelve roles, and an override beats the theme. `safety.*` and unknown roles resolve to nothing.
- `ide-extensions` `tests/metadata.rs`: the format 4 copies of the bundled manifests still match, apart from the nesting roles EM-005A added to the themes, which the test now names.
- Commands, with these results:
  - `cargo test` for `ide-contracts`, `ide-extensions` and `ide-editor-decorations` passes.
  - `cargo test -p ide-core` passes; the full local run is recorded in the commit message.
  - `cargo clippy -D warnings` passes on the changed crates, and on `ide-core` with `--no-default-features`.
  - `cargo fmt --check`, `selection.py check-tiers`, the `tools/ci` unit tests and the docs build pass.
- Advisory, not measured here: visible-range time on a 900 KB file. EM-005B measures it with the real providers, with neither, either and both rainbow extensions enabled (ADR 0073 clarification 7).

## EM-005B — Rainbow Brackets and Rainbow Indents

**Result:** done in the core and the provider crate. Native rendering of the computed kinds, retiring `rainbow_spans` and the appearance settings page are the native frontend thread's (NF package in progress, NF-023). User guide: [editor appearance extensions](../guides/editor-appearance.md).

### What was built

- **Manifests** `extensions/rainbow-brackets` and `extensions/rainbow-indents`: format 5, author Sorite (organisation), category `editor`, tags `editor` and `appearance`, one `sorite.decorations` version 2 binding each. Data only.
- **Off by default, independent.** A host table (`config::DEFAULT_DISABLED_EXTENSIONS`) starts both disabled. Turning one on is stored in the new `enabled_extensions`; turning it off in `disabled_extensions`. Neither depends on the other.
- **Providers** in `ide-editor-decorations`:
  - `brackets`: lexical rules per language, a stack of open bracket kinds (at most 254, then unresolved), pair toggles (state settings) and unmatched closing brackets as `Error`.
  - `indents`: visual columns (tabs to the language's tab size), guides at the enclosing lines' columns (at most 128 levels), line or band style and band opacity.
- **Active scope** (off by default): the host marks the innermost guide run through the caret's line, over scanned lines within 512 lines of the caret, and marks `Decorations { doc }` on caret moves only while a provider asks for it.
- **Migration.** `Settings::migrate_legacy`: a legacy `editor.rainbow_brackets = true` enables Rainbow Brackets only when neither list names it. It runs in memory at start, is idempotent, and never overrides a choice. The old key is `skip_serializing` and reads as the extension's enablement, which also gates the WebView's TypeScript copy (the documented transitional exception, removed at NF-028).
- **Previews.** `Ide::decoration_preview(extension)` decorates the provider's fixed sample with the extension's settings, also while disabled, without activating it.
- **Core changes found by measuring.** Setting reads are memoised per request (a provider asks per line; the first measurement was 2 ms per request for brackets, now about 0.2 ms). Filling is capped at about 2 ms a turn as well as 8 192 lines, keeping the state at each gap's end.

### Measurements (advisory)

`AXIOM_DECORATIONS_ONLY=<config> axiom-perf --decorations --iterations 5`, release build, one process per configuration, Linux container, 4 CPUs, kernel 6.18. A 900 KB Rust file of 37 329 lines; a view is 60 lines. "neither" is the EM-001 state (no rainbow extension).

| | neither | brackets | indents | both |
|---|---|---|---|---|
| visible-range request while scrolling, median / p95 ms | 0.034 / 0.060 | 0.226 / 0.391 | 0.151 / 0.230 | 0.335 / 0.512 |
| owner turn while scrolling, max ms | 0.03 | 2.18 | 0.03 | 0.04 |
| jump to the end with nothing cached, until drawn, median ms | 0.06 | 32.7 | 20.9 | 35.3 |
| edit above the view, then its request, median ms | 0.049 | 0.287 | 0.205 | 0.318 |
| PSS after scrolling, MiB | 60.7 | 60.7 | 61.0 | 61.2 |
| checkpoints kept | 0 | 74 | 74 | 89 |

The jump is spread over owner turns of at most about 2 ms each. A first run without waiting for the syntax parse showed +30 MiB in one configuration; massif attributed it to the tree-sitter parse of the file landing in that sample, so the workload now waits for the parse first.

### Tests

- `ide-editor-decorations` unit tests (12): lexical rules (comments, nested comments, strings across lines, Rust characters, lifetimes and raw strings, C# verbatim strings, C++ digit separators), bracket depth across lines, unmatched and recovery, pair toggles, too deep is unresolved; guides for spaces, tabs and mixed indentation, irregular indentation, blank lines, too deep.
- `ide-core` `tests/rainbow.rs` (6): bundled and off by default with no work while off; independence, and disabling one drops only its provider and cache with one mark; visual columns, the active run following the caret, an edit before the guides; settings reaching the providers without a restart (a state setting drops only that cache); previews while disabled; the migration (legacy true enables once, twice changes nothing, either explicit preference wins, a later choice survives a restart, the old key is never written).
- Updated: `tests/extensions.rs` (bundled count, both listed as disabled), `tests/extension_settings.rs` (uses the bundled Rainbow Indents manifest), `tests/decorations.rs` (more fill turns, now bounded by time too), `ide-extensions` `query.rs` and `view.rs` counts.
- Commands: `cargo test -p ide-core --lib --tests` (all pass), `cargo test` for `ide-extensions`, `ide-schemas`, `ide-contracts` and `ide-editor-decorations`, `cargo clippy -D warnings` on the changed crates and `axiom-perf`, `cargo fmt --check`, `selection.py check-tiers`, the `tools/ci` unit tests and the docs build.
- Native drawing was done afterwards by the native frontend thread: [native rainbow decorations](native-frontend-validation.md#native-rainbow-decorations), which also retired the frontend's `rainbow_spans`. The WebView was not changed beyond the alias, so its TypeScript copy draws as before when the extension is on. Physical hardware and macOS and Windows runs come from CI.

## EM-005C — Provider-neutral VCS change markers

**Result:** done. Markers were already computed the same way for every provider; this package names them, makes their kind a provider-neutral function and proves them without Git. Design: [version control](../architecture/version-control.md) and the [specification](../architecture/platform/extension-management.md#vcs-change-markers).

### What was built

- **Marker kind.** `ide_vcs::diff::Hunk::marker()` returns `ChangeMarker::Added`, `Modified` or `Deleted` from the diff alone. The baseline and its label stay the provider's (`base_revision`, `revision_label`).
- **Naming.** "VCS change markers" in the core, the VCS contract's comments, the invalidation docs, the version control architecture page, the user guide and the limitations page. `Ide::vcs_document_changes()` is unchanged. The frozen WebView's comments were left as they are.
- **AI context.** `ContextRequest::GitChanges` and `SourceKind::GitChanges` are now `VcsChanges`, with the label `vcs-changes`. Neither type is serialised or stored (the label only appears in prompt text), so no serde alias is needed. The source still answers "unavailable", as before.
- **Actions only when declared.** Unchanged and now tested without Git: a provider that declares no change actions is offered none, and asking for one is refused.

### Not covered here, and where it is

- **Disabling one provider.** There is no per-provider disable until the disable contract (EM-008) and Git as a bundled extension (EM-009). The test here turns version control off instead, which drops every marker. The real-Git disable regression test is EM-009's, re-run at EM-013.
- The capability-gated views (revert, annotations, staging, navigation) are NF-019's.

### Tests

- `ide-core` `tests/vcs_markers.rs` (3), with a synthetic provider and Git absent (the session's Git provider points at no program):
  - Added, modified and deleted markers come from the synthetic provider, with its baseline label, and move with unsaved edits.
  - A provider without change actions is offered none; `git.stage` and `revert` are refused.
  - Turning version control off marks `Invalidation::Vcs` and drops the markers. Asking again starts over and never returns stale markers.
- The existing `tests/vcs_diff.rs` (Git and the synthetic provider side by side) still passes.
- `ide-ai` tests and the `workflows.txt` fixture use the new name.
- Commands: `cargo test -p ide-ai -p ide-vcs`, `cargo test -p ide-core --test ai --test vcs_diff --test vcs_markers --test capabilities`, `cargo check --workspace --all-targets`, `cargo clippy -D warnings` on `ide-vcs`, `ide-ai` and `ide-core`, `selection.py check-tiers` and the docs build.

## EM-006 — Checkpoint A

**Result:** Stage A is complete in the core and stopped for the owner's review. Phase 3 026 does not start until then.

| Package | Commit | Notes |
|---|---|---|
| EM-001 | `2b2a2ab` | plan corrections and baseline |
| EM-002 | `e7c5292` | manifest format 5, derived trust |
| EM-003 | `9006b64` | categories, status, query |
| EM-004 | `a349872` | Extensions view model; WebView not changed |
| EM-004A | `758fb87` | extension settings model |
| EM-005 | native frontend thread | native Extensions view, in progress there |
| EM-005A | `a2c77f6` | decoration contract version 2 |
| EM-005B | `7d442a1` | Rainbow Brackets and Rainbow Indents; native drawing by the native frontend thread |
| EM-005C | `93fccd4` | provider-neutral VCS change markers |
| EM-006 | `fe3ecf2` and this section | session-host fix, baseline additions |

### Measurements against the EM-001 baseline

Same machine class as EM-001 (Linux x86_64 VM, 4 vCPUs, kernel 6.18, Xvfb with software rendering), release builds of `93fccd4` plus the baseline additions. Advisory. macOS and Windows were not measured.

| Measurement | EM-001 | Now |
|---|---|---|
| New session and open the corpus, median / p95 ms | 4.8 / 9.5 and 4.7 / 6.3 | 4.9 / 8.7 and 4.7 / 4.9 |
| First file of each language until active, median ms | 0.40 to 0.65 | 0.37 to 0.70 |
| First version control action, ms | 1.8 and 1.6 | 1.7 and 1.6 |
| Disable / enable `sorite.python`, median ms | 1.3 to 1.6 / 1.3 to 1.4 | 1.3 to 1.5 / 1.3 to 1.4 |
| 100 enable and disable cycles, total ms | 345 and 314 | 251, 246 and 263 |
| Extensions view open / filter, median ms | not available | 0.015 / 0.007 |
| Core memory, corpus and a file per language, PSS MiB | 46.1 and 45.7 | 46.8, 47.4 and 46.2 |
| Core memory after 100 cycles | unchanged | unchanged |
| Idle CPU over 10 s | 0.02 s | 0.01 s |
| App cold start, first frame (page cache dropped) | 244 and 221 ms | 174 and 191 ms |
| App warm start, first frame, 4 runs | 131 to 150 ms | 100 to 125 ms |
| App idle PSS after 10 s | 117.6 and 117.8 MiB | 112.8 and 112.9 MiB |
| App idle PSS with both rainbow extensions on | not available | 113.1 and 113.0 MiB |

- The app is the egui fallback, as at EM-001. Its start and memory improved between the two measurements, but Stage A is not the cause that was measured: the branch also took native frontend merges in between. No improvement is claimed for Stage A.
- Core memory moved within run-to-run variation (about 1 MiB). The bundled extension count went from 9 to 11.
- Enabling both rainbow extensions adds no measurable idle memory. The decoration costs are in the EM-005B section.
- Deactivation latency, first-use activation and workspace switching stay as at EM-001, because Stage A changed none of those paths. They change in Stage B (EM-007 to EM-012).

### For the owner

1. **The WebView's Extensions view was not changed** (EM-004). The WebView is frozen, so its Extensions dialog keeps reading the registry records directly. The native Extensions view (EM-005) uses the core view model.
2. **Gaps carried to Stage B.** Disabled language extensions' artifact and listing providers stay registered (EM-008, EM-011). `Ide::toolchains_activate_all` probes every ecosystem, including disabled ones, and an ecosystem activated before a disable stays active (EM-008, EM-011). There is no per-provider VCS disable before EM-008 and EM-009.
3. **Text, not syntax spans** (EM-005A). Decoration providers scan text with their own lexical rules, because syntax highlighting is windowed and asynchronous. This departs from ADR 0073 decision 5 as written. Known lexical limits: JavaScript regular expression literals and C++ raw strings are read as code.
4. **Owner thread, bounded** (EM-005A, EM-005B). Checkpoint filling runs on the owner thread, at most 8 192 lines and about 2 ms a turn. There is no worker thread.
5. **High contrast.** No high-contrast colour theme is bundled, so the "high-contrast themes define the nesting roles" clause has nothing to apply to yet.
6. **Active scope is off by default** (EM-005B), as the specification says. A blank line shows the guides of the line above it.
7. **WebView transitional exception** (EM-005B). The WebView's TypeScript rainbow brackets stay, gated by the extension's enablement through the deprecated `editor.rainbow_brackets` alias. They are not maintained, and are removed at NF-028. The session host does not send computed decorations.
8. **Native work outstanding** (native frontend thread): the EM-005 Extensions view, drawing of the computed decoration kinds with `rainbow_spans` retired, and the NF-023 appearance page.
9. **Push CI was red** on `a2c77f6` to `93fccd4`. The WebView session host is outside the Cargo workspace and did not compile after `DecorationKind::Computed` was added. Fixed in `fe3ecf2`. Lesson: check `apps/desktop-web/session-host` whenever a public core enum changes.

### CI {#em-006-ci}

Extended CI with dev builds on `fe3ecf2`, [run 48884143696](https://github.com/rowan-smith/Sorite/actions/runs/48884143696): **all jobs passed**. That covers Rust on Linux, macOS and Windows; the WebView candidate on Linux, macOS and Windows; real toolchains; .NET SDK 10 and 11; the unsafe boundary check; licences and advisories; and the documentation build. The manual "Real tools" matrix was skipped, as it always is on dispatch. The push run on the same commit ([48884144235](https://github.com/rowan-smith/Sorite/actions/runs/48884144235)) also passed. This is CI-runner evidence, not physical hardware.

Dev builds (run artifacts, not releases): `sorite-web-experimental-x86_64-unknown-linux-gnu`, `-x86_64-apple-darwin`, `-aarch64-apple-darwin` and `-x86_64-pc-windows-msvc`, on the run page above.

## EM-006 — Owner review and the lexical amendment {#em-006-owner-review}

**Owner approval, 2026-12-11 23:34 UTC (Sydney 10:34 AM, 12 December).** Stage A is approved, subject to a correctness amendment and clarifications. The full text is in the thread "Implement Sorite Phase 3 queue"; in short:

- **Lexical scanning accepted**, but an uncertain nesting depth must never become authoritative. Fix the JavaScript regular expression and C++ raw string gaps, omit colouring where lexical context is uncertain, keep uncertain state out of valid checkpoints, add regression tests, reuse existing language information, and add no second parser, whole-document parse or new dependency. Update ADR 0073.
- **Performance.** Owner-thread filling accepted provisionally, with the ~2 ms turn budget, checkpoints, cancellation and generation checks. Providers share one aggregate budget. Measure editing, scrolling, large-document navigation and rapid edits with neither, either and both extensions; move work off the owner thread only if measurements justify it.
- **Defaults.** Active scope off by default; both extensions independent, off by default and configurable; ordinary guides and bracket matching stay core. High-contrast verification stays outstanding.
- **WebView.** The TypeScript rainbow brackets and the unchanged Extensions dialog are approved exceptions. The WebView stays frozen, buildable and tested, with no parallel decoration architecture; the transitional rainbow code goes at NF-028.
- **Stage B obligations** (EM-008, EM-009, EM-011): unregister disabled language extensions' artifact and listing providers; stop automatic toolchain discovery and activation for disabled language extensions; cancel and release exclusively owned work and resources; deactivate VCS providers independently, removing their markers and contributions; reject results of earlier activation generations. Disabling must not stop shared resources another enabled extension needs. Trust and execution permission checks stay mandatory in the meantime. The documented deferrals are accepted, not completed.
- **Native frontend.** The frontend renders provider-neutral decoration data and theme roles, with no extension-specific rainbow computation. Native work is recorded against the EM packages and reconciled in this ledger when the branches are synchronised.
- **Acceptance.** Extended CI and the advisory measurements are accepted. Once the amendment and its regression tests pass, Phase 3 026 proceeds. Stages B, C and D keep their positions; no executable extension runtime is selected.

### The amendment

ADR 0073 ("Owner review at EM-006") describes the implementation and its remaining limits. In short, the bracket scanner keeps every reading it cannot decide between (at most 4), colours a bracket only where all readings agree, and stores the whole set in its checkpoints, so a checkpoint is exact. It now skips regular expression literals, C++ raw strings (across lines) and template literals with substitutions. Past its bounds a line is unresolved and nothing after it is drawn. JSX and TSX are no longer decorated.

Checkpoint filling already used one line and time budget per turn across all providers; a test now holds it to that.

### Tests

- `cargo test -p ide-editor-decorations`: 18 passed (lexer and provider unit tests, including regular expressions, ambiguous slashes, C++ raw strings, template substitutions and escaped delimiters).
- `cargo test -p ide-core --test rainbow_lexical`: 4 passed. Windows far down a JavaScript and a C++ file equal a full scan from line 0; seven edits before the viewport and a burst of 20 edits each give exactly the full scan's result; an undecidable `/` is omitted for 600 lines and drawn again once an edit settles it; two providers share one fill budget.
- `rainbow` and `decorations` tests: unchanged and passing.
- Full `cargo test -p ide-core --lib --tests`: all passed except `session::missing_language_server_degrades_gracefully` once (a language-server notice timing assertion, unrelated to decorations); it passed in three reruns of its target. Watched as a possible flake.

### Measurements (advisory) {#em-006-amendment-measurements}

Same workload and machine as EM-005B (900 KB Rust file, 37 329 lines, 60-line view, release build, 4 CPUs), with the new scanner, plus rapid edits (a key per frame in the view, every tenth a new line, each followed by the view's request and an owner turn) and go-to-line jumps around the file.

| | neither | brackets | indents | both |
|---|---|---|---|---|
| visible-range request while scrolling, median / p95 ms | 0.035 / 0.043 | 0.246 / 0.361 | 0.154 / 0.233 | 0.402 / 0.815 |
| owner turn while scrolling, max ms | 0.02 | 0.02 | 0.44 | 0.06 |
| edit above the view, then its request, median / p95 ms | 0.031 / 0.048 | 0.311 / 0.387 | 0.233 / 0.318 | 0.362 / 0.430 |
| rapid edit frame (edit, request, turn), median / p95 ms | 0.029 / 0.036 | 0.348 / 0.400 | 0.202 / 0.240 | 0.524 / 2.40 |
| go-to-line until drawn, median / p95 ms | 0.039 / 0.041 | 2.83 / 3.76 | 1.94 / 2.19 | 4.80 / 5.38 |
| jump to the end with nothing cached, until drawn, median ms | 0.03 | 36.3 | 22.5 | 43.4 |
| PSS with the file open, MiB | 63.2 | 65.3 | 65.3 | 65.5 |

- The jump and go-to-line times are wall time over several owner turns of about 2 ms each, not one blocking step. With both extensions the jump takes less than the two alone added together, because they share the budget.
- The rapid-edit p95 with both (2.4 ms) is the turn that fills after an edit drops the checkpoints below it; it stays within the turn budget.
- **Conclusion:** nothing here justifies moving the work off the owner thread. It stays there, as provisionally approved.
- Native editing latency, scrolling, go-to-line jumps and rapid edits in the native window were measured by the native frontend queue (commit `3e7d775` on the native frontend branch). The results are in the native frontend ledger, section "After checkpoint B: rainbow extensions in the native window (EM-006 owner review)" (`native-frontend-validation.md#native-em006-measurements`), which reaches this branch when the branches are synchronised.

## EM-007 — Status model and lazy activation {#em-007}

**Result:** done on `claude/project-thread-d20nhx` (Phase 4, after AW-012).

### What changed

- **Status** was already derived (EM-004, `ide_extensions::status`); its mapping test is `query.rs::statuses_cover_every_state`. Nothing new is stored.
- **Detection is data.** Language provider bindings (each language's `providers` and `[[contributes.capabilities]]` with a `sorite.language.*` contract) are registered for every enabled extension, active or not (`Manifest::language_bindings`). Other capabilities, adapters and decorations stay behaviour, registered only while active. The providers are compiled in and start nothing until first used (servers on first document, discovery on request), so file types, highlighting, project discovery and restoration work as before with the extension inactive.
- **New events** `onProject:<kind>` (a discovery report holds a project of that language id; `Ide::extensions_projects_found`, bounded to 64 kinds) and `onServiceKind:<id>` (parsed and shown; firing is left to DS-002, whose package file now says how). Schema pattern updated.
- **Bundled language extensions dropped `onStartup`**: each wakes on its languages (implicit), its root build markers (`onWorkspaceContains`, the provider's own markers, `*.csproj`-style patterns for .NET) and `onProject`. Regex and SQL wake on their language only. TODO highlights, rainbow indents, the theme and the keymap keep `onStartup` (they apply from start-up anyway).
- **No cycles.** `ExtensionRegistry::activate_caused` refuses an extension in the causing set or requiring one, and reports it. In the host the kinds come only from detection-data providers, so an activation cannot change what discovery reports.
- **No work moved to first use.** Waking an extension rebuilds the registries only when it registers behaviour (`active_behaviour` compared before and after); a language extension's wake only changes its status and marks `Extensions`.
- **P4-035 facts:** `Ide::extension_activation_facts()` returns the reported project kinds (bounded), service kinds (empty until DS-002) and which extensions declare `onProject` for them with their status. Reading it activates and grants nothing.

### Tests

- `ide-extensions` registry: `project_and_service_kind_events_parse_and_print`, `detection_data_stays_registered_while_inactive_and_on_project_wakes` (also: detection never starts a disabled extension), `an_activation_caused_by_its_own_consequence_is_refused`; view and metadata tests updated for the lazy bundled manifests.
- `ide-core` `tests/extension_activation.rs` (new, core tier): per bundled language, inactive at start-up with language, grammar and project provider registered, woken by its first file; a root marker wakes only its extension without running discovery; discovery finds a nested project while inactive, `onProject` wakes it, a disabled extension stays disabled and detects nothing, facts activate nothing, re-enabling rediscovers and wakes.
- Regression suites passed: `ide-extensions` (all), `ide-core` lib (287) and 40 integration suites (languages, extensions, foundations, contracts, lazy_start, decorations, rainbow, declared_adapters, startup, session, workspace_session, project_model, targets, tool_discovery, toolchains, dependencies, frameworks*, run_configs*, test_explorer, indexing, semantics, packages and others), `ide-workbench`, `sorite-desktop` (283; Extensions scene snapshots updated for the Active and Inactive chips), `ide-schemas`, both clippy runs (Linux and `x86_64-pc-windows-gnu`), docs checks.

### Measurements (advisory)

Same VM (4 vCPUs), release `sorite-perf --extension-baseline --iterations 20`, the same build with the bundled manifests eager (`onStartup`, as before) and lazy, three runs each; medians in ms.

| Scenario | Eager | Lazy |
|---|---|---|
| New session and open the corpus | 3.96 to 4.09 | 4.04 to 4.19 |
| First file of a language until its extension is active | 0.28 to 0.38 | 0.30 to 0.43 |
| Enable / disable `sorite.python` | 0.94 to 0.97 / 0.93 | 0.89 to 0.99 / 0.87 to 0.96 |
| 100 enable and disable cycles (total) | 211 to 218 | 209 to 212 |

The first lazy build rebuilt the registries on every wake (first file 2.4 ms in a debug build, enable 1.5 ms); the behaviour comparison above removed that, giving the parity shown. Start-up does not get faster either: the bundled language extensions register nothing beyond detection data, so lazy activation is about status, ordering and future behaviour, not a start-up saving. macOS and Windows were not measured.

## EM-008 — Disable contract {#em-008}

**Result:** done on `claude/project-thread-d20nhx`.

### What changed

- **Plan first.** `Ide::extension_disable_plan(id)` lists the enabled dependents (transitively), the work it and they own, and unsaved documents in its languages. `Ide::disable_extension(id, DisableChoice)` refuses with the plan until the person agrees to disable the dependents and stop the work. `set_extension_enabled(id, false)` stays the confirmed programmatic path (work stopped, dependents fail for the missing requirement, as before).
- **Owned work:** task, test and analysis runs whose provenance is one of the extension's providers; debug sessions whose program's language it contributes (`Active.owner`, inherited by child sessions); a refactoring preview its language server proposed (closed, never applied). Agent-held runs and sessions are included, so agent cleanup (AG-005) is not a separate path.
- **Ordered apply** (`apply_disable`): disable the records (refuses activation, ends the generation), cancel owned runs and stop owned sessions, persist the choice, then `extensions_changed`: unregister contributions, stop servers no remaining language uses, analysers forgotten, presentation unregistered, artifact inspectors and listing providers of disabled modules dropped (`ArtifactState::set_disabled_modules`; open inspections become *"`<module>` is disabled"*; registrations made after start-up are kept), ecosystems with no remaining language no longer probed (`toolchains_deactivate_unowned`; the toolchain listing probes only ecosystems of registered languages). Settings and grants are kept.
- **Generations.** `ExtensionRecord::generation` ends whenever a record leaves the enabled state; `lease`/`lease_live` expose it. Results dropped in the core: a run cancelled for a disable keeps nothing its parser reports afterwards (`RunShared.disabled_by`); an artifact inspection finishing for a disabled module is discarded; embedded hosts whose region analysers changed are unpublished and posted again (this was a real gap: disabling `sorite.sql` left its `(embedded)` diagnostics on host documents); discovery, analysers and servers already carried generations.
- **Status.** A record with work still ending shows *Disabled, stopping: 1 run* (transient) and refuses enabling; past `TEARDOWN_BOUND` (10 s) it shows *Failed, disable failed: still running…*, still prevented from activating; disabling again retries. The check runs in the turn only while a teardown is recorded.
- **Shared resources.** A language server several languages use keeps running while any of their extensions is enabled (existing behaviour of `apply_language_changes`, now tested). Persisted indexes, toolchain caches and configuration are kept; processes Sorite did not start are never selected (everything goes through the core's own run and session records).
- **Native UI.** The Extensions view's **Disable** asks first when the plan has dependents, owned work or unsaved files (*Disable Rust?*), with **Cancel** focused.

### Tests

- `ide-core` `tests/extension_disable.rs` (new, core tier): plan then apply with a running provider task whose late problem is dropped, the dependent disabled too, the unsaved document kept as plain text with its edits, settings kept, re-enable restores; "disabled is dead" for bundled Python and SQL (language, discovery, toolchain probes including the listing, activation events, SQL plan inspector and an open plan made inert, embedded diagnostics) with restore on enable; a shared server survives disabling one of its two owners and stops with the last; 100 rapid cycles end 100 generations and leave no teardown, run or lost dependant; debug sessions of the disabled language stop while another extension's keep running.
- `ide-extensions` registry: `generations_leases_and_teardown_state` (lease ends, dependants' generations end, stopping and failed statuses, enabling refused until cleared, new generation after).
- `sorite-desktop`: `disabling_an_extension_with_a_dependent_asks_first` (prompt, Cancel changes nothing, Disable disables both).
- Regression: `ide-core` lib (287) and 33 integration suites (analysis, artifacts, tasks, debugger, toolchains, tool_discovery, managed_toolchains, languages, extensions, foundations, contracts, decorations, rainbow*, declared_adapters, presentation, nested_trust, multi_root, startup, session, workspace_session, project_model, targets, test_explorer, run_configs, agent_cleanup, agent_tests, workspace_analysis, refactoring and others), `ide-extensions`, `ide-workbench`, `sorite-desktop` (284), both clippy runs.

### Limits and measurements

- The core-level path from *stopping* to *disable failed* is not exercised end to end: every test process ends on the polite stop well within the bound. Its status, refusal and retry are tested in the registry.
- Enabling during a teardown is refused with the reason rather than queued.
- Services operations and streams join the contract with the Services subsystem (DS packages); watchers are core-owned (no per-extension watcher exists yet).
- Teardown time (advisory): `disable_sorite_python` in `sorite-perf --extension-baseline` stays at 0.87 to 0.96 ms median (EM-007 runs, same VM), within the 250 ms objective; the server's exit grace is not included.

## EM-009 — Git as a bundled extension {#em-009}

**Result:** done on `claude/project-thread-d20nhx`.

### What changed

- **Manifest.** `extensions/version-control/git/extension.toml` (format 5, category `version-control`, data only) binds `sorite.vcs.provider`, `sorite.vcs.diff`, `sorite.vcs.operations`, `sorite.vcs.history` and `sorite.vcs.conflicts` to `sorite.git/git`. It is lazy: `onView:sorite.vcs/vcs`, fired by `Ide::vcs_activate` (the version control window, status bar or any consumer turning version control on).
- **Admission.** `VcsState` keeps every compiled-in provider and admits the bound ones (`vcs::BOUND_PROVIDERS`, today only `sorite.git/git` → `git`) while an enabled, bundled extension in the provider's namespace binds `sorite.vcs.provider` to it. Trust comes from the host (bundled source, own namespace, host table), never the manifest. Admission follows enablement, not activation, as for language bindings (EM-007), so discovery does not change. The provider header keeps `sorite.vcs/git` (the alias). Providers a host registers without an extension (the synthetic test provider) are always admitted.
- **Capability states.** The five bindings are *Available* when the provider offers the contract; a binding by another extension or of an unknown provider is *Unsupported* with the reason.
- **Disable path.** `Ide::vcs_bind_providers` runs from `extensions_changed` and once at start-up. When Git leaves: its running operations are cancelled (listed in the EM-008 plan as *version control operation*, counted in the teardown), status reads and discovery are cancelled, statuses, file and folder indexes, diffs (the editor's change marks), history and merge sessions are dropped, repository boundaries cleared, the registry rebuilt without Git and, if version control is on, discovery runs again with the remaining providers. Git's toolchain probes stop and the toolchain listing no longer probes Git. The exclusion service leaves Git's ignore rules out (`Exclusions::set_left_out`, cache dropped), so `.gitignore` stops hiding files from search, quick open and scans while Git is off. The watcher's metadata folders come from the registry, so `.git` folders stop being watched.

### Tests

- `ide-core` `tests/extension_git.rs` (new, core tier): bundled, enabled and inactive until version control is turned on, then active with five available bindings and the `sorite.vcs/git` header, repositories as before; disabling with a Git repository and a nested synthetic repository: statuses and change marks of the Git file go at once, only the synthetic repository remains (its status still served), `.gitignore` no longer applies, no Git process or probe remains, editing brings nothing back, refreshing does not wake it; enabling restores repositories, statuses, marks and probes; a disable is remembered by the next session (also for the toolchain listing). This is the real-Git regression test deferred from EM-005C.
- Regression: `ide-core` vcs, vcs_diff, vcs_history, vcs_markers, vcs_merge, vcs_ops, agent_vcs, hosting, history_context, extensions, extension_activation, extension_disable, extension_settings, contracts, capabilities, toolchains, tool_discovery, startup, foundations, presentation and the lib tests (287); `ide-extensions` (query and view counts include the 14th bundled extension), `ide-workbench`, `sorite-desktop` (extensions scene snapshots updated: Bundled 14, Active 4, Version control 1).

### Limits

- No test runs a long Git operation through a disable: the plan and teardown count them through the same run records as the operations view, but the end-to-end path is only exercised for runs and debug sessions (EM-008).
- Hosted services (GitHub, GitLab) are not separate extensions yet; they find nothing to work on while Git is off.

## EM-010 — Themes, icon packs and keymaps as bundled packs {#em-010}

**Result:** done on `claude/project-thread-d20nhx`. Most of it already held; this package verified it, added the tests and the screenshot, and records what stays core.

### What is a pack and what stays core

| Item | Where | Notes |
|---|---|---|
| Sorite Light and Sorite Dark | core (`theme.rs`) | the minimal core themes; cannot be disabled |
| Solarized Light and Dark | bundled pack `sorite.solarized` (`extensions/themes/solarized`, format 5, category `themes`, data only) | |
| Built-in icon packs (files, projects, workbench, symbols) | core (`builtin/appearance/*.toml`, procedural glyphs) | the fallback of every slot (ADR 0065) |
| Other first-party icon packs | none exist yet | the optional colourful pack and format 5 icon-pack contributions are P4-035 work; nothing to move |
| Sorite's default keymap | core (`keybindings.rs`) | |
| IntelliJ keymap | bundled pack `sorite.keymap-intellij` (format 5 `contributes.keymaps`, brought forward 2026-12-11) | |

### Behaviour verified

- Disabling the selected theme pack: the core theme of the profile stands in at once, with one appearance invalidation and no restart (the native frontend re-applies its style when the theme id changes); the choice stays in `settings.toml` and returns on re-enable. Switching themes is one invalidation.
- Disabling the selected keymap pack: Sorite's keys at once, the choice kept, the person's `[keybindings]` win in both states (existing test `commands::the_intellij_keymap_replaces_defaults_and_the_persons_keys_still_win`).
- Packs are data only: each bundled theme or keymap pack contributes only its themes or keymaps.

### Tests

- `ide-core` `tests/extensions.rs`: `disabling_the_selected_theme_pack_falls_back_and_keeps_the_choice`, `bundled_theme_and_keymap_packs_are_data_only` (new); `commands` keymap tests (existing).
- Screenshot `guides/extensions/theme-pack-disabled` (native, Linux VM, lavapipe).

### Limits

- The Extensions view does not say that a disabled pack holds the selected theme or keymap; the workbench silently uses the core one. A short note in the details would help (carried to EM-014 activation diagnostics).
- Windows and macOS not run for this package.

## EM-011 — AI provider kinds, toolchain probes, debug and test bindings {#em-011}

**Result:** done on `claude/project-thread-d20nhx`.

### What changed

- **Contract `sorite.ai.models` 1.0** (implemented). Each built-in wire format is a bundled, data-only extension binding it to a compiled-in kind named after itself: `sorite.openai`, `sorite.anthropic`, `sorite.openai-compatible`, `sorite.local-models` (category `ai`, `requires = ["sorite.ai"]`). Admission (`ai_providers.rs`) follows enablement with the host's table and bundled source, as for Git. A kind whose extension is disabled is turned off in `ModelProviders` (`set_off`): configuration validation skips it, `get` and `entry` refuse it with the reason, so no client is built and nothing is sent; other kinds keep working. A change drops the AI service (its running requests are cancelled; since [P4-035](phase-4-validation.md#p4-035-lifecycle) only the affected kind's requests are). Settings and stored keys are untouched.
- **Sorite AI** (`sorite.ai`, ADR 0082): a bundled, data-only record whose enablement is the AI switch. `Ide::ai_enabled` is `[ai]` present and Sorite AI enabled; `set_ai_enabled` enables or disables the extension (through the EM-008 disable path), and disabling it in the Extensions view does the same: runs, external agents and agent sessions end (`ai_turned_off`), the AI workbench's views, tab type, commands, settings section and status item are unregistered (still registered by the AI host under the `sorite.ai` ids; moving them into the manifest waits for P4-035), the conversation store closes and its files stay. Lazy: Sorite AI and the provider kinds wake with the AI workbench's first use (`onView:sorite.ai/workbench`).
- **Migration.** `[ai] enabled = false` disables Sorite AI once when there is no preference for it; the key is now a read-only alias, never written.
- **Toolchain probes** already followed their languages' extensions (EM-008) and Git's (EM-009); every bundled probe set names its languages, so nothing changed beyond the documentation.
- **Debug adapters and test frameworks** show as categories `debuggers` and `testing` of their language extensions (derived since EM-005); **SQL plan inspector** bound to `sorite.sql` since EM-008 (test `extension_disable` covers the saved plan).

### Tests

- `ide-core` `tests/extension_ai.rs` (new, fast tier): the five records and their available bindings, lazy until first use; the migration (old key, re-enable, key never written, preference wins); disabling Sorite AI (views, commands, activation and store gone, settings kept, conversations back on re-enable); a disabled provider kind sends nothing to a loopback fixture while another kind answers, settings kept, and works again on re-enable.
- `ide-extensions` query and view counts (19 bundled, AI category of five); desktop extensions scene snapshots (Bundled 19, AI 5).
- Regression: `ide-core` AI, agent, extension, foundations, commands, session, contracts, conversations, startup and presentation suites (317 before the new file), `ide-ai`, `ide-workbench`, `sorite-desktop` 285.
- Screenshot `guides/extensions/ai-extensions` (native, Linux VM).
- The rest of the `ide-core` fast tier (85 targets, 630 tests) also passes. It caught one failure from P4-034A, fixed here: the external agents' explicit-sharing check read the trust decision outside `access.rs` (`access::the_check_is_the_only_place_that_decides`); it is now `Ide::sharing_explicitly_granted` in `access.rs`.

### Limits

- Disabling one provider kind cancels every running AI request (the service is rebuilt), not only that kind's.
- With Sorite AI disabled the provider kinds show *missing dependency* rather than disabled; their own preference is kept and they return with it.
- Windows and macOS not run for this package.

## EM-012 — Global and workspace enablement {#em-012}

**Delivered.** Enablement is now layered: Default, then Profile, then Global, then Workspace (`ide_core::extension_scopes`). Workspace preferences live in the person's `settings.toml` under `workspace_extensions`, keyed by the grants' workspace key, and are never read from workspace files. Restrictions are applied by the registry after the preference: invalid or incompatible packages, clashes, permissions not granted, and requirements. `Ide::set_extension_preference` turns an extension off through the EM-008 disable plan, and asks first about dependents and running work. Switching workspaces applies the new set without a restart (`apply_enablement_scopes`) and records no preference. The Enable and Disable buttons change the layer that decides now. The native details pane has an *Enablement* section. A global enable now wins over a profile disable at start-up (previously the profile list was added after the global choice).

**Bounds.** 256 workspaces and 512 ids per workspace. A new entry past either bound is refused, and nothing is evicted. Applying the preferences on a workspace switch is bounded by the number of records. Nothing runs while the view is hidden or when there are no preferences: the check is one comparison per record when the workspace key changes.

**Tests** (`cargo test -p ide-core --features testing --test extension_scopes`, 5 pass, 1 ignored measure):
- `the_precedence_matrix_is_default_then_profile_then_global_then_workspace`: every layer, the profile beaten by a global enable at start-up, no workspace (refused), switching A to B to A without restart, no preference recorded by switching, buttons acting on the deciding layer, clearing, and a restart.
- `no_preference_overrides_a_restriction`: missing permissions (stays awaiting, consent still asked); incompatible and invalid packages (refused in both scopes, settings unchanged); workspace trust unchanged.
- `a_cloned_repository_cannot_enable_anything`: hostile `.sorite/settings.toml`, `.sorite/extensions.toml`, `.sorite/workspace.toml` and `sorite.toml` change nothing.
- `dependencies_resolve_last_across_scopes`: confirmation needed for dependents; confirmed dependents get the same scope; a wanted dependent with its requirement off reports the missing dependency; a workspace enable overrides a global disable, and the dependent follows per workspace.
- `workspace_preferences_are_bounded`.
- Desktop `an_extension_is_set_for_this_workspace_from_the_extensions_view`: the combo boxes, the disable prompt for a requirement, and nothing written to the workspace. Extensions scene snapshots were updated for the new section. Screenshot `guides/extensions/workspace-enablement` (native, Linux VM).

**Measurement** (advisory; Linux VM, 4 vCPU, release build, `measure_workspace_switch`, 20 user extensions, median of 50 switches): `open_workspace` takes 0.32 ms with no preferences. It takes 1.99 ms when each switch toggles all 20 extensions through disable and enable. No baseline from before EM-012 was taken for this path. The 0.32 ms case does the same work as before plus one comparison per record.

**Wider run.** The whole `ide-core` fast tier passes (130 targets, 953 tests), as do `--lib` (288), `ide-extensions`, `ide-workbench`, `sorite-desktop` (286), clippy for Linux and `x86_64-pc-windows-gnu` (with and without `dev-agent-bridge`), and `check-tiers`. `workspace_extensions` was added to `sorite-settings.json` (bounded); settings import skips it.

**Limits.** Profiles are not switched at runtime, so the profile layer is read at start-up and on each resolve. A workspace switch that turns an extension off stops its owned work without a prompt, because the previous workspace's work is ending anyway. Windows and macOS were not run for this package.

## EM-013 — Checkpoint B {#em-013}

**Result:** Stage B (EM-007 to EM-012) is complete in the core and the native frontend, and stopped for the owner's review. Diagnostics (EM-014 onward) and P4-035 wait for it.

| Package | Commit | Notes |
|---|---|---|
| EM-007 | see its section | status model, lazy activation |
| EM-008 | see its section | disable contract |
| EM-009 | see its section | Git as `sorite.git` |
| EM-010 | `309174a` | themes and keymaps as bundled packs |
| EM-011 | `704987c`, `6e5efb4` | Sorite AI and four model provider kinds; first-use fix from checkpoint CI |
| EM-012 | `da1bf14` | global and workspace enablement |
| EM-013 | `cfc0959` and this section | CI follow-ups, measurements, security review |

### Measurements against the baselines {#em-013-measurements}

Same machine class as EM-001 and EM-006: Linux x86_64 VM, 4 vCPUs, kernel 6.18, Xvfb with software rendering. Release builds of `6e5efb4`. Advisory, not a gate. macOS and Windows were not measured.

**Core** (`sorite-perf --extension-baseline --iterations 20`, two runs; median / p95 ms):

| Measurement | EM-001 | EM-006 | Now |
|---|---|---|---|
| New session and open the corpus | 4.8 / 9.5 and 4.7 / 6.3 | 4.9 / 8.7 and 4.7 / 4.9 | 4.19 / 4.39 |
| First file of each language until active, median | 0.40 to 0.65 | 0.37 to 0.70 | 0.29 to 0.38 |
| First version control action | 1.8 and 1.6 | 1.7 and 1.6 | 2.28 and 2.25 |
| Disable / enable `sorite.python`, median | 1.3 to 1.6 / 1.3 to 1.4 | 1.3 to 1.5 / 1.3 to 1.4 | 1.08 to 1.09 / 0.95 to 0.96 |
| Disable / enable `sorite.git`, median | not possible | not possible | 1.13 / 1.04 |
| 100 enable and disable cycles, total | 345 and 314 | 251 to 263 | 237 and 232 |
| Extensions view open / filter, median | not available | 0.015 / 0.007 | 0.022 / 0.008 |
| Switch to a small folder / back (owner-thread part), median | 0.03 / 0.05 | unchanged | 0.27 to 0.31 / 0.28 to 0.32 |
| Core PSS, corpus and a file per language, MiB | 46.1 and 45.7 | 46.2 to 47.4 | 57.9 and 63.2 |
| Core memory after 100 cycles and switches | unchanged | unchanged | unchanged (+0.2 MiB) |
| Idle CPU over 10 s | 0.02 s | 0.01 s | 0.00 and 0.01 s |

- **Workspace switching** went from about 0.04 ms to 0.3 ms on the owner thread. The phase 4 workspace work (P4-007 to P4-010, agent sessions, indexing) landed between EM-006 and now. EM-012's own share was measured apart: 0.32 ms per switch with no preferences, and 1.99 ms when a switch toggles 20 extensions (EM-012 section). The rise is not attributed to Stage B alone.
- **Core memory** rose by about 12 to 17 MiB since EM-006. Phase 4 added the symbol and text indexes, agent sessions and framework intelligence in that time, and the two runs differ by 5 MiB. No Stage B cause was measured, and none is claimed either way. EM-015's resource attribution is where this gets split.
- **First version control action** is 0.5 ms slower than at EM-001. It now goes through `vcs_bind_providers` (EM-009) and the phase 4 history context.

**App start and idle memory with each bundled extension disabled** (native egui app, one Rust file in a Cargo project, `--perf-startup` three warm runs, median of the usable time; `--perf-idle-memory 10`):

| Disabled | Usable, ms | Idle PSS, MiB |
|---|---|---|
| none | 101.3 | 159.2 |
| `sorite.todo-highlights` | 98.7 | 158.9 |
| `sorite.solarized` | 97.9 | 158.9 |
| `sorite.keymap-intellij` | 96.1 | 159.4 |
| `sorite.rust` | 94.6 | 153.5 |
| `sorite.csharp` | 94.9 | 159.0 |
| `sorite.python` | 100.2 | 159.6 |
| `sorite.java` | 98.6 | 159.5 |
| `sorite.javascript` | 95.1 | 159.1 |
| `sorite.cpp` | 97.5 | 158.8 |
| `sorite.sql` | 102.1 | 159.4 |
| `sorite.regex` | 96.8 | 159.3 |
| `sorite.git` | 99.1 | 158.5 |
| `sorite.ai` | 100.1 | 159.3 |
| `sorite.openai` / `anthropic` / `openai-compatible` / `local-models` | 100.1 to 100.7 | 158.8 to 159.4 |
| Rainbow Brackets on / Indents on / both on (off by default) | 102.5 / 100.9 / 101.8 | 158.9 / 159.4 / 159.4 |

- Only `sorite.rust` moves memory measurably (about 5.7 MiB less, with a Rust file open). Its grammar and project model are not loaded when it is off. Every other difference is within about 0.5 MiB of run-to-run variation, as expected: a lazily activated extension costs little until it is used. Start-up spread is about 7 ms with no pattern, so nothing is claimed for it.
- App idle PSS is 159 MiB now, against 112.8 MiB at EM-006. The branch has taken phase 4 and the native workbench since then. This is the figure P4H-001 tracks, and Stage B is not shown to be its cause.

**Rainbow extensions** (`sorite-perf --decorations --iterations 20`, same workload as the EM-006 amendment; median / p95 ms):

| | neither | brackets | indents | both |
|---|---|---|---|---|
| visible-range request while scrolling | — | 0.189 / 0.278 | 0.117 / 0.165 | 0.280 / 0.418 |
| owner turn while scrolling, max | — | 0.025 | 0.019 | 0.024 |
| edit above the view, then its request | — | 0.266 / 0.310 | 0.152 / 0.174 | 0.279 / 0.319 |
| rapid edit frame | 0.025 / 0.030 | 0.272 / 0.300 | 0.152 / 0.172 | 0.414 / 0.455 |
| go-to-line until drawn | 0.030 / 0.040 | 2.32 / 2.49 | 1.36 / 1.56 | 3.69 / 3.87 |
| jump to the end with nothing cached, until drawn | — | 29.3 | 16.7 | 31.4 |

Every time is at or below the EM-006 amendment's figures. The memory column is left out: this mode runs the four cases one after another in one process, so its PSS figures add up and cannot be compared per case. The app's idle PSS above with each rainbow extension on is the per-case memory figure.

**Real Git disable regression** (EM-009, owner clarification): `extension_git` (3 tests, real `git`) and `vcs_markers` (3) pass.

### CI {#em-013-ci}

- **First run, [51516676774](https://github.com/rowan-smith/Sorite/actions/runs/51516676774) on `da1bf14`: failed.**
  - **Rust (Linux)** failed `ai_workbench::the_workbench_activates_on_first_use_only_and_never_with_ai_off`. AI workbench activation took 125.7 ms against the 50 ms limit. This was a real regression from EM-011: waking the model provider kinds went through the full registry rebuild, including languages, themes, appearance and a discovery restart, on the owner thread. Fixed in `6e5efb4`. Extensions whose behaviour is only `sorite.ai.models` bindings now refresh the capability states alone, which takes 0.47 ms instead of 2.4 ms on the VM. `extension_ai` asserts that no appearance rebuild happens. That assertion fails without the fix, which was checked by reverting only the fix. The limit is unchanged.
  - **Rust (macOS)** failed `indexing::a_killed_session_resumes_without_redoing_committed_work` (P4-004): 254 files redone against a computed minimum of 255. The test counted the first session's calls right after shutdown, which waits for the indexing coordinator only up to its bound, so one more file was indexed after the count. Fixed in `cfc0959`: the count is read once the second session is idle, and both assertions are unchanged.
  - **Everything else passed:** Rust (Windows), the WebView candidate on three systems, all four WebView and native dev builds, the preview host on three systems, the real toolchains, .NET 10 and 11, the unsafe boundary check, licences and the documentation build.
- **Second run, [51522927069](https://github.com/rowan-smith/Sorite/actions/runs/51522927069) on `cfc0959`: failed, with no failure from Stage B code.** Rust (Linux) passed, so the activation fix held. The failures:
  - **Real toolchains (java):** Maven Central returned HTTP 429 (rate limiting) for `exec-maven-plugin` four times. This is infrastructure; the same job passed in the first run.
  - **Rust (macOS):** `lsp_lifecycle::process_readiness_and_semantic_readiness_are_separate_and_reset_by_restarts_and_context_changes` (P4-027 readiness) timed out. The test helper returns at the first matching event and drops the rest of that poll, so a late *Loading* and the *Ready* after it could arrive together. The test now reads the manager's state between events, and its assertions are unchanged.
  - **Rust (Windows):** two failures.
    - `agent_observe::every_request_the_agent_path_causes_is_on_the_allow_list` (AG) ran out of the operations budget. Its read loop re-asked after a fixed 50 ms, and every ask counts. It now waits until the debugger's outstanding requests are answered.
    - The desktop AI chat scene snapshot was taken while a citation was still *Checking*. Citations are checked on a worker (P4-034), and six frames were not enough there. It now waits until no citation is pending.
  - All four test fixes are harness races; no limit or assertion was relaxed. They were run locally, also with the CPU saturated by eight busy loops.
- **Third run** (51531229048, on `5ca32d5`): Rust tests passed on Linux, Windows and macOS, and the real toolchain jobs passed. The macOS Preview host, the WebView candidate and the aarch64 WebView and native dev builds were cancelled without a runner being assigned: not run, not passed. The push run on the same commit (51531231186) failed on Linux in `coverage_runs_and_verifies_an_applied_proposal` (operations budget spent while polling results); fixed by [waiting for agent test results](agentic-operation-validation.md#wait-for-test-results).

### Security review of scopes and disable {#em-013-security}

| Area | Finding | State |
|---|---|---|
| Workspace preferences come from user settings only | They are kept in `settings.toml` under `workspace_extensions`, never read from the workspace. A hostile `.sorite/settings.toml`, `.sorite/extensions.toml`, `.sorite/workspace.toml` and `sorite.toml` change nothing (test). Settings import skips the key. | Holds |
| Preferences never override restrictions | The preference sets only `wanted`. The registry still applies invalid, incompatible, conflict, consent and requirement states. Enabling an invalid or incompatible package is refused and not stored. Missing permissions stay *Awaiting permissions*, and the consent prompt is still required. Workspace trust is unchanged (tests). | Holds |
| Workspace key | The key is the workspace path, the same key grants use. A different checkout at the same path inherits that path's preferences, as it already inherits its grants. A preference can only enable extensions that are already installed, and permissions still need consent. | Accepted residual (low); the same as grants |
| Bounds | 256 workspaces and 512 ids each. A new entry past either bound is refused, and nothing is evicted silently. Settings schema `maxProperties` and `maxItems`. | Holds |
| Disable through a preference | It goes through the EM-008 plan and asks first about dependents and running work. Confirmed dependents get the same scope. | Holds |
| Disable on workspace switch | The switch stops owned work without a prompt, because that work belongs to the workspace being left. It records no preference. | For the owner (decision 2) |
| Disable contract (EM-008) | Leases and generations drop late results. Teardown has a 10-second bound with *Disable failed*. Grants and configuration are kept. Covered by the EM-008 tests, which pass. | Holds |
| Model provider kinds (EM-011) | A disabled kind is refused before anything is sent (loopback test). Its keys and settings stay. | Holds |
| External agents' sharing check (P4-034A) | It read the trust decision outside `access.rs`, and the access lint failed. Fixed in EM-011 (`Ide::sharing_explicitly_granted`). | Fixed |
| Frontend authority | The native view calls core APIs only. Trust, provenance and grants are derived in the core. No extension code runs (ADR 0055). | Holds |

### Open findings

1. Windows and macOS have no local evidence for EM-010 to EM-012. The only evidence is the CI runners above. No physical hardware was used.
2. The core and app memory rise since EM-006 (about 12 to 17 MiB core, about 46 MiB app) is not attributed. EM-015 resource attribution and P4H-001 cover it.
3. EM-011 limits:
   - disabling a provider kind cancels every running AI request (the service is rebuilt);
   - the provider kinds show *Missing dependency* while Sorite AI is disabled;
   - the AI views stay host-registered under the `sorite.ai` ids until P4-035.
4. Profiles are not switched at runtime, so the profile layer is read at start-up and on each resolve.
5. P4-035 amendment confirmed: P4-035 (its file is deleted since it was done) builds on per-workspace enablement and the diagnostics view rather than delivering them. Its 2026-12-23 amendment reuses the EM-012 preference path for contextual profiles.

### For the owner

1. Accept Stage B (EM-007 to EM-012) with the open findings above, and allow EM-014 onward (Stage C, diagnostics) and then P4-035 onward.
2. A workspace switch that turns an extension off stops that extension's work without a prompt. The alternative is to keep it running until the old workspace's work ends.
3. Phase 4 memory growth since EM-006 is carried to EM-015 and P4H-001 rather than investigated at this checkpoint.

### Owner decision (2026-12-24) {#em-013-owner}

The owner (Rowan, 2026-12-24 07:58Z) **accepted Stage B with the documented open findings** and authorised EM-014 and the packages after it, up to the next owner checkpoint (EM-016).

- **Workspace switch.** The current behaviour stays: switching workspaces stops extension-owned work that is no longer permitted or required. It must keep unsaved documents, completed results and user configuration. It cancels only the affected owned operations. It keeps shared resources that another active consumer still needs. It rejects late results through the existing generation and ownership mechanisms, and it gives understandable cancellation reasons and teardown status. Ordinary workspace switching gets no new confirmation prompt, but the existing safeguards against losing user work stay.
- **AI provider cancellation.** Carried into lifecycle maturity (P4-035 amendment): disabling one model provider kind should eventually cancel only that provider's requests, instead of rebuilding the whole AI service. Delivered: [P4-035 part B](phase-4-validation.md#p4-035-lifecycle).
- **Memory.** Attribution is carried into EM-015 and P4H-001. The 12 to 17 MiB core and about 46 MiB app increases since EM-006 are investigated and split into: native rendering and presentation, editor and document state, symbol and text indexes, project and framework intelligence, extension registrations and active behaviour, AI infrastructure, allocator retention, external processes, and environmental and measurement differences. The comparison uses comparable revisions, workloads, builds and environments, and separates retained memory from temporary peaks and shared memory. It assumes no cause, and no useful functionality is removed before the actual contributors are known.
- **CI and operation budgets.** Investigate the recurring `coverage_runs_and_verifies_an_applied_proposal` failure, where the agent's operation budget runs out while it waits for test results. Prefer shared event-driven completion, cancellable waiting or bounded backoff to repeated polling. Do not raise the budget or weaken assertions.
- **Verification.** The outstanding Windows, macOS and physical-machine verification requirements stay.

## EM-014 — Activation and failure diagnostics {#em-014}

**Result:** each extension keeps a bounded history of why and when it activated, how long registering took, and what failed. Its details also show the work and processes it owns now. Design: [Diagnostics and resources](../architecture/platform/extension-management.md#diagnostics-and-resources). The activation-time sort works now that it is measured.

| Requirement | Evidence |
| --- | --- |
| One event per transition, with its reason; activation time and pass size | `ide-extensions` `transitions_are_recorded_with_their_reason` |
| Bounds: 16 events, 300 characters, repeats counted, dropped events counted | `ide-extensions` `the_history_is_bounded` |
| Activation, server failure, disable and enable through the core | `extension_disable.rs` `the_history_follows_activation_errors_and_toggles` |
| Owned run and process counted; another extension's are not | `extension_disable.rs` `the_plan_comes_first_and_the_apply_stops_owned_work_and_drops_its_late_results` |
| A shared server is listed for each owner with the others named, until one is disabled | `extension_disable.rs` `a_shared_server_survives_disabling_one_of_its_owners` |
| Native section; nothing read while the window is hidden | desktop `an_extensions_history_shows_in_its_details`, scene `guides/extensions/diagnostics` (real rust-analyzer) |
| Grants per workspace | the Permissions section lists the other workspaces with grants (existing `ExtensionDetails.granted`) |

**Limits:** the history is not saved across restarts. Failures of tasks and debug sessions stay in their own views; only language server failures become extension errors. Launch counts cover language servers and version control. Run on a Linux VM; Windows is cross-checked with clippy only, and macOS was not run for this package.

## EM-015 — Resource measurement and attribution {#em-015}

**Result:** an extension's details show the memory and CPU of the processes its features started, measured by the one existing sampler and only while they are shown. The list sorts by them. The memory increase since EM-006 is attributed below, and extension management is not its cause. Design: [Implementation (EM-015)](../architecture/platform/extension-management.md#resources-implementation).

| Requirement | Evidence |
| --- | --- |
| Per process: memory and CPU from the system | `extension_disable.rs` `a_shared_server_survives_disabling_one_of_its_owners` |
| A shared process names its owners and counts for none of them | the same test |
| In-process memory and CPU stated as not measured, never estimated | workbench `usage_lines`; Extensions scene snapshots |
| Sampling stops when the view closes | desktop `an_extensions_history_shows_in_its_details` |
| Sorting by memory and CPU; unmeasured extensions last | `ide-extensions` `query` and `view` tests |

No in-process cache reports its size for each extension today, so none is attributed. Checks: 1,253 core tests, 287 desktop tests, `ide-workbench` and `ide-extensions` pass on Linux; clippy is clean for Linux and for the Windows target. macOS and Windows were not run locally.

### Memory since EM-006 {#em-015-memory}

**Method.** The EM-006 checkpoint (`1f90c9d`), the end of phase 3 (`b2cf944`), AG-012 (`d9334e7`) and the EM-015 code (`ef92b1c`) were built with the same compiler and the same release settings (thin LTO, one codegen unit, line tables). All ran on the same VM (4 vCPUs, Ubuntu 24.04, Mesa 25.2.8 software rendering, Xvfb 1280×800) with the same workspace, a Cargo project with one small Rust file, and an empty configuration. PSS is split by mapping from `/proc/PID/smaps`. Live heap comes from Valgrind massif call trees. Allocator figures come from glibc's `mallinfo2`, read in the running process, and from PSS after `malloc_trim(0)`. Resident code pages are matched to symbols through `/proc/PID/pagemap`. Two or three runs each; advisory; Linux only.

**The recorded 46 MiB was not all growth.** EM-006 recorded 112.8 MiB for the app. The same revision measures 134.7 MiB here, so about 22 MiB of the recorded difference is environment and build settings. The likely part is the software graphics driver, but EM-006's machine image is gone, so that is not proven. The core has no such gap: 47 MiB here, against 46.2 to 47.4 recorded.

| Idle app, PSS in MiB | EM-006 | End of phase 3 | EM-015 | Change since EM-006 |
|---|---|---|---|---|
| Graphics driver's libraries (shared, file-backed) | 66.2 | 65.5 | 65.4 | −0.8 |
| Sorite's program file: code and read-only data (file-backed, can be dropped) | 29.0 | 41.9 | 48.8 | **+19.8** |
| Heaps, stacks and other anonymous memory | 31.6 | 42.2 | 42.4 | **+10.8** |
| Other libraries, fonts, files, stack | 8.6 | 9.1 | 9.2 | +0.6 |
| **Total of the split run** | 135.4 | 158.9 | 165.9 | **+30.5** |

**By the owner's categories** (app, one small file):

| Category | Change | Evidence |
|---|---|---|
| Native rendering and presentation | about +10.5 | driver allocations 40.9 to 44.6 (the glow renderer), glyph atlas 2.0, fonts 0.5, resident interface code 6.7 to 10.8 |
| Editor and document state | about +0.3 | resident code 2.1 to 2.4; live data of a small file is below the profiler's threshold |
| Symbol and text indexes | about +1.3 | resident code 0 to 1.2, live data under 0.1 |
| Project, language and framework intelligence | about +3 | resident code 3.5 to 6.4, live data +0.2 |
| Extension registrations and behaviour | **about +0.3** | resident code 0.8 to 1.1, live data under 0.1; turning every optional extension off saves about 6 MiB, nearly all of it from Rust |
| AI infrastructure | about +0.4 | resident code 0.5 to 0.9, live data under 0.1; turning Sorite AI off changes nothing measurable |
| Rest of the session core, and shared Rust library code | about +8 | resident code 3.5 to 7.5 and 11.7 to 15.7 |
| Allocator retention | +3.2 | free memory held by glibc 3.3 to 6.5 |
| External processes | 0 | the app runs as one process here |

The categories add up to about 27 of the 30.5 MiB. The remainder is thread stacks, allocations below the profiler's threshold, and the page cache: resident code varied by about 3 MiB between runs of the same build.

**Core** (`sorite-perf --extension-baseline`), 47 MiB at EM-006, 50 at the end of phase 3, 64 to 66 now:

| MiB | EM-006 | End of phase 3 | EM-015 |
|---|---|---|---|
| Live heap | 3.1 | 3.2 | 3.6 |
| Freed memory held by glibc | 14.4 to 15.1 | 13.8 to 14.3 | 20.0 to 22.0 |
| Resident program file | 30.3 | 33.7 | 38.2 |

- Live data grew by about 0.5 MiB. The workload opens some 80 sessions one after another, and each thread's freed memory stays in its own glibc arena. With one arena (`MALLOC_ARENA_MAX=1`), the same build uses 52.4 MiB instead of 65.1. `malloc_trim` gives back 11 to 14 MiB. This is retention, not a leak: 100 enable and disable cycles add 0.2 MiB.

**Large files behave differently.** With a 900 KB Rust file open, the app uses 204 MiB at EM-006, 233 at the end of phase 3, and 239 to 243 now.
- Most of the file's cost is its syntax tree (about 35 MiB live), and that has not changed.
- The symbol index (P4-004) parses the same file again, on its own thread. That second tree lives only while the file is indexed: the peak of live heap in the core workload rises from 42 to 65 MiB.
- The freed memory stays with the allocator. In `sorite-perf --decorations`, where four sessions open the same file in turn, PSS goes 111, 157, 201, 203 to 241 MiB, against 61, 104, 108, 110 at EM-006. The live heap returns to about 5 MiB between sessions, so nothing leaks. With one arena it stays between 82 and 98.
- The EM-013 section left this memory column out because the cases add up in one process. That was true, but it hid this change.

**Not changed here.** Nothing was optimised and nothing was removed. For P4H-001 and the Phase 4H allocator work, in order of expected effect: reuse the open document's syntax tree for indexing, or run the index parse on a long-lived thread; evaluate an arena limit or trimming after indexing (ADR 0064 E-05, which needs this evidence and separate approval); then the resident size of the program file.

**Limits:** Linux with software rendering only. On a machine with a GPU the driver's share will differ, and Windows and macOS use other allocators. Categories follow symbol and crate names, so generic Rust code is not assigned to the feature that uses it.

## EM-016 — Checkpoint C {#em-016}

Covers EM-014 (`d839c5b`) and EM-015 (`ef92b1c`, `dc1928c`): diagnostics, and measured memory and CPU. **Stage D stays blocked** until the owner decides on an extension runtime (ADR 0055).

### Measurements {#em-016-measurements}

EM-006 (`1f90c9d`) and the EM-015 code (`ef92b1c`) were built with the same release settings and run alternately on one idle VM (4 vCPUs, software rendering). `sorite-perf --extension-baseline --iterations 20`, three runs each; lowest to highest median, in ms. The EM-001 column is the recorded one, from another day's machine and build settings, so compare it with care. Advisory. Windows and macOS were not measured.

| Measurement | EM-001 (recorded) | EM-006 (same machine) | Now |
|---|---|---|---|
| New session and open the corpus | 4.7 to 4.8 | 3.2 to 3.3 | 4.6 to 6.4 |
| First file of each language until active | 0.40 to 0.65 | 0.32 to 0.47 | 0.34 to 0.56 |
| First version control action | 1.6 to 1.8 | 1.5 to 1.6 | 2.2 to 2.5 |
| Extensions view open / filter | not available | 0.015 to 0.017 / 0.005 to 0.008 | 0.023 to 0.032 / 0.008 to 0.013 |
| Disable / enable `sorite.python` | 1.3 to 1.6 / 1.3 to 1.4 | 0.85 to 0.99 / 0.83 to 0.94 | 1.1 to 1.9 / 1.0 to 1.7 |
| Disable / enable `sorite.git` | not possible | not possible | 1.2 to 1.5 / 1.0 to 1.3 |
| 100 enable and disable cycles, total | 314 to 345 | 179 to 189 | 256 to 298 |
| Switch to a small folder / back (owner thread) | 0.03 to 0.04 / 0.05 to 0.07 | 0.02 / 0.03 to 0.05 | 0.40 to 0.68 / 0.45 to 0.72 |
| Core PSS, corpus and a file per language, MiB | 45.7 to 46.1 | 47.7 to 49.1 | 64.3 to 65.6 |
| Core PSS after 100 cycles, MiB | unchanged | +0.2 at most | +0.2 at most |
| Idle CPU over 10 s | 0.02 s | 0.00 to 0.01 s | 0.02 s |

**No improvement is claimed.** On one machine, almost everything here is slower than at EM-006. Every step on the owner thread is still a few milliseconds or less. EM-013 compared figures from different days, and that hid part of this.

**App**, one Rust file in a Cargo project, five warm starts:

| | EM-006 | Now |
|---|---|---|
| First interface built, median | 67 ms | 92 ms |
| First frame presented, median | 96 ms | 123 ms |
| Idle PSS | 135 MiB | 165 to 167 MiB |

| Disabled extension (now) | Usable, ms (5 starts) | Idle PSS, MiB |
|---|---|---|
| none | 104 to 107 | 166 to 167 |
| `sorite.rust` | 101 to 104 | 160 to 161 |
| `sorite.git` | 103 to 109 | 166 to 167 |
| `sorite.ai` | 101 to 110 | 166 to 167 |
| `sorite.csharp` | not measured | 166 to 167 |
| 17 bundled extensions | 100 to 103 | 159 to 160 |

The two start-up tables come from separate series, minutes apart; compare within a table only.

**Rainbow extensions** (`--decorations --iterations 20`, one run each; median ms, EM-006 then now): scrolling request 0.170 and 0.191 (brackets), 0.117 and 0.118 (indents), 0.262 and 0.289 (both); jump to the end with nothing cached 25.9 and 29.8, 16.6 and 16.9, 28.1 and 31.8. Memory with this 900 KB file is in the [EM-015 section](#em-015-memory).

### Security review {#em-016-security}

| Area | Finding | State |
|---|---|---|
| Error text in the history | Reasons come from language servers. The first line only, redacted as for logs, cut at 300 characters, shown as plain text | Holds |
| Bounds | 16 events for each extension; repeats counted; memory only, nothing written to disk | Holds |
| Ownership | Process owners come from the core's records (provider, language, session), never from a manifest or the frontend | Holds |
| Sampling | Reads only the process tree Sorite started, through the sampler reviewed with ADR 0087. No new platform code | Holds |
| Extension code | None runs (ADR 0055) | Holds |
| Agent benchmark tools | Outside the app; a model run is refused without the operator's statement that the owner approved it. Not a sandbox | Holds, with the limits stated in the [specification](./agent-effectiveness-benchmark.md#infrastructure) |

### Dogfooding

The current build was used through the development adapter's CLI for the scripted benchmark calls (search, read, list, and a refused read outside the workspace). MCP driven by Claude stays unverified: no client is signed in here.

### CI {#em-016-ci}

No limit, timeout or assertion was relaxed for any of these.

- **First run** ([51578090424](https://github.com/rowan-smith/Sorite/actions/runs/51578090424) on `bcf9c15`, extended tier with dev builds): failed.
  - **Real toolchains (core):** `rust_analyzer_postfix_completion_rewrites_the_receiver` read the text before the accepted item had been resolved and inserted. Reproduced on every run by accepting at once; the test now waits for the insertion (`dc1928c`).
  - **Rust (Windows):** `the_version_control_tool_window_stages_and_commits` timed out waiting for the commit. Not reproduced on Linux in more than 80 runs, with other copies running, a slowed `git` and delays before the click. It passed on Windows in the next run. **Not explained and not fixed.** The test now reports the reason if Sorite refused the commit (`ac5e06f`).
  - The push run on the same commit failed once in the Linux WebView window check: the app ended with status 1 at the close step. The same job passed in this run. Not investigated further; the WebView frontend is frozen.
- **Second run** ([51585595710](https://github.com/rowan-smith/Sorite/actions/runs/51585595710) on `ac5e06f`): failed.
  - **Rust (Windows):** `an_agent_http_request_is_approved_from_the_agents_window`. The run's plan arrived between finding a button and clicking it, and moved the button. Reproduced on every run with a delay before the click; the test now waits for the plan (`6e8516f`).
  - The push run failed on Linux in `a_record_left_by_a_killed_sorite_is_recovered_once_the_tree_is_gone`. This was a real defect, though a small one: when the system removes an emptied control group while crash recovery is about to kill it, recovery reported unfinished cleanup. It is now recognised as gone, and a replaced group is still never touched (`6e8516f`, `residual` test `a_cgroup_removed_during_recovery_is_settled_and_a_replaced_one_is_kept`).
- **Third run** ([51594461652](https://github.com/rowan-smith/Sorite/actions/runs/51594461652) on `6e8516f`): failed. In the [push run](https://github.com/rowan-smith/Sorite/actions/runs/51594464175) on the same commit, the Rust jobs passed on Linux, Windows and macOS. (Corrected on 2026-12-26: a push run [only compiles and checks](./phase-4-validation.md#p4-042-tiers) on Windows and macOS, so this was no test of EM-015 there. The fourth run was the first on macOS.)
  - **Rust (Windows):** `every_request_the_agent_path_causes_is_on_the_allow_list` and `a_getter_is_never_evaluated_by_any_allowed_request` used up the operations budget. The first had failed the same way at EM-013, and that fix was incomplete: the helper still asked for a stop report repeatedly when a session had stopped but its frames had not arrived. Reproduced for the first of them by delaying the frames by 150 ms. The helper now waits for the operation's effect and asks once, and the test keeps the delay. The budget is unchanged.
  - **Real toolchains (java):** Maven Central answered HTTP 429 (rate limiting), as at EM-013. The job passed in the first two runs.
- **Fourth run** ([51601082555](https://github.com/rowan-smith/Sorite/actions/runs/51601082555) on `d3ac6b9`): failed on one test. Rust passed on Linux and macOS, as did every real toolchain (java included), the macOS WebView candidate and both macOS native builds. The Preview host (macOS) and the x86_64 macOS WebView build were cancelled without a runner, so they are **not run**. In the [push run](https://github.com/rowan-smith/Sorite/actions/runs/51601083357) Rust passed on Linux and Windows; its macOS jobs were cancelled.
  - **Rust (Windows):** `the_ai_scenes_in_both_themes` waited for an answer's citations to be checked. This was a defect in the product: the AI view took a finished check only while it was being rebuilt, and it was rebuilt only when something else had changed. A check that finished after the last rebuild left the answer at "checking". Reproduced on every run by delaying the check by 400 ms. Finished checks are now taken before the view decides whether to rebuild, for citations and for context suggestions (`396286f`, `the_ai_view_takes_a_lookup_that_finishes_after_it_was_built`).
- **Fifth run** ([51609785938](https://github.com/rowan-smith/Sorite/actions/runs/51609785938) on `396286f`): failed on one test. Rust passed on Linux and Windows, as did every real toolchain, the macOS WebView candidate, both macOS native builds and the x86_64 macOS WebView build. The Preview host (macOS) and the aarch64 macOS WebView build were cancelled without a runner: **not run**. In the [push run](https://github.com/rowan-smith/Sorite/actions/runs/51609788123) on the same commit, Rust passed on Linux, Windows and macOS.
  - **Rust (macOS):** `review_with_evidence_lists_its_evidence_and_flags_fabricated_citations` found a declared name flagged. Also a defect in the product: when a file was edited or indexed again while a cited name was being looked up, the out-of-date lookup was dropped and the name was flagged as if it might be invented. The test's own edit was being indexed at that moment. Reproduced on every run by editing during the lookup. The name is now looked up again, at most three times (`99b7f10`, `a_cited_name_is_looked_up_again_when_the_folder_moves_during_the_check`).
- **Sixth run** ([51615878502](https://github.com/rowan-smith/Sorite/actions/runs/51615878502) on `99b7f10`): the first attempt failed. Rust passed on Linux and macOS, and every real toolchain passed except the one below.
  - **Rust (Windows):** `a_declared_debug_adapter_debugs_a_file_after_consent` replaced the debug adapter right after stopping it. Stopping does not wait for the exit, and Windows refuses to replace a running program. The test now keeps trying until the adapter is gone, and fails if it never goes (`e1a018e`). Not reproduced on Linux, which allows the replacement.
  - **Real toolchains (dependencies-packages):** four Maven and Gradle tests could not download packages; npm, NuGet, pip and the other tools passed in the same job. The log does not show the server's answer. The three Maven tests pass on the development VM; the Gradle test could not be checked there.
  - **Re-run of the failed and cancelled jobs**, same commit: Rust (Windows), dependencies-packages, the Preview host (macOS), the macOS WebView candidate and the x86_64 macOS WebView build passed. Three macOS builds were cancelled without a runner, so they are **not run** on this commit: both native builds (last passed on `396286f`) and the aarch64 WebView build (last passed on `d3ac6b9`). The run is therefore still marked failed, although every test job has passed on this commit.
- **After it**, only that Windows test changed. In its [push run](https://github.com/rowan-smith/Sorite/actions/runs/51626328596) Rust passed on Linux and compiled on Windows; the macOS job was cancelled.

### Open findings {#em-016-findings}

1. **Memory.** The app grew about 30 MiB since EM-006 on one machine, and 35 to 39 MiB with a 900 KB file open. The causes are recorded; none is extension management. The second syntax tree built by the symbol index and the allocator's retention are the first candidates in P4H-001.
2. **Speed.** Opening a session, the first version control action, start-up and workspace switching are slower than at EM-006, as above. The causes were not attributed. Carried to P4H-001.
3. **Verification.** Windows and macOS have CI evidence only, as listed above. Physical machines, screen readers and GPU rendering stay outstanding.
4. **Intermittent tests.** Each of the six full runs failed at first on a different test. Three of those failures were defects in Sorite and are fixed (crash cleanup, and two in AI citations); more timing-dependent tests may remain. The Windows commit test above is unexplained. `search_targets::results_follow_edits_and_file_changes` failed once on Linux (run 51521567528): folders reported again when watching starts count as changed files. The effect is an unneeded refresh offer, not a wrong result. Not fixed.
5. **Limits of the diagnostics.** The history starts with the app and is not saved. Failures of tasks and debug sessions stay in their own views. In-process memory for each extension is not measured.
6. **Agents cannot wait for a debugger stop.** They can wait for test results in one operation, but must ask again for a stop after resuming, and each ask uses the operations budget. Carried to P4-034B; the budget is not raised.

### Owner decision, 2026-12-24 {#em-016-owner}

**Stage C (EM-014 to EM-016) accepted with the open findings above.** Work continues with P4-034B, P4-035 and the authorised packages after them.

- **Performance and memory:** the attribution is accepted. The measured regressions become optimisation workloads in Phase 4H (P4H-001, P4H-006, P4H-009), with the matched revisions, configurations and method kept. No allocator is assumed better, no feature is removed and no cache is cut only to improve a figure. Unsafe allocator integrations still need their own approval (ADR 0064).
- **Test reliability:** each new failure is investigated and classed as a product defect, harness race, environmental failure or unresolved. The unexplained Windows commit failure and the other unresolved intermittent failures go to P4-040. Repeated cross-platform verification and a review of timing-dependent tests come before P4-043 acceptance.
- **P4-034B, agent waiting, development-session limits and the Agent Effectiveness Benchmark:** requirements recorded in their packages. Production defaults do not change without separate approval, and model-driven runs still need authentication, consent and a cost decision.
- **Stage D** (EM-017, EM-018) stays blocked until the decision on an executable extension runtime. All other approval gates and checkpoints stay.

### Implementation follow-up (2026-12-25)

The owner's accepted Stage C decision above is unchanged. The additional implementation safeguards are now in the existing packages: P4-034B (shared document identity/ownership, revision-bound waits, same authorised disposable benchmark root); P4-040/041/042/043 (unresolved failures, repeat verification, lease and trial security and final trace); P4H-001/004/006/009/012/016/017 (matched regression workloads, parse reuse, allocator, native presentation, resident code and acceptance); P4H-018 and the canonical benchmark specification (evaluator isolation, usage and paired reporting prerequisites). These are requirements, not completed fixes. No runtime, allocator unsafe exception, wider agent authority or model-run approval is added.

## Extension modularisation (ADR 0078) {#modularisation}

The [modularisation plan](extension-modularisation.md) ran in eight steps, M0 to M7, on `claude/project-thread-yyz7ay`, between Phase 3 026 and 027. Every move commit contains `git mv` plus the path edits needed to build.

| Step | Commit | Change |
|---|---|---|
| M0 | 83eba1c | Baseline measurements on the commit before the first move (ADR 0078 accepted in the same commit) |
| M1 | 432c01b | `crates/ide-extensions/tests/source_layout.rs`: no extension crate depends on `ide-core`, `ide-languages`, a frontend or another extension; each extension folder has a bundled manifest in a known category; a seeded layout proves each rule fails |
| M2 | f53fe59 | Data-only manifests to `extensions/{editor/todo-highlights,themes/solarized,keymaps/intellij}`; manifest tests walk `extensions/` |
| M3 | a5ca512, 0c0f271, c78e51c, b2c7e71, 9e79004, 398351c | The six language crates to `extensions/languages/{rust,dotnet,python,java,javascript,cpp}`, each with its manifest |
| M4 | 07fea7b | The rainbow crate and both manifests to `extensions/editor/rainbow` |
| M5 | 1ec88b5 | New crate `ide-vcs-git` at `extensions/version-control/git`; `ide-vcs` keeps the provider-neutral model and now depends only on `ide-contracts`, `ide-process` and `thiserror` |
| M6 | 2eb75cf | Docs, queue paths, and removal of the boundary test's transitional allow-lists |
| M7 | cf81a46 | Validation (below). The schema test still read manifests at the old flat layout; it now walks the category folders |

Package names, extension ids, provider ids, configuration keys and the single workspace are unchanged. Git stays bundled, first-party and enabled; its disable behaviour stays with EM-009 (decision D2).

### Functional checks

- Full local workspace suite (`cargo test --workspace --no-fail-fast`, without debug info for disk space): every target passed after the schema test fix above.
- Per move: workspace `cargo check --all-targets`, the moved crate's tests, `ide-extensions`, and the `ide-core` suites that load the moved crates (artifacts, rainbow, rainbow_lexical, decorations, vcs, exclusions, tool discovery). `ide-vcs-git` passes against real Git.
- `tools/ci` unit tests, `check-tiers`, the WebView session host and Tauri workspaces with `--locked`, the language matrix `--check` and the docs build pass.
- Extended CI with dev builds: see [CI](#modularisation-ci).

### Measurements (advisory) {#modularisation-measurements}

Same machine (4 CPUs, Xvfb for the window), same harness, release builds of 83eba1c (M0) and cf81a46 (M7). The two binaries were also run alternately to separate the change from machine noise.

| | M0 | M7 |
|---|---|---|
| Extension baseline: session plus corpus open, median ms (3 runs each) | 4.34, 4.61, 4.58 | 4.64, 4.61, 5.92 |
| First open per language, median ms | 0.42 to 0.65 | 0.41 to 0.67 |
| Disable / enable Python, median ms (3 runs) | 1.24-1.37 / 1.22-1.39 | 1.25-1.40 / 1.26-1.39 |
| 100 enable and disable cycles, ms (3 runs) | 261, 282, 332 | 304, 262, 254 |
| Idle CPU over 10 s | 0.01 s | 0.01 s |
| Decorations (both): visible-range request, median ms (3 runs) | 0.276, 0.289, 0.363 | 0.340, 0.296, 0.344 |
| Decorations (both): jump to end until drawn, median ms (3 runs) | 37.9, 38.9, 37.8 | 46.1, 29.7, 38.4 |
| Decorations (both): go-to-line until drawn, median ms (3 runs) | 4.43, 4.42, 4.43 | 4.54, 3.43, 4.16 |
| Decorations (both): PSS with the file open | 65.6 MiB | 65.7 MiB |
| App (egui) warm first frame, ms (4 runs after a first start, which depends on the page cache) | 117 to 131 | 110 to 122 |
| App idle PSS after 10 s (2 runs) | 119.4, 119.4 MiB | 119.9, 120.0 MiB |
| Extension baseline PSS, corpus open (alternating runs) | 43.3 to 46.6 MiB | 46.2 to 47.3 MiB |
| Clean dev build (`tools/perf/build_times.sh`), s | 377.7 | 377.3 |
| Incremental after a one-line edit, s: `ide-text` / `ide-core` / Rust language crate | 8.71 / 7.73 / 7.88 | 8.54 / 8.51 / 7.98 |

- **Timings:** no difference beyond run-to-run noise. The spread between repeated runs of the same binary is larger than any gap between M0 and M7.
- **Memory:** the headless extension baseline shows M7 between 1.7 and 3.7 MiB higher in alternating runs. The heap is not the cause: massif gives the same peak (7.46 MB at M0, 7.41 MB at M7), and per-mapping PSS at exit shows the anonymous and heap mappings within 0.3 MiB while the binary's own mapped pages rise from 28.4 to 30.7 MiB. Moving crates changed the code layout, so a few more binary pages are touched. The binaries are about 18 KB larger in text. The app's idle PSS rose by about 0.5 MiB. These are recorded as measured; nothing here is claimed as an improvement or treated as a regression.
- Raw output: kept with the session's working files, not committed (same practice as EM-001).

### CI {#modularisation-ci}

Extended run [48922569458](https://github.com/rowan-smith/Sorite/actions/runs/48922569458) on f0982a0, with dev builds: **all jobs passed**. That covers Rust and the WebView candidate on Linux, macOS and Windows, real toolchains (including every `tests_real` slice and the Jest test debugged through js-debug), .NET SDK 10.0 and 11.0, documentation, licences and advisories, the unsafe boundary check, and the four WebView dev builds. The macOS fake language server timeout seen in the 026 run did not recur.

## EM-016A: plan of the extension runtime {#em-016a}

2026-12-26. Result: the [plan with its two routes and four exceptions](extension-runtime-plan.md). Nothing entered the product.

**Work that needed no exception.** The prototypes gained an interpreter (`wasmi` 2.0.6, MIT or Apache-2.0), with and without the restriction by the system. It is in `experiments/extension-runtime/`, outside the product and its lockfile.

| Check | Result |
|---|---|
| Hostile suite, all carriers, Linux VM | 13 of 13 passed |
| Clippy and format of the experiment | Clean |
| Measurements | `target/release/bench`, 3 runs, in the [plan](extension-runtime-plan.md#routes) |
| Licences | Read from `cargo metadata` against the list in `deny.toml`: only `option-ext` is outside it. `cargo deny` itself was not run on the experiment |
| Advisories | RustSec and OSV on 2026-12-26: none open for `wasmi` 2.0.6 or Wasmtime 51.0.2 |

**Found on the way**

- The suite's "never reads again" case first failed with the interpreter, because its shim could not wait. The shim now has waiting, and nothing else to wait for than time.
- Three pages said that Wasmtime's licence is not on the allow list. It is. They are corrected, with the date.

### Platforms {#em-016a-platforms}

The hostile suite passed on Linux and Windows in run [51984312701](https://github.com/rowan-smith/Sorite/actions/runs/51984312701) on `5144bcdf` (manual CI job `extension_runtime`). macOS: **not verified**: that job was cancelled for lack of a machine.

### Owner decision (2026-12-27) {#em-016a-owner}

**The interpreter first**, in a supervised process of its own ([ADR 0116, amended](../adr/0116-executable-extension-runtime.md#owner-decision-2026-12-27)). The first bounded set of capabilities goes through the existing registry. No exception for `unsafe` or licences is granted, and each platform needs its own approval before product builds run such code. Work: EM-016B (host program, limits, hostile suite), EM-016C (containment by the system, representative extensions, independent review), EM-017 (manager) and EM-018 (checkpoint).

## EM-016B: host program for modules {#em-016b}

2026-12-28. **Experimental, in no product build.** `ide-core` has it behind the feature `extension-modules`. `release_features.py` refuses that feature, the two crates, the program and `wasmi` in every product build.

| Part | Where | What it does |
|---|---|---|
| Messages | `crates/ide-extension-channel` | Framed messages with a version, and the author's side. Names no runtime |
| Worker | `crates/ide-extension-worker` | Starts the program at the first call, checks the module's digest, enforces the limits, ends it |
| Program | `apps/extension-host` | Runs one module in Wasmi. Opens no file. Own workspace and lockfile |
| Core | `extension_modules.rs` | Turns each request into a registered capability, with the extension as the caller |

**What an extension can ask for:** a file or open document, the list of projects and files, outline and symbols, a proposal, and a line in its record. All go through the existing registry.

- The content of a file also needs the folder's sharing permission and obeys the ignore rules, as for other callers.
- An outline comes from the language server, so it needs one that offers it.
- A proposal waits for the person. The refactoring here gave extensions and agents one path, which checks the permission for every file the proposal touches.
- Withdrawing a permission, losing trust or turning the extension off ends it and drops late answers.

### Checks {#em-016b-checks}

| Check | Result |
|---|---|
| Hostile suite against the real program, Linux VM | 18 of 18 passed: loops, memory, floods, a partner that does not read, a wrong version, an exchanged file |
| Core: permissions, sharing rules, proposals, late answers | 7 of 7 passed |
| Clippy for Linux, Windows and macOS targets of the program | Clean |
| Licences and advisories of its lockfile | `cargo deny` passes, no exception added |
| `unsafe` in Sorite's own code | None (`forbid`) |
| Windows and macOS | The suite passed on both, and on Linux, in extended run [52316938744](https://github.com/rowan-smith/Sorite/actions/runs/52316938744) on `c87fe33b` |

### What it costs {#em-016b-cost}

Linux VM (4 CPUs), release build, `what_it_costs` in `tests/hostile.rs`. Advisory. Two builds of the same test extension:

| | 297 KB, stripped | 3.2 MB, with debug information |
|---|---|---|
| First call with the start, median and p95 of 30 | 5.3 and 5.5 ms | 12.5 and 14.3 ms |
| Small call, median and p95 of 200 | 0.10 and 0.12 ms | 0.10 and 0.12 ms |
| 64 KiB there and back | 1.3 and 1.3 ms | 1.3 and 1.3 ms |
| One active, proportional memory | 2.9 MiB | 6.8 MiB |
| Eight active | 11.4 MiB | 42.4 MiB |

The program is 2.0 MB stripped. The eight were copies of the same extension with little state. Real and different ones are measured in EM-016C.

### What is still missing {#em-016b-open}

- **The second layer** and **the independent security review**: done for Linux in [EM-016C](#em-016c).
- **The manifest names no module.** The core is told the file and its digest. Done in [EM-017](#em-017).
- **The approval for each platform** (EM-018).

### Sorite used on itself {#em-016b-dogfood}

Session 40 through the command line client, on a copy of this checkout: does every proposal pass the check of permissions? 6 calls, 2 refused, 0.8 s of waiting, 3 KiB of answers. No tokens are visible to this session, so none are given.

- *Helped.* Two text searches showed that the check has two callers only, the public entry point and the extensions, and who uses the entry point.
- *Did not help.* The search says that it stopped at its byte limit and left out six large files. A narrower search was refused, because it takes no folder. So "only two callers" was confirmed with `grep`, not by Sorite.
- *Refused.* References need the file to be opened for analysis first. The answer says so.

## EM-016C: containment by the system, and review {#em-016c}

2026-12-29. **Still experimental, in no product build.** On Linux the system now holds the program as well. On Windows and macOS it does not, and Sorite starts no extension there.

### The second layer on Linux {#em-016c-linux}

The program gives up its rights before it reads the first byte of an extension (`apps/extension-host/src/confine.rs`). No `unsafe`: `landlock` and `seccompiler` offer safe interfaces.

| What | How |
|---|---|
| Files | Landlock with no rule, so none. Linux 5.13 or later |
| Everything else | seccomp with a list of 29 calls: its pipes, memory, waiting, the time, chance, ending. Any other call ends the process |
| Its pipes only | Reading is allowed on input, writing on output and errors. A file that whoever started Sorite left open cannot be used |
| Memory | Private, never code, where the kernel puts it. At most 512 MiB in all; Sorite ends it earlier, at 192 MiB |
| A copy when it is ended | None, neither as a file nor to a crash collector |
| Surroundings | No variables |

**If the kernel cannot do it, no extension starts.** The program says so before it reads one, and Sorite also refuses a program that says it is not held.

### Tried without the first layer {#em-016c-alone}

`apps/extension-host/tests/second_layer.rs` runs machine code in place of the interpreter. Each attempt works without the layer and fails with it.

| Attempt | Result |
|---|---|
| Read, write, delete or look at a file; list a folder; read a file left open; read its own memory map | Refused |
| Start a program, a thread; trace or signal another process | Refused |
| Connect, send a datagram, open a local socket | Refused |
| Turn memory into code, change its limits or folder | Refused |
| The same with Landlock alone, for files and programs | Refused |
| Compute with 100 MiB, wait, read the time, use its pipes | Works |

The test also reads the list of calls as the kernel would, and compares it number by number with the expected one. That covers the 32-bit and x32 ways into the kernel and arguments that safe code cannot use. Kernels before 6.18 and ARM were **not** tried.

### Independent review {#em-016c-review}

The code was reviewed by two separate reviewing agents, neither of which had written it. Both attacked the built program. The second looked at the corrections of the first. **They are AI agents, not an outside person**; whether that is enough before third-party code runs is the owner's decision at EM-018. Nothing critical or high was found.

| Finding | Severity | Correction |
|---|---|---|
| Endless lines about faults kept one core of Sorite busy, and no limit saw it | Medium | Read as bytes, 1 MiB for each run, then ended |
| Memory was only sampled: 1 GiB could be held after a break-out, and nothing looked while a question was open | Medium | A hard limit, no shared memory, looked at all the time; unknown use ends it |
| A file left open by Sorite's starter could be read after a break-out | Medium | Calls are bound to the three pipes |
| Text of an extension reached failures with control characters | Medium | Made plain and shortened where it enters |
| Its words stood in the record as if Sorite had said them | Medium once shown | Sorite's sentence and the extension's words are separate everywhere |
| Tables of memory pages counted nowhere: 507 MiB with 2 MiB visible | Low to medium | Counted with its memory |
| Variables, with a proxy's password | Low | None are passed |
| A proposal was read before its permission and rate were asked | Low | Asked first |
| A pipe in place of its file blocked a place for ever | Low | Opened without waiting, checked, place taken afterwards |
| A long path was not counted in untaken answers | Low | Counted; 16 MiB for all |
| A limit of zero still handed the memory to a crash collector | Low | Tried here: with one byte the kernel does not |
| Tests did not notice some broken protections | Low | The exact list, and a test for each row above |

**Assumed, not checked:** nobody but the person can write to Sorite's installation, because the program itself has no digest that is compared. The interpreter's own code was not reviewed.

### Ordinary extensions {#em-016c-kinds}

Three extensions of ordinary kinds, in `apps/extension-host/samples`, with libraries of others in them. The same code runs outside as machine code, and a test compares the answers. Linux VM, release build, 100 calls each, `what_ordinary_ones_cost`. Advisory.

| Kind | Work | First call | Later, median and p95 | Machine code |
|---|---|---|---|---|
| Answers events | Notes in a saved file of 17 KiB | 6.0 ms | 0.8 and 0.8 ms | 0.04 ms, 21 times faster |
| Language tool | Reads, sorts and writes a 10 KiB TOML file | 11.5 ms | 2.9 and 2.9 ms | 0.23 ms, 13 times |
| Conversion | 123 KiB of Markdown to HTML | 20.5 ms | 10.2 and 10.4 ms | 0.54 ms, 19 times |

- **All three active:** 8.2 MiB.
- **What the second layer costs:** nothing measurable. First call 5.7 ms before and after for the test extension, a small call 0.10 ms.
- **Wasmtime is not worth another look now.** What people would wait for stays near 10 ms for a large page. A tool that needs 100 ms of machine code for each call would take about 2 s here, and nothing of that kind exists. That would be the reason to look again.

### What Windows and macOS need {#em-016c-other}

**No third-party code runs there.** The [plan](extension-runtime-plan.md#containment-requests) holds both requests: an `unsafe` exception for Windows, a signed program for macOS. **Neither is asked for yet**; they belong to the decision at EM-018.

### Checks {#em-016c-checks}

| Check | Result |
|---|---|
| Hostile suite against the real program, Linux VM | 24 of 24 passed |
| Second layer without the first | 17 refused, 4 work, 2 kernels without it start nothing |
| Core: permissions, sharing, proposals, a program that is not held | 9 of 9 passed, and 2 for sizes |
| Clippy of the program for Linux, Windows and macOS | Clean |
| Licences and advisories of its lockfile | `cargo deny` passes, no exception added |
| Windows and macOS runners | Passed, extended run [52432150348](https://github.com/rowan-smith/Sorite/actions/runs/52432150348) on `70be9824` |
| Linux runner (extended run 52432150348) | 23 of 24. The runner's own launcher had left two pipes open, every program below it inherited them, and the test took them for Sorite's. Shown again here with a pipe left open on purpose: the old test fails, the corrected one tells what Sorite gives from what it was itself started with |

What whoever starts Sorite leaves open therefore stays open in an extension's process too. It is of no use there: a call that names it ends the process (the test "read a file that was left open"). Closing it as well needs the registered call of [E-07](../development/unsafe-exceptions.md), approved for the agent supervisor only; a request to use it here goes with the other requests of P4H-013.

### Sorite used on itself {#em-016c-dogfood}

Session 43 through the command line client, on a copy of this checkout: is an extension's text shown to a person or a model anywhere yet? 4 calls, none refused, 0.9 s of waiting, 1 KiB of answers. No tokens are visible to this session.

- *Helped.* Nothing outside the core and its tests asks for an answer or a record. So the rules for showing them could go to EM-017 and need no correction now. The folder made each answer complete, apart from one large file it named.
- *Did not work at first.* The client did not start with a build of Sorite that lacks the bridge, and said only that Sorite had exited.

## EM-017: extensions with code in the manager {#em-017}

2026-12-29. Experimental, behind the feature `extension-modules`; `release_features.py` still refuses it in all three products. No new process, permission, dependency or `unsafe`.

- **The manifest names its code** (format 7): a WebAssembly module beside it, with its SHA-256. An extension with code is *Incompatible* as a whole where none can run, and one built into Sorite cannot have any this way.
- **Turning it off is real.** Its calls and questions are dropped at once, its process ends, and the manager says *stopping* until the process and its thread are gone. Until then it cannot be turned on again. Removing and replacing it go the same way.
- **What it uses is its own.** The process is listed as the extension's in the Resources window and on the details page, with memory, processor time, starts and calls.
- **Failures** are in its history, in Sorite's words. After too many it stays off, says why, and goes on only when the person turns it off and on.
- **A command can call it** (`action = { call = "name" }`). It is told the active file's path and line where it may know them, never the text. The answer goes to the Output view, below a line that says whose words follow.
- **The person is told** in the installation review and in the permission prompt that it has code of its own which Sorite did not check.
- **A manifest lowers limits and never raises them.** The plan had allowed up to 256 MiB; the Linux limit for the whole process is sized for 128, so more is not offered.

Details: [code of an extension](../architecture/platform/extension-platform.md#code).

### Checks {#em-017-checks}

| Requirement | Evidence |
|---|---|
| A disabled extension holds no memory in the runtime | `turned_off_it_is_gone` (core); `turned_off_in_the_middle_of_anything_it_is_gone` (real program): 7 hostile behaviours, 3 moments each, the process no longer exists in the system |
| Memory and processor time of each extension | `the_manager_shows_what_it_does`; the figures come from the existing monitor |
| Calls in flight are cancelled | `losing_a_permission_ends_it`, `turned_off_it_is_gone` |
| Faults and the restart policy are shown | `what_cannot_start_stays_off`, `words_of_an_extension_stay_apart_from_sorites` |
| Its words are never taken for Sorite's | `a_command_calls_its_code_and_shows_its_words` |
| A secret file's name is not told | The same test, with `.env` active |
| Only the installed file runs | `code_is_named_exactly_and_needs_a_sorite_that_runs_it`, `without_a_program_or_code_there_is_nothing` |

Linux VM: 15 of 15 core tests, 25 of 25 in the hostile suite. Extended run [52488421433](https://github.com/rowan-smith/Sorite/actions/runs/52488421433) on `b5b01626` passed them on Linux and Windows, the hostile suite included. macOS had no machine in that run and passed them in run [52505149275](https://github.com/rowan-smith/Sorite/actions/runs/52505149275) on `f0b850f7`.

**Not done, on purpose:** nothing opens a path from an answer, and the person cannot cancel one call by itself (a call ends after 5 s at the latest). No screenshot, because no product build shows any of it.

### Sorite used on itself {#em-017-dogfood}

Session 47 through the command line client, on a copy of this checkout: who sets the state *stopping*, and who reads an extension's answers? 11 calls, 1 refused, 130 s of waiting, 22 KiB of answers. No tokens are visible to this session.

- *Helped.* Only turning off sets *stopping*; withdrawing a permission does not. The draft of the documentation had claimed both and was corrected.
- *Did not help.* The references of one function took 115 s until rust-analyzer had read the project. A text search would have answered the same in 0.3 s.

## EM-018: final review of extension management {#em-018}

Reported 2026-12-29. **This is a stop for the owner.** Nothing here switches anything on.

### What there is {#em-018-state}

| Part | State |
|---|---|
| Stages A to C: one manager for built-in and installed extensions, scopes, profiles, diagnostics | Accepted earlier, in the product |
| Stage D: extensions with code of their own | Built and tested, in no product build |

| Condition set for code of extensions | Linux | Windows | macOS |
|---|---|---|---|
| The interpreter gives no way out | [Hostile suite](#em-016b) passed | The same suite passed | The same suite passed |
| The system holds the process as well | [Yes](#em-016c-linux), tried without the first layer | **No.** Needs an `unsafe` exception | **No.** Needs a signed program |
| Limits, ending, use shown for each extension | [Yes](#em-017) | [Yes, on a CI runner](#em-018-ci) | [Yes, on a CI runner](#em-018-ci) |
| Independent review | [Yes, by an AI reviewer](#em-016c-review), before EM-017 | Not of a second layer, there is none | As Windows |
| May run there | Only when the owner says so | No | No |

### Not covered {#em-018-open}

- **No person outside this project has reviewed it.** The reviewers were AI models. What EM-017 added was not reviewed independently.
- The code of the interpreter itself was not reviewed.
- No outside extension with code exists, and there is no published kit for writing one.
- Sorite does not check who published an extension. Its checksum only shows that the file is the one that was installed.

### Asked of the owner {#em-018-owner}

**Answered on 2026-12-31: Stage D is accepted as built and tried out, and extensions with code stay off in every product build.** Building the containment for Windows and macOS is put off; the requirement stays.

#### Before it is switched on anywhere {#em-018-gates}

| # | Required | State |
|---|---|---|
| 1 | A qualified person outside the project reviews the host program, the containment, the sending of requests to capabilities, and the messages between the processes | Missing |
| 2 | The same for the lifecycle and the limits of [EM-017](#em-017) | Missing |
| 3 | Containment by the operating system, verified on the system in question | Linux: verified on a virtual machine. Windows, macOS: not built |
| 4 | Documents about the kit for writing extensions and what its versions promise | Missing |
| 5 | A review of who published a package, whether it is unchanged, where it came from and how it is distributed | Missing; assessed in P4H-015 |
| 6 | The owner's approval for each operating system | Missing |

Nothing else was approved: no exception for `unsafe` code, no signing, no execution in product builds. The experiment and the tests with hostile extensions stay in CI.

As it was asked:

1. **Is Stage D accepted as built, off everywhere?** Recommended.
2. **Are AI reviewers enough before code runs on Linux in a product build?** Recommended: no. A person who knows sandboxes should look at the host program (`apps/extension-host`) first.
3. **Work on the second layer for Windows and macOS?** Recommended: not now. Nothing waits for it.

### Runners {#em-018-ci}

Extended run [52488421433](https://github.com/rowan-smith/Sorite/actions/runs/52488421433) on `b5b01626`: every job that ran passed, on Linux and Windows all tests and all real toolchains among them. Five macOS jobs were cancelled because GitHub had no machine for them, among them the Rust tests and the extension host. They count as not verified.

Extended run [52505149275](https://github.com/rowan-smith/Sorite/actions/runs/52505149275) on `f0b850f7`, which has the same extension code: **the extension host with its hostile extensions passed on Linux, Windows and macOS**, and so did the Rust tests on all three. The run is red because three macOS jobs that have nothing to do with extensions got no machine.
