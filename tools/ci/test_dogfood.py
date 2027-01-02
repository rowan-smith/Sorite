"""Checks of tools/dev-mcp/dogfood.py: what reaches the disposable copy.
No Sorite is started here."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("dogfood", ROOT / "tools" / "dev-mcp" / "dogfood.py")
dogfood = importlib.util.module_from_spec(spec)
sys.modules["dogfood"] = dogfood
spec.loader.exec_module(dogfood)


class Copy(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="dogfood-test-")
        self.addCleanup(folder.cleanup)
        base = Path(folder.name).resolve()
        self.repo, self.work = base / "repo", base / "copy" / "work"
        (self.repo / "src").mkdir(parents=True)
        self.work.mkdir(parents=True)
        (base / "secret").write_text("outside")
        for name, text in {"src/lib.rs": "one", "old.txt": "old", ".env": "SECRET=1"}.items():
            (self.repo / name).write_text(text)
        self.git("init", "-q")
        self.git("add", "src/lib.rs", "old.txt")

    def git(self, *args):
        subprocess.run(["git", "-C", str(self.repo), *args], check=True, capture_output=True)

    def copied(self):
        return sorted(str(p.relative_to(self.work).as_posix()) for p in self.work.rglob("*") if p.is_file())

    def test_only_tracked_files_are_copied_and_edits_follow(self):
        self.assertEqual(dogfood.sync(self.repo, self.work), (2, 0))
        self.assertEqual(self.copied(), ["old.txt", "src/lib.rs"])
        self.assertEqual(dogfood.sync(self.repo, self.work), (0, 0))
        (self.repo / "src/lib.rs").write_text("two")
        self.git("rm", "-q", "--cached", "old.txt")
        # What a tool wrote into the copy is left alone.
        (self.work / "made.txt").write_text("by a language server")
        self.assertEqual(dogfood.sync(self.repo, self.work), (1, 1))
        self.assertEqual((self.work / "src/lib.rs").read_text(), "two")
        self.assertEqual(self.copied(), ["made.txt", "src/lib.rs"])
        self.assertEqual((self.repo / "old.txt").read_text(), "old", "nothing goes back")

    @unittest.skipIf(sys.platform == "win32", "links need a privilege")
    def test_links_are_not_followed(self):
        (self.repo / "link").symlink_to(self.repo.parent / "secret")
        self.git("add", "link")
        # Tracked as a file and since replaced by a link.
        (self.repo / "old.txt").unlink()
        (self.repo / "old.txt").symlink_to(self.repo.parent / "secret")
        dogfood.sync(self.repo, self.work)
        self.assertEqual(self.copied(), ["src/lib.rs"])

    def test_new_files_that_are_left_out_are_named(self):
        self.assertEqual(dogfood.left_out(self.repo).count(".env"), 1)
        (self.repo / "src/new.rs").write_text("new")
        said = dogfood.left_out(self.repo)
        self.assertIn(".env, src/new.rs", said)
        self.assertNotIn("SECRET", said)
        self.git("add", "-N", "src/new.rs")
        dogfood.sync(self.repo, self.work)
        self.assertIn("src/new.rs", self.copied())
        self.assertNotIn("new.rs", dogfood.left_out(self.repo))
        (self.repo / ".gitignore").write_text(".env\n")
        self.git("add", ".gitignore")
        self.assertEqual(dogfood.left_out(self.repo), "")

    def test_a_summary_counts_calls_and_refusals(self):
        calls = [
            {"tool": "a", "ok": True, "ms": 10, "bytes": 1024},
            {"tool": "a", "ok": False, "ms": 30, "bytes": 0},
            {"tool": "b", "ok": True, "ms": 5, "bytes": 1024},
        ]
        text = dogfood.summary(calls)
        self.assertIn("3 calls, 1 refused", text)
        self.assertIn("2 KiB", text)
        self.assertIn("a: 2, median 30 ms, longest 30 ms, refused 1", text)


if __name__ == "__main__":
    unittest.main()
