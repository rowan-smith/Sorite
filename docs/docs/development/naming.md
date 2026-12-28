---
title: Names and identifiers
---

# Names and identifiers

The product is **Sorite**, and every project-owned name uses it: what a person reads, and every identifier that is stored, typed in scripts or sent to other programs.

:::info[Rule]

New names say **Sorite** (`sorite`, `sorite-*`, `sorite.*`, `SORITE_*`). Third-party names, licences, copyright notices and historical records (validation ledgers, measurement data, audits, accepted ADR text) keep the names used at the time. A CI check (`tools/ci/legacy_branding.py`) refuses the earlier working name anywhere else.

:::

## The names

| Kind | Name |
|---|---|
| Native application package and executable | `sorite-desktop`, `sorite` (`sorite.exe`); dev-build archives call it `sorite-native` |
| Preview host package and executable | `sorite-preview-host` |
| Extension host package and executable (in no product build) | `sorite-extension-host` |
| Benchmark tool | `sorite-perf` |
| WebView application | `sorite-desktop-web`, executable `sorite-web` |
| Linux application id (window class, desktop files) | `sorite` |
| Settings folder | `<platform config dir>/sorite`, without a home folder `config` in Sorite's private temporary folder, overridden by `SORITE_CONFIG_DIR` |
| Environment variables | `SORITE_*` (`SORITE_CONFIG_DIR`, `SORITE_PREVIEW_HOST`, `SORITE_DEBUG_REPAINT`, …) |
| Extension, provider and AI tool ids | `sorite.rust`, `sorite.rust/cargo`, `sorite.read_range` (wire name `sorite__read_range__v1`); `sorite.*` is reserved for built-in extensions |
| Credential store service | `dev.sorite` |
| Debug adapter `clientID` / `clientName`, language server `clientInfo.name` | `sorite` / `Sorite`, `sorite` |
| Temporary and saved-file prefixes | `.sorite-*`, `sorite-save`, `sorite-recovery`, `sorite-trx-*`, `sorite-junit-*`, `sorite-javac-*` |
| Log target | `RUST_LOG=sorite=info` |

## The 2026-12-17 hard rename

The working name was replaced everywhere at once, before the first public release, by the owner's decision of 2026-12-17 (it supersedes the earlier rule that kept stored identifiers until a migration was planned, and brings backlog P2-6 forward). There are **no compatibility aliases and no automatic migration**:

- the old extension, provider, command and tool ids are not accepted as aliases any more, in settings, key bindings or manifests;
- the old settings folder and its environment variable are not read, and nothing is copied from them;
- the old executable, package and environment variable names are gone.

Nothing is deleted either: an old settings folder stays where it is, untouched, until you remove it.

### Moving from a pre-rename build

Builds made before 2026-12-17 used `axiom` names. To keep their settings:

1. Quit every running Sorite build.
2. If no `sorite` settings folder exists yet, rename (or copy) the old one:
   - Linux: `~/.config/axiom` → `~/.config/sorite`
   - macOS: `~/Library/Application Support/axiom` → `~/Library/Application Support/sorite`
   - Windows: `%APPDATA%\axiom` → `%APPDATA%\sorite`

   If both exist, the `sorite` folder is the one used; copy over only the files you want (`settings.toml`, `keybindings.toml`, `trust.toml`, `profiles/`, `history/`).
3. In `settings.toml` and `keybindings.toml`, replace `axiom.` with `sorite.` in extension ids, theme ids and command ids (for example `theme = "sorite.solarized/dark"`).
4. Replace `AXIOM_CONFIG_DIR` with `SORITE_CONFIG_DIR`, and the `axiom` executable with `sorite`, in scripts, launchers and desktop files. Window-manager rules that match the application id `axiom` must match `sorite`.
5. Secrets need nothing: the credential store service has been `dev.sorite` since it was introduced.
6. Once the new build works, remove the old folder yourself.

## Changing an identifier later

After the first public release, rename a stored identifier only with a migration: read the old name and the new one, write the new one, and keep accepting the old one for at least one release, noted in the release notes. Wire names (tool ids, client ids) can change in a release without migration, but audits and documentation that quote them must be updated together.
