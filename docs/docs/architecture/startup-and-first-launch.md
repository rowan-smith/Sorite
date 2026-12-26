---
title: Startup and first launch
---

# Startup and first launch

How Sorite starts: which settings folder it uses, when the splash shows, what first launch offers, and what is measured. Decision: [ADR 0097](../adr/0097-distribution-and-first-launch.md) (accepted with decisions). Code: `ide_core::startup` and `ConfigPaths::discover`.

```mermaid
flowchart LR
  A[Process starts] --> B[Settings folder chosen]
  B --> C{Splash?<br/>CLI > setting > on}
  C --> D[Session: read settings]
  D --> E[Startup plan:<br/>welcome, project, tabs]
  E --> F[First frame]
  F --> G[Interactive]
  G --> H{First launch<br/>record?}
  H -- no --> I[First launch page]
```

## Settings folder

| Order | Source |
|---|---|
| 1 | `SORITE_CONFIG_DIR` |
| 2 | `<platform config dir>/sorite` (Linux `~/.config/sorite`, macOS `~/Library/Application Support/sorite`, Windows `%APPDATA%\sorite`) |
| 3 | `config` in Sorite's private temporary folder, if the user has no home folder (some containers). Settings then last until the system tidies that folder. Before P4-041 this was `.sorite-config` in the current folder, which a cloned repository could contain |

Folders and variables of the earlier working name are not read, copied or changed (hard rename, 2026-12-17). Settings from a pre-rename build are moved by hand: see [Moving from a pre-rename build](../development/naming.md#moving-from-a-pre-rename-build).

## Splash

- **Shown only when useful.** It appears once startup has run 250 ms and disappears when the workbench accepts input. A start that is ready sooner never shows it. Nothing waits for it.
- **Only real stages.** Frontends report stages (`Session`, `Project`, `Tabs`, `FirstFrame`, `Interactive`) to a `StartupTracker`; the splash shows the one running, with its detail (the project's name).
- **Branded.** The Sorite mark, "Intelligence by design", the version line from `build_info().summary()` (version, channel, commit) on the unified UI tokens, in the light or dark theme and at the display's scale. Built natively once; the WebView workbench is frozen.
- **Turned off** by `startup.splash = false` (applies from the next start), or for one start by `--no-splash`. `--splash` forces it on. The command line always wins.
- **No eager services.** Deciding reads one key from `settings.toml`; language servers, toolchain discovery and indexing start as lazily as before.

## Measurements

`StartupTracker::report()` keeps the first visible frame and the time to usable interaction as separate figures, and whether the splash was shown. Frontends print them with `--perf-startup`. Figures are advisory; no number gates CI.

## First launch

Shown once, after the workbench is interactive, until the person finishes or skips it (`first-launch.toml`):

- the theme, what opens on startup, and the splash: ordinary settings, saved through the settings API and shown later in the settings dialog;
- toolchain guidance on request: discovery through the shared toolchain service, which only probes what is installed. Nothing is downloaded or installed; managed downloads keep their own consent.

No telemetry, crash reporting or update check is turned on by first launch.
