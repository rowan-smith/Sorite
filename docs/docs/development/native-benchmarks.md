---
title: Native-platform benchmarks
---

# Native-platform benchmarks

The Phase 2.5 measurements ([feasibility evidence](../roadmap/phase-2-5-feasibility.md)) all come from one Linux VM with software rendering (llvmpipe). WebView2 on Windows, WKWebView on macOS and WebKitGTK on a real GPU may behave very differently. The sections below the measurement kit explain how to measure the WebView workbench so that the results can be compared with the VM. **No native numbers exist yet.** Record what you measure, including failures, and never fill a table with estimates.

## Measure your own machine {#own-machine}

A [development build](#development-builds-of-the-native-app) of the native app brings the kit with it. You need Python 3.10 or later and nothing else, not even the source code.

1. Unpack the archive into a new folder and open a terminal in it. On macOS, clear the quarantine flag first: `xattr -dr com.apple.quarantine .`
2. Plug a laptop in, close other programs, and run:

   ```sh
   python3 measure/kit.py measure      # Windows: py measure\kit.py measure
   ```

3. Windows open and close by themselves for two to five minutes. Leave the machine alone until the summary appears.
4. The summary is **everything** the file will hold. Answer `y` to save it, anything else to save nothing.

It works in a made-up project in a temporary folder and opens none of your files. The result holds the machine's description and the figures. It has no source text, and no folder, account or machine names: a path that turns up in an error message is replaced by its hash. The kit sends nothing.

| Part | What it says |
|---|---|
| Start, typing, idle memory | How long until Sorite can be used, the work for each key, memory of one small file |
| Nine workloads in a window | Opening 50 files, scrolling, two panes, a tree and Search Everywhere over 5,000 files, 30 times opening and closing a large file, ten seconds of nothing, a flood of terminal output, and a language server's answers. Each with memory before and after, and the tree with the time between two frames |
| The core without a window | Editing and parsing at several sizes, and for the 5,000 files: indexing, a changed file, symbols and references |

The language server is Sorite's own stand-in, so that part is Sorite's share of the time, not that of a real server. The times come from inside Sorite. The time from the key to the light on the screen is not among them ([Limits](#kit-limits)).

### Send a result {#send-a-result}

You choose whether to share the file. Read it first: it is plain text. To send it, open an issue in the repository titled "Measurements" and attach it. Everyone who can see the issue can read the file. Say in a sentence what else was running and anything odd you saw.

### Review a result {#review-a-result}

The file comes from someone else, so it is read and never run.

1. `python3 tools/native-frontend/kit.py review FILE`. It refuses a file that is larger than 8 MiB, lacks a condition, or still names a path. Otherwise it prints the machine's class and the medians.
2. Check that the commit is one of ours and that the SHA-256 of the app is that of `sorite-native` in that commit's archive. If not, it was another program: say so and stop.
3. Look at the power supply and the renderer. A laptop on its battery, or a software renderer on a machine with a graphics card, is worth a second run before anything is concluded.
4. Keep the file as `docs/docs/roadmap/data/hardware/<class>-<commit>.json` and add a row to [Results by class of machine](../performance.md#hardware).

Figures are only compared within a class, such as `windows-x64-physical`. A result of a virtual machine or a CI runner is kept as such and never stands for a physical one. The kit itself records a virtual machine as virtual, whatever `--machine` says.

### Limits {#kit-limits}

- From the key to the screen is measured outside Sorite on X11 only (`xlatency`, below), and needs the repository.
- The time between two frames is Sorite's own. Whether each reached the screen in step with its refresh is not known.
- Memory is what the system reports for Sorite's own process: the proportional share on Linux, the physical footprint on macOS, the private commit on Windows. These are different things, so they are not compared across systems.

## Native application and the measurement kit

The native application (`sorite`, [ADR 0044](../adr/0044-native-workbench-and-editor.md)) is measured with one command, the kit. It runs the same workloads on the native app and, when given, the WebView app, and writes one result file with the machine's conditions.

```sh
# Release builds of the app and of the external tools (X11 only)
cargo build --release -p sorite-desktop
(cd experiments/native-frontend && cargo build --release -p xlatency)

python3 tools/native-frontend/kit.py run \
  --native target/release/sorite \
  --web path/to/sorite-web \
  --tools experiments/native-frontend/target/release \
  --machine physical --runs 3 --out result.json
python3 tools/native-frontend/kit.py check result.json
```

`--web` is optional. `--only self,workloads,external` and `--workloads open50,split,...` narrow a run. `check` rejects a file without its conditions; `run` checks what it wrote.

### What the kit measures

Figures with different boundaries are never compared with each other. Each row in the result file says its boundary.

| Part | Boundary | Platforms |
|---|---|---|
| Start-up, typing (`--perf-startup`, `--perf-typing 200` on 100 KB) | Inside the app: process start to first frame presented; UI pass and frame CPU per keystroke | All |
| Idle memory (`--perf-idle-memory 12`) | Process tree with its scopes, from `/proc`, on Linux; Sorite's own process on Windows and macOS | All |
| Workload matrix (`apps/desktop-web/scripts/workloads.py`) | Steps inside the app; memory and CPU of the process tree | Linux, X11 |
| The same workloads run by the app (`--portable`, and `measure`) | Steps inside the app; its own memory and processor time at each mark | All |
| `sorite-perf` (`measure`) | The core without a window | All |
| `xready`, `xlatency` | Outside the process: spawn to a stable editor picture; key handed to the X server to changed pixels | X11 only |

The native app runs every workload of the WebView matrix it has (`open50`, `typing`, `files`, `terminal`, `ai`, `language`), plus `split`, `multiselect` (10 carets), `idle` (a 10 s window after 5 s of settling), and two native-only workloads added for the unified UI (UI-001): `panels` (show eight tool windows in turn, ten rounds: step `show_view`) and `search` (a workspace text search to its last result: step `search`). `conversations` (AW-013, native only) opens and scrolls conversations of 300 and 10,000 messages, opens 18 more, and types while messages are being saved; it needs Sorite AI on. The WebView app has no equivalent of the last two, so its figures are recorded as missing. Workloads only the WebView app has (`lifecycle`, `ipc`) are skipped for the native app.

:::warning External measurement on Windows, macOS and Wayland
There is no equivalent of `xready` and `xlatency` there yet. On those systems the kit records the app's own start-up and typing figures only, which have a different boundary. The [pending verification table](../roadmap/native-frontend-validation.md#pending-verification) tracks this.
:::

### Memory by scope

The native app reports its idle memory split by [budget scope](../roadmap/native-frontend-migration.md#performance-budgets-and-regression-criteria) (`"metric": "memory_scopes"`, PSS on Linux):

| Field | Meaning |
|---|---|
| `whole_tree_kib` | The app and every child process |
| `frontend_overhead_kib` | The app process less the documents' text |
| `document_text_kib` | Bytes of open documents' text (the core document cost the app can count) |
| `language_services` | Each language server process, by name |
| `other_processes_kib` | Children that are not language servers (terminals, tasks) |

The document figure counts text only; the core's other per-document state (syntax trees, undo) is still inside the frontend line. The split is computed in `ide_workbench::scopes`.

### Conditions

Every result file (format 3) has `os`, `os_version`, `arch`, `power` (mains or battery), `cpu`, `logical_cpus`, `memory_gib`, `machine` (physical, virtual or CI runner, as stated by the person running it), `renderer`, `commit`, `binaries` (SHA-256; `run` also writes the path), `display_server`, `display_resolution`, `display_scale`, `refresh_rate_hz`, `gpu` and `gpu_driver`. A condition the kit cannot read is written as `{"unavailable": reason}`, never left out. On Linux it reads `xrandr`, `xrdb` and `glxinfo` (package `mesa-utils`); on Windows, WMI; on macOS, `system_profiler`.

### Development builds of the native app

CI builds unsigned, unpublished archives of the native app beside the WebView ones (job **Native dev build**), for Linux x64, Windows x64 and macOS arm64 and x64. Each holds the binary, `README`, `LICENSE`, `THIRD_PARTY_NOTICES` and `BUILD-INFO.json`, made by `tools/native-frontend/package_dev_build.py`. The folder `measure/` in it is [the kit](#own-machine) with `sorite-perf` and `ide-fake-lsp`, about 20 MB of the archive. After packing, CI unpacks each archive and runs `measure` from it.

## What to measure

The same workloads as 004G and 004K, on the same commit, on each machine:

| Measurement | How | Where it comes from |
|---|---|---|
| Startup by stage: bare WebView, Tauri with a blank page, React workbench, CodeMirror, full | `native_bench.py --only startup` | The app's own marks (any OS) |
| Typing: keystroke to next frame, JS transaction, IPC round trip (100 KB and 900 KB Rust) | `native_bench.py --only typing` | The app (any OS) |
| Open latency by size, edit + undo, 10 MB open/close cycles | `native_bench.py --only bridge` | The app (any OS) |
| Idle memory of the whole process tree, 5 s and 60 s after start | OS tools below | Per OS |
| Idle CPU over 10 s and 60 s, editor focused | OS tools below | Per OS |
| Memory after 20, 100 and 500 open/close cycles | `--perf-cycles 500` plus OS tools below | Per OS |
| The egui app, same machine: `sorite --perf-startup FILE`, `--perf-idle-memory 5 FILE`, `--perf-typing 300 FILE` | [Benchmarking](benchmarking.md) | The baseline |

`apps/desktop-web/scripts/native_bench.py` uses only the Python standard library and works on all three platforms. The other scripts in that folder (`compare.py`, `idle_cpu.py`, `memory_cycles.py`, `startup_breakdown.py`, `sandbox_check.py`) read `/proc` and are Linux only.

## Building

Use the same commit and release builds everywhere. Instead of building, you can use a CI [development build](web-dev-builds.md) of the commit; record its `BUILD-INFO.json`. Build the egui baseline and `bare_wry` yourself, as below.

```sh
cd apps/desktop-web
npm ci && npm run build
cd src-tauri
cargo build --release                         # target/release/sorite-web(.exe)
cargo build --release --example bare_wry      # target/release/examples/bare_wry(.exe)
cd ../../..
cargo build --release -p sorite-desktop        # egui baseline: target/release/sorite(.exe)
```

Prerequisites, beyond Rust (see `rust-toolchain.toml`) and Node 22:

- **Windows 10/11:** the MSVC build tools and the Evergreen WebView2 runtime (included in Windows 11). Record the WebView2 version: `(Get-Item "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application\*\msedgewebview2.exe").VersionInfo.ProductVersion`.
- **macOS 13 or later:** the Xcode command line tools. Record the WebKit version: `defaults read /System/Library/Frameworks/WebKit.framework/Resources/Info.plist CFBundleVersion`.
- **Linux with a GPU:** `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libsoup-3.0-dev`, and the vendor's GL driver. Record `pkg-config --modversion webkit2gtk-4.1`, `glxinfo -B` (renderer string, which must not be llvmpipe), the session type (`echo $XDG_SESSION_TYPE`) and the kernel.

## Running

Prepare each machine the same way: on AC power, with the performance power profile, no other applications open, and the display at its native resolution and scale. Run every measurement twice in the same session and keep both results.

```sh
python3 apps/desktop-web/scripts/native_bench.py \
  apps/desktop-web/src-tauri/target/release/sorite-web \
  --bare apps/desktop-web/src-tauri/target/release/examples/bare_wry \
  --runs 10 --label "<machine>" > native-<machine>.jsonl
```

On Linux with a GPU, the app's `--renderer auto` keeps WebKit's GPU renderer. Also run with `--app-arg=--renderer --app-arg=software` and with `--env WEBKIT_DISABLE_DMABUF_RENDERER=1`, under both Wayland and X11 (`--env GDK_BACKEND=x11`) where available, so that [renderer configuration](../roadmap/phase-2-5-feasibility.md#renderer-configuration) can be decided from real data. On Windows, release builds use the GUI subsystem; their JSON output still reaches a redirected stdout. If nothing is printed, rerun with a debug build and say so in the results.

**Cold starts:** reboot, wait two minutes, then start once. Also flush caches where the OS allows it: `sudo purge` on macOS; `echo 3 | sudo tee /proc/sys/vm/drop_caches` on Linux. On Windows, only a reboot gives a cold start.

## Memory and CPU by platform

Start the app with a file open (`sorite-web --config <fresh dir> <file>`), leave the editor focused, and do not touch the machine.

**Windows (PowerShell).** The WebView2 browser and renderer processes are `msedgewebview2.exe` descendants of the app. Sum the tree by parent id:

```powershell
$root = (Start-Process -PassThru .\sorite-web.exe -ArgumentList '--config',"$env:TEMP\sw-cfg","$PWD\small.rs").Id
Start-Sleep 5
function Tree($id) { $id; Get-CimInstance Win32_Process -Filter "ParentProcessId=$id" | ForEach-Object { Tree $_.ProcessId } }
$ids = Tree $root
# Private working set per process and in total
Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains $_.IDProcess } |
  Select-Object IDProcess, Name, @{n='PrivateMiB'; e={[math]::Round($_.WorkingSetPrivate / 1MB, 1)}}
# CPU seconds over 10 s, per process
$before = @{}; Get-Process -Id $ids | ForEach-Object { $before[$_.Id] = $_.TotalProcessorTime.TotalSeconds }
Start-Sleep 10
Get-Process -Id $ids | Select-Object Id, ProcessName, @{n='CpuSeconds'; e={$_.TotalProcessorTime.TotalSeconds - $before[$_.Id]}}
```

Report private working set per process and in total, and CPU seconds over the window per process. Task Manager's "Memory (active private working set)" column gives the same figure for a check.

**macOS.** WKWebView's content, networking and GPU processes are XPC services started by launchd, so they are not children of the app. Find the ones started for it by name and start time, and measure them with `footprint`, which is the same measure as Activity Monitor's Memory column:

```sh
./sorite-web --config /tmp/sw-cfg small.rs & APP=$!; sleep 5
WEB=$(pgrep -n -f com.apple.WebKit.WebContent); NET=$(pgrep -n -f com.apple.WebKit.Networking); GPU=$(pgrep -n -f com.apple.WebKit.GPU)
footprint -p $APP -p $WEB -p $NET -p $GPU          # per-process and total footprint
ps -o pid,time,comm -p $APP,$WEB,$NET,$GPU; sleep 10; ps -o pid,time,comm -p $APP,$WEB,$NET,$GPU   # CPU time over 10 s
```

Check that each WebKit pid appeared after the app started (`ps -o lstart -p PID`) and that no other app using WebKit (Safari, Mail) is running.

**Linux with a GPU.** Use the VM's scripts unchanged: `compare.py --app NAME=PATH[:ENV=V]`, `idle_cpu.py` and `memory_cycles.py`, which read PSS and per-thread CPU from `/proc`. Report GPU-process CPU too if the driver has one.

**Memory after open/close cycles, any OS:** `sorite-web --config <dir> --perf-cycles 500 <folder with a 10 MB file>` prints a `{"progress":"mem ..."}` line at each checkpoint (start, before, 20, 100 and 500 cycles, 30 s idle) and pauses 2 s there. Take the memory reading above at each line.

## Manual platform checks

CI covers what an unattended runner can (see [platform runs](../roadmap/phase-2-5-migration.md#platform-runs)). These need a person at the machine, on the same build:

- **Dialogs.** Open Folder… shows the system chooser; Cancel changes nothing, choosing a folder opens it. Trust the workspace from the status bar: the native confirmation has Cancel first, and Return or Escape cancels.
- **DPI.** At 100 %, 150 % and 200 % scale, and moving the window between monitors of different scale: text and the caret stay sharp and aligned, clicks land on the character under the pointer.
- **IME.** With the system's Japanese, Chinese or Korean input method, compose and commit in the editor; the candidate window sits at the caret and undo removes the committed text in one step.
- **Screen reader.** With Narrator (Windows), VoiceOver (macOS) or Orca (Linux): the activity bar buttons, editor tabs and dialogs are announced by name, and the editor reads its current line.
- **Clipboard and shortcuts.** Copy from the editor into another app and back; the shortcuts shown in the command palette work (Cmd on macOS).

`scripts/a11y_tree_check.py` and `scripts/cleanup_check.py` also run on a desktop machine and print what they found.

## Reporting

Add a section per machine to the feasibility evidence, with:

- The machine: CPU, RAM, GPU and driver, display resolution and scale, OS version, WebView version, commit, build mode, power settings.
- Medians and p95 for every timing (max for latency), sample counts, warm or cold.
- The raw JSON lines, attached or committed under `docs/docs/roadmap/data/`, so the numbers can be recomputed.
- Anything that failed or could not be measured, and why.

The advisory targets are unchanged: idle under 150 MiB (about 200 MiB at first), warm startup under 300 ms, cold startup under 1 s, input p95 under 25 ms, near-zero idle CPU. They remain advisory, and no CI gate depends on them.
