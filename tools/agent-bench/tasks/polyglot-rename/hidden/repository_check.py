"""The workspace's own tests in both languages."""

import subprocess
import sys

subprocess.run(["cargo", "test", "--offline", "-q"], cwd="rust", check=True)
subprocess.run(
    [sys.executable, "-m", "unittest", "discover", "-s", "tests"], cwd="python", env={"PYTHONPATH": "src"}, check=True
)
