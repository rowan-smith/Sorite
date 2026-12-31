"""The repository's tests that need no other server than their own."""

import os
import subprocess
import sys

files = ["structures", "hooks", "utils", "adapters", "packages", "help"]
subprocess.run(
    [sys.executable, "-m", "pytest", "-q", "-p", "no:cacheprovider", *(f"tests/test_{f}.py" for f in files)],
    env=os.environ | {"PYTHONPATH": "src"},
    check=True,
)
