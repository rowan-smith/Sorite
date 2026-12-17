---
title: MVP scope and status
---

# MVP scope and status

The MVP proves the architecture with a usable editor: one core, lazy language services, a real extension contract and quality gates. Status reflects what was verified, not what was intended.

**Legend:** ✅ implemented and verified · ◐ partial (see notes) · ✗ not implemented

## Repository

| Criterion | Status | Evidence |
|---|---|---|
| Rust workspace with component boundaries | ✅ | [Components](../architecture/components.md) |
| Builds from a clean checkout | ✅ | CI; `cargo build --workspace` |
| AGPL-3.0 licence preserved; SPDX `AGPL-3.0-or-later` in metadata | ✅ | `LICENSE`, `Cargo.toml` |
| CLA draft and contribution files | ✅ | `CLA.md` (draft, not enforced), `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md` |
| Issue and pull request templates | ✅ | `.github/` |
| Docusaurus site builds | ✅ | CI `docs` job |
| Agent skills | ✅ | `.skills/`, `AGENTS.md`, `CLAUDE.md` |
| CI: fmt, check, clippy, tests, docs, cargo-deny; macOS/Windows compile | ◐ | Workflows added; first run happens on the pull request |

## Application

| Criterion | Status | Notes |
|---|---|---|
| Desktop app launches | ✅ | Verified on Linux (Xvfb + Mesa); not yet run on macOS/Windows |
| Open a folder; explorer | ✅ | Lazy, virtualised; typed-path dialog (no native picker yet) |
| Open, edit, save, close files; tabs | ✅ | |
| Undo/redo | ✅ | |
| Unsaved changes tracked and protected | ✅ | Dirty markers, close/quit confirmation, on-disk conflict handling |
| Syntax highlighting for ≥ 2 languages | ✅ | Rust, TypeScript, TSX, JavaScript |
| Light/dark theme switching | ✅ | Plus extension themes |
| Visible errors instead of silent failures | ✅ | Notices, banners, status bar |

## Architecture and intelligence

| Criterion | Status | Notes |
|---|---|---|
| Editor core independent of the GUI | ✅ | `ide-core` has no UI dependency; `sorite-perf` drives it headlessly |
| Explicit language capability contract | ✅ | `Capability`, `DocumentCapabilities`, `ProviderKind` |
| Working LSP integration | ✅ | rust-analyzer diagnostics and go-to-definition, verified manually and by an opt-in test |
| Missing/crashing servers handled | ✅ | Tests with missing binary and crashing fake server |
| Lazy, shared, evictable services | ✅ | Lifecycle tests |
| Application profiles | ✅ | `generic`, `rust`, user profiles |
| Working extension contribution | ✅ | Decorations, commands, themes, languages |
| Trust boundaries enforced | ✅ | Servers gated by trust; tests |
| AI | ✅ | Explain Selection with preview, streaming and cancel; verified against a local OpenAI-compatible test server, not a hosted model |
| Completion, hover, references, rename, formatting, code actions | ✗ | Contract only; reported when servers advertise them |

## Engineering

| Criterion | Status |
|---|---|
| Formatting, clippy (`-D warnings`), tests pass locally | ✅ |
| Build and test commands documented | ✅ |
| Performance baseline | ✅ (Linux VM, software rendering) |
| Known limitations recorded | ✅ [Limitations](./limitations.md) |
| ADRs recorded | ✅ Proposed, awaiting owner review |
| Backlog | ✅ [Backlog](./backlog.md) (not yet filed as GitHub issues) |
