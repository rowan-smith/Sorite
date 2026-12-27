# EM-016C — Containment by the system, representative extensions, independent review

**Task identifier:** EM-016C. **Queue:** extension management, Stage D. **Priority:** P2. After EM-016B.

## Requirements

- Linux: the second layer (Landlock, seccomp), shown by a test that skips the first layer on purpose. If the kernel cannot do it, the extension does not start.
- Windows and macOS: say what the second layer needs (an `unsafe` exception, signing) and prepare each request. No third-party code there without it.
- Measure with real kinds of extensions, not arithmetic: one that answers events, language tools, conversions of data, and several different ones active at once. Decide from that whether Wasmtime is worth evaluating again.
- An independent security review by somebody who did not write the code.
- "Sandboxed" is said only where both layers were tested.

## Completion

Ledger section #em-016c, then EM-017 and EM-018. Each platform needs its own approval by the owner before product builds run third-party code.
