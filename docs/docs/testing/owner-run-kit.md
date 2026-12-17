---
title: Owner-run verification kit
---

# Owner-run verification kit

This page is for a person verifying the native workbench on a physical machine. It covers measurements, screen readers, input methods, and real windows at different scales. CI and the development container can't do these checks: they have no physical machine, no GPU, no screen reader and no input method. [Production verification](./production-verification.md) explains why each check is needed. This page explains how to run it and how to return the results.

:::warning[Physical machines only, at the end of Phase 5]
The kit is run in the final Phase 5 production qualification checkpoint ([FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md)); by the owner's decision of 2026-12-17 it gates nothing before then ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)). The consolidated checklist is [remaining verification](./remaining-verification.md). It can be run earlier, and its results are kept. A virtual machine or a CI runner can be recorded with `--machine virtual` or `--machine ci-runner`; such a file never clears a pending row.
:::

## 1. Get one build of both frontends

1. Start a CI run with development builds on the commit under test:

   ```sh
   gh workflow run ci.yml --ref <branch> -f tier=extended -f dev_builds=true
   ```

   Or use **Actions › CI › Run workflow** and tick *dev_builds*.
2. From the run's **Artifacts**, download for your platform:
   - the native archive, `sorite-native-…-<target>` (`.zip` on Windows, `.tar.gz` elsewhere);
   - the WebView archive of the same run.
3. Unpack each archive into its own new folder. Each one holds `BUILD-INFO.json` with the commit, and you pass that file to the results tool.
4. macOS only: the builds are unsigned, so clear the quarantine flag first: `xattr -d com.apple.quarantine sorite-native`.
5. Start each app once with an empty configuration folder, so earlier settings don't affect the run:
   - Linux and macOS: `SORITE_CONFIG_DIR=$(mktemp -d) ./sorite-native`
   - Windows (PowerShell): `$env:SORITE_CONFIG_DIR = New-Item -ItemType Directory "$env:TEMP\sorite-check"; .\sorite-native.exe`

Prerequisites on every machine:
- Python 3.10 or later;
- a clone of the repository at the same commit, for the `tools/` scripts and the fixtures;
- for the context-menu checks, Git on `PATH`.

## 2. Create a result file

Make one result file for each machine, and another for each tester on that machine:

```sh
python3 tools/native-frontend/owner_results.py new \
  --platform windows --machine physical --tester "<name>" \
  --assistive "NVDA 2026.4; Narrator" \
  --build <native folder>/BUILD-INFO.json \
  --out results-windows.json
```

- `--platform` is one of `windows`, `macos`, `linux-x11` or `linux-wayland`.
- `--session M|S|I|W` limits the file to the sessions you plan to run. Repeat the flag for more than one session. Without it the file holds every check.
- `list` prints every check with what to do and what to expect. Add `--session S` to see one session only.

Record each result as you finish the check. A failure needs a note that says what happened:

```sh
python3 tools/native-frontend/owner_results.py mark results-windows.json S5 pass
python3 tools/native-frontend/owner_results.py mark results-windows.json S7 fail \
  --note "NVDA read nothing when the line-ending picker opened; focus moved to its first item"
python3 tools/native-frontend/owner_results.py mark results-windows.json W10 fail --note "the preview window opened behind the workbench and stayed there"
```

## 3. The sessions

The authoritative wording of each check is the `list` output. This section adds what each session needs.

### M: measurements (PV-2, PV-4)

You need a physical machine with a GPU. Record each display's resolution, scale and refresh rate. Then run the kit three times, once per renderer:

```sh
python3 tools/native-frontend/kit.py run --native <native folder>/sorite-native \
  --web <webview folder>/sorite-web --machine physical --runs 3 --out <machine>-auto.json
SORITE_RENDERER=glow python3 tools/native-frontend/kit.py run … --out <machine>-glow.json
SORITE_RENDERER=wgpu python3 tools/native-frontend/kit.py run … --out <machine>-wgpu.json
python3 tools/native-frontend/kit.py check <machine>-auto.json
```

- Start-up, typing and idle memory run on every OS.
- The external `xready` and `xlatency` tools need Linux with X11. Build them with `cargo build --release` in `experiments/native-frontend` and pass `--tools <dir>`.
- **Timing, internal or external.** Every timed figure in the result file says `"timing": "internal"` (measured by a clock inside the app) or `"external"` (measured from outside the process). Only `xready` and `xlatency` are external, and only on X11. On Windows, macOS and Wayland the app's own start-up and input timing is accepted for initial verification (owner decision, PV-7). It is **not** key-to-pixels latency, and the two are never compared. Where external measurement is impossible, the file says so with the reason.
- **The workload matrix outside X11.** On Windows, macOS and Wayland the kit runs the native app's workloads itself: each workload runs through `--perf-workload`, and the app reports its own step timings. For memory, install psutil first (`python3 -m pip install psutil`). The kit then records the process tree's USS, or RSS where USS can't be read, and names which one it is. Without psutil, memory is recorded as unavailable. Three workloads need extra handling:
  - `ai`: when the kit prints "press Send in the AI preview now", press Send. Note any delay in the result note, because it adds to the workload's time.
  - `windows`: the kit starts two instances itself, and records the memory of each tree along with each app's own report.
  - `language`: pass `--fake-lsp <ide-fake-lsp>`, built with `cargo build --release -p ide-core --bin ide-fake-lsp`. Without it, the kit records the workload as skipped, with the reason.
  - The WebView app's workloads also need the X11 driver, so outside X11 its start-up, typing and memory figures are the comparison.
- Pass `--portable` on X11 to run that same procedure there. This lets you compare it with the driver's figures on one machine.

**M4, start-up with a slow session.** `tools/native-frontend/slow_start.py make DIR` writes a project of 24 files of 8 MiB and a last session that reopens them all, so the splash has real work to cover (no delay is added to the app). `slow_start.py perf --native BIN --dir DIR --runs 3` prints one `--perf-startup` line per run. Run it once right after restarting the machine (cold) and once straight after (warm). On Linux, `--cold` run as root drops the file cache instead of a restart. Note the drive type, and which runs were cold, in the check's note.

The figures are advisory (NF-027 condition 6). Mark M1–M3 as `pass` when `check` accepts the file, and attach the JSON.

### S: screen readers (PV-3, PV-5)

Run S1–S11 once with each reader:
- Windows: NVDA and Narrator;
- macOS: VoiceOver;
- Linux: Orca on X11 and on Wayland.

Use the fixtures of the [screen-reader protocol](./screen-reader-protocol.md). Record the reader's version with `--assistive`.

Checkpoint C deferred three limits until there is real screen-reader evidence: popups and pickers drawn inside the window, the accessibility rectangles of off-screen text, and long lines in large documents. S2 and S7 test them directly. Write exactly what the reader said in the note, even when you mark `pass`, because the owner decides from these notes whether each limit must be fixed before the switch.

### I: input methods (PV-3, PV-6)

Run I1–I2 on each system:
- Japanese, Pinyin and Korean;
- the system emoji picker;
- dead keys and AltGr;
- on Linux, both IBus and Fcitx 5.

Follow the [input-method protocol](./input-method-protocol.md). Name every input method and its version in `--assistive`.

### W: real windows (PV-1, PV-8 to PV-14)

- Run W2–W11 at 100, 150 and 200 % (W1), with one change of display while the app is open.
- W4 to W9 cover the Phase 3 features wired into the native workbench during NF-027: context menus, Welcome and recent projects, New Project and Clone, status-bar pickers, coverage, and settings export and import.
- W10 on Windows and macOS: the Markdown preview opens in its own window beside the workbench (dev builds ship `sorite-preview-host` next to `sorite`). An extension web panel must show its refusal ("not available on … yet", naming WebRTC) and load nothing; that is a pass for the panel half (PV-12, PV-13).
- W11: the splash and first launch in a real window. Make two fixtures with `slow_start.py make` (`--theme dark` and `--theme light`) and start the app with `SORITE_CONFIG_DIR` set to each fixture's `config` folder. Then start it with `SORITE_CONFIG_DIR` set to a new empty folder for first launch. The CI screenshots of both are VM evidence only (ledger, Phase 3 038).

## 4. Return the results

```sh
python3 tools/native-frontend/owner_results.py summary results-windows.json > results-windows.md
```

The summary lists each check with its state and note, and counts the pending checks. A file whose machine is not `physical` says that it clears no rows. Send both the `.json` and the `.md` (and the kit JSON files from session M). Attach them to the NF-027 thread, or commit them under `docs/docs/roadmap/data/nf027-results/`.

Each file becomes one section of the [validation ledger](../roadmap/native-frontend-validation.md#nf-027), with these parts:
- the conditions;
- what passed;
- what failed, with the note as its reproduction;
- the pending rows it clears.

A row is cleared only by a `physical` file on the platform that the row names. Every failure is recorded, and none of them blocks the WebView default, which stays an acceptable outcome.
