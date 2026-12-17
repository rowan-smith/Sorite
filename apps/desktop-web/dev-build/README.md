# Sorite WebView workbench: experimental development build

**This is not a release.** It is an unsigned, experimental build of the
WebView (Tauri 2 + Wry) workbench, made by CI for testing on real hardware
during development. Sorite's default desktop frontend is the native
workbench; the WebView workbench is the foundation for the browser and
cloud version. There are no published releases yet.
Do not use this build for work you cannot afford to lose, and please do
not publish it as a Sorite release.

- Build: see `BUILD-INFO.json` (commit, target, toolchains, build profile).
- Licence: Sorite is AGPL-3.0-or-later (`LICENSE`). Third-party licences
  and notices: `THIRD_PARTY_NOTICES.md`.
- Unsigned: the binary is not code-signed or notarised. Your operating
  system will warn about it. Only run it if you trust the CI run it came
  from (the run's link is in `BUILD-INFO.json`).

## Check the download

Each archive has a `.sha256` file beside it in the CI run's artifact.
Check it before running anything:

- Linux: `sha256sum -c sorite-*.tar.gz.sha256`
- macOS: `shasum -a 256 -c sorite-*.tar.gz.sha256`
- Windows (PowerShell): `(Get-FileHash sorite-*.zip -Algorithm SHA256).Hash`
  and compare it with the first word of the `.sha256` file.

A matching checksum shows the file is the one CI built; it is not a
signature. `BUILD-INFO.json` lists the inputs (commit, toolchain,
lockfile digests) needed to rebuild it.

## Run it

Start it from a terminal, with a folder or a file:

```
sorite-web [--config <dir>] [<folder or file>]
```

`--config <dir>` (or `SORITE_CONFIG_DIR`) keeps its settings, session and recovery files apart from
any other Sorite installation; use a fresh directory for measurements.

### Windows 10/11 (x64)

- Needs the Evergreen WebView2 runtime (part of Windows 11; on Windows 10
  install it from Microsoft if Sorite reports that it is missing).
- Unzip `sorite-web.exe` and run it from PowerShell. SmartScreen may say
  "Windows protected your PC" because the file is unsigned: choose
  "More info", then "Run anyway", only if you trust the build.

### macOS 13 or later (arm64 or x64)

- Unpack the archive in a terminal: `tar xzf sorite-web-*.tar.gz`.
- Run `./sorite-web` from that terminal. Gatekeeper blocks unsigned
  binaries that were downloaded: open System Settings > Privacy & Security
  and choose "Open Anyway" for `sorite-web`, then run it again. Do not turn
  Gatekeeper off.
- The x64 build is for Intel Macs. It was compiled on an Apple Silicon
  runner, and `BUILD-INFO.json` says whether CI could run it.

### Linux (x64)

- Needs WebKitGTK 4.1 and GTK 3, and bubblewrap and xdg-dbus-proxy for the
  web content sandbox (on by default). Debian/Ubuntu:
  `sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0 bubblewrap xdg-dbus-proxy`.
  Fedora: `sudo dnf install webkit2gtk4.1 gtk3 bubblewrap xdg-dbus-proxy`.
- Unpack with `tar xzf sorite-web-*.tar.gz` and run `./sorite-web`.
- If Sorite exits with status 78, the sandbox could not start. On Ubuntu
  24.04 and later, AppArmor restricts unprivileged user namespaces: the
  message prints a small AppArmor profile for this binary that allows them,
  the same profile CI uses. The sandbox is never turned off silently.
- Renderer: `--renderer auto` (default), `gpu` or `software`.

## Known limitations

- Experimental: the workbench reached functional parity with the egui app
  in tasks 005 to 013, but it has not had broad use. Report anything odd.
- Performance has been measured only on a Linux VM with software rendering.
  Numbers on real hardware are exactly what this build is for.
- WebKitGTK's fixed cost on that VM is about 230 MiB and 330 ms before any
  Sorite code runs; whether it is lower with a GPU is unknown.
- macOS and Windows: no signing, no notarisation, no installer, no
  automatic updates, no file associations.
- Language servers, debuggers and other tools are found on your PATH, as in
  the egui app; nothing is bundled.

## Measure it

The measurement guide is in the repository at
`docs/docs/development/native-benchmarks.md` (also on sorite.dev under
Development > Native-platform benchmarks). It lists what to record about
the machine, the commands for each platform, and the manual checks (dialogs,
DPI, IME, screen readers). Record failures too, and never estimate.
