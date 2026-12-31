"""P4H-015: the bill of materials and the licence texts of an archive."""
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools/packaging"), str(ROOT / "tools/native-frontend")]
import package_dev_build  # noqa: E402
import sbom  # noqa: E402


def package(**fields) -> dict:
    return {"name": "a", "version": "1.0.0", "license": "MIT", "source": sbom.CRATES_IO, "repository": None} | fields


class SbomTests(unittest.TestCase):
    def test_a_crate_has_its_licence_address_and_the_locked_hash(self):
        c = sbom.component(package(license="MIT/Apache-2.0"), {("a", "1.0.0"): "00"})
        self.assertEqual(c["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        self.assertEqual(c["purl"], "pkg:cargo/a@1.0.0")
        self.assertEqual(c["hashes"], [{"alg": "SHA-256", "content": "00"}])

    def test_a_changed_copy_is_not_called_sorites_own(self):
        self.assertIn("supplier", sbom.component(package(source=None, license=sbom.OURS), {}))
        copy = sbom.component(package(source=None), {})
        self.assertNotIn("supplier", copy)
        self.assertIn("pedigree", copy)

    def test_a_crate_from_elsewhere_or_without_a_hash_is_refused(self):
        with self.assertRaises(SystemExit):
            sbom.component(package(source="git+https://example.org/a"), {})
        with self.assertRaises(KeyError):
            sbom.component(package(), {})

    def test_missing_licences_hashes_and_components_are_named(self):
        main = {"bom-ref": "main"}
        good = {"bom-ref": "a", "licenses": [1], "hashes": [1]}
        bom = {"metadata": {"component": main}, "components": [good], "dependencies": [{"ref": "main", "dependsOn": ["a"]}]}
        self.assertEqual(sbom.problems(bom), [])
        bom["components"].append({"bom-ref": "b"})
        bom["dependencies"][0]["dependsOn"].append("c")
        self.assertEqual(sbom.problems(bom), [
            "b has no licence", "b has no hash", "main needs c, which is not listed"])

    def test_the_lockfile_pins_every_crate_from_the_registry(self):
        found = sbom.lock_checksums(ROOT / "Cargo.toml")
        self.assertGreater(len(found), 400)
        self.assertTrue(all(len(v) == 64 for v in found.values()))


class LicenceTextTests(unittest.TestCase):
    def test_every_text_is_there_once_and_a_crate_without_one_is_named(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in "ab":
                (Path(tmp) / name).mkdir()
                (Path(tmp) / name / "LICENSE-MIT").write_text("Permission is\nhereby granted", encoding="utf-8")
            (Path(tmp) / "f/fonts").mkdir(parents=True)
            (Path(tmp) / "f/fonts/OFL.txt").write_text("SIL OPEN FONT", encoding="utf-8")
            (Path(tmp) / "c").mkdir()
            rows = [(n, "1", "MIT", "", str(Path(tmp) / n), "Someone") for n in "abcf"]
            text = package_dev_build.licence_texts(rows)
        self.assertEqual(text.count("hereby granted"), 1)
        self.assertIn("### a 1, b 1\n", text)
        self.assertIn("SIL OPEN FONT", text)
        self.assertIn("| c | 1 | MIT | Someone |", text)


if __name__ == "__main__":
    unittest.main()
