#!/usr/bin/env python3
"""P4H-015: a software bill of materials for one program (CycloneDX 1.6, JSON).

Lists every third-party crate the program links on one target, with its
version, licence, package URL and the SHA-256 that Cargo.lock pins, which
crate needs which, and the third-party schemas compiled into it. It reads
the lockfile and Cargo's metadata only: nothing is built, fetched or
published. The same commit and target give the same bytes.

Usage: sbom.py write --target TRIPLE --out FILE [--preview-host]
       sbom.py check FILE
"""
import argparse
import json
import re
import subprocess
import sys
import uuid
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import devarchive  # noqa: E402

REPO = devarchive.REPO
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
OURS = "AGPL-3.0-or-later"
PROGRAMS = [("Cargo.toml", "sorite-desktop")]
PREVIEW_HOST = ("apps/preview-host/Cargo.toml", "sorite-preview-host")


def lock_checksums(manifest: Path) -> dict:
    """(name, version) to SHA-256, from the lockfile beside `manifest`."""
    text = (manifest.parent / "Cargo.lock").read_text(encoding="utf-8")
    found = {}
    for block in text.split("[[package]]")[1:]:
        fields = dict(re.findall(r'^(name|version|checksum) = "([^"]+)"$', block, re.M))
        if "checksum" in fields:
            found[fields["name"], fields["version"]] = fields["checksum"]
    return found


def linked(target: str, manifest: Path, package: str) -> tuple[dict, dict]:
    """The packages `package` links or is built with on `target`, by id, and
    for each the ids it needs."""
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target,
         "--manifest-path", str(manifest)],
        cwd=REPO, capture_output=True, text=True, encoding="utf-8", check=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    stack = [next(p["id"] for p in meta["packages"] if p["name"] == package)]
    needs = {}
    while stack:
        pid = stack.pop()
        if pid in needs:
            continue
        needs[pid] = sorted({d["pkg"] for d in nodes[pid]["deps"]
                             if any(k["kind"] in (None, "build") for k in d["dep_kinds"])})
        stack += needs[pid]
    return {pid: packages[pid] for pid in needs}, needs


def ref(p: dict) -> str:
    return f"pkg:cargo/{p['name']}@{p['version']}"


def component(p: dict, checksums: dict) -> dict:
    """A path dependency has no source: it is Sorite's own, or a copy of
    another's crate that Sorite changed (`vendor`)."""
    local = p["source"] is None
    out = {"type": "library", "bom-ref": ref(p), "name": p["name"], "version": p["version"]}
    if p.get("license"):
        # Old crates write "MIT/Apache-2.0" for "MIT OR Apache-2.0".
        out["licenses"] = [{"expression": re.sub(r"\s*/\s*", " OR ", p["license"])}]
    if local and p.get("license") == OURS:
        return out | {"supplier": {"name": "Sorite"}}
    if local:
        return out | {"purl": ref(p), "pedigree": {"notes": "A copy with changes of Sorite's, in vendor/"}}
    if p["source"] != CRATES_IO:
        raise SystemExit(f"{p['name']} {p['version']} comes from {p['source']}, not crates.io")
    out["purl"] = ref(p)
    out["hashes"] = [{"alg": "SHA-256", "content": checksums[p["name"], p["version"]]}]
    if p.get("repository"):
        out["externalReferences"] = [{"type": "vcs", "url": p["repository"]}]
    return out


def make(target: str, programs: list) -> dict:
    components, needs = {}, {}
    for manifest, package in programs:
        path = REPO / manifest
        packages, edges = linked(target, path, package)
        checksums = lock_checksums(path)
        for pid, p in packages.items():
            components[ref(p)] = component(p, checksums)
            needs.setdefault(ref(p), set()).update(ref(packages[d]) for d in edges[pid])
    main = components.pop(f"pkg:cargo/{programs[0][1]}@{version()}")
    data = []
    included = [("schema", *row) for row in devarchive.bundled_schemas()]
    included += [("table", *row[:4]) for row in devarchive.BUNDLED_TABLES]
    for kind, name, licence, source, sha in included:
        spdx, _, holder = licence.partition(" (")
        data.append({"type": "data", "bom-ref": f"{kind}:{name}", "name": name,
                     "licenses": [{"expression": spdx}],
                     "copyright": holder.rstrip(")") or None,
                     "hashes": [{"alg": "SHA-256", "content": sha}],
                     "externalReferences": [{"type": "distribution", "url": source}]})
    data = [{k: v for k, v in d.items() if v} for d in data]
    commit = devarchive._run("git", "rev-parse", "HEAD") or "unknown"
    when = datetime.fromtimestamp(devarchive.source_date_epoch(), timezone.utc)
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, f'sorite:{commit}:{target}')}",
        "version": 1,
        "metadata": {
            "timestamp": when.strftime("%Y-%m-%dT%H:%M:%SZ"),
            "component": main | {"type": "application", "name": "Sorite"},
            "properties": [{"name": "sorite:commit", "value": commit},
                           {"name": "sorite:target", "value": target}],
        },
        "components": [components[k] for k in sorted(components)] + sorted(data, key=lambda d: d["name"]),
        "dependencies": [{"ref": k, "dependsOn": sorted(v)} for k, v in sorted(needs.items())],
    }


def version() -> str:
    text = (REPO / "Cargo.toml").read_text(encoding="utf-8")
    return re.search(r'^version = "([^"]+)"', text, re.M)[1]


def write(bom: dict, path: Path) -> None:
    path.write_text(json.dumps(bom, indent=1) + "\n", encoding="utf-8")


def problems(bom: dict) -> list[str]:
    """What is missing in a bill made here, or an empty list."""
    out = []
    refs = {c["bom-ref"] for c in bom["components"]} | {bom["metadata"]["component"]["bom-ref"]}
    if len(refs) != len(bom["components"]) + 1:
        out.append("two components share a name")
    for c in bom["components"]:
        if not c.get("licenses"):
            out.append(f"{c['bom-ref']} has no licence")
        if not (c.get("supplier") or c.get("pedigree") or c.get("hashes")):
            out.append(f"{c['bom-ref']} has no hash")
    for d in bom["dependencies"]:
        out += [f"{d['ref']} needs {n}, which is not listed" for n in [d["ref"], *d["dependsOn"]] if n not in refs]
    return out


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="what", required=True)
    w = sub.add_parser("write")
    w.add_argument("--target", required=True)
    w.add_argument("--out", required=True)
    w.add_argument("--preview-host", action="store_true", help="list its crates too")
    c = sub.add_parser("check")
    c.add_argument("file")
    a = ap.parse_args(argv)
    if a.what == "write":
        programs = PROGRAMS + ([PREVIEW_HOST] if a.preview_host else [])
        bom = make(a.target, programs)
        write(bom, Path(a.out))
    else:
        bom = json.loads(Path(a.file).read_text(encoding="utf-8"))
    found = problems(bom)
    for p in found:
        print(p)
    third = sum("supplier" not in c for c in bom["components"])
    print(f"{len(bom['components'])} components, {third} of third parties")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
