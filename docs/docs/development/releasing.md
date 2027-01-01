---
title: Releasing (draft)
---

# Releasing (draft)

:::warning A draft, not in use
Sorite has no releases, no installers and no certificates. This page is the plan that goes with [ADR 0120](../adr/0120-distribution-architecture.md), whose architecture the owner accepted on 2027-01-01. **Buying, signing and publishing are not approved.**
:::

How archives are made today is in [Packaging](packaging.md).

## Steps of a release

| # | Step | By | Approval |
|---|---|---|---|
| 1 | Choose the commit. The extended CI run on it passed on all three systems, and what is unverified is listed | Maintainer | |
| 2 | Raise the version, write the notes with known limitations | Maintainer | |
| 3 | Read the advisories, the licence check and the performance assessment | Maintainer | |
| 4 | Build in CI: programs, installers, symbols, SBOM, notices, checksums | CI | |
| 5 | Sign and notarise | CI, in a protected step | **Owner** |
| 6 | On a clean system each: install, start, open a folder, update from the version before, go back, remove | Tester | |
| 7 | Publish the files, the tag and the source | CI, in a protected step | **Owner** |
| 8 | Sign the version note on a computer outside CI | Holder of the key | **Owner** |
| 9 | Keep the symbols and the build record | Maintainer | |

## What each system installs and removes

| | Windows | macOS | Linux (`.deb`) |
|---|---|---|---|
| Programs | `%LOCALAPPDATA%\Programs\Sorite` | `/Applications/Sorite.app` | `/usr/lib/sorite`, `/usr/bin/sorite` |
| Entries | Start menu, "Open with" | In the bundle | `.desktop` file, icon |
| Changed without asking | No `PATH`, no file types | None | No services |
| Removed with it | Programs and entries | The bundle | Programs and entries |
| Kept, and named at removal | Settings, credentials, indexes, downloaded tools | The same | The same |

## When something goes wrong

| Case | What to do |
|---|---|
| A bad release | Publish the version before under a higher number, or take the note back to it with a new number. Installed copies never go down by themselves |
| A signing key leaked | Revoke it with the provider. On macOS that stops every copy signed with it, so a new release has to be ready first |
| The key of the version note leaked or is lost | Use the second key that is already in the program, and ship a new second one |
| A part has an advisory | Look it up in the SBOM of each release still offered, then answer in the notes |

## Order of work once approved {#order}

Each is a package of its own, and none starts before the decision it names.

1. Actions named by commit; signing apart from building (D9).
2. The Linux build for [glibc 2.34](../adr/0120-distribution-architecture.md#linux-floor) with `tools/packaging/linux`, `.deb` and `.tar.xz`, tests on clean systems (D5). Building and checking exist; no workflow uses them yet.
3. The Roslyn extension file (D10).
4. The crash file and its button (D8).
5. Windows installer, then its signature (D1, D2).
6. macOS bundle, then signature and notarisation (D3, D4).
7. The version note and its setting (D7).
8. The first preview, with its own approval (D6).
