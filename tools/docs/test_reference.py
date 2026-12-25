"""Tests for reference.py: the pages match the app's data, and bad data fails."""

import unittest

import reference as r


class Reference(unittest.TestCase):
    def test_the_repository_pages_are_current(self):
        self.assertEqual(r.main(["--check"]), 0)

    def test_duplicates_and_unknown_fields_fail(self):
        c = [{"id": "a", "title": "A", "category": "X"}] * 2
        s = [{"key": "k", "title": "K", "type": "boolean", "colour": 1}]
        e = r.validate(c, s)
        self.assertTrue(any("appears twice" in x for x in e), e)
        self.assertTrue(any("unknown fields" in x for x in e), e)

    def test_a_profile_names_only_bundled_extensions(self):
        profiles = [{"id": "p", "recommended": [{"id": "sorite.planned"}]}]
        e = r.validate_profiles(profiles, {"sorite.git": "Git"})
        self.assertEqual(len(e), 1)
        self.assertIn("sorite.planned", e[0])

    def test_unknown_conditions_fail(self):
        c = [{"id": "a", "title": "A", "category": "X", "when": ["nowhere"]}]
        s = [{"key": "k", "title": "K", "type": "boolean"}]
        self.assertTrue(r.validate(c, s))

    def test_mdx_text_escapes_outside_code_only(self):
        self.assertEqual(
            r.mdx_text("a {b} <c> | `{d}`"),
            "a &#123;b&#125; &lt;c&gt; \\| `{d}`",
        )


if __name__ == "__main__":
    unittest.main()
