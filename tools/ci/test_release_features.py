import unittest

import release_features as rf


class Parse(unittest.TestCase):
    def test_a_test_feature_in_the_graph_is_reported(self):
        tree = 'ide-core feature "testing"\n└── sorite-desktop v0.1.0\nide-core feature "default"\n'
        self.assertEqual(rf.violations(tree), ["ide-core/testing"])

    def test_the_remote_experiment_is_reported(self):
        tree = 'ide-core feature "remote-experiment"\n└── ide-remote v0.1.0\n'
        self.assertEqual(rf.violations(tree), ["ide-core/remote-experiment"])

    def test_extensions_with_code_are_reported(self):
        tree = 'ide-core feature "extension-modules"\n└── ide-extension-worker v0.1.0\n'
        self.assertEqual(rf.violations(tree), ["ide-core/extension-modules"])
        self.assertIn("wasmi", rf.ABSENT)

    def test_other_features_and_crates_pass(self):
        tree = 'ide-core feature "default"\nide-language-api feature "testing"\n'
        self.assertEqual(rf.violations(tree), [])


if __name__ == "__main__":
    unittest.main()
