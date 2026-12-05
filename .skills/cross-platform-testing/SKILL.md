---
name: cross-platform-testing
description: Verify supported operating systems, architectures and platform-specific behaviour.
---
# cross platform testing

- Use the actual supported platform matrix; do not claim support from a successful build alone. Platform targets are not yet established.
- Cover filesystem case sensitivity, Unicode paths, permissions, symlinks, line endings, subprocesses and terminal behaviour where applicable.
- Exercise launch, shutdown, packaging and UI scaling on representative native runners. Avoid assuming Linux emulation validates Windows or macOS behaviour.
- Use one primary platform for fast feedback; run affected supported platforms on ready PRs and broader scheduled checks. Reuse compatible artifacts only.
- Record OS, architecture, toolchain and exact test results. Clearly identify untested platforms.
