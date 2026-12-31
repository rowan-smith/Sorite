---
title: Remaining manual verification
sidebar_label: Remaining manual verification
---

# Remaining manual verification (end of Phase 5)

This page lists every mandatory check that the engineering baseline `18d34f33` could not run itself. On 2026-12-17 the owner deferred all of them to **the end of Phase 5**, together with making the native workbench the default frontend (the WebView build stays as the browser and cloud version). For each one it gives the machine, tools, build and commands. It is the single list to work from. The detailed steps stay in the [owner-run kit](./owner-run-kit.md) and the two protocols, and this page links to them instead of repeating them.

:::warning[Required, not waived]

Every row is **deferred, not waived** (owner decision 2026-12-17). The rows are required for the final acceptance at the end of Phase 5, and nothing in this list blocks work before then. A result from a CI runner, the development VM or any other virtual machine never clears a hardware row. Record those as `--machine virtual` or `--machine ci-runner`.

:::

## What is not on this list

These were decided by the owner and need no manual check now:

| Item | Disposition |
|---|---|
| Real Java debugging, stepped Java prediction | Approved deferral to P4-026 |
| Independent binary reproducibility (MV-6) | Approved deferral to P4H-012 |
| Advisory performance attribution and unmeasured 039 metrics (MV-7) | Approved deferral to the existing Phase 4H packages (P4H-001, P4H-004, P4H-007, P4H-012). The hardware measurements in session M below are still required |
| macOS IPC fuzz timeout (P2-8) | Moved to P4H-014 |
| Extension web panels on Windows and macOS | Refused by design until reviewed containment (PV-13); W10 checks the refusal only |

## Machines

| Machine | Needed for | Must have |
|---|---|---|
| **A. Windows x64, physical**, GPU | M, S, I, W, R, C | Windows 11; NVDA and Narrator; Microsoft Japanese IME, Pinyin, Korean; a second display or a 150 % / 200 % scale; Git, Python 3.10+, `psutil` |
| **B. macOS Apple silicon, physical** | M, S, I, W, R | VoiceOver; Japanese, Pinyin and Korean input sources; Retina display plus one non-Retina or scaled display; Git, Python 3.10+, `psutil`; Xcode command-line tools (`lldb-dap`) |
| **C. macOS Intel, physical** (or Rosetta on B, recorded as Rosetta) | X | Any supported macOS. Hardware is the default; a Rosetta run is recorded as Rosetta and does not count as Intel hardware |
| **D. Linux x86_64, physical**, GPU, X11 and Wayland sessions | M, S, I, W, K | Orca; IBus and Fcitx 5 with Japanese, Pinyin, Korean; GNOME Keyring (or KWallet) that locks; Git, Python 3.10+, `psutil`; the X11 tools `xready` and `xlatency` (built from `experiments/native-frontend`) |

All four need a clone of the repository at the commit under test, for `tools/` and the fixtures.

## Builds

1. Make fresh development builds of the commit under test when the checks run. CI keeps artifacts for 14 days, so the builds of run 49898027119 (`18d34f33`) will have expired by the end of Phase 5.

   ```sh
   gh workflow run ci.yml --ref claude/project-thread-yyz7ay -f tier=extended -f dev_builds=true
   ```

2. From that run's artifacts, download per machine: `sorite-native-experimental-<target>` and `sorite-web-experimental-<target>`. The targets are `x86_64-pc-windows-msvc` (A), `aarch64-apple-darwin` (B), `x86_64-apple-darwin` (C) and `x86_64-unknown-linux-gnu` (D).
3. Check each archive before use: `sha256sum -c *.sha256` (or `shasum -a 256 -c` on macOS), then `python3 tools/packaging/devarchive.py verify-dir <folder>`. `BUILD-INFO.json` must name the commit under test.
4. Record the commit under test. It will be later than `18d34f33`; the owner decides which revision the end-of-Phase-5 acceptance covers.

## Checklist

Each row says where its result goes. Kit rows use `owner_results.py`; the result files go to `docs/docs/roadmap/data/nf027-results/` or the NF-027 thread, as the [kit](./owner-run-kit.md#4-return-the-results) says.

### Owner-run kit (MV-4; PV-1 to PV-15, UV-1 to UV-6)

| Session | Checks | Machines | Command to start | Clears |
|---|---|---|---|---|
| M, measurements | M1–M4 | A, B, D | `kit.py run --native … --web … --machine physical --runs 3`, once per renderer (auto, glow, wgpu); `slow_start.py perf` cold and warm | PV-2, PV-4, PV-7, UV-1; hardware performance for 039 |
| S, screen readers | S1–S11 per reader | A (NVDA, Narrator), B (VoiceOver), D (Orca, X11 and Wayland) | [Screen-reader protocol](./screen-reader-protocol.md) | PV-3, PV-5; popup, rectangle and long-line limits decided from the notes |
| I, input methods | I1–I2 per input method | A, B, D (IBus and Fcitx 5) | [Input-method protocol](./input-method-protocol.md) | PV-3, PV-6 |
| W, real windows | W1–W11 at 100, 150 and 200 % | A, B, D (X11 and Wayland) | `owner_results.py list --session W` | PV-1, PV-8 to PV-12, PV-14, UV-2 to UV-6; W10 checks the PV-13 refusal |

Start each machine with:

```sh
python3 tools/native-frontend/owner_results.py new --platform <windows|macos|linux-x11|linux-wayland> \
  --machine physical --tester "<name>" --assistive "<readers and input methods with versions>" \
  --build <native folder>/BUILD-INFO.json --out results-<machine>.json
```

### Other physical checks

| Id | Check | Machine | How | Pass when |
|---|---|---|---|---|
| C1 | **Windows console windows (P0 fix)** | A | Open a mixed project (Rust, .NET, Python, Node) in the native build; run tasks, tests, a debug session and Git operations; open the terminal | No console window flashes or stays open; Task Manager shows no orphaned `conhost.exe` after closing the project |
| K1 | **Credential store unlock flows** | A (Credential Manager), B (Keychain), D (Secret Service) | Save a run-configuration secret and an AI key; lock the store (log out of the keyring, or lock the Keychain); restart Sorite and use the secret | Locked shows as locked (not unavailable) with a reason; unlocking lets the next use succeed; Windows refuses with a reason when the store fails, with no file fallback |
| X1 | **Intel macOS execution (MV-5)** | C | `./sorite-native --version`, `./sorite-web --version`, then open a folder in each and type | Both print `Sorite 0.1.0 · Development build · <commit>`; both open a window and edit. Record "hardware" or "Rosetta" |
| D1 | **Install, launch and first launch from the archive** | A, B, C, D | Unpack, start with an empty config folder (`SORITE_CONFIG_DIR`), go through first launch | First-launch dialog once; no missing-library or signing error except the documented quarantine step on macOS |
| L1 | **Loss of power** (kept open when P4H-014 was accepted) | A, B, D | While Sorite saves a large file, writes its index and stores settings, cut the power (not a shutdown); start again; repeat ten times | Every saved file is the old or the new one, whole; settings, conversations and the recovery of unsaved text are there; a damaged index is made again and nothing else asks for help |
| L2 | **A session of a working day** (kept open when P4H-014 was accepted) | A, B, D | Work for eight hours in the native build; note its memory each hour | Recorded with machine and figures; nothing hangs and memory comes to rest |

### Real tools on macOS and Windows (MV-3)

**R1 passed for Rust, .NET and Python:** run [50027591970](https://github.com/rowan-smith/Sorite/actions/runs/50027591970) on `56aa82d5` passed on both systems ([Phase 3 acceptance, MV-3](../roadmap/phase-3-acceptance.md#mv-3)). The owner reopened MV-3: Java, JS/TS, C/C++ and native-workbench workflows must also run on both systems on CI now. R2 on physical machines stays deferred to the end of Phase 5.

| Route | Covers | How |
|---|---|---|
| **R1, CI on hosted runners** | Rust, .NET and Python core suites; debugpy; lldb-dap (macOS); netcoredbg (Windows); desktop first frame | `gh workflow run ci.yml --ref <branch> -f tier=extended -f real_tools_other_os=true`, job "Real tools (macos-latest / windows-latest, manual)". This job is advisory in the workflow today, so a failing leg must be read and recorded, not skipped over. Hosted runners are CI evidence, not physical evidence |
| **R2, on machines A and B** | All six ecosystems, through the core and the native app | Install the tools listed in `.github/workflows/ci.yml` ("Real toolchains" job). Then run `cargo test -p ide-core --test <suite> -- --ignored --test-threads=1` for `rust_real`, `dotnet_real`, `python_real`, `java_real`, `javascript_real`, `cpp_real`, `tests_real` (with `TESTS_REAL_REQUIRED=1`), `debug_real` and `acceptance_real` (with `ACCEPTANCE_REAL_REQUIRED=1`). For the native app, run `cargo test -p sorite-desktop acceptance -- --ignored --test-threads=1` |

**R1 ran on 2026-12-17:** run 50027591970 on `56aa82d5` (attempt 2) passed on hosted macOS arm64 and Windows x64 runners ([results](../roadmap/phase-3-acceptance.md#mv-3)). Not covered: Java, JS/TS and C/C++ language services, builds and tests; lldb-dap on Windows; netcoredbg on macOS; and the native app's real-tool workflows on either system. The review's MV-3 named every real-tool suite, so these gaps are still open. The owner decides whether R1 plus R2 for the missing ecosystems is enough, or whether all of R2 is required.

## When everything is in

1. Each result file becomes a section of the [native validation ledger](../roadmap/native-frontend-validation.md#nf-027) or the [Phase 3 ledger](../roadmap/phase-3-validation.md). Every failure is recorded with its note.
2. The [Phase 3 acceptance trace](../roadmap/phase-3-acceptance.md#outstanding) and the [native acceptance trace](../roadmap/native-frontend-acceptance.md) clear only the rows these results cover.
3. An independent review of that evidence comes before the final acceptance at the end of Phase 5.
