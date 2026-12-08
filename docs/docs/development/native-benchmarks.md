---
title: Native-platform benchmarks
---

# Native-platform benchmarks (WebView candidate)

The Phase 2.5 measurements ([feasibility evidence](../roadmap/phase-2-5-feasibility.md)) all come from one Linux VM with software rendering (llvmpipe). WebView2 on Windows, WKWebView on macOS and WebKitGTK on a real GPU may behave very differently. This page explains how to measure them so that the results can be compared with the VM. **No native numbers exist yet.** Record what you measure, including failures, and never fill a table with estimates.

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
| The egui app, same machine: `axiom --perf-startup FILE`, `--perf-idle-memory 5 FILE`, `--perf-typing 300 FILE` | [Benchmarking](benchmarking.md) | The baseline |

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
cargo build --release -p axiom-desktop        # egui baseline: target/release/axiom(.exe)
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
