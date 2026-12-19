#!/usr/bin/env python3
"""NF-021: Markdown preview reclamation in the native window.

Runs `sorite --perf-workload preview` on a folder with a Markdown file and
samples the whole process tree (workbench, preview host and its web
processes) from /proc at each of the workload's marks:

    before      README.md open, no preview yet
    open_N      the preview of cycle N shows its page (N = 1, 20, 100)
    after_N     30 s after cycle N's preview was closed

and prints one JSON report: memory at each mark, the processes present,
the open time of the first preview and of the later ones, and how far each
`after_N` is above `before` (the task's limit is 15 MiB).

Memory is PSS from /proc on Linux, USS (memory private to each process,
from psutil) on Windows, and RSS on macOS, where USS needs root (psutil
is refused the task port of another process); the report names which.
A mark where no process could be read, or where a process was refused,
makes the report `ok: false`: a silent zero is never a measurement. On
macOS WebKit starts its web processes as system services rather than as
children of the preview host, so the WebKit processes started after the
workbench are counted with its tree.

Needs a display (on Linux run it under `xvfb-run -a`) and the preview host
next to the binary (`sorite-preview-host`, built from apps/preview-host) or
in SORITE_PREVIEW_HOST. Windows and macOS need `pip install psutil`.

    xvfb-run -a python3 tools/perf/preview_reclamation.py target/perf/release/sorite
"""

from __future__ import annotations

import argparse
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

LINUX = Path("/proc/self/smaps_rollup").exists()
MAC = sys.platform == "darwin"
METRIC = "PSS" if LINUX else "RSS (psutil)" if MAC else "USS (psutil)"

PAGE = 4096
LIMIT_MIB = 15.0
MARKS = ["before", "open_1", "after_1", "open_20", "after_20", "open_100", "after_100"]


def readme() -> str:
    """A Markdown file with the kinds of blocks the preview draws."""
    parts = ["# Preview reclamation\n\nA file for the `preview` workload.\n"]
    for i in range(40):
        parts.append(
            f"## Section {i}\n\nSome *emphasis*, **strong** text, `code` and a "
            f"[link](#section-{(i + 1) % 40}).\n\n"
            f"- item one\n- item two\n  - nested\n\n"
            f"```rust\nfn section_{i}() -> u32 {{\n    {i}\n}}\n```\n\n"
            f"| a | b |\n|---|---|\n| {i} | {i * i} |\n\n> A quote in section {i}.\n"
        )
    return "\n".join(parts)


def tree(root: int) -> list[int]:
    if not LINUX:
        import psutil
        try:
            top = psutil.Process(root)
            pids = [root] + [c.pid for c in top.children(recursive=True)]
        except psutil.Error:
            return []
        if sys.platform == "darwin":
            # WebKit's XPC services (WebContent, Networking, GPU) started
            # since the workbench: launchd's children, not the host's.
            since = top.create_time()
            for p in psutil.process_iter(["name", "create_time"]):
                if (p.info["name"] or "").startswith("com.apple.WebKit") and (p.info["create_time"] or 0) >= since:
                    pids.append(p.pid)
        return pids
    kids: dict[int, list[int]] = {}
    for d in Path("/proc").iterdir():
        if d.name.isdigit():
            try:
                ppid = int((d / "stat").read_text().rsplit(")", 1)[1].split()[1])
                kids.setdefault(ppid, []).append(int(d.name))
            except (OSError, ValueError, IndexError):
                pass
    out, stack = [], [root]
    while stack:
        p = stack.pop()
        out.append(p)
        stack.extend(kids.get(p, []))
    return out


def sample(root: int) -> dict:
    total_kib = 0
    names: list[str] = []
    refused: list[int] = []
    for pid in tree(root):
        if not LINUX:
            import psutil
            try:
                p = psutil.Process(pid)
                if MAC:
                    total_kib += p.memory_info().rss // 1024
                else:
                    total_kib += p.memory_full_info().uss // 1024
                names.append(p.name())
            except psutil.NoSuchProcess:
                pass  # ended between listing and reading
            except psutil.Error:
                refused.append(pid)
            continue
        try:
            for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    total_kib += int(line.split()[1])
            names.append(Path(f"/proc/{pid}/comm").read_text().strip())
        except (OSError, ValueError, IndexError):
            pass
    out = {"mib": round(total_kib / 1024, 1), "processes": sorted(names)}
    if refused:
        out["refused"] = refused
    return out


def run(binary: str, tmp: Path, timeout: float) -> dict:
    folder = tmp / "ws"
    folder.mkdir()
    (folder / "README.md").write_text(readme())
    cfg = tmp / "cfg"
    cfg.mkdir()
    (cfg / "trust.toml").write_text(f"trusted = [{json.dumps(str(folder.resolve()))}]\n")
    env = dict(os.environ, SORITE_CONFIG_DIR=str(cfg))
    env.setdefault("RUST_LOG", "info")
    # The app's log is kept and its tail printed when the run fails, so a
    # failure on a runner says why (the preview host not starting, ...).
    log_path = tmp / "sorite.log"
    log_file = open(log_path, "w", encoding="utf-8", errors="replace")
    proc = subprocess.Popen(
        [binary, "--perf-workload", "preview", str(folder)],
        stdout=subprocess.PIPE, stderr=log_file, text=True, env=env,
    )
    lines: queue.Queue = queue.Queue()

    def read() -> None:
        assert proc.stdout
        for line in proc.stdout:
            lines.put(line)
        lines.put(None)

    threading.Thread(target=read, daemon=True).start()
    marks: dict[str, dict] = {}
    report: dict | None = None
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            line = lines.get(timeout=1)
        except queue.Empty:
            continue
        if line is None:
            break
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if "progress" in msg:
            marks[msg["progress"]] = sample(proc.pid)
            print(f"{msg['progress']}: {marks[msg['progress']]['mib']} MiB", file=sys.stderr)
        elif msg.get("metric") == "workload":
            report = msg
    if proc.poll() is None:
        proc.kill()
    proc.wait()
    log_file.close()
    if not (report and report.get("ok")):
        tail = log_path.read_text(encoding="utf-8", errors="replace").splitlines()[-60:]
        print("--- sorite log (last 60 lines) ---", file=sys.stderr)
        for line in tail:
            print(line, file=sys.stderr)
    unread = sorted(m for m, v in marks.items() if not v["processes"] or v.get("refused"))
    out: dict = {"ok": bool(report and report.get("ok")) and bool(marks) and not unread,
                 "platform": sys.platform, "memory": METRIC, "workload": report, "marks": marks}
    if unread:
        out["unreadable_marks"] = unread
    if "before" in marks:
        base = marks["before"]["mib"]
        out["above_before_mib"] = {
            m: round(marks[m]["mib"] - base, 1) for m in MARKS[1:] if m in marks
        }
        out["within_limit"] = all(
            out["above_before_mib"].get(f"after_{n}", float("inf")) <= LIMIT_MIB
            for n in (1, 20, 100)
        )
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("binary", help="the native sorite binary")
    parser.add_argument("--timeout", type=float, default=900.0)
    args = parser.parse_args()
    if not LINUX:
        try:
            import psutil  # noqa: F401
        except ImportError:
            print("needs psutil off Linux: pip install psutil", file=sys.stderr)
            return 2
    with tempfile.TemporaryDirectory(prefix="preview-reclamation-") as tmp:
        out = run(args.binary, Path(tmp), args.timeout)
    print(json.dumps(out, indent=1))
    return 0 if out["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
