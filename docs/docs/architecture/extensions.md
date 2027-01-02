---
title: Extensions
---

# Extensions

Extensions contribute through a versioned manifest, `extension.toml`. Every format is **declarative**: the manifest adds data the IDE interprets (themes, language mappings, decoration rules, commands with built-in actions, settings) and names trusted providers compiled into the IDE. No extension code runs. Bundled extensions in `extensions/` use exactly the same format and validation as user extensions.

Format 5 (EM-002, [ADR 0070](../adr/0070-extension-metadata-classification-and-discovery.md)) is current. It adds discovery metadata to format 4: authors, categories, tags, an SPDX licence, links and supported platforms. Format 4 (PF-013) reserved what later tiers need (the host range, where logic runs, permissions with reasons, activation events, dependency ranges, conflicts, resource limits) and added richer settings. Formats 1 to 4 keep loading. The format is experimental until P4-035: there is no stability promise yet.

## Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Installed: manifest read
  Installed --> Failed: invalid, incompatible, clash, conflict, requirement missing
  Installed --> Disabled: user or profile
  Installed --> Installed: waiting for consent
  Installed --> Resolved: checks pass
  Resolved --> Inactive: languages, commands, settings, themes listed
  Inactive --> Activating: activation event
  Activating --> Active: decorations and capability bindings registered
  Active --> Deactivating: disabled, consent withdrawn, requirement lost
  Deactivating --> Disabled
  Deactivating --> Failed
  Deactivating --> Installed
```

Every move goes through one typed transition table (`ide_extensions::Lifecycle`), which refuses moves the model does not allow.

- **Discovery**: bundled manifests, then `<config>/extensions/*/extension.toml`. Extensions are **never** loaded from the opened folder.
- **Resolution** runs before anything is listed: the manifest, the host API range, the id, consent, `conflicts`, then `requires` (in range, acyclic, at most 8 deep). A failure leaves the extension with a reason and nothing registered.
- **Activation**: an inactive extension is listed (its languages, commands, settings and themes are known) so that its events can fire. Its language provider bindings (each language's `providers` and capabilities with a `sorite.language.*` contract) are **detection data** (EM-007): they name compiled-in providers that start nothing until first used, so they are registered while it is inactive and file types, highlighting and project discovery work exactly as before. An event registers its behaviour (decorations, adapters and other capability bindings) and activates what it requires first; when it registers none, the registries are not rebuilt. Activation runs on opening a document, a change of folders, a project discovery report, invoking its command or asking for a view's data, never while typing.
- **No cycles**: events are evaluated by the core from detection data, never by another extension's activation. An extension woken by the consequence of its own activation, directly or through `requires`, is refused and reported.
- **Deactivation**: disabling an extension, withdrawing its permissions or losing a requirement removes everything it registered and tells frontends (`Extensions` and registry invalidations).
- **Enablement**: **View → Extensions…** toggles extensions; the choice is saved in `settings.toml` and takes effect immediately. Disabling a language moves its open files to plain text (or another language) and stops its language service.
- **Contributions** are exposed with qualified ids such as `sorite.todo-highlights/insert-todo`.

## Identity, permissions and consent

Grants attach to an **installation** the host identified, never to the `publisher.name` a manifest declares.

| Case | Result |
|---|---|
| A folder seen for the first time | A new installation (`local-<n>`) with no grants. Recorded in `<config>/extension-installs.toml` with its location and content digest |
| The same folder with new content | The same installation; permissions it did not ask for before (a new program to start included) need consent again |
| The same name in another folder | Another installation, with no grants |
| Two folders declaring the same id | A clash: neither is enabled until the user removes one |
| A folder declaring a `sorite.*` id | Refused: that namespace belongs to built-in extensions, which are trusted and never ask |
| A manifest that fails validation after an update | Disabled with its grants kept but unused |

Turning on an extension that asks for permissions shows them, with the manifest's reasons, in the frontend's **native** prompt; the WebView page cannot grant anything. Grants are stored in `<config>/extension-grants.toml` per installation and workspace (the saved workspace file, else the first folder), so another workspace asks again. Each permission maps onto one access class of the core's single access check ([permissions table](./platform/extension-platform.md#permissions)); an extension caller is allowed exactly what was granted, and the folder must still allow it (workspace trust).

:::note
Tier 0 extensions run no code, so today a grant only decides whether the extension is enabled. The access check already applies grants to any `Caller::Extension`, so executable tiers start from the same records.
:::

## Manifest reference {#manifest-reference}

```toml
manifest_version = 5                # required: 1 to 7
id = "example.todo"                 # required, publisher.name
name = "TODO tools"                 # required
version = "1.0.0"                   # required, semver
description = "…"                   # optional
publisher = "example"               # optional, display only
categories = ["editor", "productivity"]  # format 5: up to 4 known ids
tags = ["todo", "markers"]          # format 5: up to 16, a-z 0-9 -
license = "MIT OR Apache-2.0"       # format 5: SPDX expression
repository = "https://example.org/todo"  # format 5: https, shown, never fetched
homepage = "https://example.org"    # format 5
requires = ["example.base", { id = "example.lib", version = "^2" }]
conflicts = ["other.todo"]          # cannot be enabled together
permissions = [
  { name = "vcs.read", reason = "Shows who wrote each TODO" },
]
activation = ["onLanguage:rust", "onWorkspaceContains:Cargo.toml"]

[[authors]]                         # format 5: up to 16, names only
name = "Example Ltd"
kind = "organisation"               # person (default) | organisation
url = "https://example.org"

[compatibility]                     # format 5
platforms = ["linux", "macos"]      # omit for all; elsewhere: Incompatible

[host]
api = "^0.1"                        # required: semver range of the extension API (0.1.0)
runs_on = "ui"                      # ui | workspace (with a remote workspace)

[code]                              # format 7, experimental: no released Sorite runs any
kind = "module"                     # a WebAssembly module that answers calls
file = "todo.wasm"                  # beside this manifest
sha256 = "…"                        # of that file, 64 lower-case hexadecimal digits

[limits]                            # requested; the host lowers them to its maximum
memory_mib = 128                    # host maximum 512
call_timeout_ms = 2000              # host maximum 30 000

[[contributes.decorations]]         # pattern decorations on visible lines
id = "markers"
pattern = "\\b(TODO|FIXME)\\b"     # Rust regex syntax: linear time, no backtracking
style = "warning"                   # info | warning | error | highlight
languages = ["*"]                   # language ids or "*"

[[contributes.commands]]            # appear in the command palette
id = "insert-todo"
title = "Insert TODO Comment"
action = { insert_text = "// TODO: " }        # or { set_editor_theme = "light" }, { call = "count" } or { insert_comment = "TODO: " }, which writes it as the language does (format 7)
description = "Insert a TODO marker"
category = "Edit"
icon = "edit"
key = "Ctrl+Alt+T"                  # default; built-ins and the user's keymap win
when = ["editor"]                   # workspace, trusted, editor, selection, explorerFile, explorerFolder
menus = ["palette", "editorContext"] # palette, mainMenu, toolbar, editorContext, explorerContext, tabContext

[[contributes.capabilities]]        # bind a compiled-in provider to a contract
contract = "sorite.language.tasks"
version = 3
provider = "sorite.rust/cargo"
languages = ["rust"]

[[contributes.themes]]              # editor colours over the built-in light/dark base
id = "paper"
label = "Paper"
kind = "light"
editor = { background = "#fffff8", selection = "#3366ff40" }
syntax = { keyword = "#7a3e9d", comment = "#8a8a8a" }

[[contributes.languages]]           # map files to a language, optionally a built-in grammar
id = "mylang"
name = "MyLang"
extensions = ["myl"]
grammar = "javascript"
provider_contract = 1
providers = { project = "sorite.rust/project" }
icon = { badge = "ML", tone = "teal" }  # file-type icon (format 4)
classify = [                            # roles for appearance (format 4)
  { name = "MyLang.toml", role = "build-manifest" },
  { suffix = "_test.myl", role = "test" },
  { folder = "migrations", role = "migration" },
]

[[contributes.settings]]            # typed settings with bounded defaults
id = "mode"
title = "Mode"
description = "How markers are found"
scope = "workspace"                 # user | workspace | language
value = { enum = { default = "fast", values = ["fast", "exact"], labels = ["Fast", "Exact"] } }
# or bool / integer (min, max) / string (max_length) / list (max_items, max_length)

[[contributes.setting_groups]]      # format 5: titled, ordered groups
id = "guides"
title = "Guides"
order = 1

[[contributes.settings]]
id = "opacity"
title = "Band opacity"
group = "guides"                    # format 5
order = 2                           # format 5: within the group
scopes = ["workspace", "language"]  # format 5: instead of `scope`
visible_when = { setting = "mode", equals = "exact" }  # format 5: one equality
value = { integer = { default = 40, min = 10, max = 100, step = 10, slider = true } }
# format 5 also: list { ..., reorderable = true }, colour { default = "#rrggbb" },
# colour_sequence { default = [2 to 12 colours] }, and colour or colour_sequence
# with `role` bound to appearance roles the extension owns (user scope only)
```

| Field | Rules |
|---|---|
| `activation` | `onStartup` (declarative only), `onLanguage:<id>`, `onCommand:<own command>`, `onView:<qualified view id>`, `onWorkspaceContains:<relative path>` (up to 4 segments; `*` only in the last, matched against one folder's names). `onProject:<kind>` (project discovery reported a project of that language id), `onServiceKind:<id>` (a connection to that service answered; the service by its full id or by the part after the `/`). Each contributed language and command is also an implicit event. Without `onStartup` nothing activates at start-up |
| `permissions` | Names from the [permissions table](./platform/extension-platform.md#permissions): `workspace.read`, `process.launch:<tool>`, `network:<host>`, … Each needs a reason of 1 to 200 bytes. `ui.customView` is reserved |
| `requires` | Up to 16; a plain id, or `{ id, version }` with a semver range |
| Language `icon` | `badge`: 1 to 3 visible characters (no spaces, control or invisible characters), such as `RS`, `C#`, `M↓`. `tone`: `green`, `blue`, `yellow`, `orange`, `purple`, `red`, `teal` or `muted`, a role the theme colours, never a colour. Read as `LanguageDefinition::icon` (`ide.languages().detect(path).icon`); without one, frontends draw a generic icon. Supporting formats (JSON, YAML, TOML, Markdown, Git files) have built-in icons |
| Settings | Integer ranges must hold the default and a `step` must fit them; enumerations have 1 to 64 distinct values with optional labels; lists bound items and length; colours are `#rrggbb` or `#rrggbbaa`, sequences 2 to 12. Groups must exist, `visible_when` names another setting of the extension with a value of its type, role-bound colours bind only roles the extension owns and are user scope. Text settings that name credentials are refused. Values, scopes, reset and the settings view: [extension settings](./platform/extension-management.md#extension-settings) |

Formats 1 to 3 are upgraded in memory: `engine` becomes `host.api`, no permissions, `onStartup` activation (how they behaved before). Using a field in a format older than the one that introduced it is an error, and formats 4 and 5 refuse `engine`. Formats 1 to 4 have no discovery metadata; EM-003 derives their categories from what they contribute.

### Discovery metadata and trust (format 5)

| Field | Rule |
|---|---|
| `authors` | Up to 16; `name` 1 to 128 bytes with no `@` (no e-mail addresses); `kind` `person` or `organisation`; optional https `url` |
| `categories` | Up to 4 of `languages`, `services`, `api`, `version-control`, `themes`, `icon-packs`, `databases`, `frameworks`, `build-tools`, `debuggers`, `testing`, `code-quality`, `formatters`, `ai`, `remote-development`, `productivity`, `keymaps`, `editor`, `other`. An unknown id is a warning and is ignored |
| `tags` | Up to 16, 1 to 32 bytes of `a-z`, `0-9` and `-`; duplicates dropped |
| `license` | An SPDX expression up to 128 bytes, checked against the SPDX licence list with the `spdx` crate; `NOASSERTION` and `LicenseRef-…` are allowed |
| `repository`, `homepage` | `https://` links up to 512 printable ASCII bytes, with a host and no user name. Shown, never fetched |
| `[compatibility] platforms` | One or more of `linux`, `macos`, `windows`. On any other platform the extension is Incompatible, with the reason |

None of this is a trust signal. Sorite derives trust itself (`ExtensionRecord::trust`). **Bundled** means compiled into this build. **Official** means bundled, or (once a trust anchor exists) published by Sorite. **Third party** means everything else, whatever the manifest says. **Verified** needs signing, which is deferred, so nothing is verified. A user extension cannot claim a `sorite.*` id, and a manifest has no field for trust or origin. Each user installation also records when it was first seen and when its content last changed (`InstallRecord::first_seen`, `last_changed`).

Unknown fields are rejected, so a manifest written for a future runtime (for example with `[runtime]` or a `main` entry point) cannot load with weaker semantics, and nothing in a manifest can claim an origin. Limits: 256 KiB per manifest, 16 levels of nesting, 64 contributions per kind, 32 permissions and activation events, 512-byte patterns (which may not match empty text), 4 KiB strings. Theme keys are listed in [themes and decorations](./theming.md).

### Validation and the schema

`ide_extensions::validate(text)` returns **every** problem with its key path, line and column. Authors run it with `sorite --check-extension <folder or package>`, which also checks what a package may hold ([authoring guide](../guides/extension-authoring.md)). The editor also checks `extension.toml` against the bundled JSON Schema `sorite-extension` (completion and hover included).

### Packages

A package ([ADR 0113](../adr/0113-local-extension-packages.md)) is a ZIP file with the extension's files and a listing of their sizes and SHA-256 digests. `ide_extensions::package` reads, checks and builds packages and changes files; `Ide::check_extension_package`, `install_extension_package` and `remove_extension` run it for the person.

```mermaid
sequenceDiagram
  participant P as Person
  participant F as Frontend (native prompt)
  participant C as Core (session thread)
  participant W as Worker
  P->>F: Choose a package
  F->>C: check_extension_package
  C->>W: Read and check, nothing written
  W-->>C: Contents, digest
  C-->>F: Review: adds, asks for, needs, replaces
  P->>F: Install
  F->>C: install_extension_package
  C->>C: Disable contract on the old version, wait for its work to end
  C->>W: Read again (same digest), write beside, rename in
  W-->>C: Installed; old files deleted or kept
  C->>C: New installation, no permissions; contributions register
```

| Rule | Detail |
|---|---|
| Bounds | 16 MiB a package and its content, 4 MiB a file, 2,560 files (raised from 512 for icon packs), a listing of 1 MiB, 8 folders deep; sizes in headers are not trusted |
| Names | Portable ASCII only; no parent folders, hidden files, device names, streams, or names that differ only in case. Links are refused |
| Identity | Another package is a new installation without permissions, whatever id it declares. The identical package keeps them. Removing forgets them |
| Failure | Before the files change, nothing is lost and the old version is turned on again. After a crash the next start puts back the old files or keeps the new ones |
| Kept | A folder that is not exactly what its package held is moved to `<config>/removed-extensions`, never deleted; a linked folder loses only the link |
| One at a time | One package per session, and a lock file in `<config>/extension-work` between sessions |

### Providers

A language may name one provider per role: `project`, `toolchain`, `semantic`, `tasks`, `debug`, `prediction`, `ai_context`, through `providers` (format 2) or capability bindings (format 3 and later). Values are qualified ids of **providers compiled into the IDE**. A manifest cannot name a script or library, and names a program only as a declared adapter's tool (below). An unknown id, a provider that does not offer that role, or a newer contract skips that language with a warning; the rest of the extension and other extensions still load. See [language capabilities](./languages.md#providers).

### Declared adapters

A format 4 manifest may declare a language server or debug adapter **the user installed**, speaking the protocol Sorite already implements (Tier 1, PF-014). It is data: no code from the extension runs.

```toml
permissions = [
  { name = "process.languageServer", reason = "Runs gopls, which you installed" },
  { name = "process.debugAdapter", reason = "Runs Delve's debug adapter" },
]

[[contributes.adapters]]
id = "gopls"
kind = "language-server"          # or "debug-adapter"
languages = ["go"]                # languages this extension contributes
tool = "gopls"                    # a tool name, never a path
args = ["serve"]                  # passed as written; {root} and {data} are replaced
initialization_options = { staticcheck = true }   # data, at most 16 KiB

[[contributes.adapters]]
id = "delve"
kind = "debug-adapter"
languages = ["go"]
tool = "dlv-dap"
adapter_type = "go"               # the adapterID
launch = { program = "{program}", cwd = "{cwd}" }   # data; only these variables
```

```mermaid
sequenceDiagram
  participant U as User
  participant H as Frontend host (native prompt)
  participant C as Core
  U->>H: Turn the extension on
  C->>C: Resolve each tool (override, else PATH); refuse workspace or extension folders
  H->>U: Permissions, reasons, resolved programs, arguments, "full privileges, not sandboxed"
  U->>H: Allow
  H->>C: Grant, with the key of what was shown
  C->>C: Record program path, identity and launch digest with the grant
  Note over C: Later, before every start and restart
  C->>C: Same path, identity and launch? Root trusted? Else withdraw the grant and ask again
```

| Rule | Detail |
|---|---|
| Program | Found by the toolchain service: the user's override for the tool (settings or Development Environment), else the launch `PATH` (absolute entries only). A program inside an open workspace folder or inside the extension's own folder is refused. A missing tool is reported with how to fix it |
| Arguments | A list of at most 32, 512 bytes each, no NUL. No shell: `$(…)`, `;` and `|` reach the program as text. Only `{root}` (the server's folder) and `{data}` (a private folder under the user's configuration) are replaced; any other `{name}` is an error |
| Options | `initialization_options` (language servers) and `launch` (debug adapters, with `{program}` and `{cwd}`) are tables of at most 16 KiB, sent as data |
| Permission | `process.languageServer` or `process.debugAdapter`, required by the manifest and granted per workspace in the native prompt, which lists each resolved program |
| Trust | The root must allow running programs, as for every language server and debugger |
| Identity | The approval records the program's path and identity (SHA-256 for programs up to 4 MiB, else size and modification time; the record says which) and a digest of the launch configuration. A difference in any of them, including the tool resolving elsewhere, withdraws the grant before the start; the supervisor re-checks the identity before each automatic restart too |
| Built-in extensions | A bundled extension is trusted, but a program the person installed is not part of it. Its adapter does nothing until the person allows it on the extension's page (**Optional Programs**), per workspace, in the same prompt. The rest of the extension works without it, and nobody is asked by themselves |
| Precedence | An adapter serves only languages its own extension contributes. Built-in languages keep their providers, and a binding to a compiled-in provider wins over an adapter for the same role |
| Labels | Results are marked "third-party, from (extension name)" in the language status and in diagnostic sources |
| Debugging | A declared debug adapter discovers a project per folder that holds files of its language and debugs single files; attaching is not supported |

:::warning
Consent and supervision are not a sandbox. An approved program runs with your full privileges, as every language server and debugger does today. The prompt says so.
:::

### Views, tabs and status items {#surfaces}

`[[contributes.views]]`, `[[contributes.tabs]]` and `[[contributes.status_items]]` (format 6) register in the core's presentation registry like the built-in ones ([shapes](./platform/interfaces.md#presentation-in-ide-core), [ADR 0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md)). `ide_extensions::surfaces` checks the data, `ide_core::extension_surfaces` registers it while the extension is active and removes it, with its open tabs, when it is not.

| Rule | How |
|---|---|
| Content is data | Text, a tree, a table, or a query the host offers. Labels are drawn as text, never as markup |
| No borrowed authority | A query is called as the extension, through the shared dispatcher and access checks. A row's command is an ordinary command with its own title, checks and prompts |
| Work only while shown | A query runs when its surface is visible, and again after a change named in `refresh_on`. Nothing polls |
| Icons | Only names of Sorite's command icons |
| Not available | Markdown and forms as content, notifications, and menus of the source control, test or debug views |

`menu_group` puts a command under a named submenu in context menus. Two extensions with the same group name share it.

### Services {#services}

`[[contributes.services]]` (format 6, at most 8 for each extension) declares a service for the [Services tool window](./platform/services.md). Data only: `ide_extensions::services` checks it, and the code that answers is compiled into Sorite and bound by the service's full id (ADR 0069). A service without such code is shown as unavailable; declaring one reaches nothing.

| Key | Meaning |
|---|---|
| `id`, `title`, `icon` | The full id is `<extension>/<id>`. Icons are names from Sorite's own set |
| `connection_kinds` | At least one: how a service is reached (`id`, `title`, up to 16 `fields`). A field has `id`, `title`, `kind` (`text`, `choice` with `values`, or `secret`), `required` and `hint`. `remote = true` marks one that leaves this computer; those are refused for now |
| `resource_kinds` | What there is (`id`, `title`, `icon`) |
| `actions` | `id`, `title`, `icon`, the `kinds` it applies to, its `classes` (`inspect`, `operate`, `destroy`, `execute`), its `placement` (`toolbar`, `context_menu`, `inline`), an optional `confirm` sentence, and `max_nodes`. `terminal = true` marks one that opens a terminal in one resource (`execute` only). `destroy` and `execute` are always asked about. `may_need` lists classes that depend on the resource; the service is then asked before the action. `fields` are filled in first, as in `run_types`. `plans = true`: the service says before each one what it would do |
| `streams` | Text of a resource that is read live (`id`, `title`, `kinds`) |
| `metrics` | What is measured (`id`, `title`, `kinds`, `unit`: `count`, `percent`, `bytes`, `bytes_per_second` or `milliseconds`) |
| `facets` | Choices that narrow the tree (`id`, `title`, `values`) |
| `filters_text` | The service filters by text itself |
| `program` | The one program the service may run: `tool` (a name the toolchain service finds), `endpoint_args` (put in front; `{endpoint}` is the address the person allowed), `refuse_env` (variables a run may not set; `PREFIX_*` works) `commands`, each with `id`, `words`, `classes` and the options to `refuse`, and `tools`: other programs with the variables (`env`) that tell them where to go, which a command names with `tool`. `signs_in = true` marks the one command that gets a password, `own_settings = true` one that reads the person's own settings. `ends_options = true` marks one that starts another program after `--`. See [programs](./platform/services.md#programs) |
| `run_types` | What a run configuration can start: `id`, `title`, `classes` and up to 32 `fields` (`id`, `title`, `kind`: `text`, `lines`, `choice`, `flag`, `path`, `number` or `files`, `values`, `required`, `hint`) |
| `sign_ins` | Places the service goes to that ask who one is: `title`, `place`, `hint`, `user` and `secret` are the words for them. See [signing in](./platform/services.md#sign-ins) |
| `files` | Files of the workspace that describe resources: `id`, `title`, `names`, `every` (names with one `*`), `with` (names read with it), `with_field` (the field that replaces those) and `fields` the person fills in. See [files](./platform/services.md#files) |
| `access_note` | One sentence, quoted when the person is asked to allow the service: what somebody with access can do |

### Schemas, run templates, references and templates {#project-data}

`[[contributes.schemas]]`, `[[contributes.run_templates]]`, `[[contributes.references]]` and `[[contributes.templates]]` (format 6) live in `ide_extensions::project_data` and `ide_core::extension_data`.

- A schema file is at most 1 MiB, inside the package, and read when a matching file is opened. The order is the person's associations, the project's, the built-in ones, then extensions. An unreadable schema is reported on the extension.
- A template becomes a run configuration only when the person saves it. It then belongs to them and stays when the extension goes. Execution permission and every check of [run configurations](./run-configurations.md) apply unchanged.
- References say which values of JSON, YAML and TOML files stand for something else. `names` point to a key of the object `to` in the same file; `paths` point to a file, looked for from the folder of the file, or from the value of a sibling (`folder`), with `index` naming what to open in a folder. `from` is a place such as `services/*/depends_on/[]`: `*` is any key, `[]` any item, `{key}` at the end the key itself. `after`, `until` and `unless` cut the value or leave it out. At most 32 rules each. A target that does not exist is not reported as a mistake.
- Templates are live templates with a `prefix`, a `body` with tab stops, and the `languages` and `files` they are for. A person's own template with the same prefix comes first.
- A language's `file_names` can end in one `*` (`Dockerfile.*`). A whole name wins over such a pattern.

### Colour themes {#colour-themes}

`[[contributes.color_themes]]` (format 6) sets editor, syntax and workbench colours over the built-in theme of its `kind` (`dark`, `light`, `high-contrast-dark`, `high-contrast-light`). Data only: the core parses the colours, the workbench checks that they can be read. See [theming](./theming.md#two-theme-layers) and the [authoring guide](../guides/extension-authoring.md#colour-themes).

### Font profiles and bundles {#typography}

`[[contributes.typography]]` (format 6) names installed font families and sizes; `[[contributes.appearance_bundles]]` (format 6) names a contribution for any of the six appearance slots. `ide_core::fonts` resolves them; see [theming](./theming.md#fonts) and the [authoring guide](../guides/extension-authoring.md#fonts-and-bundles).

### Icon packs {#icon-packs}

`[[contributes.icon_packs]]` (format 6) names a pack for one or more icon slots and its mapping file. The `[appearance]` settings choose packs by `publisher.extension/id`. `ide_core::icon_packs` reads the mapping on a worker and refuses a pack with any mistake as a whole; `ide_core::icon_images` reads, checks and draws single icons when they are first shown. Format, precedence, limits and security are in [appearance packs](./appearance-packs.md); how to write one is in the [authoring guide](../guides/extension-authoring.md#icon-packs).

### Keymaps

`[[contributes.keymaps]]` (format 4 and later; `sorite.keymap-intellij` is format 5 with category `keymaps`) names a base keymap: data only, at most 512 bindings of command id to chord. The `keymap` setting chooses one by `publisher.extension/id`. It replaces Sorite's default chord for each command it lists and takes that chord from any other command; an empty chord removes a default. Your `[keybindings]` still win. A command not registered yet (one a frontend adds later) is picked up when it registers; a chord this build cannot read is reported and skipped. If the keymap's extension is disabled or missing, Sorite's keys apply and the setting is kept for when it comes back.

```toml
[[contributes.keymaps]]
id = "intellij"
label = "IntelliJ"

[contributes.keymaps.bindings]
"language.gotoDefinition" = "Ctrl+B"
"file.save" = ""          # no key; Ctrl+S saves all instead
"file.saveAll" = "Ctrl+S"
```

One chord per command, with `Ctrl` meaning Command on macOS. Two-stroke chords and double-tap keys (IntelliJ's double Shift) cannot be written yet.

## Bundled extensions

All are format 5 unless the table says otherwise, built in (trusted, no consent) and active from start-up. Each declares categories, tags, its licence and Sorite as its author.

| Extension | Contributes |
|---|---|
| `sorite.todo-highlights` | Marks TODO/FIXME/HACK and your own words in comments, the [TODO Explorer](../guides/todo-explorer.md) window, and an "Insert TODO Comment" command. Format 7. |
| `sorite.data-tools` | The [Data Tools](../guides/data-tools.md) window: queries, conversion and comparison of JSON, YAML and TOML, tables of CSV files, made-up data, encodings, hashes and web tokens. Off until switched on. Format 5. |
| `sorite.rainbow-csv` | The CSV and TSV file types, and the [colours of their columns](../guides/csv.md), what is wrong in them, where the caret is, and steps from column to column. Off until switched on. Format 5. |
| `sorite.bookmarks-plus` | [Bookmarks](../guides/bookmarks.md) with names, groups, numbers and notes, their window and commands. The core keeps them. Off until switched on. Format 5. |
| `sorite.cron` | [Cron Studio](../guides/cron-studio.md): schedules of workflows, CronJobs, pipelines and crontabs explained in the file and in a window with their runs. `ide-cron` reads them, `ide_core::schedules` finds them. Off until switched on. Format 5. |
| `sorite.clipboard-history` | [Paste from History](../guides/clipboard-history.md): what was copied in an editor, in memory only, by `ide_core::clipboard_history`. Off until switched on. Format 5. |
| `sorite.gitignore` | [Generate .gitignore and Test Ignore Rules](../guides/gitignore.md): templates and how they are added by `ide-ignore-files`, the rest by `ide_core::ignore_files`. What is ignored is the Git extension's answer. Off until switched on. Format 5. |
| `sorite.image-inspector` | [Images in a tab](../guides/image-inspector.md): the readers and the drawing of PNG, BMP and icons in `ide-images`, an [artifact inspector](./artifact-inspection.md#images); SVG through `ide-svg` in `ide_core::image_files`. Off until switched on. Format 5. |
| `sorite.font-inspector` | [Fonts in a tab](../guides/font-inspector.md): the readers in `ide-fonts`, an [artifact inspector](./artifact-inspection.md#fonts). Text is drawn by the editor's text engine in `ide_editor_view::specimen`. Off until switched on. Format 5. |
| `sorite.architecture` | [Architecture](../guides/architecture.md): neighbours, ways, cycles, places and export of any graph in `ide-architecture`; the graphs by `ide_core::architecture_graphs`. See [Graphs](#graphs). Boundary rules are in the core and stay without it. Format 5. |
| `sorite.openapi` | [OpenAPI](../guides/openapi.md): reading, comparing, requests and mistakes of API descriptions in `ide-openapi`; the files and the window by `ide_core::api_contracts`. See [API descriptions](#api-descriptions). Off until switched on. Format 5, category `api`. |
| `sorite.json-schema` | [JSON Schema](../guides/json-schema.md): what a keyword means and what differs between two versions, in `ide-json-schema`. Reading a schema as parts, its drafts, its references and every check are those of the shared [schema engine](./supporting-files.md#schemas), samples those of Data Tools; the files and the window by `ide_core::json_schema`. Off until switched on. Format 5, category `languages`. |
| `sorite.injection` | [Dependency injection](../guides/dependency-injection.md): registrations and questions brought together in `ide-injection`; the facts by framework support, the window and the commands by `ide_core::injection`. See [Dependency injection](#dependency-injection). Off until switched on. Format 5, category `frameworks`. |
| `sorite.coverage-lens` | [Coverage Lens](../guides/coverage-lens.md): what the tests ran at each line, as a line provider in `ide-editor-decorations`. The results and the tests of each line are those of the [test explorer](./testing.md#coverage). It collects nothing itself. Off until switched on. Format 5, category `testing`. |
| `sorite.binary-explorer` | [Binary Explorer](../guides/binary-explorer.md): what a file spends its bytes on and what grew, read by `size` of `ide-artifacts-native`; the file and the window by `ide_core::binary_explorer`. See [Sizes](./artifact-inspection.md#sizes). Disassembly is that of the artifact inspector. Off until switched on. Format 5, category `build-tools`. |
| `sorite.memory-layout` | [Memory Layout](../guides/memory-layout.md): how the types of a program lie in memory, read by `layout` of `ide-artifacts-native` from debug information; the program and the window by `ide_core::memory_layout`. See [Memory layouts](./artifact-inspection.md#layouts). It stores nothing. Off until switched on. Format 5, category `debuggers`. |
| `sorite.code-health` | [Code Health](../guides/code-health.md): files that deserve attention, with their reasons. Decisions by `ide_languages::measures`, copies and the list by `ide_core::code_health`, changes by the version control provider, coverage from the recorded run ([ADR 0125](../adr/0125-code-measures.md)). It measures when asked and stores nothing. Off until switched on. Format 5, category `code-quality`. |
| `sorite.documentation` | [Documentation checks](../guides/documentation-checks.md): broken links by `structured::markdown` and comments by `doc_comments` of `ide-languages`; decision records, releases, signatures in the history and the window by `ide_core::documentation_checks`. Reading documentation stays with the preview and the viewer. It checks when asked and stores nothing. Off until switched on. Format 5, category `code-quality`. |
| `sorite.dotnet.efcore` | [Entity Framework Core](../guides/entity-framework.md): a `MigrationProvider` of the .NET module reads contexts, migrations and the model from the source and says how `dotnet ef` is called ([ADR 0127](../adr/0127-migration-providers.md), proposed); `ide_core::migrations` reads, asks, runs and makes the proposals. The diagram is drawn by `sorite.architecture`. It runs the tool only when asked and has no operation that changes a database. Off until switched on. Format 5, category `frameworks`. |
| `sorite.react` | [React components](../guides/react.md): a `ComponentReader` of the React module reads one file at a time; `ide_core::components` follows names through files, settings and packages in the scan of the framework facts ([ADR 0128](../adr/0128-components-of-a-user-interface.md), proposed). The diagram is drawn by `sorite.architecture`. It reads when asked, runs nothing and stores nothing. Off until switched on. Format 5, category `frameworks`. |
| `sorite.css-explorer` | [Style sheets](../guides/css-explorer.md): `ide_languages::stylesheets` reads one CSS, SCSS or Less file, or the names in one page or code file; `ide_core::stylesheets` joins them for the open folders in one background job. A rename is an edit proposal that is reviewed. It reads when asked, compiles and runs nothing and stores nothing. Off until switched on. Format 5, category `frameworks`. |
| `sorite.accessibility-lens` | [Accessibility](../guides/accessibility-lens.md): `ide_languages::accessibility` has the rules, over the elements that a `MarkupReader` reads (HTML, Vue and Svelte there, JSX in the JavaScript module). `ide_core::accessibility` looks at one open file at a time on a worker and puts what it finds among the problems, and at a folder when asked. Fixes and comments that allow a finding are edit proposals that are reviewed. Nothing runs and no page is opened. |
| `sorite.gherkin` | [Cucumber and Gherkin](../guides/gherkin.md): the crate `ide-lang-gherkin` reads feature files, works out the cases of examples and says which pattern fits a step. The step definitions are read by the modules of their languages, through the `StepReader` of the provider contract (3.66), so none of them knows Gherkin. `ide_core::gherkin` reads the files on a worker once a feature file is open or the window is shown, and after that only those that changed. Nothing runs, and a step is only called missing when every definition could be read |
| `sorite.localization` | [Translations](../guides/localization.md): the crate `ide-localization` (`/extensions/productivity/localization`) says from names which files belong together, reads and changes five formats, compares the languages and finds where a source asks for a key. `ide_core::localization` reads the folders on a worker once such a file is open or the window is shown, and after that only what changed. Every change is an edit proposal that is reviewed. Nothing runs and no text is sent anywhere. Off until switched on. Format 5, category `productivity`. |
| `sorite.crash-lab` | [Crash Lab](../guides/crash-lab.md): what a program was doing when it crashed, read by `crash` of `ide-artifacts-native` from core files, minidumps and the text of Rust panics; programs, source files and the window by `ide_core::crash_lab`. See [Crashes](./artifact-inspection.md#crashes). It stores nothing. Off until switched on. Format 5, category `debuggers`. |
| `sorite.hex-editor` | [Hex Editor](../guides/hex-editor.md): a file of any size as bytes. Finding, reading numbers and comparing are `ide-hex` (`/extensions/editor/hex-editor`); the file is opened, page by page, by `ide_core::hex_view`. It writes nothing. Off until switched on. Format 5, category `editor`. |
| `sorite.test-lab` | [Test Lab](../guides/test-lab.md): what recorded results say, in `ide-test-lab`; the results and the runs are those of the [test explorer](./testing.md#results), the window and the commands by `ide_core::test_lab`. It has no runner, discovery or store of its own. Off until switched on. Format 5, category `testing`. |
| `sorite.scaffolding` | [Templates of files and projects](../guides/file-templates.md): the catalogue and what a project suggests in `ide-scaffolding`, the form of a template in `ide_language_api::blueprints`. See [Templates](#templates). Off until switched on. Format 5. |
| `sorite.scratchpad` | [Scratchpads](../guides/scratchpads.md): files below `<config>/scratchpads` that save themselves, by `ide_core::scratchpads`. Off until switched on. Format 5. |
| `sorite.snapshot-testing` | [Snapshots](../guides/snapshots.md): reading the snapshot files of six test tools and what they print, in `ide-snapshots`. Finding the files, their tests and the new values, and replacing expected ones as one change, by `ide_core::snapshots`; running tests and their results are those of the Tests window. Off until switched on. Format 5, category `testing`. |
| `sorite.build-detective` | [Build reports](../guides/build-reports.md): reading Cargo's timings page and MSBuild's binary log, and comparing two of them, in `ide-build-reports`. Opening a file, and asking an ordinary build task for a report, by `ide_core::build_reports`; it stores nothing. Off until switched on. Format 5, category `build-tools`. |
| `sorite.generated-code` | [Generated code](../guides/generated-code.md): what a generated file says about itself, the lines that came from elsewhere, and the C and C++ preprocessor as a listing, in `ide-generated-code`. Finding the files and opening a macro's expansion by `ide_core::generated_code`; the language server expands, and the artifact viewer shows it. It stores nothing. Off until switched on. Format 5, category `code-quality`. |
| `sorite.smart-paste` | [Paste Special](../guides/smart-paste.md): the ways to paste a text at its place, by `ide_core::smart_paste`. Off until switched on. Format 5. |
| `sorite.solarized` | Solarized light and dark editor themes. |
| `sorite.keymap-intellij` | The IntelliJ keymap (JetBrains default keys for Windows and Linux), chosen with `keymap = "sorite.keymap-intellij/intellij"`. |
| `sorite.rust` | Rust files, highlighting, Cargo project discovery, `cargo` detection, rust-analyzer. |
| `sorite.csharp` | C# files, solution and project discovery, `dotnet` detection. |
| `sorite.python` | Python files, project discovery, interpreter choice, Pyright, tasks and debugpy plans. |
| `sorite.container-files` | Dockerfiles (checks, names, highlighting), references and templates for Compose files, Bake file names, `docker-language-server` as an optional program. |
| `sorite.java`, `sorite.javascript`, `sorite.cpp` | Their languages, projects, toolchains, servers, tasks and debuggers. |

### Source layout

Each first-party extension lives under `extensions/<category>/<name>`, with its manifest, its Rust crate (if it has code), resources and tests together ([ADR 0078](../adr/0078-extension-source-layout.md)). The category is one of the [discovery categories](#discovery-metadata-and-trust-format-5); the folder never changes an id. `crates/ide-extensions/tests/source_layout.rs` enforces the boundary over `cargo metadata`: an extension crate depends only on the shared contracts and services (`ide-contracts`, `ide-language-api`, `ide-toolchains`, `ide-process`, `ide-text`, `ide-artifacts`, and `ide-vcs` for version control), never on the core, another extension or a frontend; only `ide-languages` and `ide-core` compile them in; and every manifest under `extensions/` is bundled.

### Graphs

Projects, packages and symbols have one form of graph, `ide_contracts::graph` 1.0 ([ADR 0123](../adr/0123-graph-contract.md), proposed). Every relation says where it comes from, and the graph says what is missing.

- **The core makes it** from the project model, the dependency graphs and the open hierarchy, when a view asks. Nothing is resolved, run or fetched for it.
- **`ide-architecture` computes** on the background lanes, and stops when the question changes. The same question about the same facts is answered from what is there.
- **Nothing is kept** once no view shows a graph, and nothing runs while none does.

### API descriptions

What an API offers has one form, `ide_contracts::api` 1.0 ([ADR 0122](../adr/0122-api-contract.md), proposed), for OpenAPI documents and for endpoints that framework support finds in code.

- **`ide-openapi` computes.** It reads the form from a document, compares two of them, writes a request and an example, and finds mistakes and uses. It opens no file, and asks for each through `Files`.
- **`ide_core::api_contracts` reads the files**, on the background lanes: unsaved text first, only inside the workspace folder or in one revision, at most 8 MiB a file, 64 MiB a question and 256 files. An address is never opened.
- **No second engine.** Structure is checked by the shared schema engine with the bundled schemas, an answer by the same engine. Requests go to the HTTP client as unsaved text. Endpoints come from framework support.
- **Nothing is kept** but the description in the window, and that goes when the window closes. The checks of open documents run again only when a document changes.

### Dependency injection

Who is registered and who asks is one kind of fact for all frameworks, `ide_language_api::injection` (provider contract 3.60).

- **A framework module says it** with its other facts: `Provides`, `Asks` or `Unread`. With `InjectionRules` it also says how the framework matches: whether the last registration wins, whether a cycle or a missing registration fails, what the framework has itself. No rule of one framework is used for another.
- **`ide-injection` brings them together.** It knows no framework by name, reads no file and runs nothing.
- **No second scan.** It happens at the end of the framework scan that a person asks for, on the same thread, and the result goes with that report. Off, that step is left out, and the facts stay as before.
- **What cannot be read is said.** `Unread` names what a call may register. A question that it may answer is not called missing.
- **The diagram** is a [graph](#graphs) like the others, drawn by `sorite.architecture`.

### Templates

One form of template serves new files and new projects, those of Sorite, of other extensions and of the person: `ide_language_api::blueprints`, through the contract `sorite.project.templates` 1.2 (`TemplateProvider::blueprints`).

- **Data only.** `Blueprint::check` refuses a template that names an unknown question, spelling or condition. `Blueprint::fill` puts answers in, and nothing else: it computes, reads and runs nothing. The result passes `check_scaffold`, so every path stays below the folder on every system.
- **Suggestions are the host's.** A question names what it wants to know (`suggest = "csharp-namespace"`). `ide_scaffolding::suggest` answers from files read as text, with the evidence in words, or not at all.
- **One way to write.** `Ide::draft_from_template` makes an ordinary `EditProposal` with its preview. `Ide::create_from_draft` applies just that preview, and refuses when something changed since. A new file can go in a folder that the same proposal makes.
- **Another extension** lists its templates by registering a provider. It gets the dialogs, the questions and the checks with that, and no dependency on `ide-scaffolding`. The lists show them while Project and File Templates is on, and New Project always.
- `tools/templates/verify.py` fills every template with every answer, and builds and tests the results with the real tools.

## Code-executing extensions (proposed)

Manifests cannot run code. The direction ([ADR 0055](../adr/0055-extension-platform.md), [extension platform](./platform/extension-platform.md)) keeps tiers: declared adapters for tools the user installed, then an executable runtime that is not chosen yet ([measured prototypes](../roadmap/extension-runtime-prototypes.md), proposed [ADR 0116](../adr/0116-executable-extension-runtime.md)). A separate process gives fault isolation, **not** a security sandbox. Native dynamic libraries loaded into the IDE process are rejected (ADR 0042).
