#!/usr/bin/env python3
"""004K: memory across repeated open/close of a large document.

Launches BINARY --perf-cycles N on a workspace holding one generated file,
and at each checkpoint the app announces ("mem before", "mem cycles 20", ...,
"mem idle 30s") samples every process in its tree from /proc:
PSS split into anonymous and file-backed pages, and for each process the
resident size of its main heap ([heap], glibc brk arena). Linux only.

With --trim, each checkpoint is sampled a second time after gdb has called
glibc malloc_trim(0) inside the host process: memory that this releases was
free memory the allocator kept, not live allocations. (Diagnostic only: the
app itself never calls malloc_trim.)

Each cycle mounts the document in the real CodeMirror editor, scrolls to its
end and unmounts the view before the core closes it; the report counts editor
views created, destroyed and garbage collected (FinalizationRegistry), and the
script fails if a closed view was not destroyed. --bridge-only runs the older
004K cycle without mounting an editor.
Usage: memory_cycles.py BINARY [--cycles 500] [--size-mb 10] [--env K=V ...] [--trim] [--bridge-only]
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def tree(root: int) -> list[int]:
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


def sample(pid: int) -> dict | None:
    try:
        name = Path(f"/proc/{pid}/comm").read_text().strip()
        roll = {}
        for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()[1:]:
            k, v = line.split(":", 1)
            roll[k] = int(v.split()[0])
        heap = 0
        current = None
        for line in Path(f"/proc/{pid}/smaps").read_text().splitlines():
            if not line[:1].isupper() or line.startswith("VmFlags"):
                current = line.split()[-1] if len(line.split()) >= 6 else ""
            elif line.startswith("Rss:") and current == "[heap]":
                heap += int(line.split()[1])
        return {"pid": pid, "name": name, "pss_kib": roll.get("Pss", 0), "pss_anon_kib": roll.get("Pss_Anon", 0),
                "pss_file_kib": roll.get("Pss_File", 0), "brk_heap_rss_kib": heap}
    except (OSError, ValueError):
        return None


def judge(growth: float | None, after: float | None, by_itself: float | None, limit: float) -> tuple[str, str]:
    """What is wrong with what is held, and what to say of ordinary cleaning up.

    `growth` is after 30 s without work, `after` once the engine was made to
    collect, both in MiB; `by_itself` the seconds until it had collected every
    closed view without being made to. Held documents fail the check; a late
    collection only warns.
    """
    kept = ""
    if growth is None or after is None:
        kept = "no figure for the web process: nothing was checked"
    elif after > limit:
        kept = (f"the web process holds {after:.0f} MiB more than before, after the engine was made to collect "
                f"(limit {limit:.0f}): something keeps the closed documents")
    late = ""
    if growth is not None and growth > limit:
        when = "not within 150 s" if by_itself is None else f"after {by_itself:.0f} s"
        late = f"{growth:.0f} MiB still held after 30 s without work (limit {limit:.0f}); collected by itself {when}"
    return kept, late


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--cycles", type=int, default=500)
    ap.add_argument("--size-mb", type=int, default=10)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--label", default="")
    ap.add_argument("--trim", action="store_true", help="also sample after gdb calls malloc_trim(0) in the host")
    ap.add_argument("--max-web-growth-mib", type=float, default=None,
                    help="fail if the WebKit web process holds more than this much PSS than before the cycles, "
                         "once the engine was made to collect (H08: catches closed documents kept alive by "
                         "the page). Ordinary cleaning up is reported apart and warned about when it is late")
    ap.add_argument("--bridge-only", action="store_true", help="open/close through the bridge without mounting CodeMirror")
    a = ap.parse_args()
    env = dict(os.environ)
    for kv in a.env:
        k, _, v = kv.partition("=")
        env[k] = v
    line = "The quick brown fox jumps over the lazy dog; 0123456789 abcdefghij.\n"
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        (ws / "big.txt").write_text(line * (a.size_mb * 1_000_000 // len(line) + 1))
        proc = subprocess.Popen([a.binary, "--config", str(Path(tmp) / "cfg"), "--perf-cycles", str(a.cycles),
                                 *(["--diag", "cycles-bridge"] if a.bridge_only else []), str(ws)],
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)
        report = None
        web: dict[str, float] = {}
        assert proc.stdout
        for out in proc.stdout:
            if not out.startswith("{"):
                continue
            rec = json.loads(out)
            label = rec.get("progress", "")
            if isinstance(label, str) and label.startswith("mem "):
                procs = [s for s in (sample(p) for p in tree(proc.pid)) if s]
                print(json.dumps({"metric": "memory_checkpoint", "label": a.label, "checkpoint": label[4:],
                                  "ms": rec.get("ms"), "processes": procs}), flush=True)
                web[label[4:]] = sum(p["pss_kib"] for p in procs if p["name"].startswith("WebKitWebProc")) / 1024
                if a.trim and label != "mem start":
                    subprocess.run(["gdb", "-p", str(proc.pid), "-batch", "-ex", "call (int) malloc_trim(0)"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
                    procs = [s for s in (sample(p) for p in tree(proc.pid)) if s]
                    print(json.dumps({"metric": "memory_checkpoint", "label": a.label, "checkpoint": label[4:] + " trim",
                                      "ms": rec.get("ms"), "processes": procs}), flush=True)
            elif rec.get("metric") == "cycles":
                report = rec
        proc.wait(timeout=60)
    ok = bool(report) and report.get("ok", True)
    growth = web["idle 30s"] - web["before"] if "idle 30s" in web and "before" in web else None
    later = web.get("after a collection")
    after = later - web["before"] if later is not None and "before" in web else None
    if a.max_web_growth_mib is not None:
        kept, late = judge(growth, after, (report or {}).get("collected_by_itself_s"), a.max_web_growth_mib)
        if kept:
            ok = False
            print(kept, file=sys.stderr)
        if late:
            # Not a failure, but it must be seen: an annotation in CI.
            print(f"::warning title=WebView cleans up late::{late}", flush=True)
    print(json.dumps({"label": a.label, "web_growth_mib": None if growth is None else round(growth, 1),
                      "web_growth_after_collection_mib": None if after is None else round(after, 1),
                      **(report or {"metric": "cycles", "error": "no report"}), "ok": ok}), flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
