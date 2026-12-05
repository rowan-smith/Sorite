---
name: extensions-and-theming
description: Design extension APIs, runtime isolation, themes, syntax tokens or editor decorations.
---
# extensions and theming

- Separate application UI/layout themes, editor syntax themes, semantic tokens and extension-provided decorations. Define precedence, fallback and accessibility behaviour.
- Define capability discovery, activation/deactivation, API versioning, compatibility and ownership. Keep extensions behind stable contracts rather than internal implementation access.
- Evaluate runtime and process boundaries before committing via ADR. Design permissions, workspace trust, resource limits and failure isolation.
- Batch and cancel decoration work; avoid per-keystroke full-buffer scans, unbounded caches and blocking UI callbacks. Measure extension overhead including subprocesses.
- Test conflicting decorations, theme switching, large files, extension failure and denied permissions. Preserve keyboard navigation and readable contrast.
- Document public APIs and examples under /docs/docs/; do not assume SDK licensing or compatibility decisions that have not been accepted.
