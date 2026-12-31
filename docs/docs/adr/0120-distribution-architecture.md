# 0120: How Sorite is distributed

- Status: **Proposed** (P4H-015, 2026-12-31). Design only. Nothing here is signed, published, bought or registered, and each [decision](#decisions) waits for the owner on its own.
- Date: 2026-12-31
- Builds on [0029](./0029-frontend-roles-after-phase-2-5h.md) (installers, signing and releases are gated), [0097](./0097-distribution-and-first-launch.md) (versions, channels, archives), [0061](./0061-managed-tool-installations.md) (downloaded tools). Steps and duties: [Releasing (draft)](../development/releasing.md).

Prices and rules were read on 2026-12-31; each has its [source](#sources). They change, so read them again before buying anything.

## Context

CI makes unsigned archives for testing. They are reproducible and carry checksums, but nobody outside the project can install Sorite, learn of a new version, or tell a real build from a false one. What an ordinary person needs differs by system, costs money every year, and binds the owner to duties.

Three things stay apart, each with its own approval:

| | What it is | Today |
|---|---|---|
| Development archive | A CI artifact for testers | Exists |
| Installer | The same programs in the form a system expects | Not built |
| Published release | An installer the owner approved, signed and offered to everyone | None |

```mermaid
flowchart LR
  C[Approved commit] --> B[CI builds<br/>program, SBOM, notices]
  B --> S[Signing<br/>owner approves]
  S --> T[Install and start<br/>on clean systems]
  T --> P[Publishing<br/>owner approves]
  P --> N[Signed version note]
  N -.->|asked for by the person| U[Installed Sorite]
```

## Decisions asked of the owner {#decisions}

| # | Question | Recommended | Cost a year |
|---|---|---|---|
| D1 | Form on **Windows** | An installer for one person, without administrator rights (Inno Setup), and the `.zip` | None, see [below](#windows) |
| D2 | Signing on **Windows** | Azure Artifact Signing if the owner is eligible, otherwise an OV certificate | About 120 USD, or 150 to 300 USD |
| D3 | Form and signing on **macOS** | `Sorite.app` in a disk image, signed with a Developer ID and notarised | 99 USD |
| D4 | **Intel Macs** | Build for them until Apple's security updates for macOS 26 end | None |
| D5 | Form on **Linux** | `.deb` and `.tar.xz`, built against an older system. No Flathub | None |
| D6 | **Channels** | `dev` and `preview` as approved. `stable` only after FINAL-000 | None |
| D7 | **Updates** | A notice, off until the person turns it on. Installing stays with the person or the package manager | Hosting of one small file |
| D8 | **Crash reports** | A file on the person's computer and a button that copies it. No server | None |
| D9 | **Origin** | Checksums, SBOM and a GitHub attestation for each file | None |
| D10 | Ship the **Roslyn extension file** (34 KiB, Sorite's own code) | Yes | None |
| D11 | **Bundled tools** | None. No offline packs now | None |

**If nothing is bought**, D5, D9, D10 and D11 are enough for a first Linux preview. Windows and macOS would then warn strongly or refuse.

## Windows {#windows}

| Form | For | Against |
|---|---|---|
| **Inno Setup, per person** (recommended) | No administrator rights; start menu, "Open with", clean removal; one script. Free under its own licence | Its authors ask commercial users to buy a licence |
| MSI made with WiX | What companies roll out | WiX 7 has a licence agreement with a monthly fee for those who earn money with it; under 10,000 USD a year is exempt |
| MSIX, also through the Microsoft Store | The Store signs it, no warning | Windows gives such programs their own view of settings folders and registry. An IDE that starts other people's tools must be tried in it first; that was not done. Store terms and the AGPL need a legal look |
| `.zip` only | Exists | No menu entry, no removal |

MSI can follow when a company asks for it.

**Signing.** Without a signature SmartScreen blocks strongly.

| Way | Who may | Cost | Note |
|---|---|---|---|
| **Azure Artifact Signing** | Organisations in the USA, Canada, the EU and the UK; individuals in the USA and Canada only | about 9.99 USD a month | No key to keep: signing runs in the cloud, from CI |
| OV certificate | Worldwide | 150 to 300 USD a year | Since 2026-03-01 valid for 460 days at most; the key must be in certified hardware or a cloud service |
| EV certificate | Worldwide | 400 USD a year and more | No advantage since 2024: it no longer skips the SmartScreen warning |
| SignPath Foundation | Open-source projects | Free | **Does not fit as things are**: its terms exclude commercial dual licensing, and Sorite's README keeps that open. The publisher shown would be SignPath Foundation |

With each of them the first downloads still warn, until enough people have installed Sorite.

## macOS {#macos}

A disk image with `Sorite.app`, signed with a **Developer ID**, with the hardened runtime, notarised by Apple and with the ticket attached. It needs the Apple Developer Program, 99 USD a year.

- Without it Gatekeeper blocks the program, and Homebrew's official casks no longer take it (since September 2026).
- Signed copies go on working when the certificate or the membership ends. A **revoked** certificate stops every installed copy, so a leaked key is the worst case.
- Two builds, Apple silicon and Intel, as CI makes them now. One file for both would double the size.
- The Mac App Store is no option: its sandbox does not let an IDE start compilers and debuggers, and its terms and the AGPL are a known question.
- macOS 26 is the last for Intel, with security updates until late 2028. Homebrew stops there in September 2027.

## Linux {#linux}

| Form | For | Against |
|---|---|---|
| **`.deb`** (recommended) | Names the libraries Sorite needs, so the missing `libxkbcommon-x11` cannot happen; menu entry; removal | Debian, Ubuntu and relatives only |
| **`.tar.xz`** (recommended) | Everywhere; a third smaller than `.gz` (25 instead of 38 MB) | No dependencies, no menu entry |
| `.rpm` | Fedora and relatives | A second format to test; when asked for |
| AppImage | One file | Another way to start for the same people. WebKitGTK and bubblewrap would have to come from the system or make the file much larger |
| Flathub | Many people look there | It generally does not take IDEs, the sandbox hides the person's tools, and its manifests must not be made with AI |

**What must change first:** a build of today needs **glibc 2.39** (Ubuntu 24.04). It does not start on Debian 12, Ubuntu 22.04 or RHEL 9. The only functions behind it are `pidfd_spawnp` and `pidfd_getpid`, which Rust uses when they exist, and `hypot` from 2.35. Building on the oldest supported system avoids it. Recommended floor: Ubuntu 22.04 (glibc 2.35).

## Updates and the way back {#updates}

1. **Off until turned on.** Sorite asks nothing on its own ([ADR 0097](./0097-distribution-and-first-launch.md#open-decisions)).
2. **One small signed note** for each channel: version, date, expiry, and the SHA-256 and address of each file. Asking for it sends no identifier, no version and no list of anything.
3. **Signed with a key of its own** (Ed25519) that is not in CI. Sorite holds two public keys, the current and the next, so one can be replaced.
4. **Never backwards, never silent.** A lower version, an expired note, a wrong signature or another channel changes nothing, and the settings page says so. This covers an old note replayed and a server that holds new ones back.
5. **Sorite shows, the person installs.** No program replaces itself. That would need write access to its own folder and a second trust path, and package managers do it already.
6. **The way back** is the installer of the version before, which stays offered. Before a release, its settings are opened with the version before: a newer index is set aside and built again; other files need this check each time.

The Update Framework covers more, such as several signers. It is worth its weight when Sorite installs updates itself or serves extensions, and should be looked at again then.

## Crash reports {#crashes}

A crash prints version, commit and addresses today. Recommended: the same text also goes into a file in Sorite's own folder, and the next start offers to show and copy it. The person sees all of it and decides where it goes. It holds no source, no path of a project and no name. The symbol archive of each release is kept as long as the release is offered; without it a report cannot be read.

A server for reports needs consent, a privacy statement, storage limits and someone who reads them. Not recommended before there are many users.

## Where a file comes from {#origin}

| Measure | State |
|---|---|
| Lockfiles, licence policy, advisories in CI | Exists |
| Same program from the same commit | [Exists](../roadmap/phase-4h-validation.md#p4h-012-same) |
| Checksums | Exists |
| **SBOM** (CycloneDX 1.6), every crate with version, licence and hash | **New**, in each native archive (`tools/packaging/sbom.py`) |
| **Texts of all licences** | **New** in the native archive. It named the licences only, while most of them ask that their text goes along |
| Attestation by GitHub: this file came from this commit and workflow | Proposed. Free for public repositories, SLSA build level 2. It writes to a public log, so the owner approves the first one |
| Actions named by commit instead of by tag | **Missing.** All 17 outside actions are named by a tag, which its owner can move. Required before any key is near CI |
| A protected step for signing and publishing | Proposed: an environment the owner has to release each time |

## Tools {#tools}

Sorite stays small and brings no tool. It finds what is installed and offers downloads from the makers' servers only where [ADR 0061](./0061-managed-tool-installations.md) allows it.

| Candidate | Finding | |
|---|---|---|
| `Sorite.Roslyn.dll` | 34 KiB, Sorite's own code, holds nothing of Roslyn, same bytes from two builds. Takes effect only with the Roslyn server, which the person installs | Ship (D10), then follow the [plan](./0108-dotnet-intelligence-architecture.md#provisioning) |
| Roslyn language server | MIT, may be passed on. 277 MB installed, prerelease, needs .NET 10, changes often | Do not ship |
| Other servers, debuggers, profilers, SDKs | Licences in the [inventory](../development/external-tools.md). Each brings its own advisories, updates and size for each system | Do not ship |
| Packs for computers without a network | Would need hashes, a signature, updates, a way back and room in the managed store | Not now; when someone needs it, as a separate signed file |

## Duties {#duties}

- **Someone holds the accounts and keys**, with a second person or a sealed copy. Losing the note key means an update by hand for everyone.
- **Renewals:** Apple each year, a Windows certificate at most every 460 days.
- **Advisories:** each release has a list of its parts, so each advisory needs an answer for the releases still offered.
- **AGPL:** every release names its commit, and that source stays available as long as the release.
- **EU Cyber Resilience Act:** free software that earns nothing is outside. If Sorite is sold or offered under a paid licence, its maker has reporting duties now and all others from 2027-12-11. **Needs legal advice** before any paid offer.

## Consequences

- With D1 to D3 a year costs about 220 to 400 USD.
- Installers are new code with tests of their own on clean systems. Three systems and an upgrade path for each are more work than the design suggests.
- Extension identity, signing and a registry stay out ([EM-018 conditions](../roadmap/extension-management-validation.md#em-018-gates)).
- Nothing changes until the owner decides. The order of work is in [Releasing](../development/releasing.md#order).

## Sources {#sources}

- Windows: [signing options, prices and eligibility](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options), [460 days](https://my-ssl.com/learn/code-signing-certificate-validity), [SignPath Foundation terms](https://signpath.org/terms), [WiX fee](https://github.com/wixtoolset/issues/issues/8974), [Inno Setup](https://en.wikipedia.org/wiki/Inno_Setup)
- macOS: [Developer ID](https://developer.apple.com/support/developer-id), [membership](https://developer.apple.com/programs/whats-included/), [notarisation](https://developer.apple.com/forums/thread/710738), [Homebrew](https://workbrew.com/blog/homebrew-5-0-0)
- Linux: [Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements)
- Origin: [GitHub attestations](https://docs.github.com/en/actions/concepts/security/artifact-attestations), [The Update Framework](https://theupdateframework.io/specification)
- Law: [Cyber Resilience Act and open source](https://cms.law/en/hun/legal-updates/eu-commission-clarifies-how-cyber-resilience-act-applies-to-software-open-source-and-cloud)
