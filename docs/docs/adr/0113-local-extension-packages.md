# 0113: Local extension packages and extension versioning

- Status: Proposed (2026-12-25), implemented by P4-035 within the scope the owner approved for it (local packages; no marketplace, signing or runtime).
- Date: 2026-12-25
- Builds on [0055](./0055-extension-platform.md) (identity and grants), [0070](./0070-extension-metadata-classification-and-discovery.md) (provenance), [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) (disable contract).

## Context

An extension could only be installed by copying a folder into the configuration and starting Sorite again. Nothing told a person what a folder would add, whether a copy was complete, or how to take it out again. Extension authors had no command to check their work.

ADR 0055 already decides who may keep permissions: an installation the host identified, never a name a manifest declares. A package format has to keep that, and must not suggest a trust it cannot give, because signing is deferred.

## Decision

1. **Format.** A package is a ZIP file named `<id>-<version>.sorite-extension`. It holds `extension.toml`, any data files, and `package.toml`: format number, id, version, and the path, size and SHA-256 of every other file. The listing and the files must match exactly.
2. **What the check means.** It proves the package is complete and undamaged. It does not say who made it. Every prompt says so in words, and nothing is shown as verified.
3. **Untrusted input.** Reading is bounded before it starts: 16 MiB for the file and for its content, 4 MiB a file, 2,560 files (512 until icon packs, whose limit is 2,048 icons, needed more), 8 folders deep. Names are ASCII letters, digits, spaces and `-_+@.`, with no parent folder, hidden file, device name, drive, stream, or two names that differ only in case. Links and special files are refused. Files are written without execute permission. The bytes written are the bytes that were checked.
4. **A person decides.** Opening a package only reads it. Sorite then shows what it adds, what it will ask for, which programs it would start, what it needs and what it replaces. Installing and removing exist only behind native prompts; they are not commands an agent or an extension can call.
5. **Identity.** Installing another package over an installation makes a **new installation with no permissions**, even with the same id and the same permission list, because no one vouches that the author is the same. Only the identical package (same digest, manifest not edited since) keeps them. Removing an extension forgets its permissions. When signing exists, a verified signer can be the continuity ADR 0055 allows.
6. **Order.** The disable contract of ADR 0072 runs first, and files change only when the extension's work has ended. Its dependents are named in the prompt; they are not turned off by preference, so they come back when a version that suits them is there. If the change fails, the extension is turned on again as it was.
7. **Files.** New files are written beside the extension folder and moved in with one rename. A crash leaves the old files or the new ones, and the next start or change finishes the rest. A lock keeps two running Sorites from changing extensions at once. Files that are not exactly what a package held (a folder a person made, or edited) are moved to `removed-extensions` in the configuration and never deleted.
8. **Versioning policy.**
   - `manifest_version` is the shape of the manifest. A build reads every format from 1 to its own newest. A new format is needed for any new key; a key's meaning never changes within a format. An unknown format is named in the refusal, whatever else the file contains.
   - `host.api` is a semver range over the extension API. While it is `0.x`, a minor number may break extensions and a patch number may not. `1.0` is not declared here: that needs the executable runtime decision and the owner.
   - Capability contracts have their own numbers, as before.
   - The package format has its own number. A build that does not know it refuses the package and says which it reads.
   - Withdrawing a format, a contribution kind or an API range needs an ADR and one release in which it is only reported.

## Alternatives considered

- **A plain ZIP without a listing.** Smaller, but a truncated or edited copy would install without a word, and there would be no digest to record.
- **Keeping permissions when the new version asks for nothing new.** Convenient, but anyone can make a package with another author's id. That is exactly the inheritance ADR 0055 forbids.
- **Unpacking straight into the extension folder.** A crash would leave a mixture of two versions.
- **tar.gz, or reusing the toolchain unpacker.** The toolchain unpacker allows links, execute permission and gigabytes, because tools need them. An extension needs none of it, so a stricter reader that holds the whole package in memory is simpler and safer.

## Consequences

- `ide-extensions` gains the `zip` crate, already in the build for tool archives and artifact inspection. No new dependency.
- Updating a third-party extension asks for its permissions again. That is the price of having no signatures.
- Extension files are still read only at start-up and after an install. A folder copied in by hand appears at the next start, as before.
- A package cannot be opened from the operating system's file manager yet: Sorite registers no file type.

## Validation

`crates/ide-extensions/tests/package.rs`, `crates/ide-core/tests/extension_packages.rs` and the native test `an_extension_package_is_installed_and_removed_through_native_prompts`. Evidence: [Phase 4 validation](../roadmap/phase-4-validation.md#p4-035).
