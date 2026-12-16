# 0097: Preview distribution, build identity, settings folder and first launch

- Status: Proposed (2026-12-16), Phase 3 038. Owner decisions listed under [Open decisions](#open-decisions).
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

## Open decisions {#open-decisions}

| Decision | Proposal |
|---|---|
| First version number | `0.1.0-alpha.1` (workspace is `0.1.0` today) |
| Channels | `dev` (CI artifacts) now; `preview` for owner-approved preview archives |
| Native binary name | Owner, 2026-12-16: keep the internal `axiom` executable during NF-027 (archives already ship it as `sorite-native`); branding clean-up before the first public release (backlog P2-6, phase-5-final 001 amendment) |
| Installers, signing, notarisation, publishing, tags | Not done; each needs an explicit owner decision (ADR 0029) |
| Bundling third-party tools | None bundled; any tool needs per-tool owner approval |
| Update notifications, crash reporting | P2: explicit opt-in only, no telemetry or auto-update by default |

## Validation

Tests `ide-core/tests/startup.rs` (migration, build identity, splash precedence, stages, first launch) and `tools/ci/test_devarchive.py` (reproducible bytes in both formats, tamper and honesty checks, schema notices). Results in the [validation ledger](../roadmap/phase-3-validation.md#038).
