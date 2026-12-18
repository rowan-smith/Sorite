"""Tests for legacy_branding.py, and the repository check itself."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import legacy_branding as lb  # noqa: E402

OLD = "Ax" + "iom"


class Rules(unittest.TestCase):
    def test_the_repository_uses_no_legacy_name_outside_the_allow_list(self):
        found = lb.findings(lb.ROOT, lb.tracked(lb.ROOT))
        self.assertEqual(found, [], "\n".join(found))

    def test_names_paths_and_mixed_case_are_found(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            (root / "src").mkdir()
            (root / "src" / "a.rs").write_text(f"let x = \"{OLD.upper()}_X\";\nok\n")
            (root / "src" / f"{OLD.lower()}.txt").write_text("clean\n")
            (root / "docs" / "audits").mkdir(parents=True)
            (root / "docs" / "audits" / "r.md").write_text(f"{OLD} then\n")
            (root / "bin.dat").write_bytes(b"\0\1" + OLD.lower().encode())
            subprocess.run(["git", "add", "-A"], cwd=root, check=True)
            found = lb.findings(root, lb.tracked(root))
        joined = "\n".join(found)
        self.assertIn("src/a.rs:1:", joined)
        self.assertIn("the path uses the old name", joined)
        self.assertIn("bin.dat:1:", joined)
        self.assertNotIn("docs/audits", joined)
        self.assertEqual(len(found), 3, joined)

    def test_every_allowed_entry_has_a_reason_and_exists(self):
        for path, why in lb.ALLOWED.items():
            self.assertTrue(why.strip(), path)
            self.assertTrue((lb.ROOT / path).exists(), path)


if __name__ == "__main__":
    unittest.main()
