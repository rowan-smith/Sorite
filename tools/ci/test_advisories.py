"""Tests for the accepted security notices."""

import datetime
import unittest

import advisories

DAY = datetime.date(2027, 1, 10)


def accepted(**change):
    record = {
        "id": "RUSTSEC-1",
        "crate": "bus",
        "version": "5.19.0",
        "fixed": "6.9.0",
        "approved": datetime.date(2027, 1, 1),
        "review_by": datetime.date(2027, 1, 31),
    }
    return {**record, **change}


def check(records, ignore=("RUSTSEC-1",), versions=("5.19.0",), today=DAY):
    deny = {"advisories": {"ignore": [{"id": i, "reason": "r"} for i in ignore]}}
    lock = {"package": [{"name": "bus", "version": v} for v in versions]}
    return advisories.problems(deny, records, [lock], today)


class Accepted(unittest.TestCase):
    def test_a_recorded_exception_passes_until_its_review(self):
        self.assertEqual(check([accepted()]), [])
        self.assertEqual(check([accepted()], today=datetime.date(2027, 1, 31)), [])
        self.assertEqual(check([], ignore=()), [])

    def test_a_late_review_fails(self):
        self.assertIn("was due on 2027-01-31", check([accepted()], today=datetime.date(2027, 2, 1))[0])
        late = accepted(review_by=datetime.date(2027, 2, 1))
        self.assertIn("more than 30 days", check([late])[0])

    def test_only_what_was_approved_is_left_out(self):
        self.assertIn("RUSTSEC-2, which has no approval", check([accepted()], ignore=("RUSTSEC-1", "RUSTSEC-2"))[0])
        # Named without a reason is no way around it.
        found = advisories.problems({"advisories": {"ignore": ["RUSTSEC-2"]}}, [], [], DAY)
        self.assertEqual(len(found), 1)
        self.assertIn("deny.toml does not name it", check([accepted()], ignore=())[0])

    def test_an_exception_that_is_not_needed_has_to_go(self):
        self.assertIn("not used any more", check([accepted()], versions=("6.9.0",))[0])
        self.assertEqual(check([accepted()], versions=("5.19.0", "6.10.1")), [])
        self.assertIn("5.20.0 is affected too", check([accepted()], versions=("5.19.0", "5.20.0"))[0])

    def test_this_repository(self):
        """Its records are read and fit, whatever the day is."""
        read = lambda f: advisories.tomllib.loads((advisories.ROOT / f).read_text())  # noqa: E731
        records = read("tools/ci/advisories.toml").get("accepted", [])
        day = min((r["review_by"] for r in records), default=DAY)
        self.assertEqual(advisories.problems(read("deny.toml"), records, [read(f) for f in advisories.LOCKS], day), [])
        self.assertEqual(advisories.elsewhere(), [])


if __name__ == "__main__":
    unittest.main()
