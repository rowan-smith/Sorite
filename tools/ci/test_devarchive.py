"""Phase 3 038: development archives are reproducible and verified."""
import json
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import devarchive  # noqa: E402


def make_tree(base: Path, signed: bool = False, executable: str = "sorite") -> Path:
    root = base / "sorite-test-0.1.0-x-experimental"
    root.mkdir()
    (root / executable).write_bytes(b"\x7fELF binary")
    (root / "LICENSE").write_text("licence", encoding="utf-8")
    (root / "THIRD_PARTY_NOTICES.md").write_text("notices", encoding="utf-8")
    info = {"status": "EXPERIMENTAL development build: unsigned and not a release",
            "signed": signed, "executable": executable,
            "reproducibility": {"lockfiles": {"Cargo.lock": "00"}}}
    (root / "BUILD-INFO.json").write_text(json.dumps(info), encoding="utf-8")
    return root


class DevArchiveTests(unittest.TestCase):
    def setUp(self):
        self._env = os.environ.get("SOURCE_DATE_EPOCH")
        os.environ["SOURCE_DATE_EPOCH"] = "1765843200"

    def tearDown(self):
        if self._env is None:
            os.environ.pop("SOURCE_DATE_EPOCH", None)
        else:
            os.environ["SOURCE_DATE_EPOCH"] = self._env

    def test_the_same_contents_give_the_same_bytes_in_both_formats(self):
        for zip_format in (False, True):
            digests = []
            for _ in range(2):
                with tempfile.TemporaryDirectory() as tmp:
                    root = make_tree(Path(tmp))
                    # Different file times must not matter.
                    os.utime(root / "LICENSE", (1, 1 + len(digests)))
                    archive = devarchive.write_archive(root, Path(tmp) / "out", zip_format, "sorite")
                    devarchive.write_checksum(archive)
                    self.assertEqual(devarchive.verify(archive), [])
                    digests.append(devarchive.sha256_file(archive))
            self.assertEqual(digests[0], digests[1], f"zip={zip_format}")

    def test_a_changed_archive_or_a_dishonest_build_info_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_tree(Path(tmp), signed=True)
            (root / "THIRD_PARTY_NOTICES.md").unlink()
            archive = devarchive.write_archive(root, Path(tmp) / "out", False, "sorite")
            devarchive.write_checksum(archive)
            with open(archive, "ab") as f:
                f.write(b"tampered")
            problems = " | ".join(devarchive.verify(archive))
            self.assertIn("SHA-256 does not match", problems)
            self.assertIn("THIRD_PARTY_NOTICES.md is missing", problems)
            self.assertIn("signed: false", problems)

    def test_symbols_are_an_archive_of_their_own_that_names_its_program(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_tree(Path(tmp))
            symbols = Path(tmp) / "kept"
            (symbols / "sorite.dSYM/Contents").mkdir(parents=True)
            archive = devarchive.write_symbols(root, symbols, Path(tmp) / "out", False)
            self.assertIn("there is no symbol file in the archive", devarchive.verify(archive))
            (symbols / "sorite.dSYM/Contents/lines").write_bytes(b"dwarf")
            shutil.rmtree(root.with_name(root.name + "-symbols"))
            archive = devarchive.write_symbols(root, symbols, Path(tmp) / "out", True)
            self.assertEqual(devarchive.verify(archive), [])
            self.assertEqual(archive.name, root.name + "-symbols.zip")

    def test_the_executable_keeps_its_mode_and_nothing_else_is_executable(self):
        import tarfile
        with tempfile.TemporaryDirectory() as tmp:
            root = make_tree(Path(tmp))
            archive = devarchive.write_archive(root, Path(tmp) / "out", False, "sorite")
            with tarfile.open(archive) as t:
                modes = {m.name.split("/", 1)[-1]: m.mode for m in t.getmembers() if m.isfile()}
                owners = {(m.uid, m.gid, m.mtime) for m in t.getmembers()}
            self.assertEqual(modes["sorite"], 0o755)
            self.assertEqual(modes["LICENSE"], 0o644)
            self.assertEqual(owners, {(0, 0, 1765843200)})

    def test_a_rebuild_has_something_to_compare_with_and_no_name_of_a_person(self):
        from unittest import mock
        with tempfile.TemporaryDirectory() as tmp:
            program = Path(tmp) / "sorite"
            program.write_bytes(b"program")
            for actions, told in (("true", True), ("", False)):
                with mock.patch.dict(os.environ, {"GITHUB_ACTIONS": actions}):
                    info = devarchive.reproducibility([], [program])
                self.assertEqual(info["programs"], {"sorite": devarchive.sha256_file(program)})
                self.assertEqual(info["source_folder"] is not None, told)
                self.assertNotIn(tmp, json.dumps(info))

    def test_every_bundled_schema_is_in_the_notices(self):
        text = (devarchive.REPO / "crates/ide-schemas/src/bundled.rs").read_text(encoding="utf-8")
        listed = devarchive.bundled_data_notices()
        rows = [line for line in listed.splitlines() if line.startswith("| ") and "`" in line]
        import re
        # Third-party entries carry the upstream digest; Sorite's own do not.
        self.assertEqual(len(rows), len(re.findall(r'sha256: "[0-9a-f]{64}"', text)))
        self.assertNotIn("Sorite's licence", listed)
        self.assertTrue(all("Apache-2.0" in r or "MIT" in r or "BSD-3-Clause" in r for r in rows))

    def test_other_bundled_data_is_in_the_notices_with_its_licence(self):
        listed = devarchive.bundled_data_notices()
        licences = {str(p.relative_to(devarchive.REPO)).replace("\\", "/")
                    for p in (devarchive.REPO / "extensions").rglob("LICENSE-*")}
        self.assertEqual(licences, {row[4] for row in devarchive.BUNDLED_TABLES})
        for name, _, _, sha, text in devarchive.BUNDLED_TABLES:
            said = (devarchive.REPO / text).read_text(encoding="utf-8").strip()
            self.assertIn(name, listed)
            self.assertIn(sha, listed)
            self.assertIn(said, listed)


if __name__ == "__main__":
    unittest.main()
