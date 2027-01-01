# 0120: How Sorite is distributed

- Status: **Accepted** by the owner on 2027-01-01, all eleven [decisions](#decisions) as recommended, with Linux from glibc 2.34 and the limits of the preview window on RHEL and its relatives. **The architecture is accepted, not its execution:** no purchase, certificate, signing, publication or distribution to others is authorised. Each needs its own approval.
- Date: 2026-12-31
- Amended the same day at the owner's request: Linux from [glibc 2.34](#linux-floor) instead of 2.35.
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

## Decisions {#decisions}

Accepted by the owner on 2027-01-01 as in the column "Recommended". What costs money or publishes something waits for a separate approval.

| # | Question | Recommended | Cost a year |
|---|---|---|---|
| D1 | Form on **Windows** | An installer for one person, without administrator rights (Inno Setup), and the `.zip` | None, see [below](#windows) |
| D2 | Signing on **Windows** | Azure Artifact Signing if the owner is eligible, otherwise an OV certificate | About 120 USD, or 150 to 300 USD |
| D3 | Form and signing on **macOS** | `Sorite.app` in a disk image, signed with a Developer ID and notarised | 99 USD |
| D4 | **Intel Macs** | Build for them until Apple's security updates for macOS 26 end | None |
| D5 | Form on **Linux** | `.deb` and `.tar.xz`, for systems with [glibc 2.34](#linux-floor) or newer. No Flathub | None |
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

### From which system on {#linux-floor}

A build of today needs **glibc 2.39** (Ubuntu 24.04) and does not start on Debian 12, Ubuntu 22.04 or RHEL 9. **Recommended floor: glibc 2.34.** Tried with real builds; measurements in the [ledger](../roadmap/phase-4h-validation.md#p4h-019-glibc).

| System | glibc | Its security support | Sorite | Preview window |
|---|---|---|---|---|
| RHEL 9 and relatives | 2.34 | 2032 (AlmaLinux 9) | Runs | **No**: the system has WebKitGTK without the 4.1 interface |
| Ubuntu 22.04 | 2.35 | 2027 | Runs | Runs |
| Debian 12 | 2.36 | 2028 | Runs | Runs |
| Ubuntu 24.04 | 2.39 | 2029 | Runs | As today |

**How.** Sorite and the extension host are built on AlmaLinux 9, the preview host on Ubuntu 22.04, the oldest system that has what it links to. All three then ask for glibc 2.34 at most. `tools/packaging/linux` holds both systems, the build, and a check that fails when a program asks for a newer glibc or an unexpected library.

**Against a floor of 2.35:** the same work, and RHEL 9 is lost. Ubuntu 22.04 as the only build system would also end in 2027 instead of 2032.

| Cost | |
|---|---|
| Two build systems | The preview host's moves to Debian 12 when Ubuntu 22.04 ends in 2027 |
| Security updates | From the makers of both systems, by building the image anew. Rust, the crates and the advisory check are the same as today. glibc is not brought along, so its fixes come from the person's system |
| An older C compiler (GCC 11) | Compiles jemalloc and the grammars. No change to the sources was needed |
| Functions newer than 2.34 | Rust looks for them at the start only when they exist. A new C dependency could ask for one; the check finds it |

No static or musl build is needed, and glibc is not bundled.

**Kernel and libraries, apart from glibc:**

| Needs | For | Without it |
|---|---|---|
| Linux **5.14** (RHEL 9), the oldest kernel of the systems above | What is supported. The programs' own note says 3.2 | Not tested on older ones |
| 5.11, `close_range` with `CLOEXEC` | Programs Sorite starts inherit no open files | Sorite reports it |
| 5.13 with Landlock, seccomp, user namespaces | The extension host, which no product build enables | It refuses to start |
| User namespaces and `bubblewrap` | The preview window's sandbox | It refuses to start and says why |
| `libxkbcommon-x11`, `libX11`, `libGL`, `libEGL` | The window | Named at the start |
| WebKitGTK 4.1 and GTK 3 | The preview window only | Everything else runs |
| A font | Editor, tabs, file names | Sorite's own fixed-width font is used |

A `.deb` names these libraries: the window's as required, those of the preview window as recommended. HTTPS needs nothing from the system: rustls and its list of roots are part of the program.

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
- Nothing is bought, signed or published by this decision. The order of work is in [Releasing](../development/releasing.md#order).

## Sources {#sources}

- Windows: [signing options, prices and eligibility](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options), [460 days](https://my-ssl.com/learn/code-signing-certificate-validity), [SignPath Foundation terms](https://signpath.org/terms), [WiX fee](https://github.com/wixtoolset/issues/issues/8974), [Inno Setup](https://en.wikipedia.org/wiki/Inno_Setup)
- macOS: [Developer ID](https://developer.apple.com/support/developer-id), [membership](https://developer.apple.com/programs/whats-included/), [notarisation](https://developer.apple.com/forums/thread/710738), [Homebrew](https://workbrew.com/blog/homebrew-5-0-0)
- Linux: [Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements); support of [AlmaLinux 9](https://endoflife.date/almalinux), [Debian 12](https://www.debian.org/News/2026/20260712), [Ubuntu](https://ubuntu.com/about/release-cycle)
- Origin: [GitHub attestations](https://docs.github.com/en/actions/concepts/security/artifact-attestations), [The Update Framework](https://theupdateframework.io/specification)
- Law: [Cyber Resilience Act and open source](https://cms.law/en/hun/legal-updates/eu-commission-clarifies-how-cyber-resilience-act-applies-to-software-open-source-and-cloud)
