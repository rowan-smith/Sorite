#!/usr/bin/env python3
"""Phase 2.5H (H09): package an experimental development build.

Puts the release binary next to the experimental README, the licence, the
third-party notices and BUILD-INFO.json, and archives them: .zip on
Windows, .tar.gz elsewhere (keeps the executable bit, which CI artifacts
lose). Nothing is signed; the archive name and BUILD-INFO say so.

Usage: package_dev_build.py --binary PATH --target TRIPLE --out DIR
                            [--symbols DIR]
                            [--smoke passed|failed|not-run] [--smoke-note TEXT]
Writes DIR/sorite-web-<version>-<short sha>-<target>-experimental.(zip|tar.gz)
and its .sha256 (reproducible: tools/packaging/devarchive.py), and prints
the archive's path.
"""
import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
REPO = HERE.parent.parent
sys.path.insert(0, str(REPO / "tools/packaging"))
import devarchive  # noqa: E402


def run(*cmd: str, cwd: Path = HERE) -> str:
    try:
        return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def version() -> str:
    for line in (HERE / "src-tauri/Cargo.toml").read_text(encoding="utf-8").splitlines():
        if line.startswith("version"):
            return line.split("=", 1)[1].strip().strip('"')
    return "0.0.0"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--target", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--symbols", help="folder of the symbol files (tools/packaging/release_build.py); makes a second archive")
    ap.add_argument("--smoke", choices=["passed", "failed", "not-run"], default="not-run")
    ap.add_argument("--smoke-note", default="")
    a = ap.parse_args()

    binary = Path(a.binary)
    sha = os.environ.get("GITHUB_SHA") or run("git", "rev-parse", "HEAD")
    run_url = None
    if os.environ.get("GITHUB_RUN_ID"):
        run_url = (f"{os.environ.get('GITHUB_SERVER_URL', 'https://github.com')}/"
                   f"{os.environ.get('GITHUB_REPOSITORY', '')}/actions/runs/{os.environ['GITHUB_RUN_ID']}")
    info = {
        "product": "Sorite WebView workbench (Tauri 2 + Wry)",
        "status": "EXPERIMENTAL development build: unsigned and not a release",
        "version": version(),
        "commit": sha,
        "ref": os.environ.get("GITHUB_REF_NAME") or run("git", "rev-parse", "--abbrev-ref", "HEAD"),
        "target": a.target,
        "profile": "release (thin LTO, codegen-units 1; stack trace lines in the -symbols archive)",
        "reproducibility": devarchive.reproducibility([
            HERE / "src-tauri/Cargo.lock", HERE / "session-host/Cargo.lock", HERE / "package-lock.json"], [binary]),
        "ci_run": run_url,
        "build_host": f"{platform.system()} {platform.machine()}",
        "rustc": run("rustc", "--version"),
        "node": run("node", "--version"),
        "webview": {"x86_64-pc-windows-msvc": "WebView2 (system runtime)",
                    "aarch64-apple-darwin": "WKWebView (system WebKit)",
                    "x86_64-apple-darwin": "WKWebView (system WebKit)"}.get(
            a.target, "WebKitGTK 4.1 (system library), web content sandbox on by default"),
        "signed": False,
        "executable": "sorite-web.exe" if a.target.endswith("windows-msvc") else "sorite-web",
        "smoke_test": {"result": a.smoke, "note": a.smoke_note},
    }
    stem = f"sorite-web-{info['version']}-{sha[:9]}-{a.target}-experimental"
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / stem
        root.mkdir()
        exe = "sorite-web.exe" if a.target.endswith("windows-msvc") else "sorite-web"
        shutil.copy2(binary, root / exe)
        shutil.copy2(HERE / "dev-build/README.md", root / "README-EXPERIMENTAL.md")
        shutil.copy2(REPO / "LICENSE", root / "LICENSE")
        notices = root / "THIRD_PARTY_NOTICES.md"
        subprocess.run([sys.executable, str(HERE / "scripts/notices.py"), "--check", "--out", str(notices)],
                       cwd=HERE, check=True)
        with open(notices, "a", encoding="utf-8") as f:
            f.write(devarchive.bundled_data_notices())
        (root / "BUILD-INFO.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
        archive = devarchive.write_archive(root, out, a.target.endswith("windows-msvc"), exe)
        devarchive.write_checksum(archive)
        if a.symbols:
            print(devarchive.write_symbols(root, Path(a.symbols), out, a.target.endswith("windows-msvc")))
    print(archive)
    return 0


if __name__ == "__main__":
    sys.exit(main())
