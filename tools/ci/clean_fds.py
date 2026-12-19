#!/usr/bin/env python3
"""Run a command with only stdin, stdout and stderr open.

GitHub's runner leaves descriptors open without close-on-exec in every
step's shell. Agent-held process trees refuse to start when Sorite has
such descriptors, because they would reach the agent's processes (ADR
0102), so steps that start agent trees run through this wrapper, as a
desktop launch or a terminal normally starts Sorite.

Usage: clean_fds.py <program> <args>...
"""

import subprocess
import sys

if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    # close_fds=True (the default) closes every descriptor above 2.
    sys.exit(subprocess.call(sys.argv[1:], close_fds=True))
