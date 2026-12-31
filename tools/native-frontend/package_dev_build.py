#!/usr/bin/env python3
"""NF-009: package an experimental development build of the native
application, the counterpart of the WebView workbench's
apps/desktop-web/scripts/package_dev_build.py.

Puts the release binary next to a short README, the licence, the
third-party notices (every crate the binary links, from `cargo metadata`)
and BUILD-INFO.json, and archives them: .zip on Windows, .tar.gz elsewhere.
Nothing is signed and nothing is published; the name and BUILD-INFO say so.

With --preview-host, the isolated preview host (ADR 0084) goes beside it
as `sorite-preview-host`, where the workbench looks for it, and its crates
join the notices.

Usage: package_dev_build.py --binary PATH --target TRIPLE --out DIR
                            [--preview-host PATH] [--symbols DIR]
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
import sbom  # noqa: E402
PACKAGE = "sorite-desktop"
HOST_PACKAGE = "sorite-preview-host"

README = """# Sorite native workbench: experimental development build

This is an **unsigned, experimental** build of the native workbench
(ADR 0044), made by CI for testing on real hardware. It is not a release.

Run `sorite-native` (or `sorite-native.exe`) with a folder or file. Set
`SORITE_CONFIG_DIR` to choose a separate configuration folder when testing.

- macOS: the binary is not signed or notarised. Clear the quarantine flag
  first: `xattr -d com.apple.quarantine sorite-native`.
- Windows: SmartScreen may warn that the publisher is unknown.
- Linux: needs a desktop with X11 or Wayland and OpenGL (software
  rendering works). The Markdown preview and extension panels also need
  WebKitGTK 4.1 and bubblewrap (for example `libwebkit2gtk-4.1-0` and
  `bubblewrap` on Debian and Ubuntu); without them the preview says why.
- Windows: the Markdown preview and extension panels use the Microsoft
  Edge WebView2 Runtime (part of Windows 11 and current Windows 10). They
  open in a window of their own beside the workbench.
- macOS: the Markdown preview and extension panels open in a window of
  their own beside the workbench.

`sorite-preview-host` must stay next to `sorite-native`: it is the separate
process that shows web content, so the workbench never loads a browser
engine itself.

To measure this machine: `python3 measure/kit.py measure` in this folder
(Python 3.10 or later, nothing else to install; `py measure\\kit.py measure`
on Windows). It opens and closes windows for several minutes, shows
everything it would save, asks, and saves one file here. It opens none of
your files and sends nothing. On macOS, clear the quarantine flag of the
programs in `measure/` too. The native benchmarks page of the
documentation says how to send the file. BUILD-INFO.json says which commit
this is.

If it crashes, the last lines it prints in the terminal say which build it
was and where it happened. Please send them with a description: the
`-symbols` archive of the same build turns them into functions and lines.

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


def web_notices():
    """The WebView's notices script: licence policy (deny.toml) and texts."""
    spec = importlib.util.spec_from_file_location(
        "web_notices", ROOT / "apps/desktop-web/scripts/notices.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def licence_policy():
    module = web_notices()
    allowed, exceptions = module.policy()
    return lambda name, expr: module.satisfied(expr, allowed | exceptions.get(name, set()))


def linked(target: str, manifest: Path, package: str) -> set:
    """(name, version, licence, source, folder, authors) of every
    third-party crate `package` links on `target`."""
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target,
         "--manifest-path", str(manifest)],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = next(p["id"] for p in meta["packages"] if p["name"] == package)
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
    return {(packages[p]["name"], packages[p]["version"], packages[p].get("license") or "see crate",
             packages[p].get("repository") or "", str(Path(packages[p]["manifest_path"]).parent),
             ", ".join(a.split(" <")[0] for a in packages[p].get("authors") or [])) for p in seen
            if p not in first_party and not packages[p]["name"].startswith("ide-")}


def notices(target: str, preview_host: bool) -> str:
    """Every third-party crate the binaries link on `target`, with its
    licence. Fails if a crate has no licence or one outside the policy."""
    # The kit's two programs link crates of the workbench only; the
    # package named here covers them (checked in tools/ci/test_kit.py).
    found = linked(target, ROOT / "Cargo.toml", PACKAGE)
    what = "The native workbench links"
    if preview_host:
        # The preview host is a workspace of its own: Sorite's crates there
        # are first-party too.
        found |= linked(target, ROOT / "apps" / "preview-host" / "Cargo.toml", HOST_PACKAGE)
        what = "The native workbench and its preview host link"
    rows = sorted(found)
    allowed = licence_policy()
    bad = [f"{n} {v}: {lic}" for n, v, lic, *_ in rows if lic == "see crate" or not allowed(n, lic)]
    if bad:
        raise SystemExit("licences outside the policy (deny.toml):\n  " + "\n  ".join(bad))
    lines = ["# Third-party notices", "",
             f"{what} these {len(rows)} crates. The [texts of their licences](#licence-texts) follow.",
             "", "| Crate | Version | Licence | Source |", "|---|---|---|---|"]
    lines += [f"| {n} | {v} | {lic} | {repo} |" for n, v, lic, repo, *_ in rows]
    return "\n".join(lines) + "\n" + devarchive.bundled_data_notices() + licence_texts(rows)


def licence_texts(rows: list) -> str:
    """The licence files of each crate, each text once. Many licences ask
    that their text and copyright line go with the program. A crate without
    such a file is named with its authors."""
    files = web_notices().license_files
    texts: dict[str, tuple[str, list]] = {}
    without = []
    for name, version, licence, _, folder, authors in rows:
        folder = Path(folder)
        # Fonts carry theirs beside them, under names of their own.
        found = files(folder) + sorted((folder / "fonts").glob("*.txt"))
        if not found:
            without.append(f"| {name} | {version} | {licence} | {authors} |")
        for f in found:
            body = f.read_text(encoding="utf-8", errors="replace").strip()
            if body:
                texts.setdefault(" ".join(body.split()), (body, []))[1].append(f"{name} {version}")
    lines = ["", "## Licence texts {#licence-texts}", ""]
    for body, users in sorted(texts.values(), key=lambda t: t[1]):
        lines += [f"### {', '.join(sorted(set(users)))}", "", "```text", body.replace("```", "'''"), "```", ""]
    if without:
        lines += ["### Crates that come without a licence file", "",
                  "The licence each of them names is among the texts above.", "",
                  "| Crate | Version | Licence | Authors |", "|---|---|---|---|", *without, ""]
    return "\n".join(lines) + "\n"


def add_kit(root: Path, perf: str, fake_lsp: str, windows: bool) -> list[str]:
    """The measurement kit (P4H-003): the script, the driver whose made-up
    project it uses, and the two programs."""
    folder = root / "measure"
    folder.mkdir()
    shutil.copy2(ROOT / "tools/native-frontend/kit.py", folder / "kit.py")
    shutil.copy2(ROOT / "apps/desktop-web/scripts/workloads.py", folder / "workloads.py")
    names = []
    for name, path in (("sorite-perf", perf), ("ide-fake-lsp", fake_lsp)):
        target = folder / (name + (".exe" if windows else ""))
        shutil.copy2(path, target)
        names.append(target.name)
    return names


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--target", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--preview-host", help="the release sorite-preview-host for the same target")
    ap.add_argument("--perf", help="the release sorite-perf for the same target; with --fake-lsp, adds the measurement kit")
    ap.add_argument("--fake-lsp", help="the release ide-fake-lsp for the same target")
    ap.add_argument("--symbols", help="folder of the symbol files (tools/packaging/release_build.py); makes a second archive")
    ap.add_argument("--smoke", choices=["passed", "failed", "not-run"], default="not-run")
    ap.add_argument("--smoke-note", default="")
    a = ap.parse_args()
    if bool(a.perf) != bool(a.fake_lsp):
        ap.error("the measurement kit needs both --perf and --fake-lsp")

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
        "product": "Sorite native workbench (egui, ADR 0044)",
        "status": "EXPERIMENTAL development build: unsigned and not a release",
        "version": version,
        "commit": sha,
        "ref": os.environ.get("GITHUB_REF_NAME") or run("git", "rev-parse", "--abbrev-ref", "HEAD"),
        "target": a.target,
        "profile": "release (thin LTO, codegen-units 1; stack trace information in the -symbols archive)",
        "reproducibility": devarchive.reproducibility(
            [ROOT / "Cargo.lock"], [Path(p) for p in (a.binary, a.preview_host, a.perf, a.fake_lsp) if p]),
        "ci_run": run_url,
        "build_host": f"{platform.system()} {platform.machine()}",
        "rustc": run("rustc", "--version"),
        "renderer": "automatic: glow (OpenGL) on Linux, wgpu (Direct3D 12 or Metal) on Windows and macOS, with fallback",
        "preview_host": "included (separate process, ADR 0084)" if a.preview_host else "not included",
        "measurement_kit": "included (measure/kit.py)" if a.perf else "not included",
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
        if a.preview_host:
            host = "sorite-preview-host.exe" if "windows" in a.target else "sorite-preview-host"
            shutil.copy2(a.preview_host, root / host)
        (root / "README-EXPERIMENTAL.md").write_text(README, encoding="utf-8")
        shutil.copy2(ROOT / "LICENSE", root / "LICENSE")
        (root / "THIRD_PARTY_NOTICES.md").write_text(notices(a.target, bool(a.preview_host)), encoding="utf-8")
        programs = sbom.PROGRAMS + ([sbom.PREVIEW_HOST] if a.preview_host else [])
        sbom.write(sbom.make(a.target, programs), root / "SBOM.cdx.json")
        (root / "BUILD-INFO.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
        executables = [exe]
        if a.preview_host:
            executables.append(host)
        if a.perf:
            executables += add_kit(root, a.perf, a.fake_lsp, "windows" in a.target)
        archive = devarchive.write_archive(root, out, "windows" in a.target, executables)
        devarchive.write_checksum(archive)
        if a.symbols:
            print(devarchive.write_symbols(root, Path(a.symbols), out, "windows" in a.target))
    print(archive)
    return 0


if __name__ == "__main__":
    sys.exit(main())
