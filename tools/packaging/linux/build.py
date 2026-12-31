#!/usr/bin/env python3
"""Build Sorite's Linux programs in the image of an old system (ADR 0120).

    build.py --out DIR [--image TAG] [--program NAME]... [--registry DIR]

Builds the committed state of this repository, never the working tree, with
tools/packaging/release_build.py inside the image (see Dockerfile), and puts
the programs and their symbol files into DIR. `baseline.py` says what a
program needs of the system it is started on.

--registry lends the container a folder of already downloaded crates; the
lockfiles decide what is used either way. Needs Docker.
"""
import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
TARGET = "x86_64-unknown-linux-gnu"
# Each program is built alone: in one build Cargo would join their features.
PROGRAMS = {
    "sorite": ["--package", "sorite-desktop", "--bin", "sorite"],
    "sorite-perf": ["--package", "sorite-perf", "--keep-names"],
    "ide-fake-lsp": ["--package", "ide-languages", "--bin", "ide-fake-lsp", "--keep-names"],
    "sorite-extension-host": ["--package", "sorite-extension-host", "--manifest", "apps/extension-host/Cargo.toml",
                              "--keep-names"],
    "sorite-preview-host": ["--package", "sorite-preview-host", "--manifest", "apps/preview-host/Cargo.toml",
                            "--keep-names"],
}


def script(programs: list[str], commit: str) -> str:
    """What the container runs."""
    lines = ["set -eu", "git config --global --add safe.directory '*'", f"export SORITE_COMMIT={commit}"]
    for name in programs:
        args = " ".join(PROGRAMS[name])
        lines.append(f"python3 tools/packaging/release_build.py build --target {TARGET} --symbols /out/symbols {args}")
        folder = "apps/" + name.removeprefix("sorite-") + "/" if "--manifest" in PROGRAMS[name] else ""
        lines.append(f"cp {folder}target/{TARGET}/release/{name} /out/")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--image", default="sorite-linux-build:9")
    parser.add_argument("--program", action="append", choices=PROGRAMS)
    parser.add_argument("--registry", type=Path)
    parser.add_argument("--network", default="bridge")
    args = parser.parse_args(argv)
    commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=REPO, check=True, capture_output=True, text=True)
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="sorite-linux-") as tmp:
        source = Path(tmp) / "source"
        subprocess.run(["git", "clone", "--quiet", "--shared", str(REPO), str(source)], check=True)
        # A shared clone reads the objects of this repository.
        run = ["docker", "run", "--rm", "--network", args.network, "--volume", f"{source}:/sorite",
               "--volume", f"{REPO / '.git'}:{REPO / '.git'}:ro", "--volume", f"{out}:/out"]
        if args.registry:
            run += ["--volume", f"{args.registry.resolve()}:/opt/cargo/registry"]
        for name in ("https_proxy", "http_proxy", "CARGO_BUILD_JOBS", "CARGO_NET_OFFLINE"):
            if os.environ.get(name):
                run += ["--env", name]
        programs = args.program or list(PROGRAMS)
        return subprocess.run([*run, args.image, "sh", "-c", script(programs, commit.stdout.strip())]).returncode


if __name__ == "__main__":
    sys.exit(main())
