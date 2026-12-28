#!/usr/bin/env python3
"""013: run the frontend comparison workloads on the egui and WebView apps.

Usage:
  workloads.py --app egui=BIN --app web=BIN [--workloads a,b] [--runs N]
               [--fake-lsp PATH] [--out results.json]

Generates one folder for all runs (50 small Rust files, a 900 KB Rust file,
a 10 MB text file, a 1 MB single line, an AI file and a language file),
starts a local fake AI provider (streams about 2,000 chunks), and runs
`BIN --perf-workload NAME` once per run with a fresh configuration:
indent guides and rainbow brackets on, the AI provider configured, a
profile that stops idle language servers after 5 s, and the folder
trusted for the workloads that need it (terminal, language). For
`language`, `rust-analyzer` on PATH is the repository's fake server.

At each `{"progress": ...}` line the driver samples the app's process tree
from /proc (PSS and CPU seconds). At "approve" it answers the AI request
as a person would: the WebView app's native confirmation with Alt+S, the
egui preview's Send button with a mouse click where the app drew it.
`windows` is driver-only: two instances on two folders.

Linux only (/proc, xdotool), on a display with xdotool. Numbers are advisory; nothing here is a CI gate.
"""
import argparse
import shlex
import json
import os
import queue
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ALL = ["open50", "open100", "tabs", "tabsrandom", "cycles", "workspace", "scroll", "large", "longline", "files",
       "split", "multiselect", "lifecycle", "ipc", "idle", "terminal", "ai", "language", "windows"]
# Workloads only the WebView app can run (egui has one view per document
# and one caret, and no view lifecycle to check).
WEB_ONLY = {"split", "multiselect", "lifecycle", "ipc", "idle"}
TRUSTED = {"terminal", "language"}
# Windows has no sysconf; the kit imports this file there for its folder.
TICK = os.sysconf("SC_CLK_TCK") if hasattr(os, "sysconf") else 100


# ---- the folder --------------------------------------------------------------

def rust_file(index: int, lines: int) -> str:
    out = [f"// generated file {index}", "use std::collections::HashMap;", ""]
    n = 0
    while len(out) < lines:
        out += [
            f"pub fn item_{index}_{n}(input: &[u32]) -> Option<HashMap<u32, Vec<u32>>> {{",
            "    let mut map = HashMap::new();",
            "    for (i, v) in input.iter().enumerate() {",
            "        if v % 3 == 0 {",
            "            map.entry(*v).or_insert_with(Vec::new).push((i as u32) * (v + 1));",
            "        } else if let Some(list) = map.get_mut(&(v / 2)) {",
            "            list.extend([v, v * 2].iter().map(|x| (x + 1) * (x - 1)));",
            "        }",
            "    }",
            "    Some(map)",
            "}",
            "",
        ]
        n += 1
    return "\n".join(out[:lines]) + "\n"


def make_tabs(root: Path) -> None:
    """1,000 files of five languages for `tabs250` to `tabs1000` (P4H-007):
    4 to 7 KB, and each hundredth 200 KB."""
    code = {
        "ts": "export function work{0}(input: number[]): Map<number, number> {{\n  const out = new Map<number, number>();\n"
              "  for (const v of input) {{\n    out.set(v, (out.get(v) ?? {0}) + v * 2);\n  }}\n  return out;\n}}\n\n",
        "py": "def work{0}(values: list[int]) -> dict[int, int]:\n    out = {{}}\n    for v in values:\n"
              "        out[v] = out.get(v, {0}) + v * 2\n    return out\n\n\n",
        "cpp": "std::map<int, int> work{0}(const std::vector<int>& values) {{\n  std::map<int, int> out;\n"
               "  for (int v : values) {{\n    out[v] += v * 2 + {0};\n  }}\n  return out;\n}}\n\n",
        "java": "class Work{0} {{\n  java.util.Map<Integer, Integer> run(int[] values) {{\n"
                "    var out = new java.util.HashMap<Integer, Integer>();\n    for (int v : values) {{\n"
                "      out.merge(v, v * 2 + {0}, Integer::sum);\n    }}\n    return out;\n  }}\n}}\n\n",
    }
    for i in range(1000):
        ending = ("rs", "ts", "py", "cpp", "java")[i % 5]
        folder = root / f"d{i // 100:02}"
        folder.mkdir(parents=True, exist_ok=True)
        large = i % 100 == 0
        if ending == "rs":
            text = rust_file(i, 4000 if large else 150)
        else:
            text = "".join(code[ending].format(n) for n in range(30))
        (folder / f"f{i:04}.{ending}").write_text(text)


def make_folder(root: Path) -> None:
    (root / "many").mkdir(parents=True)
    for i in range(100):
        (root / "many" / f"f{i:02}.rs").write_text(rust_file(i, 150))
    (root / "big.rs").write_text(rust_file(999, 900 * 1024 // 52))
    line = "0123456789 abcdefghij ABCDEFGHIJ (){}[] " * 64
    with (root / "huge.txt").open("w") as f:
        while f.tell() < 10 * 1024 * 1024:
            f.write(line[:100] + "\n")
    (root / "line.txt").write_text(("word " * (1024 * 1024 // 5))[: 1024 * 1024])
    (root / "main.rs").write_text("fn main() {\n    greet();\n}\n\nfn greet() {\n    println!(\"hi\");\n}\n")
    (root / "lang.rs").write_text("fn main() {\n    // ERROR here\n}\n")
    make_files(root / "files")
    if os.name == "nt":
        # `cmd` cannot count: the `terminal` workload prints this instead.
        (root / "numbers.txt").write_text("".join(f"{i}\n" for i in range(1, 200001)))
    # Next to it, so that it is in no other workload: a tree at scale.
    for i in range(5000):
        d = root.parent / "tree" / f"part{i // 100:02}"
        d.mkdir(parents=True, exist_ok=True)
        (d / f"unit{i:04}.rs").write_text(f"pub fn unit_{i}() -> u32 {{\n    {i}\n}}\n")
    make_tabs(root.parent / "tabs")
    # A second folder next to it, for workspace switching and windows.
    second = root.parent / "ws2"
    second.mkdir()
    for i in range(10):
        (second / f"f{i:02}.rs").write_text(rust_file(1000 + i, 150))


def make_files(d: Path) -> None:
    """Kinds of large and long-line files for the `files` workload (H04)."""
    d.mkdir()
    js = "function f{0}(a,b){{var c=[a,b,{0}].map(function(x){{return x*2+\"s{0}\"}});return c.join(\",\")}};"
    with (d / "min.js").open("w") as f:
        i = 0
        while f.tell() < 1024 * 1024:
            f.write(js.format(i))
            i += 1
    with (d / "data.min.json").open("w") as f:
        f.write("[")
        i = 0
        while f.tell() < 1024 * 1024:
            f.write(("," if i else "") + json.dumps({"id": i, "name": f"item {i}", "tags": ["a", "b"], "ok": i % 2 == 0},
                                                    separators=(",", ":")))
            i += 1
        f.write("]")
    with (d / "Cargo.lock").open("w") as f:
        f.write("version = 4\n\n")
        i = 0
        while f.tell() < 2 * 1024 * 1024:
            f.write(f'[[package]]\nname = "crate-{i}"\nversion = "1.{i % 50}.{i % 7}"\n'
                    f'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
                    f'checksum = "{(i * 2654435761) % (1 << 64):064x}"\n'
                    f'dependencies = [\n "crate-{i + 1}",\n "crate-{i + 2}",\n]\n\n')
            i += 1
    with (d / "app.log").open("w") as f:
        i = 0
        while f.tell() < 20 * 1024 * 1024:
            f.write(f"2026-12-08T12:{i // 60 % 60:02}:{i % 60:02}.{i % 1000:03}Z INFO  worker-{i % 16} "
                    f"request id={i:08x} path=/api/items/{i} status=200 took={i % 97}ms\n")
            i += 1
    lines = ["Grüße, señor: naïve café", "日本語のテキストと漢字の行", "emoji 👩‍👩‍👧‍👦 🏳️‍🌈 👍🏽 family",
             "عربي: مرحبا بالعالم 123", "עברית: שלום עולם (mixed) עם English", "combining: e\u0301 a\u0308 o\u0302 n\u0303",
             "math 𝔸𝔹ℂ ∀x∈ℝ: x² ≥ 0", "Ελληνικά και Кириллица"]
    with (d / "unicode.txt").open("w", encoding="utf-8") as f:
        i = 0
        while f.tell() < 1024 * 1024:
            f.write(f"{i:06} {lines[i % len(lines)]} {lines[(i * 3) % len(lines)]}\n")
            i += 1
        # One long mixed-script line at the end.
        f.write(" ".join(lines) * 400 + "\n")
    line = "the quick brown fox jumps over the lazy dog 0123456789 " * 2
    with (d / "f50m.txt").open("w") as f:
        chunk = line + "\n"
        block = chunk * 1000
        while f.tell() < 50 * 1024 * 1024:
            f.write(block)


# ---- fake AI provider ---------------------------------------------------------

class Provider:
    def __init__(self, chunks: int):
        self.requests = 0
        self.received: list[float] = []
        chunk_count = chunks

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *a):  # noqa: N802
                pass

            def do_POST(handler):  # noqa: N802,N805
                handler.rfile.read(int(handler.headers.get("content-length", 0)))
                self.received.append(time.monotonic())
                self.requests += 1
                handler.send_response(200)
                handler.send_header("Content-Type", "text/event-stream")
                handler.end_headers()
                for i in range(chunk_count):
                    text = f"chunk-{i} lorem ipsum dolor "
                    if i % 40 == 39:
                        text += "\n\n"
                    data = {"choices": [{"index": 0, "delta": {"content": text}}]}
                    handler.wfile.write(f"data: {json.dumps(data)}\n\n".encode())
                    handler.wfile.flush()
                end = {"choices": [{"index": 0, "delta": {"content": " END-OF-STREAM"}, "finish_reason": "stop"}]}
                handler.wfile.write(f"data: {json.dumps(end)}\n\ndata: [DONE]\n\n".encode())

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}/v1"


# ---- configuration -----------------------------------------------------------

def make_config(cfg: Path, folder: Path, provider: Provider, trusted: bool,
                server: Path | None = None) -> None:
    cfg.mkdir(parents=True)
    # Since 013D the language server comes from the toolchain service,
    # which ranks rustup's rust-analyzer above one on PATH: the fake
    # server is an explicit override (older builds still find it on PATH).
    override = (
        f'\n[[toolchains.override]]\ntool = "rust-analyzer"\npath = {json.dumps(str(server))}\n'
        if server else ""
    )
    (cfg / "settings.toml").write_text(
        'profile = "perf"\n\n'
        "[editor]\nindent_guides = true\nrainbow_brackets = true\n\n"
        f'[ai]\n[[ai.providers]]\nid = "local"\nkind = "local"\nbase_url = "{provider.url}"\nmodels = ["m"]\n\n'
        '[ai.routes]\nchat = "local/m"\ninline = "local/m"\nedit = "local/m"\n'
        + override
    )
    (cfg / "profiles").mkdir()
    (cfg / "profiles" / "perf.toml").write_text(
        'id = "perf"\nname = "Benchmark"\ndescription = "Stops idle language servers after 5 s."\n'
        'theme = "builtin.dark"\n\n[languages]\nservers = ["*"]\n\n'
        "[resources]\nidle_grace_seconds = 5\nmax_running_services = 4\nmax_restarts = 3\n"
    )
    # The second folder is a recent folder (File > Open Recent).
    (cfg / "workbench.toml").write_text(f"recent = [{json.dumps(str((folder.parent / 'ws2').resolve()))}]\n")
    if trusted:
        (cfg / "trust.toml").write_text(f"trusted = [{json.dumps(str(folder.resolve()))}]\n")


def toolchain_settings(binary: str) -> bool:
    """Whether `binary` reads `[toolchains]` settings (013C and later, which
    also added the managedToolchains capability):
    older builds refuse unknown settings tables."""
    try:
        return b"managedToolchains" in Path(binary).read_bytes()
    except OSError:
        return False


# ---- process sampling --------------------------------------------------------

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


def processes(root: int) -> list[dict]:
    """`root` and everything below it. "Own" is the program itself, a
    program beside it (its hosts) and WebKit's processes; anything else
    (language servers, shells, tools) is external."""
    try:
        home = os.path.dirname(os.readlink(f"/proc/{root}/exe"))
    except OSError:
        return []
    out = []
    for pid in tree(root):
        try:
            fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
            pss = 0
            for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    pss += int(line.split()[1])
            name = Path(f"/proc/{pid}/comm").read_text().strip()
            exe = os.readlink(f"/proc/{pid}/exe")
            own = pid == root or name.startswith("WebKit") or (
                os.path.dirname(exe) == home and "fake" not in os.path.basename(exe))
            out.append({"pid": pid, "name": name, "own": own, "pss_mib": pss / 1024,
                        "cpu_s": (int(fields[11]) + int(fields[12])) / TICK})
        except (OSError, ValueError, IndexError):
            pass
    return out


def thread_cpu(pid: int, seen: dict[int, tuple[str, float]]) -> dict[str, float]:
    """Processor seconds of the program's threads by name ("llvmpipe-3"
    counts as "llvmpipe"): what a workload's figure is made of. `seen`
    keeps the last figure of threads that ended since an earlier call."""
    for task in Path(f"/proc/{pid}/task").glob("*"):
        try:
            head, rest = (task / "stat").read_text().rsplit(")", 1)
        except OSError:
            continue
        name = head.split("(", 1)[1]
        name = "main" if task.name == str(pid) else re.sub(r"[-_ :]*\d+$", "", name)
        fields = rest.split()
        seen[int(task.name)] = (name, (int(fields[11]) + int(fields[12])) / TICK)
    out: dict[str, float] = {}
    for name, cpu in list(seen.values()):
        out[name] = out.get(name, 0.0) + cpu
    return out


def sample(root: int, seen: dict | None = None) -> dict:
    found = processes(root)
    return {"pss_mib": round(sum(p["pss_mib"] for p in found), 1), "cpu_s": round(sum(p["cpu_s"] for p in found), 2),
            "external_pss_mib": round(sum(p["pss_mib"] for p in found if not p["own"]), 1),
            "external_cpu_s": round(sum(p["cpu_s"] for p in found if not p["own"]), 2),
            "threads": thread_cpu(root, {} if seen is None else seen), "processes": [p["name"] for p in found]}


# ---- approvals ---------------------------------------------------------------

def xdotool(*args: str) -> str:
    return subprocess.run(["xdotool", *args], capture_output=True, text=True).stdout.strip()


def approve(frontend: str, pid: int, provider: Provider, before: int, click: list | None) -> bool:
    """Answer the AI confirmation as a person would; True once sent.

    WebView app: the native GTK confirmation, whose accept button "Send"
    has the mnemonic Alt+S. egui app: a mouse click on the preview's Send
    button, at the position the app reported for it."""
    for _ in range(10):
        for _ in range(10):
            time.sleep(0.1)
            if provider.requests > before:
                return True
        if frontend != "egui":  # any WebView build label (A/B runs)
            xdotool("key", "alt+s")
        elif click:
            window = xdotool("search", "--onlyvisible", "--pid", str(pid)).splitlines()
            if not window:
                continue
            geo = dict(
                kv.split("=", 1) for kv in xdotool("getwindowgeometry", "--shell", window[0]).splitlines() if "=" in kv
            )
            x, y = int(geo["X"]) + int(click[0]), int(geo["Y"]) + int(click[1])
            xdotool("mousemove", str(x), str(y))
            time.sleep(0.2)
            xdotool("click", "1")
    return provider.requests > before


# ---- runs --------------------------------------------------------------------

def run_one(frontend: str, binary: str, workload: str, folder: Path, provider: Provider,
            fake_lsp: str | None, tmp: Path, web_diag: str | None = None) -> dict:
    cfg = tmp / f"cfg-{frontend}-{workload}-{time.monotonic_ns()}"
    env = dict(os.environ)
    wrapper = None
    if fake_lsp:
        bin_dir = tmp / "bin"
        bin_dir.mkdir(exist_ok=True)
        wrapper = bin_dir / "rust-analyzer"
        # Absolute: the server starts in the workload's folder.
        target = shlex.quote(str(Path(fake_lsp).resolve()))
        wrapper.write_text(f"#!/bin/sh\nexec {target} \"$@\"\n")
        wrapper.chmod(wrapper.stat().st_mode | stat.S_IEXEC)
        env["PATH"] = f"{bin_dir}:{env['PATH']}"
    make_config(cfg, folder, provider, workload in TRUSTED,
                wrapper if workload == "language" and toolchain_settings(binary) else None)
    if frontend == "egui":
        env["SORITE_CONFIG_DIR"] = str(cfg)
        argv = [binary, "--perf-workload", workload, str(folder)]
    else:
        argv = [binary, "--config", str(cfg), "--perf-workload", workload, str(folder)]
        if web_diag:
            argv[1:1] = ["--diag", web_diag]
    proc = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)
    lines: queue.Queue = queue.Queue()

    def read() -> None:
        assert proc.stdout
        for line in proc.stdout:
            lines.put(line)
        lines.put(None)

    threading.Thread(target=read, daemon=True).start()
    peak = {"pss_mib": 0.0}
    threads: dict[int, tuple[str, float]] = {}

    def sample_peak() -> None:
        while proc.poll() is None:
            peak["pss_mib"] = max(peak["pss_mib"], sample(proc.pid, threads)["pss_mib"])
            # Threads can be short-lived: read them more often (cheap).
            for _ in range(8):
                time.sleep(0.03)
                thread_cpu(proc.pid, threads)

    threading.Thread(target=sample_peak, daemon=True).start()
    marks: dict[str, dict] = {}
    report = None
    deadline = time.time() + 400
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
            marks[msg["progress"]] = sample(proc.pid, threads)
            marks[msg["progress"]]["at"] = time.monotonic()
            if msg["progress"] == "approve":
                # Answer in the background so the marks that follow are
                # sampled as soon as they arrive.
                before, click, pid = provider.requests, msg.get("click"), proc.pid
                threading.Thread(target=lambda: approve(frontend, pid, provider, before, click), daemon=True).start()
        elif msg.get("metric") == "workload":
            report = msg
    if proc.poll() is None:
        proc.kill()
    proc.wait()
    shutil.rmtree(cfg, ignore_errors=True)
    if report is None:
        report = {"metric": "workload", "frontend": frontend, "name": workload, "ok": False,
                  "error": f"no report (exit {proc.returncode})"}
    report["marks"] = marks
    report["pss_mib_peak"] = peak["pss_mib"]
    servers = lambda m: sum(1 for n in marks.get(m, {}).get("processes", []) if "fake-lsp" in n or "rust-analyzer" in n)  # noqa: E731
    if workload == "ai" and provider.received and "end" in marks:
        # From the provider receiving the request to the app reporting the
        # whole answer shown (same clock: this script's).
        report["request_to_answer_shown_ms"] = round((marks["end"]["at"] - provider.received[-1]) * 1000)
    if workload == "language":
        report["servers_before_close"] = servers("before_close")
        report["servers_after_idle"] = servers("after_idle")
        if "before_close" in marks and "after_idle" in marks:
            report["pss_mib_before_close"] = marks["before_close"]["pss_mib"]
            report["pss_mib_after_idle"] = marks["after_idle"]["pss_mib"]
    if "start" in marks and "end" in marks:
        report["cpu_s"] = round(marks["end"]["cpu_s"] - marks["start"]["cpu_s"], 2)
        report["pss_mib_end"] = marks["end"]["pss_mib"]
        report["pss_mib_start"] = marks["start"]["pss_mib"]
        report["external_cpu_s"] = round(marks["end"]["external_cpu_s"] - marks["start"]["external_cpu_s"], 2)
        report["external_pss_mib_end"] = marks["end"]["external_pss_mib"]
        before = marks["start"]["threads"]
        report["cpu_threads"] = {f"{name}_s": round(s - before.get(name, 0.0), 2)
                                 for name, s in marks["end"]["threads"].items() if s - before.get(name, 0.0) >= 0.02}
    return report


def run_windows(frontend: str, binary: str, folder: Path, provider: Provider, tmp: Path) -> dict:
    """Two instances on two folders: startup of the second, memory of both."""
    second = folder.parent / "ws2"
    procs, results = [], []
    for i, ws in enumerate([folder, second]):
        cfg = tmp / f"cfg-{frontend}-win{i}-{time.monotonic_ns()}"
        make_config(cfg, ws, provider, False)
        env = dict(os.environ)
        target = ws / ("main.rs" if i == 0 else "f00.rs")
        if frontend == "egui":
            env["SORITE_CONFIG_DIR"] = str(cfg)
            argv = [binary, "--perf-idle-memory", "15", str(target)]
        else:
            argv = [binary, "--config", str(cfg), "--perf-idle-memory", "15", str(target)]
        t0 = time.monotonic()
        procs.append(subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env))
        results.append(t0)
        time.sleep(5)
    time.sleep(3)
    both = [sample(p.pid) for p in procs]
    for p in procs:
        try:
            p.wait(timeout=60)
        except subprocess.TimeoutExpired:
            p.kill()
    return {"metric": "workload", "frontend": frontend, "name": "windows", "ok": True,
            "first_pss_mib": both[0]["pss_mib"], "second_pss_mib": both[1]["pss_mib"],
            "total_pss_mib": round(both[0]["pss_mib"] + both[1]["pss_mib"], 1),
            "processes": [len(b["processes"]) for b in both]}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", action="append", required=True, help="FRONTEND=BINARY (egui or web)")
    ap.add_argument("--workloads", default=",".join(ALL))
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--fake-lsp", default=None, help="ide-fake-lsp binary (for the language workload)")
    ap.add_argument("--chunks", type=int, default=2000)
    ap.add_argument("--out", default=None)
    ap.add_argument("--web-diag", default=None, help="--diag switches for the WebView app (e.g. views-all)")
    a = ap.parse_args()
    apps = [tuple(x.split("=", 1)) for x in a.app]
    tmp = Path(tempfile.mkdtemp(prefix="workloads-"))
    folder = tmp / "ws"
    make_folder(folder)
    provider = Provider(a.chunks)
    results = []
    try:
        for workload in a.workloads.split(","):
            for frontend, binary in apps:
                if workload in WEB_ONLY and frontend == "egui":
                    continue
                for run in range(a.runs):
                    if workload == "windows":
                        r = run_windows(frontend, binary, folder, provider, tmp)
                    else:
                        r = run_one(frontend, binary, workload, folder, provider, a.fake_lsp, tmp, a.web_diag)
                    r["run"] = run
                    # The app's own report says "web" or "egui"; keep the
                    # --app label too, so A/B runs of two builds stay apart.
                    r["app"] = frontend
                    results.append(r)
                    brief = {k: v for k, v in r.items() if k not in ("marks",)}
                    print(json.dumps(brief), flush=True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    if a.out:
        Path(a.out).write_text(json.dumps(results, indent=1) + "\n")
    return 0 if all(r.get("ok") for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
