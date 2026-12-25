# 0061: Managed tool installations: catalogue, verification, consent

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint: download sources stay opt-in (off by default), and the catalogue is maintained and reviewed in the repository.
- Date: 2026-12-09
- Builds on [0059](./0059-shared-toolchain-discovery.md) and [0060](./0060-requirement-roles-and-resolution.md); Phase 3 task 013C

## Context

Discovery (013A) and resolution (013B) can say that a project needs Node 26 or the .NET 10 SDK and that none is installed. The user should be able to approve a download and start working. Not every tool may be downloaded by a third party, some vendors need their own installer, and a download is a supply-chain risk. Nothing may change system state.

## Decision

- **A catalogue shipped as data.** `crates/ide-toolchains/catalogue.toml` lists each tool with a class (bundle, download, guided, discover-only), its licence and a dated licence review, its source and the only host it may come from, and per platform the URL, size, pinned SHA-256 and optionally the vendor's SHA-512. It is compiled into Sorite and checked when read. A workspace can never add entries, URLs or scripts. Updates come with Sorite releases.
- **Sources off by default.** A source is used only after the user lists it in `[toolchains] sources`. Which sources are on by default, and who maintains the catalogue, are owner decisions.
- **Consent per download, rememberable per source.** The native host shows the plan (host, URL, size, licence, destination and how the download is verified) and the user confirms. The user may say not to be asked again for that source; this is kept in the user's configuration and can be revoked. The page cannot confirm.
- **Verification without override.** Downloads use HTTPS to the source's host only. Redirects are followed by hand and must stay on that host. No credentials or cookies are sent. The file must match the pinned SHA-256, and the vendor's SHA-512 or published checksum list where the catalogue names one. On a mismatch the file is deleted. None of the catalogued vendors signs archives in a scheme Sorite verifies; the plan says so.
- **Unpack, never run.** Sorite reads tar.gz and zip entries itself. Paths are checked per component (no `..`, absolute, drive or stream names). Links may only point inside and are created after every file. Hard links, devices and set-ID bits are refused or dropped, and entry count, path length, size and expansion ratio are bounded. The same unpacker serves task 021.
- **Atomic, journalled, locked.** The download goes to a content-addressed cache and resumes. The archive is unpacked into a staging folder, the manifest (provenance: source, URL, hashes, licence, time) and a per-file record are written, and one rename moves it to `<config>/toolchains/<tool>/<version>-<arch>/`. A journal records each stage, so recovery can delete staging, keep partial downloads or roll back an interrupted replacement. One OS file lock per tool-version serialises windows and processes. At most two downloads run at once.
- **Discovery reads managed tools like any other.** Probes add `origin = "managed"` locations under `$SORITE_TOOLCHAINS`. A folder without a manifest is never reported.

## Consequences

- Installing is lazy: nothing is fetched until the user asks, and nothing runs while no job does.
- Repair re-verifies every file against the record and replaces the installation from the cached or re-downloaded archive.
- Removal is refused while a language service runs from the tool. On Windows the move fails for any running program, which is reported as in use. Other users, such as tasks or debug sessions, are not checked yet.
- The pinned hash is the trust anchor. A compromised Sorite release could pin a bad hash. Vendor signatures (Node's GPG-signed checksum list, Authenticode) are not verified.
- Catalogue refresh over the network needs a signing key for the catalogue itself, which waits for release signing (gated by the owner).

## Alternatives considered

- **Run vendor install scripts** (`dotnet-install.sh`, `rustup-init`). This would track vendors automatically, but it runs remote code and changes shell profiles. Those tools stay guided.
- **Use `tar`'s own unpack.** It is well tested, but it allows hard links and writes through links unless configured carefully, and it does not bound expansion. A small reader of our own keeps every rule visible and tested.
- **Remember consent for every source at once.** Fewer prompts, but the user would never see which host a download comes from.

## Owner decision at the 013E checkpoint (2026-12-10)

- Download sources stay opt-in: off by default, enabled per source by the user.
- The catalogue is maintained in this repository and changed only through review, like code.
- Tracked limitations (backlog): removing a tool that an active task or debug session is using; vendor signature verification (only pinned hashes are checked today); validation on physical Windows and macOS machines.

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

Default distribution bundles integrations and essential native functionality, not every external analyser, debugger, profiler or SDK. Reuse compatible discovered tools and provision only missing requested dependencies via existing reviewed opt-in catalogue; no changes to source consent, checksums, licences, extraction or release-signing gates. Plan durable machine-local versioned shared storage with safe migration from existing &lt;config&gt;/toolchains, cache separation, usage/repair/cleanup and cross-window leases for all active consumers. No automatic system-wide changes, temp/roaming executable store or unapproved redistribution. Offline-pack and installer design at P4H-015. Details: [toolchains](../architecture/toolchains.md#amendment-2026-12-23-discovery-first-optional-tools-and-language-version-fallback).

## Amendment 2026-12-25: storage as built (P4-037)

Tools moved to the machine's local data folder and downloads to its cache folder; `<config>/toolchains` above is the earlier place. Earlier installations are moved by one rename each, or stay and keep working ([details](../architecture/toolchains.md#managed-storage)).

- **No leases between windows.** Before moving or removing a tool, Sorite looks for running programs that use its files. That also covers programs a lease could not know, such as a terminal's. macOS gives no such answer without new native code, so there a program of another window is not seen. Nothing is moved on macOS.
- **No copy to another disk.** Copying and checking a tool is possible, but would need its space twice. Such a tool stays where it is.
- **Downloads are kept until the person deletes them.** An age limit was considered; it could take away an offline repair without saying so.
