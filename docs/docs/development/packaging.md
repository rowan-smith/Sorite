---
title: Packaging and reproducible builds
---

# Packaging and reproducible builds

How CI turns a release build into a development archive, what makes it reproducible, how to rebuild one, and what still needs the owner's decision before anything is published. Decision: [ADR 0097](../adr/0097-distribution-and-first-launch.md) (accepted with decisions, 2026-12-16).

## What an archive holds

| File | Content |
|---|---|
| `sorite-web` / `sorite-native` (`.exe` on Windows) | The release binary, built by `tools/packaging/release_build.py`: without debug information and without the folders it was built in |
| `README-EXPERIMENTAL.md` | Run, check and platform notes |
| `LICENSE` | AGPL-3.0-or-later |
| `THIRD_PARTY_NOTICES.md` | Every third-party crate (and, for the WebView, npm package) the binary contains, the texts of their licences, plus the 20 bundled third-party JSON schemas with source, licence and digest |
| `SBOM.cdx.json` (native) | [What the programs are made of](#sbom), for tools that look up advisories |
| `BUILD-INFO.json` | Commit, target, `signed: false`, smoke-test result, SHA-256 of each program, and the rebuild inputs below |

Beside it: `<archive>.sha256`, and an archive that ends in `-symbols` with what turns [addresses into lines](#crash-traces). Scripts: `apps/desktop-web/scripts/package_dev_build.py`, `tools/native-frontend/package_dev_build.py`, both through `tools/packaging/devarchive.py`.

## Reproducible archives

The archive's bytes depend only on its files:

- entries sorted; directories `0755`, the executable `0755`, everything else `0644`; owner `0:0`, no names;
- every time is the commit time (`SOURCE_DATE_EPOCH`, else `git log -1 --format=%ct`); the gzip header has no name or time;
- `BUILD-INFO.json` records inputs, never the packaging time.

**Archive reproducibility is verified locally:** packaging the same binary twice gives the same SHA-256 (tested in `tools/ci/test_devarchive.py` and checked by hand for both scripts). CI runs `devarchive.py verify-dir` before upload: checksum, licence, notices and an honest `BUILD-INFO.json`.

## Reproducible programs {#reproducible-programs}

`release_build.py build` replaces the folders of the checkout, of Cargo and of Rust with fixed names (`--remap-path-prefix`), sets every time to that of the commit, and lets the linker of Windows write no time (`/Brepro`). Two builds are compared with:

```bash
python3 tools/packaging/release_build.py compare ONE OTHER
```

It names the parts that differ. What was compared, and what was found, is in the [ledger](../roadmap/phase-4h-validation.md#p4h-012-same). The preview host is the same only when it is built from the same folder, which `BUILD-INFO.json` names for builds of CI: Cargo mixes the full path of packages outside a workspace into their names.

## Code that lies together {#code-order}

Linux reads a program in pages, with several around each one that is needed. The code Sorite runs at start and while typing is a fifth of the program. Spread over all of it, it made the system read and keep nearly everything. On Linux `release_build.py` therefore has the linker put that code in one place. The program does the same and is as large as before; [what it saves](../roadmap/phase-4h-validation.md#p4h-012-order).

- **The list** is `tools/packaging/code-order.txt`: names of functions, sorted, without the numbers that change with every dependency.
- **It cannot make a build wrong.** A name that is gone is left out, and new code lies where it did before. The build ends with an error when the code is not together, and warns when fewer than four of five names are left.
- **Make it anew** when it warns, or before a release. Take a build with its symbols and record what runs (Linux, `valgrind`, about ten minutes):

```bash
cargo build --release --locked -p sorite-desktop --bin sorite
record() { xvfb-run -a valgrind --tool=callgrind --demangle=no --callgrind-out-file="$1" target/release/sorite "${@:2}"; }
record start.cg --perf-startup small.rs
record typing.cg --perf-typing 40 large.rs
record folder.cg --perf-workload idle a-folder
record terminal.cg --perf-workload terminal a-folder
record search.cg --perf-workload everywhere a-folder
python3 tools/packaging/code_order.py collect --program target/release/sorite *.cg
```

## Reading a crash {#crash-traces}

A published program has no names and lines of its own. When it crashes, it prints its version, commit and target, the place of the error, and `Calls:` with addresses. With the `-symbols` archive of the same build:

```bash
python3 tools/packaging/release_build.py trace --symbols symbols/sorite.debug crash.txt
```

CI does this for every development build before it is uploaded (`check`). It needs `llvm-symbolizer` or `addr2line`.

## Bill of materials {#sbom}

`tools/packaging/sbom.py` lists every crate the native programs contain, in the format CycloneDX 1.6: version, licence, address, the SHA-256 from `Cargo.lock`, and which crate needs which. The JSON schemas inside Sorite are listed too. It reads the lockfile and Cargo's metadata, and builds and sends nothing. The same commit gives the same bytes.

```bash
python3 tools/packaging/sbom.py write --target x86_64-unknown-linux-gnu --preview-host --out sbom.json
python3 tools/packaging/sbom.py check sbom.json
```

`devarchive.py verify` runs the same check on the one in an archive: each part has a licence and a hash, and each need is listed.

## Rebuild an archive

1. Check out the commit in `BUILD-INFO.json` and install the toolchain in `reproducibility.rust_toolchain_file`.
2. Confirm the lockfile digests in `reproducibility.lockfiles` match.
3. Build with `python3 tools/packaging/release_build.py build --package sorite-desktop --bin sorite --target <target> --symbols <folder>`. For the WebView `npm ci && npm run build` in `apps/desktop-web` first, then `--manifest apps/desktop-web/src-tauri/Cargo.toml --package sorite-desktop-web --bin sorite-web --keep-names`.
4. Compare the program's SHA-256 with `reproducibility.programs`.
5. Package with the script above and `SOURCE_DATE_EPOCH` from `reproducibility.source_date_epoch`.

## Redistribution review

| What ships | How it is checked |
|---|---|
| Rust crates | `cargo deny` licence policy in CI; notices generated per target and checked against `deny.toml` |
| npm packages (WebView) | `notices.py --check` and npm advisories |
| Tree-sitter grammars and parsers | Compiled crates: covered above (all MIT) |
| JSON schemas | Unmodified upstream files with source, licence and SHA-256 in `ide-schemas`; listed in the notices (Apache-2.0, MIT, BSD-3-Clause) |
| Words of Gherkin | A table of Cucumber (MIT) in `ide-lang-gherkin`, with its licence beside it; listed in the notices and the list of parts |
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
| Installers | Designed in [ADR 0120](../adr/0120-distribution-architecture.md), accepted 2027-01-01. Not built; signing and publishing are not authorised |
| Signing and notarisation | Deferred to Phase 4H; needs certificates and an owner-held process |
| Update notifications, crash reporting | Explicit opt-in only; no auto-update or telemetry by default |

## Draft release notes: 0.1.0-alpha.1 (not released) {#draft-release-notes}

A first preview of Sorite, a free, modern IDE with a shared Rust core.

- **Frontends:** the native workbench (the default desktop IDE) and the WebView workbench (the foundation for a browser or cloud version). Both read the same settings.
- **Breaking: one name everywhere.** The executable is `sorite`, settings live in a `sorite` folder and are overridden by `SORITE_CONFIG_DIR`, and extension, provider and tool ids are `sorite.*`. Folders, variables and ids of the earlier working name are not read any more; nothing is deleted. To keep settings from a pre-rename build, follow [Moving from a pre-rename build](naming.md#moving-from-a-pre-rename-build).
- **Startup:** a Sorite splash for slow starts (`startup.splash`, `--no-splash`), and a one-time first-launch page.

## Linux programs for older systems {#older-linux}

An evaluation for [ADR 0120](../adr/0120-distribution-architecture.md#linux-floor); no workflow uses it. A program built on AlmaLinux 9 runs on every system with glibc 2.34 or newer.

```sh
docker build --tag sorite-linux-build:9 tools/packaging/linux
python3 tools/packaging/linux/build.py --out DIR --program sorite
python3 tools/packaging/linux/baseline.py --glibc 2.34 DIR/sorite
```

`baseline.py` lists the newest glibc functions and the libraries each program asks for, and fails on a newer glibc or an unexpected library. The preview host has its own system, `preview.Dockerfile`.

Known limitations: unsigned, no installers or updates; performance not yet measured on physical hardware; screen reader and IME verification of the native workbench pending; Linux `perf` profiling needs a capable machine.
