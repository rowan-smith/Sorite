---
title: Packaging and reproducible builds
---

# Packaging and reproducible builds

How CI turns a release build into a development archive, what makes it reproducible, how to rebuild one, and what still needs the owner's decision before anything is published. Decision: [ADR 0097](../adr/0097-distribution-and-first-launch.md) (accepted with decisions, 2026-12-16).

## What an archive holds

| File | Content |
|---|---|
| `sorite-web` / `sorite-native` (`.exe` on Windows) | The release binary, built with `SORITE_COMMIT` set |
| `README-EXPERIMENTAL.md` | Run, check and platform notes |
| `LICENSE` | AGPL-3.0-or-later |
| `THIRD_PARTY_NOTICES.md` | Every third-party crate (and, for the WebView, npm package) the binary contains, plus the 20 bundled third-party JSON schemas with source, licence and digest |
| `BUILD-INFO.json` | Commit, target, `signed: false`, smoke-test result, and the rebuild inputs below |

Beside it: `<archive>.sha256`. Scripts: `apps/desktop-web/scripts/package_dev_build.py`, `tools/native-frontend/package_dev_build.py`, both through `tools/packaging/devarchive.py`.

## Reproducible archives

The archive's bytes depend only on its files:

- entries sorted; directories `0755`, the executable `0755`, everything else `0644`; owner `0:0`, no names;
- every time is the commit time (`SOURCE_DATE_EPOCH`, else `git log -1 --format=%ct`); the gzip header has no name or time;
- `BUILD-INFO.json` records inputs, never the packaging time.

**Archive reproducibility is verified locally:** packaging the same binary twice gives the same SHA-256 (tested in `tools/ci/test_devarchive.py` and checked by hand for both scripts). CI runs `devarchive.py verify-dir` before upload: checksum, licence, notices and an honest `BUILD-INFO.json`.

:::note Binary reproducibility is not verified yet
Two independent builds of the same commit have not been compared. Rust embeds build paths unless they are remapped, so binaries from different checkouts may differ. Proving it needs `--remap-path-prefix` and a second builder; that belongs with P4H-012.
:::

## Rebuild an archive

1. Check out the commit in `BUILD-INFO.json` and install the toolchain in `reproducibility.rust_toolchain_file`.
2. Confirm the lockfile digests in `reproducibility.lockfiles` match.
3. Build with `SORITE_COMMIT=<commit>`: `cargo build --release --locked -p sorite-desktop --target <target>`, or for the WebView `npm ci && npm run build`, then the same in `apps/desktop-web/src-tauri`.
4. Package with the script above and `SOURCE_DATE_EPOCH` from `reproducibility.source_date_epoch`.

## Redistribution review

| What ships | How it is checked |
|---|---|
| Rust crates | `cargo deny` licence policy in CI; notices generated per target and checked against `deny.toml` |
| npm packages (WebView) | `notices.py --check` and npm advisories |
| Tree-sitter grammars and parsers | Compiled crates: covered above (all MIT) |
| JSON schemas | Unmodified upstream files with source, licence and SHA-256 in `ide-schemas`; listed in the notices (Apache-2.0, MIT, BSD-3-Clause) |
| Third-party tools | None bundled. Toolchains are discovered, never installed silently; managed downloads stay opt-in from a reviewed catalogue |

## Packaging plan (non-publishing)

```mermaid
flowchart LR
  A[038 now: CI dev archives<br/>reproducible + SHA-256] --> B{Owner decisions}
  B --> C[Preview archives<br/>0.1.0-alpha.1]
  B --> D[P4H-012/015:<br/>stripped binaries, installers]
  B --> E[Signing, notarisation]
  C --> F[Publishing, tags]
```

Each step after "now" needs an explicit owner decision under ADR 0029. Nothing in the repository publishes, tags or signs. Owner decisions of 2026-12-16 are in [ADR 0097](../adr/0097-distribution-and-first-launch.md#open-decisions): `0.1.0-alpha.1` approved; installers, signing and notarisation deferred to Phase 4H; no publication, tags, automatic updates or telemetry.

| Decision | Proposal |
|---|---|
| First version | `0.1.0-alpha.1` (approved) |
| Channels | `dev` (CI artifacts), `preview` (each build owner-approved) (approved) |
| Installers | Deferred to P4H-015 (MSI, DMG, AppImage or tarball to assess) |
| Signing and notarisation | Deferred to Phase 4H; needs certificates and an owner-held process |
| Update notifications, crash reporting | Explicit opt-in only; no auto-update or telemetry by default |

## Draft release notes: 0.1.0-alpha.1 (not released) {#draft-release-notes}

A first preview of Sorite, a free, modern IDE with a shared Rust core.

- **Frontends:** the native workbench (the default desktop IDE) and the WebView workbench (the foundation for a browser or cloud version). Both read the same settings.
- **Breaking: one name everywhere.** The executable is `sorite`, settings live in a `sorite` folder and are overridden by `SORITE_CONFIG_DIR`, and extension, provider and tool ids are `sorite.*`. Folders, variables and ids of the earlier working name are not read any more; nothing is deleted. To keep settings from a pre-rename build, follow [Moving from a pre-rename build](naming.md#moving-from-a-pre-rename-build).
- **Startup:** a Sorite splash for slow starts (`startup.splash`, `--no-splash`), and a one-time first-launch page.

Known limitations: unsigned, no installers or updates; performance not yet measured on physical hardware; screen reader and IME verification of the native workbench pending; binary reproducibility not verified; Linux `perf` profiling needs a capable machine.
