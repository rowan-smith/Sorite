#!/usr/bin/env python3
"""NF-009: package an experimental development build of the native
application, the counterpart of the WebView workbench's
apps/desktop-web/scripts/package_dev_build.py.

Puts the release binary next to a short README, the licence, the
third-party notices (every crate the binary links, from `cargo metadata`)
and BUILD-INFO.json, and archives them: .zip on Windows, .tar.gz elsewhere.
Nothing is signed and nothing is published; the name and BUILD-INFO say so.

Usage: package_dev_build.py --binary PATH --target TRIPLE --out DIR
                            [--smoke passed|failed|not-run] [--smoke-note TEXT]
"""
import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import importlib.util
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/packaging"))
import devarchive  # noqa: E402
PACKAGE = "axiom-desktop"

README = """# Sorite native workbench: experimental development build

This is an **unsigned, experimental** build of the native desktop application,
made by CI for testing on real hardware. It is not a release.
The WebView workbench (`sorite-web`) stays the default application.

Run `sorite-native` (or `sorite-native.exe`) with a folder or file. Set
`SORITE_CONFIG_DIR` to choose a separate configuration folder when testing.

- macOS: the binary is not signed or notarised. Clear the quarantine flag
  first: `xattr -d com.apple.quarantine sorite-native`.
- Windows: SmartScreen may warn that the publisher is unknown.
- Linux: needs a desktop with X11 or Wayland and OpenGL (software
  rendering works).

Check the archive first with its `.sha256` file: `sha256sum -c` (Linux),
`shasum -a 256 -c` (macOS) or `Get-FileHash` (Windows). A matching checksum
is not a signature. BUILD-INFO.json identifies the source commit and the
inputs needed to rebuild it. The native migration is
being developed separately; feature coverage depends on this source.
"""


def run(*cmd: str) -> str:
    try:
        return subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def licence_policy():
    """The licence policy check of the WebView notices (deny.toml)."""
    spec = importlib.util.spec_from_file_location(
        "web_notices", ROOT / "apps/desktop-web/scripts/notices.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    allowed, exceptions = module.policy()
    return lambda name, expr: module.satisfied(expr, allowed | exceptions.get(name, set()))


def notices(target: str) -> str:
    """Every crate the binary links on `target`, with its licence. Fails
    if a crate has no licence or one outside the policy."""
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = next(p["id"] for p in meta["packages"] if p["name"] == PACKAGE)
    # Sorite's own crates are not third-party.
    first_party = set(meta["workspace_members"])
    seen, stack = set(), [start]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            # Normal and build dependencies end up in (or produce) the binary.
            if any(k["kind"] in (None, "build") for k in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    rows = sorted((packages[p]["name"], packages[p]["version"], packages[p].get("license") or "see crate",
                   packages[p].get("repository") or "") for p in seen if p not in first_party)
    allowed = licence_policy()
    bad = [f"{n} {v}: {lic}" for n, v, lic, _ in rows if lic == "see crate" or not allowed(n, lic)]
    if bad:
        raise SystemExit("licences outside the policy (deny.toml):\n  " + "\n  ".join(bad))
    lines = ["# Third-party notices", "",
             f"The native workbench links these {len(rows)} crates. Their licence texts are in each crate's source.",
             "", "| Crate | Version | Licence | Source |", "|---|---|---|---|"]
    lines += [f"| {n} | {v} | {lic} | {repo} |" for n, v, lic, repo in rows]
    return "\n".join(lines) + "\n" + devarchive.bundled_data_notices()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--target", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--smoke", choices=["passed", "failed", "not-run"], default="not-run")
    ap.add_argument("--smoke-note", default="")
    a = ap.parse_args()

    sha = os.environ.get("GITHUB_SHA") or run("git", "rev-parse", "HEAD")
    run_url = None
    if os.environ.get("GITHUB_RUN_ID"):
        run_url = (f"{os.environ.get('GITHUB_SERVER_URL', 'https://github.com')}/"
                   f"{os.environ.get('GITHUB_REPOSITORY', '')}/actions/runs/{os.environ['GITHUB_RUN_ID']}")
    version = "unknown"
    for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines():
        if line.startswith("version"):
            version = line.split("=", 1)[1].strip().strip('"')
            break
    info = {
        "product": "Sorite native desktop (egui)",
        "status": "EXPERIMENTAL development build: unsigned and not a release",
        "version": version,
        "commit": sha,
        "ref": os.environ.get("GITHUB_REF_NAME") or run("git", "rev-parse", "--abbrev-ref", "HEAD"),
        "target": a.target,
        "profile": "release",
        "reproducibility": devarchive.reproducibility([ROOT / "Cargo.lock"]),
        "ci_run": run_url,
        "build_host": f"{platform.system()} {platform.machine()}",
        "rustc": run("rustc", "--version"),
        "renderer": "native egui/eframe renderer for this source commit",
        "signed": False,
        "executable": "sorite-native.exe" if "windows" in a.target else "sorite-native",
        "smoke_test": {"result": a.smoke, "note": a.smoke_note},
    }
    stem = f"sorite-native-{version}-{sha[:9]}-{a.target}-experimental"
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / stem
        root.mkdir()
        exe = "sorite-native.exe" if "windows" in a.target else "sorite-native"
        shutil.copy2(a.binary, root / exe)
        (root / "README-EXPERIMENTAL.md").write_text(README, encoding="utf-8")
        shutil.copy2(ROOT / "LICENSE", root / "LICENSE")
        (root / "THIRD_PARTY_NOTICES.md").write_text(notices(a.target), encoding="utf-8")
        (root / "BUILD-INFO.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
        archive = devarchive.write_archive(root, out, "windows" in a.target, exe)
        devarchive.write_checksum(archive)
    print(archive)
    return 0


if __name__ == "__main__":
    sys.exit(main())
