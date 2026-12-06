import unittest

from shop.pricing import classify, with_vat


class PricingTests(unittest.TestCase):
    def test_adds_vat(self):
        self.assertEqual(round(with_vat(10), 1), 12.0)

    def test_classifies(self):
        self.assertEqual(classify(9, 2), 5)
