"""Fast checks of the dogfooding corpus manifest and runner arguments
(P4-001). No network: fetching is consented to separately."""

import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("corpus", ROOT / "tools" / "perf" / "corpus.py")
corpus = importlib.util.module_from_spec(spec)
sys.modules["corpus"] = corpus
spec.loader.exec_module(corpus)


class CorpusManifest(unittest.TestCase):
    def test_manifest_is_valid(self):
        self.assertEqual(corpus.problems(corpus.load()), [])

    def test_covers_every_ecosystem_and_size(self):
        doc = corpus.load()
        ecosystems = {x for e in doc["entries"].values() for x in e["ecosystems"]}
        for needed in ("rust", "dotnet", "java", "javascript", "typescript", "python", "cpp"):
            self.assertIn(needed, ecosystems)
        sizes = {e["size"] for e in doc["entries"].values()}
        self.assertEqual(sizes, {"small", "medium", "large"})
        self.assertTrue(any(len(e["ecosystems"]) >= 4 for e in doc["entries"].values()), "a polyglot monorepo")
        self.assertTrue(doc.get("sets"), "a multi-root set")

    def test_problems_are_reported(self):
        bad = {"entries": {"x": {"url": "http://e", "commit": "abc", "size": "huge", "tier": "always", "open": ["../out"]}},
               "sets": {"s": {"roots": ["y"], "tier": "ci"}}}
        found = "\n".join(corpus.problems(bad))
        for text in ("full SHA", "https", "size", "tier", "relative", "unknown entry", "two roots", "missing licence"):
            self.assertIn(text, found)

    def test_runner_arguments_are_restricted_by_default(self):
        e = corpus.load()["entries"]["rust-small"]
        args = corpus.perf_args(e, Path("/c/rust-small"), trust=False)
        self.assertNotIn("--trust", args)
        self.assertEqual(args[:3], ["--json", "--corpus", "/c/rust-small"])
        self.assertIn("--open", args)
        self.assertIn("--trust", corpus.perf_args(e, Path("/c"), trust=True))

    def test_fetch_needs_consent(self):
        with self.assertRaises(SystemExit) as ctx:
            corpus.main(["fetch", "--cache", "/tmp/sorite-corpus-test-none", "--only", "rust-small"])
        self.assertIn("--allow-network", str(ctx.exception))

    def test_cache_outside_repository(self):
        with self.assertRaises(SystemExit) as ctx:
            corpus.main(["fetch", "--allow-network", "--cache", str(ROOT / "corpus-cache")])
        self.assertIn("outside the repository", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
