"""P4H-003: what the measurement kit saves, refuses and reviews."""
import contextlib
import importlib.util
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]


def load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


kit = load("kit_under_test", ROOT / "tools/native-frontend/kit.py")


def bundle(**conditions) -> dict:
    known = {key: {"value": "x"} for key in kit.CONDITIONS}
    known.update({"os": {"value": "Windows"}, "arch": {"value": "AMD64"}, "machine": {"value": "physical"},
                  "binaries": {"value": {"native": {"sha256": "a" * 64}}}})
    known.update({k: {"value": v} for k, v in conditions.items()})
    timed = {"timing": "internal", "boundary": "inside the app"}
    return {"format": kit.FORMAT, "conditions": known, "results": [
        {"metric": "startup", "app": "native", "usable_ms": 100, **timed},
        {"metric": "startup", "app": "native", "usable_ms": 140, **timed},
        {"metric": "idle_memory", "app": "native", "own": {"private_commit_kib": 102400}, "boundary": "own"},
        {"metric": "workload", "app": "native", "name": "idle", "ok": True, "steps": {},
         "own": [{"at": "start", "ms": 0, "cpu_ms": 0}, {"at": "end", "ms": 10000, "cpu_ms": 50}], **timed}]}


def quiet(call, *args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        status = call(*args)
    return status, out.getvalue()


class Sharing(unittest.TestCase):
    def test_paths_and_names_are_not_saved(self):
        given = {"error": "open /home/robin/src/a.rs failed", "list": [r"C:\Users\robin\b", r"\\nas\share\c", "~/d"],
                 "host": "robins-laptop and robin", "pid": 4, "path": "/x", "gpu": "llvmpipe (LLVM 20/256 bits)"}
        saved = kit.shareable(given, ["robins-laptop", "robin"])
        self.assertEqual(kit.absolute_paths(saved), [])
        self.assertEqual(saved["host"], "{name} and {name}")
        self.assertEqual(saved["gpu"], given["gpu"])
        for word in ("robin", "home", "nas", "Users"):
            self.assertNotIn(word, json.dumps(saved))
        self.assertFalse({"pid", "path"} & set(saved))
        self.assertEqual(len(kit.absolute_paths(given)), 5)

    def test_the_person_reads_every_condition_before_saving(self):
        text = "\n".join(kit.contents(bundle(gpu="A GPU")))
        for key in kit.CONDITIONS:
            self.assertIn(f"  {key}: ", text)
        self.assertIn("start until usable: 120 ms (2)", text)

    def saved(self, answer: str | None, yes: bool = False) -> tuple[int, bool]:
        """`measure` with everything that takes time replaced."""
        doc = bundle()
        with tempfile.TemporaryDirectory() as tmp:
            out, app = Path(tmp) / "out.json", Path(tmp) / "app"
            app.write_bytes(b"x")
            args = mock.Mock(native=str(app), perf=None, fake_lsp=None, machine="physical", runs=1,
                             workloads="idle", yes=yes, out=str(out))
            terminal = mock.Mock(isatty=lambda: answer is not None)
            with mock.patch.object(kit, "self_reported", return_value=doc["results"]), \
                    mock.patch.object(kit, "portable_workloads", return_value=[]), \
                    mock.patch.object(kit, "beside", return_value=None), \
                    mock.patch.object(kit, "conditions", return_value=doc["conditions"]), \
                    mock.patch.object(kit.sys, "stdin", terminal), \
                    mock.patch("builtins.input", return_value=answer):
                status, _ = quiet(kit.measure, args)
            return status, out.exists()

    def test_nothing_is_saved_without_a_yes(self):
        self.assertEqual(self.saved("n"), (3, False))
        self.assertEqual(self.saved(""), (3, False))
        self.assertEqual(self.saved(None), (3, False))
        self.assertEqual(self.saved("y"), (0, True))
        self.assertEqual(self.saved(None, yes=True), (0, True))


class Reviewing(unittest.TestCase):
    def review(self, content: bytes) -> tuple[int, str]:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "sent.json"
            path.write_bytes(content)
            return quiet(kit.review, [str(path)])

    def test_a_whole_file_gives_its_class_and_medians(self):
        status, text = self.review(json.dumps(bundle()).encode())
        self.assertEqual(status, 0, text)
        self.assertIn("## windows-x64-physical", text)
        self.assertIn("| start until usable | 120 ms | 2 |", text)
        self.assertIn("| idle memory, private_commit | 100 MiB | 1 |", text)
        self.assertIn("| idle, processor use | 0.5 % | 1 |", text)

    def test_a_file_that_is_not_whole_or_not_clean_is_refused(self):
        missing = bundle()
        del missing["conditions"]["gpu"]
        with_path = bundle(cpu="/home/robin/cpu")
        for content in (b"not json", b"[]", b"[" * 100_000, json.dumps(missing).encode(), json.dumps(with_path).encode(),
                        b" " * (kit.MAX_BUNDLE + 1), json.dumps({**bundle(), "results": [7]}).encode()):
            status, text = self.review(content)
            self.assertEqual(status, 2, content[:60])
            self.assertIn("REJECTED", text)

    def test_text_of_a_sent_file_cannot_steer_the_terminal(self):
        _, text = self.review(json.dumps(bundle(cpu="a\x1b[2Jb|c\nd")).encode())
        self.assertNotIn("\x1b", text)
        self.assertIn("a?[2Jb/c?d", text)


class Machine(unittest.TestCase):
    def kind(self, given, virtual):
        with mock.patch.dict(kit.os.environ, {"GITHUB_ACTIONS": ""}), \
                mock.patch.object(kit, "virtual_here", return_value=virtual):
            return kit.machine_kind(given).get("value")

    def test_a_virtual_machine_is_never_recorded_as_physical(self):
        self.assertEqual(self.kind("physical", (True, "kvm")), "virtual")
        self.assertEqual(self.kind("physical", (None, "")), "physical")
        self.assertEqual(self.kind(None, (False, "x")), "physical")
        self.assertIsNone(self.kind(None, (None, "")))


class Notices(unittest.TestCase):
    def test_the_kits_programs_link_nothing_the_workbench_does_not(self):
        """The archive's notices are made from the workbench's crates."""
        def crates(*args: str) -> set[str]:
            out = subprocess.run(["cargo", "tree", "--locked", "--offline", "--prefix", "none", "-e", "normal,build",
                                  "--target", "all", *args], cwd=ROOT, capture_output=True, text=True)
            if out.returncode:
                self.skipTest("cargo or its registry is not here: " + out.stderr[-200:])
            return {" ".join(line.split()[:2]) for line in out.stdout.splitlines() if line and "(/" not in line}
        workbench = crates("-p", "sorite-desktop")
        for package in ("sorite-perf", "ide-languages"):
            self.assertEqual(crates("-p", package) - workbench, set(), package)


if __name__ == "__main__":
    sys.exit(unittest.main())
