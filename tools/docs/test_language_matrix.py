"""Tests for language_matrix.py: the 013E rules hold for bad data."""

import copy
import json
import unittest
from pathlib import Path

import language_matrix as m


def good() -> dict:
    return json.loads((m.DATA / "rust.json").read_text(encoding="utf-8"))


class Rules(unittest.TestCase):
    def errors(self, data: dict) -> list[str]:
        return m.validate("rust.json", data)

    def test_the_repository_data_is_valid_and_the_page_current(self):
        self.assertEqual(m.main(["--check"]), 0)

    def test_verified_without_evidence_or_platforms_fails(self):
        d = good()
        d["cells"]["syntax"] = {"status": "verified", "summary": "x"}
        e = self.errors(d)
        self.assertTrue(any("without an evidence link" in x for x in e), e)
        self.assertTrue(any("without the platforms" in x for x in e), e)

    def test_implemented_without_evidence_fails(self):
        d = good()
        d["cells"]["semantic"] = {"status": "implemented", "summary": "x"}
        self.assertTrue(any("without an evidence link" in x for x in self.errors(d)))

    def test_evidence_must_resolve(self):
        d = good()
        cell = d["cells"]["syntax"]
        for ref, reason in [
            ("test:crates/nope.rs::f", "does not exist"),
            ("test:crates/ide-languages/src/syntax.rs::no_such_test", "has no fn"),
            ("doc:docs/docs/roadmap/phase-3-validation.md#no-such-heading", "has no heading"),
            ("doc:docs/docs/roadmap/phase-3-validation.md", "needs a Markdown file and #"),
            ("https://example.com", "is not test:"),
            ("test:../outside.rs::f", "does not exist"),
        ]:
            cell["evidence"] = [ref]
            e = self.errors(copy.deepcopy(d))
            self.assertTrue(any(reason in x for x in e), (ref, e))

    def test_schema_violations_fail(self):
        d = good()
        d["cells"]["syntax"]["status"] = "done"
        d["cells"]["extra"] = {"status": "planned", "summary": "x", "package": "1"}
        del d["cells"]["toolchain"]
        d["colour"] = 1
        e = self.errors(d)
        for reason in ("status must be one of", "unknown dimension", "toolchain: missing", "unknown field"):
            self.assertTrue(any(reason in x for x in e), (reason, e))

    def test_planned_needs_a_package(self):
        d = good()
        d["cells"]["profiling-coverage"] = {"status": "planned", "summary": "x"}
        self.assertTrue(any("without the package" in x for x in self.errors(d)))

    def test_slugs_follow_docusaurus(self):
        self.assertEqual(m.slug("013D — Development-environment settings"), "013d--development-environment-settings")
        self.assertEqual(m.slug("Phase 2.5 `code` [link](x)"), "phase-25-code-link")


if __name__ == "__main__":
    unittest.main()
