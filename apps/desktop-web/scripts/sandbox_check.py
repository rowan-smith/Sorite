#!/usr/bin/env python3
"""004K: what OS-level isolation each process of the WebView candidate has.

Launches BINARY on a workspace, waits for its web process, then for every
process in the tree (bubblewrap's helpers included) reports, from /proc:

- which namespaces (user, pid, net, mnt, ipc, uts, cgroup) differ from the
  host process's;
- the seccomp mode and the no_new_privs flag;
- whether the workspace, the home directory, the app's configuration
  directory and /etc/shadow-like host files are visible through its root;
- how many network interfaces its network namespace has.

Must run as the same user as the app (or root) to read /proc/PID/ns and
/proc/PID/root. Linux only. Prints one JSON object.

With --assert (the regression test), exits non-zero unless every WebKit web
process has its own PID, network and mount namespaces (and a user namespace
when not run as root), a seccomp filter with no_new_privs, only a loopback
interface, and no view of the workspace, the app's configuration or the
directory holding them.

Usage: sandbox_check.py BINARY [--env K=V ...] [--wait 10] [--assert]
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

NAMESPACES = ["user", "pid", "net", "mnt", "ipc", "uts", "cgroup"]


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


def ns(pid: int) -> dict:
    out = {}
    for n in NAMESPACES:
        try:
            out[n] = os.readlink(f"/proc/{pid}/ns/{n}")
        except OSError:
            out[n] = None
    return out


def status(pid: int) -> dict:
    out = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        k, _, v = line.partition(":")
        if k in ("Seccomp", "Seccomp_filters", "NoNewPrivs", "Uid", "CapEff"):
            out[k] = v.strip()
    return out


def visible(pid: int, path: Path) -> bool:
    try:
        return (Path(f"/proc/{pid}/root") / str(path).lstrip("/")).exists()
    except OSError:
        return False


def interfaces(pid: int) -> list[str]:
    try:
        lines = Path(f"/proc/{pid}/net/dev").read_text().splitlines()[2:]
        return [l.split(":")[0].strip() for l in lines]
    except OSError:
        return []


def check(rows: list[dict]) -> int:
    web = [r for r in rows if r["name"].startswith("WebKitWebProces")]
    failures = []
    if not web:
        failures.append("no WebKit web process found")
    need = {"pid", "net", "mnt"} | ({"user"} if os.geteuid() != 0 else set())
    for r in web:
        missing = need - set(r["own_namespaces"])
        if missing:
            failures.append(f"web process {r['pid']} shares namespaces {sorted(missing)} with the host")
        if r.get("Seccomp") != "2" or r.get("NoNewPrivs") != "1":
            failures.append(f"web process {r['pid']}: seccomp {r.get('Seccomp')}, no_new_privs {r.get('NoNewPrivs')}")
        if r["interfaces"] != ["lo"]:
            failures.append(f"web process {r['pid']} has network interfaces {r['interfaces']}")
        for k in ("workspace", "config", "tmp_parent", "ssh"):
            if r["sees"].get(k):
                failures.append(f"web process {r['pid']} can see the {k}")
    for f in failures:
        print("FAIL " + f, file=sys.stderr)
    if not failures:
        print(f"ok   {len(web)} web process(es) isolated", file=sys.stderr)
    return 1 if failures else 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--wait", type=float, default=10)
    ap.add_argument("--assert", dest="check", action="store_true", help="fail unless web processes are isolated")
    a = ap.parse_args()
    env = dict(os.environ)
    for kv in a.env:
        k, _, v = kv.partition("=")
        env[k] = v
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        (ws / "main.rs").write_text("fn main() {}\n")
        cfg = Path(tmp) / "cfg"
        log = open(Path(tmp) / "stderr.txt", "w+")
        proc = subprocess.Popen([a.binary, "--config", str(cfg), str(ws)], stdout=subprocess.DEVNULL,
                                stderr=log, env=env)
        try:
            deadline = time.time() + a.wait
            pids: list[int] = []
            while time.time() < deadline:
                pids = tree(proc.pid)
                if any(Path(f"/proc/{p}/comm").read_text().startswith("WebKitWebProces") for p in pids
                       if Path(f"/proc/{p}/comm").exists()):
                    break
                time.sleep(0.25)
            time.sleep(2)
            pids = tree(proc.pid)
            host_ns = ns(proc.pid)
            probes = {"workspace": ws, "config": cfg, "home": Path.home(), "etc_shadow": Path("/etc/shadow"),
                      "ssh": Path.home() / ".ssh", "tmp_parent": Path(tmp)}
            rows = []
            for p in pids:
                try:
                    comm = Path(f"/proc/{p}/comm").read_text().strip()
                    rows.append({
                        "pid": p, "name": comm,
                        "own_namespaces": [n for n, v in ns(p).items() if v != host_ns[n]],
                        **status(p),
                        "sees": {k: visible(p, v) for k, v in probes.items()},
                        "interfaces": interfaces(p),
                    })
                except OSError:
                    pass
            print(json.dumps({"metric": "sandbox", "processes": rows}, indent=1))
            if a.check:
                status_code = check(rows)
                if status_code:
                    # Show why: the app's own diagnostics, or that it exited.
                    log.flush()
                    log.seek(0)
                    print(f"app exit status: {proc.poll()}; app stderr (tail):", file=sys.stderr)
                    print(log.read()[-4000:], file=sys.stderr)
                return status_code
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
            log.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
