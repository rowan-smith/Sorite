"""The repository's own tests, without needing pytest. One of them fails
at the start state on purpose (the fixture shows a failing test), so it
is left out here."""

import importlib.util

spec = importlib.util.spec_from_file_location("test_prices", "tests/test_prices.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
tests = [f for name, f in vars(module).items() if name.startswith("test_")]
assert len(tests) == 3, "every repository test is present"
for test in tests:
    if test.__name__ != "test_a_discount_rounds_down":
        test()
