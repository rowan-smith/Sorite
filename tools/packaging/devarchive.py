#!/usr/bin/env python3
"""Phase 3 038: reproducible development archives for both frontends.

Shared by apps/desktop-web/scripts/package_dev_build.py and
tools/native-frontend/package_dev_build.py:

- build metadata that identifies every input (commit and its time,
  toolchain, lockfile digests) and never the packaging time;
- archives whose bytes depend only on their contents: entries sorted,
  times set to the commit time (SOURCE_DATE_EPOCH), owners and modes
  normalised, gzip header without a name or time;
- a SHA-256 file beside each archive, and `verify`, which checks the
  checksum and that the archive carries its licence, notices and an
  honest BUILD-INFO.json (unsigned, not a release).

Nothing is signed, uploaded or published here.

Usage: devarchive.py verify ARCHIVE [ARCHIVE...]
       devarchive.py verify-dir DIR    (every .zip and .tar.gz in DIR; none is an error)
"""
import gzip
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import zipfile
from datetime import datetime, timezone
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
# The earliest time a zip entry can carry.
ZIP_EPOCH = 315532800  # 1980-01-01T00:00:00Z
REQUIRED = ("LICENSE", "THIRD_PARTY_NOTICES.md", "BUILD-INFO.json")


def _run(*cmd: str, cwd: Path = REPO) -> str | None:
    try:
        return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True,
                              encoding="utf-8", check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def source_date_epoch() -> int:
    """SOURCE_DATE_EPOCH if set, else the commit time of HEAD, else 0."""
    value = os.environ.get("SOURCE_DATE_EPOCH")
    if value and value.isdigit():
        return int(value)
    committed = _run("git", "log", "-1", "--format=%ct")
    return int(committed) if committed and committed.isdigit() else 0


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def reproducibility(lockfiles: list[Path], programs: list[Path]) -> dict:
    """The inputs a rebuild needs to match, and the programs it is compared
    with (`release_build.py compare`), for BUILD-INFO.json."""
    epoch = source_date_epoch()
    toolchain = REPO / "rust-toolchain.toml"
    return {
        "source_date_epoch": epoch,
        "source_date": datetime.fromtimestamp(epoch, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "rust_toolchain_file": toolchain.read_text(encoding="utf-8") if toolchain.exists() else None,
        "rustc": _run("rustc", "--version") or "unknown",
        "cargo": _run("cargo", "--version") or "unknown",
        "rustflags": os.environ.get("RUSTFLAGS", ""),
        "lockfiles": {str(p.relative_to(REPO)).replace("\\", "/"): sha256_file(p)
                      for p in lockfiles if p.exists()},
        "programs": {p.name: sha256_file(p) for p in programs},
        # The preview host is only the same from the same folder. Of a
        # person's computer the folder stays unsaid: it can name them.
        "source_folder": REPO.as_posix() if os.environ.get("GITHUB_ACTIONS") == "true" else None,
        "binary_reproducible": "see docs/docs/development/packaging.md#reproducible-programs",
    }


def bundled_schemas() -> list[tuple[str, str, str, str]]:
    """(name, licence, source, SHA-256) of each third-party schema compiled
    into Sorite (crates/ide-schemas/src/bundled.rs)."""
    import re
    text = (REPO / "crates/ide-schemas/src/bundled.rs").read_text(encoding="utf-8")
    consts = dict(re.findall(r'const (\w+): &str = "([^"]+)";', text))
    rows = []
    for name, source, licence, sha in re.findall(
            r'schema!\("[^"]+", "([^"]+)", "[^"]+",[^)]*?source: "([^"]+)", license: (\w+|"[^"]+"),\s*sha256: "([0-9a-f]+)"\)',
            text, re.S):
        rows.append((name, consts.get(licence, licence.strip('"')), source, sha))
    if not rows:
        raise SystemExit("no bundled schemas found in crates/ide-schemas/src/bundled.rs")
    return sorted(rows)


# Other data of third parties that is compiled in, with its licence beside it:
# name, licence, source, digest of the upstream file, licence text.
BUNDLED_TABLES = [
    ("Words of Gherkin in the languages of Cucumber (without the names of its keys)",
     "MIT (Cucumber Ltd, Gaspar Nagy, Björn Rasmusson, Peter Sergeant, and contributors)",
     "https://www.npmjs.com/package/@cucumber/gherkin/v/43.1.2",
     "84c50533cce6f2fbb1c1e1eca14811000a69ef70b5b564075b50bdfa7333c329",
     "extensions/testing/gherkin/src/LICENSE-languages"),
]


def bundled_data_notices() -> str:
    """A notices section for [`bundled_schemas`] and [`BUNDLED_TABLES`]."""
    rows = bundled_schemas()
    lines = ["", "## Bundled data", "",
             f"Sorite includes these {len(rows)} third-party JSON schemas, unmodified apart from minification.",
             "", "| Schema | Licence | Source | SHA-256 of the upstream file |", "|---|---|---|---|"]
    lines += [f"| {n} | {lic} | {src} | `{sha}` |" for n, lic, src, sha in rows]
    for name, licence, source, sha, text in BUNDLED_TABLES:
        said = (REPO / text).read_text(encoding="utf-8").strip()
        lines += ["", f"### {name}", "", f"{licence}. From {source}, SHA-256 `{sha}`.",
                  "", "```", said, "```"]
    return "\n".join(lines) + "\n"


def _mode(path: Path, executable) -> int:
    """`executable` is one file name or several (a program and its helper)."""
    names = {executable} if isinstance(executable, str) else set(executable)
    return 0o755 if path.is_dir() or path.name in names else 0o644


def write_archive(root: Path, out_dir: Path, zip_format: bool, executable) -> Path:
    """Archive the folder `root` (its name is the top folder) into out_dir."""
    epoch = source_date_epoch()
    files = sorted(p for p in root.rglob("*"))
    out_dir.mkdir(parents=True, exist_ok=True)
    if zip_format:
        archive = out_dir / f"{root.name}.zip"
        stamp = datetime.fromtimestamp(max(epoch, ZIP_EPOCH), timezone.utc).timetuple()[:6]
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            for f in files:
                name = f.relative_to(root.parent).as_posix() + ("/" if f.is_dir() else "")
                info = zipfile.ZipInfo(name, date_time=stamp)
                info.create_system = 3  # Unix, so the mode below is read
                info.external_attr = ((0o40000 if f.is_dir() else 0o100000) | _mode(f, executable)) << 16
                if f.is_dir():
                    z.writestr(info, b"")
                else:
                    info.compress_type = zipfile.ZIP_DEFLATED
                    z.writestr(info, f.read_bytes())
        return archive
    archive = out_dir / f"{root.name}.tar.gz"
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.PAX_FORMAT) as t:
        for f in [root, *files]:
            info = t.gettarinfo(str(f), arcname=f.relative_to(root.parent).as_posix())
            info.mtime = epoch
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            info.mode = _mode(f, executable)
            info.pax_headers = {}
            if f.is_dir():
                t.addfile(info)
            else:
                with open(f, "rb") as data:
                    t.addfile(info, data)
    with open(archive, "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=epoch, compresslevel=9) as gz:
            gz.write(buffer.getvalue())
    return archive


def write_checksum(archive: Path) -> Path:
    """`<archive>.sha256` in the format `sha256sum -c` reads."""
    target = archive.with_name(archive.name + ".sha256")
    target.write_text(f"{sha256_file(archive)}  {archive.name}\n", encoding="utf-8")
    return target


def write_symbols(program_root: Path, symbols: Path, out_dir: Path, zip_format: bool) -> Path:
    """The symbol files of a build, as an archive of their own beside the
    program's (`program_root` is that one's folder), with its checksum."""
    root = program_root.with_name(program_root.name + "-symbols")
    root.mkdir()
    for name in REQUIRED:
        shutil.copy2(program_root / name, root / name)
    info = json.loads((root / "BUILD-INFO.json").read_text(encoding="utf-8"))
    info.pop("executable")
    info["symbols_of"] = program_root.name
    (root / "BUILD-INFO.json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    shutil.copytree(symbols, root / "symbols")
    archive = write_archive(root, out_dir, zip_format, ())
    write_checksum(archive)
    return archive


def _members(archive: Path) -> dict[str, bytes | None]:
    """Top-level-relative names and, for the required files, contents."""
    out: dict[str, bytes | None] = {}
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as z:
            for name in z.namelist():
                rel = name.split("/", 1)[1] if "/" in name else ""
                if rel and not name.endswith("/"):
                    out[rel] = z.read(name) if rel in REQUIRED else None
    else:
        with tarfile.open(archive, "r:gz") as t:
            for m in t.getmembers():
                rel = m.name.split("/", 1)[1] if "/" in m.name else ""
                if rel and m.isfile():
                    f = t.extractfile(m) if rel in REQUIRED else None
                    out[rel] = f.read() if f else None
    return out


def verify(archive: Path) -> list[str]:
    """Problems with `archive`, or an empty list."""
    problems = []
    checksum = archive.with_name(archive.name + ".sha256")
    if not checksum.exists():
        problems.append(f"{checksum.name} is missing")
    else:
        expected, _, name = checksum.read_text(encoding="utf-8").strip().partition("  ")
        if name != archive.name:
            problems.append(f"{checksum.name} names {name!r}")
        if expected != sha256_file(archive):
            problems.append("the SHA-256 does not match")
    members = _members(archive)
    for required in REQUIRED:
        if not members.get(required):
            problems.append(f"{required} is missing or empty")
    if members.get("SBOM.cdx.json"):
        import sbom
        problems += sbom.problems(json.loads(members["SBOM.cdx.json"]))
    raw = members.get("BUILD-INFO.json")
    if raw:
        info = json.loads(raw)
        if info.get("signed") is not False:
            problems.append("BUILD-INFO.json must say signed: false")
        if "not a release" not in str(info.get("status", "")):
            problems.append("BUILD-INFO.json status must say it is not a release")
        if not info.get("reproducibility", {}).get("lockfiles"):
            problems.append("BUILD-INFO.json has no lockfile digests")
        executable = info.get("executable")
        if info.get("symbols_of"):
            if not any(name.startswith("symbols/") for name in members):
                problems.append("there is no symbol file in the archive")
        elif not executable or executable not in members:
            problems.append(f"the executable {executable!r} is not in the archive")
    return problems


def main(argv: list[str]) -> int:
    if len(argv) < 2 or argv[0] not in ("verify", "verify-dir"):
        print(__doc__)
        return 2
    paths = argv[1:]
    if argv[0] == "verify-dir":
        folder = Path(argv[1])
        paths = sorted(str(p) for p in folder.iterdir() if p.name.endswith((".zip", ".tar.gz")))
        if not paths:
            print(f"{folder}: no archive")
            return 1
    failed = False
    for path in paths:
        problems = verify(Path(path))
        for p in problems:
            print(f"{path}: {p}")
        failed |= bool(problems)
        if not problems:
            print(f"{path}: ok")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
