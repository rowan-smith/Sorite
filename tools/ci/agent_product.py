#!/usr/bin/env python3
"""Run the product-build agentic debugging checks on their own.

`ide-agent-product` links ide-core without its `testing` feature, as the
released application does. In a workspace-wide test run Cargo unifies
features and the checks only report that they were skipped, so CI runs the
crate alone here and fails unless the checks really ran: the output must
say `product checks: N passed on <os>` with the expected N (7 with
`--real`, which adds a real lldb-dap agent session).
"""

import os
import platform
import re
import subprocess
import sys

CHECKS = 6


def main() -> int:
    real = "--real" in sys.argv[1:]
    env = dict(os.environ)
    if real:
        env["SORITE_AGENT_PRODUCT_REAL"] = "1"
    else:
        env.pop("SORITE_AGENT_PRODUCT_REAL", None)
    run = subprocess.run(
        ["cargo", "test", "--locked", "-p", "ide-agent-product", "--test", "product"],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    print(run.stdout)
    if run.returncode != 0:
        print(f"::error::product-build checks failed (exit {run.returncode})")
        return 1
    os_name = {"Linux": "linux", "Windows": "windows", "Darwin": "macos"}[platform.system()]
    want = CHECKS + (1 if real else 0)
    found = re.search(r"product checks: (\d+) passed on (\w+)", run.stdout)
    if not found or int(found.group(1)) != want or found.group(2) != os_name:
        print(f"::error::expected 'product checks: {want} passed on {os_name}'")
        return 1
    print(f"EVIDENCE product build: {want} checks passed on {os_name} (real adapter: {real})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
