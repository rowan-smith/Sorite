---
title: Application profiles
---

# Application profiles

A profile is a small set of defaults applied to the same binary and core. It is not a separate application and cannot block files: every profile opens and highlights every supported language.

| Setting | Example | Effect |
|---|---|---|
| `theme` | `builtin.dark` | Theme when the user has not chosen one. |
| `[languages] servers` | `["rust-analyzer"]`, `["*"]`, `[]` | Which language servers may start (still subject to trust). |
| `[resources]` | `idle_grace_seconds`, `max_running_services`, `max_restarts` | Language-service policy. |
| `[workspace] excluded_dirs` | `["target"]` | Extra directories hidden in the explorer. |
| `[extensions] suggest` | `["sorite.reading"]` | [Extension profiles](../reference/extension-profiles.md) suggested in every workspace. They turn nothing on. |
| `[extensions] disabled` | `["sorite.solarized"]` | Extensions off unless the user enables them. |

Built-in profiles:

- **generic** (default): all known servers allowed, 30 s idle grace, 4 services.
- **rust**: all servers allowed, 300 s grace (rust-analyzer is expensive to restart), 2 services, hides `target/`. A profile tunes defaults; it never turns a language off, so C# and Python in the same workspace still work.

Select one with `--profile rust` or `profile = "rust"` in `settings.toml`. A file in `<config>/profiles/` with the same `id` replaces a built-in; invalid files are reported and skipped.

```toml
# ~/.config/sorite/profiles/quiet.toml — editing only, no language servers
id = "quiet"
name = "Quiet"
theme = "builtin.light"

[languages]
servers = []
```

:::note

Switching profile requires a restart in the MVP. Profiles do not yet set keybindings or panel layout.

:::

## The settings catalogue

A settings dialog reads Sorite's own settings from the core's catalogue (`ide_core::settings_catalogue`, NF-R21) rather than knowing them itself. The catalogue is built from one source, the bundled `sorite-settings` schema that also validates and completes `settings.toml`. Each entry has the schema's key, description, type, bounds, values and default. The core adds a title, a category, whether a change needs a restart, and whether the dialog may edit it.

- **Scopes** are the ones that exist: the application (`settings.toml`) for every setting, and a language (`[language.<id>]`) for the editor settings a language may override.
- **Writes** (`Ide::set_setting`, `Ide::reset_setting`) are checked against the entry, saved with the atomic configuration write, and then applied. Appearance, keymap, inspection profile and continuous testing go through their owners' setters. Each write reports one `Invalidation::Settings` naming the key. A refused write changes neither the file nor the running state.
- **Map settings** (`files.associations`, `schemas.associations`) are edited one entry at a time (`Ide::setting_entries`, `Ide::set_setting_entry`, NF-R22): the glob must compile, a language association names a language id, a schema association is a bundled id, an `https://` URL or a relative path, and at most 256 entries are kept. Open documents take their language or schema again.
- **Not edited here:** extension enablement (the Extensions view), allowed download sources (an approval) and AI settings. Extension settings have their own view.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Application profiles remain session defaults. Planned composable extension recommendation profiles add language, framework, dependency, ecosystem and workflow sets without selecting a different application or overriding explicit user preferences. See the [contextual recommendation specification](./platform/extension-management.md#amendment-2026-12-23-contextual-extension-profiles-and-recommendations). P4-035 owns the shared mechanism; Phase 4E populates it. Existing profile files retain their meaning.
