#!/usr/bin/env python3
"""A controlled slow start for the native workbench (Phase 3 038).

Startup is slowed by real work only, with no delay added to the product. The
fixture's last session reopens many large source files (``startup.mode =
"restoreSession"``). Reading and decoding them keeps the ``Tabs`` stage running
after the first frame, so the splash shows in a real window under the same
rules as on a slow drive.

    slow_start.py make DIR [--files 24] [--mib 8] [--theme dark|light]
    slow_start.py run --native BIN --dir DIR --out OUT [--scale 2] [--seconds 6]
    slow_start.py perf --native BIN --dir DIR [--runs 3] [--cold]

``make`` writes DIR/project (the files) and DIR/config: settings, the recent
project with its tabs, and a first-launch record, so first launch does not
cover the splash.

``run`` starts the binary on the current X11 display (Linux) and captures the
screen every 40 ms with ImageMagick's ``import`` into OUT. ``--scale`` sets
``WINIT_X11_SCALE_FACTOR``, for high-DPI scaling.

``perf`` prints each run's ``--perf-startup`` line. With ``--cold`` it drops the
file cache first (``/proc/sys/vm/drop_caches``, needs root), so the run reads
the files from disk. Without it, runs after the first read from the cache.

The figures are advisory. Record the machine, display, scale, renderer and
build with them, and say whether it was a VM or physical hardware.
"""

import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

THEMES = {"dark": "builtin.dark", "light": "builtin.light"}


def toml_str(text: str) -> str:
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def make(a) -> int:
    root = Path(a.dir).resolve()
    project, config = root / "project", root / "config"
    if root.exists():
        shutil.rmtree(root)
    (project / "src").mkdir(parents=True)
    config.mkdir()
    line = "    let value = compute(index, \"a line of generated source text\"); // {n}\n"
    per_file = a.mib * 1024 * 1024
    tabs = []
    for i in range(a.files):
        path = project / "src" / f"generated_{i:02}.rs"
        with path.open("w", encoding="utf-8") as f:
            written, n = 0, 0
            while written < per_file:
                chunk = "".join(line.format(n=n + k) for k in range(1000))
                f.write(chunk)
                written += len(chunk)
                n += 1000
        tabs.append(path)
    (project / "Cargo.toml").write_text("[package]\nname = \"slow-start\"\nversion = \"0.1.0\"\n", encoding="utf-8")
    (config / "settings.toml").write_text(
        "[startup]\nmode = \"restoreSession\"\nsplash = true\n\n"
        f"[appearance]\ncolor_theme = {toml_str(THEMES[a.theme])}\n",
        encoding="utf-8")
    entry = [
        "[[entries]]",
        f"id = {toml_str(str(project))}",
        "kind = \"folder\"",
        f"path = {toml_str(str(project))}",
        "name = \"project\"",
        f"opened = {int(time.time())}",
        "tabs = [" + ", ".join(toml_str(str(t)) for t in tabs) + "]",
        f"active_tab = {toml_str(str(tabs[-1]))}",
    ]
    (config / "recent-projects.toml").write_text("version = 1\n\n" + "\n".join(entry) + "\n", encoding="utf-8")
    (config / "first-launch.toml").write_text("at = 0\nversion = \"fixture\"\nskipped = true\n", encoding="utf-8")
    print(f"{a.files} files of {a.mib} MiB in {project}; config {config}")
    return 0


def env_for(a, scale=None) -> dict:
    env = dict(os.environ, SORITE_CONFIG_DIR=str(Path(a.dir).resolve() / "config"))
    if scale:
        env["WINIT_X11_SCALE_FACTOR"] = str(scale)
    return env


def run(a) -> int:
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    proc = subprocess.Popen([a.native], env=env_for(a, a.scale),
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    start = time.monotonic()
    n = 0
    try:
        while time.monotonic() - start < a.seconds:
            ms = int((time.monotonic() - start) * 1000)
            subprocess.run(["import", "-window", "root", str(out / f"frame-{n:03}-{ms:05}ms.png")],
                           stderr=subprocess.DEVNULL, check=False)
            n += 1
            time.sleep(0.04)
    finally:
        proc.terminate()
        proc.wait(timeout=10)
    print(f"{n} captures in {out}")
    return 0


def perf(a) -> int:
    for _ in range(a.runs):
        if a.cold:
            if not sys.platform.startswith("linux"):
                print("--cold drops the file cache on Linux only: restart the machine for a cold run",
                      file=sys.stderr)
                return 2
            subprocess.run(["sync"], check=True)
            Path("/proc/sys/vm/drop_caches").write_text("3\n", encoding="utf-8")
        r = subprocess.run([a.native, "--perf-startup"], env=env_for(a), capture_output=True, text=True, timeout=120)
        print(next((l for l in r.stdout.splitlines() if '"metric":"startup"' in l), r.stdout.strip()))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("make")
    m.add_argument("dir")
    m.add_argument("--files", type=int, default=24)
    m.add_argument("--mib", type=int, default=8)
    m.add_argument("--theme", choices=sorted(THEMES), default="dark")
    r = sub.add_parser("run")
    r.add_argument("--native", required=True)
    r.add_argument("--dir", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--scale", type=float)
    r.add_argument("--seconds", type=float, default=6.0)
    p = sub.add_parser("perf")
    p.add_argument("--native", required=True)
    p.add_argument("--dir", required=True)
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--cold", action="store_true")
    a = ap.parse_args()
    return {"make": make, "run": run, "perf": perf}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
