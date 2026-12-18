#!/usr/bin/env python3
"""NF-009 measurement kit: one command that runs the same measurements on
the native application and the WebView application and writes one result
file with the machine's conditions. Advisory; nothing here is a CI gate.

    python3 tools/native-frontend/kit.py run --native target/release/sorite \
        [--web apps/desktop-web/src-tauri/target/release/sorite-web] \
        [--tools DIR_WITH_xlatency_AND_xready] [--fake-lsp PATH] \
        [--workloads open50,split,...] [--runs 3] [--machine physical] --out result.json

    python3 tools/native-frontend/kit.py check result.json
    python3 tools/native-frontend/kit.py selftest

What runs, and its boundary (figures with different boundaries are never
compared with each other):

  startup     the app's own --perf-startup: process start to first frame
              presented, as the app measures it (every OS)
  typing      the app's own --perf-typing 200 on a 100 KB Rust file: per
              frame UI pass and frame CPU, inside the app (every OS)
  memory      --perf-idle-memory 12: process tree after 12 s idle, and the
              native app's split by budget scope (Linux: /proc)
  workloads   apps/desktop-web/scripts/workloads.py, the WebView workbench's
              matrix, on both apps (Linux, X11: /proc and xdotool); on
              Windows, macOS and Wayland (or with --portable) the native
              app runs each workload itself and reports its own timing,
              with memory from psutil when installed
  external    xready and xlatency from outside the process: spawn to a
              stable editor picture, key press to changed pixels (X11 only;
              build them with `cargo build --release` in
              experiments/native-frontend, then pass --tools)

Every timed result says `"timing": "internal"` (a clock inside the app)
or `"external"` (outside the process); the two are never compared. Every
condition in CONDITIONS is written; one that cannot be read here is
written as {"unavailable": reason}, never left out. `check` rejects a file
with a missing condition, and `run` checks what it wrote.
"""
import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / "apps/desktop-web/scripts"

FORMAT = 2
# Metrics that time something: each says whether the clock was inside the
# app ("internal") or outside the process ("external"), never compared
# with each other (PV-7, owner decision 2026-12-16). Format 2 added it.
TIMED = {"startup", "typing", "workload", "xready", "xlatency", "external"}
CONDITIONS = [
    "os", "os_version", "cpu", "logical_cpus", "memory_gib", "machine",
    "display_resolution", "display_scale", "refresh_rate_hz", "display_server",
    "gpu", "gpu_driver", "renderer", "commit", "binaries",
]
# The WebView matrix's workloads that measure only its page or bridge.
WEB_ONLY = {"lifecycle", "ipc"}
# Workloads only the native app has (UI-001: the frozen WebView workbench
# gains no new workloads); their WebView figures are recorded as missing.
NATIVE_ONLY = {"panels", "search", "notifications"}


def sh(*cmd: str, timeout: float = 20) -> str | None:
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return out.stdout.strip() if out.returncode == 0 else None


def have(value, reason: str) -> dict:
    return {"value": value} if value not in (None, "", []) else {"unavailable": reason}


# ---- conditions ---------------------------------------------------------------

def linux_display() -> dict:
    out = {}
    server = "wayland" if os.environ.get("WAYLAND_DISPLAY") else ("x11" if os.environ.get("DISPLAY") else None)
    out["display_server"] = have(server, "no DISPLAY or WAYLAND_DISPLAY")
    xr = sh("xrandr", "--current") if os.environ.get("DISPLAY") else None
    res = rate = None
    if xr:
        for line in xr.splitlines():
            if "*" in line:
                parts = line.split()
                res = parts[0]
                rate = next((p.rstrip("*+") for p in parts[1:] if "*" in p), None)
                break
    out["display_resolution"] = have(res, "xrandr unavailable or no current mode")
    out["refresh_rate_hz"] = have(float(rate) if rate and float(rate) > 0 else None,
                                  "xrandr reported no rate (a virtual X server such as Xvfb has none)")
    scale = os.environ.get("GDK_SCALE") or os.environ.get("QT_SCALE_FACTOR")
    dpi = sh("xrdb", "-query")
    if not scale and dpi:
        for line in dpi.splitlines():
            if line.startswith("Xft.dpi:"):
                scale = round(float(line.split()[1]) / 96, 2)
    out["display_scale"] = have(float(scale) if scale else (1.0 if xr else None),
                                "no scale setting and no X server to ask")
    gl = sh("glxinfo", "-B") if os.environ.get("DISPLAY") else None
    gpu = driver = None
    if gl:
        for line in gl.splitlines():
            if "OpenGL renderer string" in line:
                gpu = line.split(":", 1)[1].strip()
            if "OpenGL version string" in line:
                driver = line.split(":", 1)[1].strip()
    if not gpu:
        lspci = sh("lspci")
        if lspci:
            gpu = "; ".join(line.split(": ", 1)[1] for line in lspci.splitlines() if "VGA" in line or "3D controller" in line) or None
    out["gpu"] = have(gpu, "no glxinfo or lspci output")
    out["gpu_driver"] = have(driver, "glxinfo unavailable (install mesa-utils)")
    return out


def windows_display() -> dict:
    ps = sh("powershell", "-NoProfile", "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion,CurrentHorizontalResolution,"
            "CurrentVerticalResolution,CurrentRefreshRate | ConvertTo-Json -Compress", timeout=60)
    v = {}
    if ps:
        try:
            data = json.loads(ps)
            v = data[0] if isinstance(data, list) else data
        except json.JSONDecodeError:
            v = {}
    res = (f"{v['CurrentHorizontalResolution']}x{v['CurrentVerticalResolution']}"
           if v.get("CurrentHorizontalResolution") else None)
    dpi = sh("powershell", "-NoProfile", "-Command",
             "(Get-ItemProperty 'HKCU:\\Control Panel\\Desktop\\WindowMetrics' -ErrorAction SilentlyContinue).AppliedDPI")
    return {
        "display_server": {"value": "windows"},
        "display_resolution": have(res, "no resolution from Win32_VideoController"),
        "refresh_rate_hz": have(v.get("CurrentRefreshRate"), "no refresh rate from Win32_VideoController"),
        "display_scale": have(round(int(dpi) / 96, 2) if dpi and dpi.isdigit() else None, "AppliedDPI not set"),
        "gpu": have(v.get("Name"), "no Win32_VideoController"),
        "gpu_driver": have(v.get("DriverVersion"), "no driver version"),
    }


def mac_display() -> dict:
    raw = sh("system_profiler", "SPDisplaysDataType", "-json", timeout=60)
    gpu = res = rate = None
    scale = None
    if raw:
        try:
            cards = json.loads(raw).get("SPDisplaysDataType", [])
        except json.JSONDecodeError:
            cards = []
        for card in cards:
            gpu = gpu or card.get("sppci_model")
            for d in card.get("spdisplays_ndrvs", []):
                res = res or d.get("_spdisplays_pixels") or d.get("spdisplays_pixelresolution")
                text = d.get("_spdisplays_resolution", "")
                if "@" in text:
                    rate = rate or text.split("@")[1].strip().split()[0]
                if "retina" in str(d.get("spdisplays_pixelresolution", "")).lower():
                    scale = 2.0
    return {
        "display_server": {"value": "macos"},
        "display_resolution": have(res, "system_profiler reported no display"),
        "refresh_rate_hz": have(float(rate) if rate else None, "system_profiler reported no rate"),
        "display_scale": have(scale or (1.0 if res else None), "no display"),
        "gpu": have(gpu, "system_profiler reported no GPU"),
        "gpu_driver": {"unavailable": "macOS does not expose a driver version"},
    }


def machine_kind(given: str | None) -> dict:
    if given:
        return {"value": given, "source": "stated by the person running the kit"}
    if os.environ.get("GITHUB_ACTIONS") == "true":
        return {"value": "ci-runner"}
    virt = sh("systemd-detect-virt") if platform.system() == "Linux" else None
    if virt and virt != "none":
        return {"value": "virtual", "detail": virt}
    if virt == "none":
        return {"value": "physical", "source": "systemd-detect-virt"}
    return {"unavailable": "cannot tell physical from virtual here; pass --machine"}


def memory_gib() -> float | None:
    system = platform.system()
    if system == "Linux":
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                return round(int(line.split()[1]) / 1024 / 1024, 1)
    if system == "Darwin":
        b = sh("sysctl", "-n", "hw.memsize")
        return round(int(b) / 1024 ** 3, 1) if b else None
    if system == "Windows":
        b = sh("powershell", "-NoProfile", "-Command", "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory")
        return round(int(b) / 1024 ** 3, 1) if b and b.isdigit() else None
    return None


def cpu_name() -> str | None:
    if platform.system() == "Linux":
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    if platform.system() == "Darwin":
        return sh("sysctl", "-n", "machdep.cpu.brand_string")
    return platform.processor() or None


def digest(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def conditions(apps: dict, machine: str | None, renderers: dict) -> dict:
    system = platform.system()
    display = {"Linux": linux_display, "Windows": windows_display, "Darwin": mac_display}.get(system, lambda: {})()
    c = {
        "os": {"value": system},
        "os_version": {"value": platform.platform()},
        "cpu": have(cpu_name(), "no CPU name"),
        "logical_cpus": have(os.cpu_count(), "unknown"),
        "memory_gib": have(memory_gib(), "no total memory"),
        "machine": machine_kind(machine),
        "renderer": have(renderers, "no app reported its renderer"),
        "commit": have(os.environ.get("GITHUB_SHA") or sh("git", "-C", str(ROOT), "rev-parse", "HEAD"), "not a git checkout"),
        "binaries": {"value": {name: {"path": path, "sha256": digest(path)} for name, path in apps.items()}},
    }
    c.update(display)
    for key in CONDITIONS:
        c.setdefault(key, {"unavailable": f"not read on {system}"})
    return c


# ---- checking -----------------------------------------------------------------

def problems(doc) -> list[str]:
    out = []
    if not isinstance(doc, dict):
        return ["not a JSON object"]
    if doc.get("format") != FORMAT:
        out.append(f"format is {doc.get('format')!r}, expected {FORMAT}")
    cond = doc.get("conditions")
    if not isinstance(cond, dict):
        return out + ["no conditions"]
    for key in CONDITIONS:
        entry = cond.get(key)
        if not isinstance(entry, dict) or not (("value" in entry) ^ ("unavailable" in entry)):
            out.append(f"condition {key}: missing, or neither one value nor one stated reason")
        elif "unavailable" in entry and not str(entry["unavailable"]).strip():
            out.append(f"condition {key}: unavailable without a reason")
    results = doc.get("results")
    if not isinstance(results, list):
        out.append("no results list")
        return out
    for i, r in enumerate(results):
        if not isinstance(r, dict) or r.get("metric") not in TIMED or "skipped" in r:
            continue
        if r.get("timing") not in ("internal", "external"):
            out.append(f"result {i} ({r.get('metric')}): timing is neither internal nor external")
        elif not str(r.get("boundary") or r.get("unavailable") or "").strip():
            out.append(f"result {i} ({r.get('metric')}): no boundary or reason")
    return out


def check(path: str) -> int:
    try:
        doc = json.loads(Path(path).read_text())
    except (OSError, json.JSONDecodeError) as err:
        print(f"{path}: unreadable: {err}")
        return 2
    found = problems(doc)
    for p in found:
        print(f"{path}: {p}")
    if found:
        print(f"{path}: REJECTED")
        return 2
    print(f"{path}: conditions complete, {len(doc['results'])} results")
    return 0


# ---- measurements -------------------------------------------------------------

RUST_LINE = "    let value = compute(alpha, beta, gamma); // a line of ordinary code\n"


def app_argv(kind: str, binary: str, cfg: Path, *args: str) -> tuple[list[str], dict]:
    env = dict(os.environ)
    if kind == "native":
        env["SORITE_CONFIG_DIR"] = str(cfg)
        return [binary, *args], env
    return [binary, "--config", str(cfg), *args], env


def json_lines(argv: list[str], env: dict, timeout: float = 180) -> list[dict]:
    try:
        out = subprocess.run(argv, capture_output=True, text=True, env=env, timeout=timeout).stdout
    except subprocess.TimeoutExpired:
        return [{"metric": "error", "error": f"timed out after {timeout} s"}]
    rows = []
    for line in out.splitlines():
        line = line.strip()
        if line.startswith("{"):
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError:
                pass
    return rows


def samples(tmp: Path) -> tuple[Path, Path]:
    """Write the sample files afresh: a small file and a 100 KB one."""
    ws = tmp / "self"
    ws.mkdir(exist_ok=True)
    small = ws / "small.rs"
    small.write_text("fn main() {\n    println!(\"hello\");\n}\n")
    big = ws / "r100k.rs"
    big.write_text("fn f() {\n" + RUST_LINE * (100_000 // len(RUST_LINE)) + "}\n")
    return small, big


def self_reported(kind: str, binary: str, tmp: Path, runs: int) -> list[dict]:
    small, big = samples(tmp)
    rows = []

    def cfg() -> Path:
        d = tmp / f"cfg-{kind}-{time.monotonic_ns()}"
        d.mkdir()
        return d

    for run in range(runs):
        for metric, args in [("startup", ["--perf-startup", str(small)]),
                             ("typing", ["--perf-typing", "200", str(big)])]:
            argv, env = app_argv(kind, binary, cfg(), *args)
            for r in json_lines(argv, env):
                r.update({"app": kind, "run": run, "timing": "internal", "boundary": "inside the app"})
                rows.append(r)
    argv, env = app_argv(kind, binary, cfg(), "--perf-idle-memory", "12", str(small))
    for r in json_lines(argv, env, timeout=120):
        r.update({"app": kind, "run": 0, "boundary": "process tree (/proc)" if platform.system() == "Linux" else "none"})
        rows.append(r)
    return rows


def driver():
    """The WebView workbench's workload driver (frozen; used unchanged
    except for one probe). Its `toolchain_settings` looks for the string
    "managedToolchains" in the binary to tell builds before 013C, which
    refused a `[toolchains]` table; current builds no longer contain that
    string, so the probe said no and the language workload silently ran
    against rustup's real rust-analyzer instead of the fake server, and
    timed out (NF-027). Both apps measured here are later builds."""
    sys.path.insert(0, str(SCRIPTS))
    import workloads as wl

    wl.toolchain_settings = lambda binary: True
    return wl


def x11() -> bool:
    return platform.system() == "Linux" and bool(os.environ.get("DISPLAY")) and not os.environ.get("WAYLAND_DISPLAY")


def workloads(apps: dict, names: list[str], runs: int, fake_lsp: str | None, tmp: Path) -> list[dict]:
    if not x11() or not shutil.which("xdotool"):
        return portable_workloads(apps, names, runs, tmp, fake_lsp)
    wl = driver()

    folder = tmp / "wl" / "ws"
    folder.parent.mkdir()
    wl.make_folder(folder)
    provider = wl.Provider(2000)
    rows = []
    for name in names:
        for kind, binary in apps.items():
            if (kind == "native" and name in WEB_ONLY) or (kind == "web" and name in NATIVE_ONLY):
                continue
            # The driver knows the native app by its old label, "egui".
            frontend = "egui" if kind == "native" else "web"
            for run in range(runs):
                if name == "windows":
                    r = wl.run_windows(frontend, binary, folder, provider, tmp)
                else:
                    r = wl.run_one(frontend, binary, name, folder, provider, fake_lsp, tmp)
                r.pop("marks", None)
                r.update({"app": kind, "run": run, "timing": "internal",
                          "boundary": "steps inside the app; memory and CPU from /proc"})
                rows.append(r)
                print(json.dumps({k: r.get(k) for k in ("app", "name", "run", "ok")}), flush=True)
    return rows


def portable_windows(binary: str, folder: Path, provider, wl, tmp: Path) -> dict:
    """Two instances on two folders, as the X11 driver's `windows`: each
    idles 15 s and prints its own memory; psutil samples both trees."""
    procs, own = [], []
    for i, ws in enumerate([folder, folder.parent / "ws2"]):
        cfg = tmp / f"cfg-portable-win{i}-{time.monotonic_ns()}"
        wl.make_config(cfg, ws, provider, False)
        env = dict(os.environ, SORITE_CONFIG_DIR=str(cfg))
        target = ws / ("main.rs" if i == 0 else "f00.rs")
        procs.append(subprocess.Popen([binary, "--perf-idle-memory", "15", str(target)], stdout=subprocess.PIPE,
                                      stderr=subprocess.DEVNULL, text=True, env=env))
        time.sleep(5)
    time.sleep(3)
    both = [tree_memory(p.pid) for p in procs]
    for p in procs:
        try:
            out, _ = p.communicate(timeout=60)
        except subprocess.TimeoutExpired:
            p.kill()
            out, _ = p.communicate()
        own += [json.loads(line) for line in out.splitlines() if line.startswith("{")]
    return {"metric": "workload", "name": "windows", "ok": True, "first_memory": both[0],
            "second_memory": both[1], "app_reported": own}


def tree_memory(pid: int) -> dict:
    """The process tree's memory with psutil when it is installed, named
    by what each platform reports: USS where psutil can read it, otherwise
    RSS. Never PSS (only Linux has it); unavailable without psutil."""
    try:
        import psutil  # optional: pip install psutil
    except ImportError:
        return {"unavailable": "psutil is not installed (pip install psutil); the app's own figures still apply"}
    try:
        root = psutil.Process(pid)
        procs = [root, *root.children(recursive=True)]
        total, kind = 0, "uss"
        for p in procs:
            try:
                info = p.memory_full_info()
                total += getattr(info, "uss", 0) or info.rss
                if not getattr(info, "uss", 0):
                    kind = "rss"
            except (psutil.AccessDenied, psutil.NoSuchProcess):
                info = p.memory_info()
                total += info.rss
                kind = "rss"
        return {"value": round(total / 2**20, 1), "measure": f"{kind} MiB, process tree (psutil)"}
    except Exception as e:  # noqa: BLE001  a sample that fails is recorded, not fatal
        return {"unavailable": f"psutil could not read the tree: {e}"}


def portable_workloads(apps: dict, names: list[str], runs: int, tmp: Path,
                       fake_lsp: str | None = None) -> list[dict]:
    """The workload matrix where the X11 driver cannot run (Windows, macOS,
    Wayland): the native app runs each workload itself (`--perf-workload`)
    and reports its own step timings, which are internal timing. Memory is
    sampled with psutil when installed and labelled with its measure. The
    AI workload waits for a person to press Send in the preview, as the
    kit prints. The WebView app is driven only by the X11 driver."""
    wl = driver()  # folder, provider and configuration only

    folder = tmp / "wl" / "ws"
    folder.parent.mkdir()
    wl.make_folder(folder)
    provider = wl.Provider(2000)
    rows: list[dict] = []
    binary = apps["native"]
    for kind in apps:
        if kind != "native":
            rows.append({"metric": "workload", "app": kind, "skipped": "the WebView app's workloads need the X11 driver"})
    # The language workload's server: a copy of ide-fake-lsp named as the
    # server (no shell wrapper, so it works on Windows too).
    server = None
    if fake_lsp:
        bin_dir = tmp / "bin"
        bin_dir.mkdir(exist_ok=True)
        server = bin_dir / ("rust-analyzer.exe" if platform.system() == "Windows" else "rust-analyzer")
        shutil.copy2(fake_lsp, server)
    for name in names:
        if name in WEB_ONLY:
            continue
        if name == "language" and server is None:
            rows.append({"metric": "workload", "app": "native", "name": name,
                         "skipped": "pass --fake-lsp (ide-fake-lsp) for the language workload"})
            continue
        for run in range(runs):
            if name == "windows":
                r = portable_windows(binary, folder, provider, wl, tmp)
                r.update({"app": "native", "run": run, "timing": "internal",
                          "boundary": "two instances idle 15 s; memory from psutil and as each app reports it"})
                rows.append(r)
                continue
            cfg = tmp / f"cfg-portable-{name}-{time.monotonic_ns()}"
            uses_server = name == "language" and wl.toolchain_settings(binary)
            wl.make_config(cfg, folder, provider, name in wl.TRUSTED, server if uses_server else None)
            env = dict(os.environ, SORITE_CONFIG_DIR=str(cfg))
            if server is not None:
                env["PATH"] = f"{server.parent}{os.pathsep}{env.get('PATH', '')}"
            proc = subprocess.Popen([binary, "--perf-workload", name, str(folder)], stdout=subprocess.PIPE,
                                    stderr=subprocess.DEVNULL, text=True, env=env)
            report, peak = None, None
            missing = {"unavailable": "the app reported no progress marks to sample at"}
            deadline = time.time() + 400
            assert proc.stdout
            for line in proc.stdout:
                if time.time() > deadline:
                    break
                line = line.strip()
                if not line.startswith("{"):
                    continue
                try:
                    msg = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if "progress" in msg:
                    m = tree_memory(proc.pid)
                    if "value" not in m:
                        missing = m
                    elif peak is None or m["value"] > peak["value"]:
                        peak = m
                    if msg["progress"] == "approve":
                        print("AI workload: press Send in the AI preview now.", flush=True)
                elif msg.get("metric") == "workload":
                    report = msg
            if proc.poll() is None:
                proc.kill()
            proc.wait()
            shutil.rmtree(cfg, ignore_errors=True)
            r = report or {"metric": "workload", "name": name, "ok": False, "error": f"no report (exit {proc.returncode})"}
            r.pop("marks", None)
            r.update({"app": "native", "run": run, "timing": "internal",
                      "boundary": "steps inside the app (--perf-workload); no external driver on this platform",
                      "memory_peak": peak or missing})
            rows.append(r)
            print(json.dumps({k: r.get(k) for k in ("app", "name", "run", "ok")}), flush=True)
    return rows


def external(apps: dict, tools: str | None, tmp: Path) -> list[dict]:
    """The approach of measure_renderers.py: xready from spawn to a stable
    picture of the editor area, xlatency from a key press handed to X to a
    changed row (window focused with xdotool; a 1280-wide screen)."""
    if not tools:
        return [{"metric": "external", "skipped": "no --tools given (xready, xlatency)"}]
    if not x11():
        return [{"metric": "external", "timing": "external", "unavailable": "external measurement exists for X11 "
                 "only; on Wayland, Windows and macOS the app's own startup and typing figures (timing: internal) "
                 "are accepted for initial verification (owner, PV-7); they are not key-to-pixels latency"}]
    rows = []
    small, big = samples(tmp)
    for kind, binary in apps.items():
        cfg = tmp / f"cfg-x-{kind}-{time.monotonic_ns()}"
        cfg.mkdir()
        argv, env = app_argv(kind, binary, cfg, str(small))
        ready = Path(tools) / "xready"
        if ready.exists():
            for r in json_lines([str(ready), "400", "100", "600", "300", "20000", "--", *argv], env, timeout=60):
                r.update({"metric": "xready", "app": kind, "timing": "external", "boundary": "outside the process (X11)"})
                rows.append(r)
        latency = Path(tools) / "xlatency"
        if latency.exists() and shutil.which("xdotool"):
            # A fresh configuration: the killed xready runs leave backups,
            # and a recovery prompt would cover the row being measured.
            cfg = tmp / f"cfg-l-{kind}-{time.monotonic_ns()}"
            cfg.mkdir()
            argv, env = app_argv(kind, binary, cfg, str(big))
            proc = subprocess.Popen(argv, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                time.sleep(6)
                win = (sh("xdotool", "search", "--onlyvisible", "--pid", str(proc.pid)) or "").split()
                if win:
                    # Focus the window, then click into the editor so it
                    # has keyboard focus (as measure_c.py does).
                    sh("xdotool", "windowfocus", "--sync", win[0])
                    time.sleep(0.2)
                    sh("xdotool", "mousemove", "700", "400", "click", "1")
                    time.sleep(0.3)
                    out = sh(str(latency), "0", "380", "1280", "40", "100", "120", timeout=300) or ""
                    for line in out.splitlines():
                        if line.startswith("{"):
                            r = json.loads(line.replace("NaN", "null"))
                            r.update({"metric": "xlatency", "app": kind, "timing": "external",
                                      "boundary": "outside the process (X11)"})
                            rows.append(r)
                else:
                    rows.append({"metric": "xlatency", "app": kind, "skipped": "window not found"})
            finally:
                proc.kill()
                proc.wait()
    return rows


def run(a) -> int:
    apps = {"native": a.native}
    if a.web:
        apps["web"] = a.web
    for path in apps.values():
        if not Path(path).is_file():
            print(f"no such binary: {path}")
            return 2
    tmp = Path(tempfile.mkdtemp(prefix="nf-kit-"))
    results = []
    try:
        for kind, binary in apps.items():
            if "self" in a.only:
                results += self_reported(kind, binary, tmp, a.runs)
        if "workloads" in a.only:
            names = a.workloads.split(",")
            results += (portable_workloads(apps, names, a.runs, tmp, a.fake_lsp) if a.portable
                        else workloads(apps, names, a.runs, a.fake_lsp, tmp))
        if "external" in a.only:
            results += external(apps, a.tools, tmp)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    renderers = {r["app"]: r["renderer"] for r in results if r.get("metric") == "startup" and r.get("renderer")}
    doc = {
        "format": FORMAT,
        "tool": "tools/native-frontend/kit.py",
        "advisory": "measurements are advisory and never a CI gate",
        "conditions": conditions(apps, a.machine, renderers),
        "results": results,
    }
    Path(a.out).write_text(json.dumps(doc, indent=1) + "\n")
    return check(a.out)


def selftest() -> int:
    good = {"format": FORMAT, "results": [],
            "conditions": {k: {"value": 1} for k in CONDITIONS}}
    assert problems(good) == [], problems(good)
    missing = json.loads(json.dumps(good))
    del missing["conditions"]["refresh_rate_hz"]
    assert any("refresh_rate_hz" in p for p in problems(missing))
    empty = json.loads(json.dumps(good))
    empty["conditions"]["gpu"] = {"unavailable": " "}
    assert any("gpu" in p for p in problems(empty))
    both = json.loads(json.dumps(good))
    both["conditions"]["renderer"] = {"value": "glow", "unavailable": "x"}
    assert any("renderer" in p for p in problems(both))
    assert problems({"format": FORMAT, "results": []}) == ["no conditions"]
    timed = json.loads(json.dumps(good))
    timed["results"] = [{"metric": "startup", "boundary": "inside the app"}]
    assert any("internal nor external" in p for p in problems(timed))
    timed["results"][0]["timing"] = "internal"
    assert problems(timed) == [], problems(timed)
    timed["results"].append({"metric": "workload", "skipped": "no driver"})
    assert problems(timed) == [], problems(timed)
    print("kit selftest: ok")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--native", required=True, help="the native application (sorite)")
    r.add_argument("--web", help="the WebView application (sorite-web)")
    r.add_argument("--tools", help="folder with xready and xlatency (X11)")
    r.add_argument("--fake-lsp", help="ide-fake-lsp, for the language workload")
    r.add_argument("--workloads", default="open50,tabs,scroll,large,longline,split,multiselect,idle,terminal")
    r.add_argument("--only", default="self,workloads,external")
    r.add_argument("--runs", type=int, default=3)
    r.add_argument("--machine", choices=["physical", "virtual", "ci-runner"])
    r.add_argument("--portable", action="store_true",
                   help="run the workloads the way the kit does off X11 (the app's own timing), even on X11")
    r.add_argument("--out", required=True)
    c = sub.add_parser("check")
    c.add_argument("file")
    sub.add_parser("selftest")
    a = ap.parse_args()
    if a.cmd == "check":
        return check(a.file)
    if a.cmd == "selftest":
        return selftest()
    a.only = set(a.only.split(","))
    return run(a)


if __name__ == "__main__":
    sys.exit(main())
