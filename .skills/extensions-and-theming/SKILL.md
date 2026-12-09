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
- Read /docs/docs/architecture/platform/extension-platform.md and the platform-contracts skill. First-party features register through the same registries and manifest shape as extensions, with native handlers and no isolation overhead.
- Do not select or assume an executable extension runtime: WebAssembly, subprocess, scripting, JavaScript and WebView scripting stay candidates until the owner decides (PF-003 writes the evaluation, P4-036 measures). Native dynamic libraries stay rejected (ADR 0005, ADR 0042). Design every contract to work under any candidate.
- Extension interfaces are declarative data rendered by host components. Contributed strings are text, never markup. Custom content needs an enforceable sandbox on every platform; a WebView control alone is not one (security-model.md, custom content and preview surfaces).
- A manifest change states its effect on format compatibility, permissions, activation, dependency resolution, limits and deactivation (everything unregisters by origin). Trust, AI approval and attribution chrome is never contributable or themeable.
