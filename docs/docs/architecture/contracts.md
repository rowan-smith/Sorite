---
title: Capability and command contracts
---

# Capability and command contracts

Every shared service is reached through a **narrow, versioned capability contract**. A contract has a stable qualified id (`sorite.<area>.<name>`), a version, one owner that implements it and a list of consumers. Extensions bind compiled-in providers to contracts; they never run code. A contract this build does not implement is listed as **Unsupported**, with the task that will add it, so nothing silently pretends to work.

The table lives in `crates/ide-extensions/src/contracts.rs`. The WebView receives it in `hello` and each extension's bindings in the Extensions view.

```mermaid
flowchart LR
  M[extension.toml<br/>format 3 bindings] --> V{Known contract?<br/>version ≤ build?<br/>provider has role?}
  V -- no --> U[Unsupported or Incompatible:<br/>reason shown, rest of the extension loads]
  V -- yes --> R[Core registry]
  R --> C1[Language services]
  R --> C2[Command registry]
  C2 --> S[Palette, keys, toolbar,<br/>context menus]
```

## Contracts in this build

| Contract | Version | Owner | Consumers | State |
|---|---|---|---|---|
| `sorite.language.project`, `.toolchain`, `.semantic`, `.tasks`, `.debug`, `.prediction` | 3 | `ide-languages` providers | tasks, toolchains, LSP manager, debugger, prediction, Explorer | Implemented |
| `sorite.theme` | 1 | core theme | WebView theme, egui | Implemented (declarative) |
| `sorite.decorations` | 3 | core decorations subsystem | editor (both frontends draw) | Implemented: version 1 pattern rules from the manifest; version 2 compiled-in scan providers from `ide-editor-decorations` (EM-005A), with samples of colours (P4E-027), the meaning of numbers (P4E-040) and characters that are not what they seem (P4E-050); version 3 line decorations from facts of the host (P4E-048, [ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md)) |
| `sorite.commands` | 2 | core command registry | palette, menus, keys, toolbar, context menus | Implemented |
| `sorite.vcs.provider`, `.diff`, `.operations`, `.history`, `.conflicts` | 1 | version control registry | Explorer, status bar, watcher, exclusions, editor, AI | Unsupported until 006–010 ([design](./version-control.md)) |
| `sorite.semantic.advanced`, `.inspections`, `.refactor` | 1 | `ide-languages` | editor, Problems, review | Implemented (012, [ADR 0041](../adr/0041-advanced-semantic-intelligence.md)) |
| `sorite.files.format`, `.embeddedRegions`, `.schema` | 1 | core | editor, language servers, validation | Implemented (013; see [Supporting files](./supporting-files.md)) |
| `sorite.execution.suggestions` | 1 | core run configurations, from `ide-languages` projects and tasks | run profiles, execution toolbar | Implemented (018; see [Run configurations](./run-configurations.md)) |
| `sorite.artifacts` | 1 | `ide-languages` | virtual documents | Unsupported until 021 |
| `sorite.testing`, `sorite.testing.coverage` | 1 | `ide-languages` | Test explorer, decorations | Unsupported until 026/027 |
| `sorite.packages` | 1 | `ide-languages` | Dependencies view | Unsupported until 028/029 |
| `sorite.profiler` | 1 | `ide-languages` | Profiler view | Unsupported until 031 |
| `sorite.docs` | 1 | `ide-languages` | documentation viewer | Unsupported until 034 |
| `sorite.project.templates` | 1 | `ide-languages` | Welcome page | Unsupported until 035 |
| `sorite.ai.context`, `sorite.ai.tools` | 1 | `ide-languages`, core AI tools | AI context, agent | Unsupported until 036 (the built-in tools and sources are registered capabilities since PF-009; contributing them is not) |
| `sorite.language.analysisHost` | 1 | `ide-language-api` analysis host client | semantic facts, index (P4-003) | Unsupported: contract and fake host only ([ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md)) |

## Semantic facts

Every semantic answer can be expressed as a **fact**: a symbol, a relation (declares, defines, references, implements, overrides, calls, imports, tests, generates) and a target symbol or location, with its source, its confidence (authoritative, derived, approximate, textual) and the revision and generations it holds for. The types are in `ide_contracts::wire::facts`; consumers check `Fact::is_current` before using a fact and show an `IntelligenceState` (ready, partial, stale, unavailable) beside the answer. See [language capabilities](./languages.md#semantic-facts) and [ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md).

## Rules

- **Binding check.** A binding names a known contract, a version no newer than the build's and a provider that offers that role. An unknown provider or missing role skips that language with a warning; a newer version is **Incompatible**; a planned contract is **Unsupported**. The rest of the extension and other extensions still load.
- **Migration.** Format 2 `providers = { … }` entries become `sorite.language.*` bindings when loaded, so old manifests keep working unchanged.
- **Independent activation.** Each extension's bindings come and go with it. Disabling an extension stops its language services and cancels their in-flight work; other extensions are unaffected.
- **No giant trait.** Each contract maps to the provider functions it needs, nothing more. New crates (`ide-vcs`, `ide-test`, …) are created by the task that first needs them, not ahead of time ([ADR 0033](../adr/0033-capability-and-command-contracts.md)).

## Commands

The core registry describes every command: title, description, category, icon, default shortcut, contexts (`workspace`, `trusted`, `editor`, `selection`, `explorerFile`, `explorerFolder`), menus (`palette`, `mainMenu`, `toolbar`, `editorContext`, `explorerContext`, `tabContext`, `recentProjectContext`, and the subject menus `symbolContext`, `diagnosticContext`, `testContext`, `changeContext`, `stackFrameContext`, `referenceContext`), required permission and capabilities. Extensions contribute the same metadata in format 3, except subject menus. A command that runs on a subject (a test, a problem, a stack frame) names its kind and runs only through `Ide::execute_command_on` with an id the core handed out for something it can see; request data never names the subject itself ([ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-003)).

Each command has a handler kind: **native** (a core subsystem's function), **declarative** (a manifest action such as inserting text or setting the theme), **frontend** (the workbench carries it out; the core checks access and contexts first) or **endpoint** (reserved for a future executable tier; refused today). The workbench's own commands are registered in the same registry with the frontend kind, so palette, keys and menus come from one list. An id is registered once: an extension can never replace, wrap or observe a built-in command.

There is **one run path**. Palette, keys, toolbar buttons and context menus all call the same function in the page, which sends the command id and where it was invoked (selection, Explorer file or folder). The core then decides workspace, trust and editor itself, so the page cannot claim them; it refuses with a reason when a context does not hold. Built-in default shortcuts win over extension defaults; the user's keymap wins over both.

:::note
The WebView has no main menu bar yet (task 011). The editor's registry menu opens with the keyboard menu key or Shift+F10; a right-click keeps the platform menu with cut, copy and paste.
:::

## Version skew

The generated bridge contract (`contract.ts`) ends with a digest of itself. The host reports the digest it was built with in `hello`; a page built from another contract refuses to connect and says why, instead of sending arguments the host cannot read.
