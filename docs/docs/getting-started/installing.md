---
title: Installing a development build
---

# Installing a development build

Sorite has **no releases yet**. CI makes unsigned development archives of both frontends for testing; this page says how to check, install and remove them.

:::warning Unsigned, not a release
The archives are not signed or notarised and are not published. Your operating system will warn about them. Run one only if you trust the CI run it came from (its link is in `BUILD-INFO.json`).
:::

## Get an archive

Open a successful CI run on the branch, then its artifacts:

| Artifact | Frontend |
|---|---|
| `sorite-native-experimental-<target>` | Native workbench, the default |
| `sorite-web-experimental-<target>` | WebView workbench (the browser and cloud version, built as a desktop app for now) |

Targets: `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` (Apple Silicon), `x86_64-apple-darwin` (Intel Mac). Each artifact holds the archive and its `.sha256`.

## Check it

| System | Command |
|---|---|
| Linux | `sha256sum -c sorite-*.tar.gz.sha256` |
| macOS | `shasum -a 256 -c sorite-*.tar.gz.sha256` |
| Windows | `(Get-FileHash sorite-*.zip -Algorithm SHA256).Hash`, compared with the `.sha256` file |

A matching checksum shows the file is what CI built. It is not a signature.

## Install

Unpack the archive anywhere you can run programs from; there is no installer.

- **Linux:** `tar xzf sorite-*.tar.gz`, then run the binary. The WebView build needs WebKitGTK 4.1, GTK 3, bubblewrap and xdg-dbus-proxy; see its `README-EXPERIMENTAL.md`.
- **macOS:** unpack in a terminal. Gatekeeper blocks the unsigned binary once: allow it in System Settings > Privacy & Security. Do not turn Gatekeeper off.
- **Windows:** unzip. SmartScreen may warn about an unknown publisher; the WebView build needs the WebView2 runtime.

## Uninstall

1. Delete the unpacked folder.
2. To remove settings too, delete the settings folder (`~/.config/sorite`, `~/Library/Application Support/sorite` or `%APPDATA%\sorite`). Builds from before the rename (2026-12-17) used a folder named after the earlier working name; see [Moving from a pre-rename build](../development/naming.md#moving-from-a-pre-rename-build).
3. Secrets are in the operating system's credential store under the service `dev.sorite`. Remove them in Settings first, or with the system's keychain tool.

Sorite installs nothing else: no services, file associations, update agents or PATH entries.

## Limitations

- No installers, signing, notarisation, automatic updates or file associations.
- Tools (compilers, language servers, debuggers) are found on your system; none is bundled.
- Performance figures so far come from VMs and CI; physical-hardware results are still needed.
