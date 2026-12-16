---
title: Names and identifiers
---

# Names and identifiers

The product is **Sorite**. Its working name was **Axiom**, and some internal identifiers still use it. This page says which names are user-facing (and must say Sorite) and which are stable identifiers that stay as they are until a migration is planned.

:::info[Rule]

Text a person reads (window title, dialogs, notices, guidance, documentation, the label on AI requests) says **Sorite**. Identifiers that are stored, typed in scripts or sent to other programs keep their current spelling: renaming them would silently break existing settings, extensions or scripts.

:::

## User-facing: Sorite

Window title, UI text, tool guidance ("Sorite never installs SDKs"), the label on predicted values sent to an AI provider, the debug adapter's `clientName`, and the documentation. Historical records ([Phase 2 validation](../roadmap/phase-2-validation.md)) keep the name used at the time.

## Stable identifiers: unchanged

| Identifier | Where it is used | Why it stays |
|---|---|---|
| `axiom` binary, `axiom-desktop`, `axiom-perf` packages, Linux app id `axiom` | Command line, scripts, desktop files, CI | Renaming breaks launchers and scripts |
| Debug adapter `clientID` `axiom`, language server `clientInfo.name` `axiom` | Sent to adapters and servers | Some tools key behaviour on the client id |
| Temporary file prefix `.axiom-` | Short-lived files next to saved files | Harmless; changing it needs no migration but brings no benefit |
| Test-only variables (`AXIOM_DEBUG_REPAINT`, …) and the `AxiomApp` type | Development only | Internal |

Saved files and recovery records already use `sorite-save` and `sorite-recovery`.

## Renamed with a migration: the settings folder (038)

The settings folder is `<platform config dir>/sorite` (fallback `.sorite-config`), overridden by `SORITE_CONFIG_DIR`. `AXIOM_CONFIG_DIR` is still accepted after it. The first time Sorite starts without a `sorite` folder and an `axiom` folder exists, that folder is copied (through a temporary folder renamed at the end, keeping each file's and folder's permissions) and `migrated-from.toml` records where from and what was left out: lock files, the schema and language-server caches (rebuilt when needed), and links. The old folder is never changed, so an older build keeps working with it; the two then diverge. A folder over 256 MiB is not copied: Sorite uses the old one where it is. Secrets are in the operating system's credential store under the same profile id, so both folders see the same secrets.

## Renamed: extension, provider and AI tool ids

PF-013 moved Sorite's own extension ids (`sorite.rust`, `sorite.todo-highlights`, …), provider ids (`sorite.rust/cargo`) and AI tool ids (`sorite.read_range`, wire name `sorite__read_range__v1`) from `axiom.*` to `sorite.*`, with the migration described below. The old ids are aliases for one manifest format: settings (`disabled_extensions`, `theme`), key bindings naming a command and user manifests that name an old id keep working, and a manifest using one gets a diagnostic. `sorite.*` extension ids are reserved for built-in extensions. Manifest format 5 refuses the old ids.

## Changing an identifier later

Rename a stored identifier only with a migration: read the old name and the new one, write the new one, and keep accepting the old one for at least one release, noted in the release notes. Wire names (tool ids, client ids) can change in a release without migration, but audits and documentation that quote them must be updated together.
