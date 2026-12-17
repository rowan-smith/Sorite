# 0097: Preview distribution, build identity, settings folder and first launch

- Status: Accepted with decisions (2026-12-16), Phase 3 038 checkpoint. See [Owner decisions](#open-decisions).
- Date: 2026-12-16
- Builds on [0029](./0029-frontend-roles-after-phase-2-5h.md) (frontend roles; installers, signing and releases are separately gated), [0044](./0044-native-workbench-and-editor.md) (native workbench), [0091](./0091-credential-store.md) (credentials). Design: [Startup and first launch](../architecture/startup-and-first-launch.md), [Packaging](../development/packaging.md).

## Context

Phase 3 038 asks for Sorite branding, a splash, first launch, development packaging, reliable installation and launch, third-party notices and reproducible build metadata, without publishing, tagging, signing or changing the default frontend. The settings folder still carried the working name (`axiom`), and the archives CI made were neither checksummed nor reproducible.

## Decision

1. **Build identity is fixed at build time.** `ide_core::startup::build_info()` gives product, tagline, workspace version, channel (`SORITE_CHANNEL`: `dev` unless `preview`), commit (`SORITE_COMMIT`) and `signed: false`. Nothing is fetched.
2. **The splash shows only real stages.** Frontends report stages to a `StartupTracker`; the splash shows the running stage, appears only after 250 ms and never once the workbench is interactive, and adds no delay. `--splash`/`--no-splash` win over `startup.splash`, which wins over the default (on). First visible frame and usable interaction are measured separately.
3. **First launch is shown once and uses real settings.** It offers catalogued settings (theme, startup mode, splash), notes a settings migration, and runs toolchain discovery only when asked, through the shared toolchain service (no downloads). `first-launch.toml` records that it was finished or skipped.
4. **The settings folder is `sorite`, migrated by copy.** `SORITE_CONFIG_DIR`, then `AXIOM_CONFIG_DIR`, then `<config>/sorite`, copied once from `<config>/axiom` (staged and renamed, permissions kept, locks, caches and links left out, old folder untouched, over 256 MiB uses the old folder in place).
5. **Preview archives are reproducible and checksummed, not released.** Both frontends' CI archives are byte-reproducible from their contents (sorted entries, commit-time mtimes, normalised owners and modes), carry a `.sha256`, notices (crates, npm packages, bundled schemas) checked against `deny.toml`, and `BUILD-INFO.json` with the rebuild inputs. CI verifies each archive before upload. They are run artifacts only.

## Alternatives considered

| Option | Why not |
|---|---|
| Move (rename) the old settings folder | Atomic and cheap, but an older build would then start empty; a copy keeps both working |
| A fixed splash duration | An artificial delay; rejected by the 038 requirements |
| Installers (MSI, DMG, AppImage) now | Gated by ADR 0029 and P4H-012/015; needs signing and owner decisions |
| Bit-reproducible binaries now | Needs path remapping and a second independent build to prove it; recorded as not verified |

## Consequences

- The two settings folders diverge after the copy; both see the same secrets (same credential profile id in the OS store).
- Archive digests change only when contents change, so two packagings of one binary can be compared.
- Binary reproducibility, signing, notarisation, installers, update notifications and crash reporting stay open.

## Owner decisions (2026-12-16) {#open-decisions}

| Decision | Outcome |
|---|---|
| First version number | `0.1.0-alpha.1` approved as the initial preview version |
| Channels | `dev` and `preview` approved. Ordinary CI artifacts stay `dev`; a `preview` build needs explicit owner approval |
| Native binary name | Keep the internal `axiom` executable until the branding clean-up scheduled before the first public release |
| Installers, signing, notarisation, distribution design | Deferred to the existing Phase 4H packages (P4H-012, P4H-015) |
| Bundling third-party tools | None without individual owner approval per tool |
| Update notifications, crash reporting | Explicit opt-in only |
| Publication, release tags, automatic updates, telemetry | Not authorised |

Startup: the conditional splash, settings migration, first launch and build identity are accepted; instant interaction and progressive intelligence are preserved (no artificial splash duration, no eager optional services, no unnecessary startup work).

## Amendment 2026-12-17: hard rename {#hard-rename}

The owner brought the branding clean-up (backlog P2-6) forward to before final Phase 3 acceptance and replaced decision 4 and the "Native binary name" row above:

- Every project-owned name uses Sorite: the executable `sorite`, packages `sorite-desktop`, `sorite-preview-host`, `sorite-perf`, the Linux app id, `SORITE_*` variables, temporary-file prefixes, client ids and the `sorite.*` ids.
- No compatibility aliases and no migration: the earlier working name's settings folder and variable are no longer read or copied (the copy and `migrated-from.toml` are removed), and its `axiom.*` ids are no longer aliases.
- Nothing is deleted: an old folder stays untouched. The breaking change and the manual transition are in [Names and identifiers](../development/naming.md#moving-from-a-pre-rename-build) and the draft release notes.
- Third-party names, licences and historical records keep the names used at the time. `tools/ci/legacy_branding.py` refuses the old name elsewhere.

## Validation

Tests `ide-core/tests/startup.rs` (no copy into a new settings folder since the hard rename, build identity, splash precedence, stages, first launch) and `tools/ci/test_devarchive.py` (reproducible bytes in both formats, tamper and honesty checks, schema notices). Results in the [validation ledger](../roadmap/phase-3-validation.md#038).
