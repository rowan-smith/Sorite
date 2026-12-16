# Sorite

A modular, performance-first IDE platform with a shared core and deeply integrated language services.

- [Documentation source and local setup](docs/README.md)
- [Engineering agent instructions](AGENTS.md)
- [Contributing](CONTRIBUTING.md)
- [License](LICENSE): AGPL-3.0-or-later

Status: pre-release, no published builds. The desktop editor has Rust, C# and Python language services, tasks, debugging, predictions and optional AI.

- **Default frontend:** the WebView workbench (`apps/desktop-web`: React and CodeMirror 6 in Tauri 2 + Wry over the shared Rust core; [ADR 0029](docs/docs/adr/0029-frontend-roles-after-phase-2-5h.md)).
- **Native workbench:** `apps/desktop` (egui shell with Sorite's own editor view over the same core). It is intended to become the preferred local desktop frontend once it passes production verification and the owner approves the switch ([native frontend migration](docs/docs/roadmap/native-frontend-migration.md)). Both frontends are kept and maintained for good.
- **Validation:** both are verified on Linux, and the WebView app passes its checks in CI on macOS and Windows. No physical-hardware performance validation yet. See [Phase 2.5H](docs/docs/roadmap/phase-2-5h.md) and [known limitations](docs/docs/roadmap/limitations.md).

The public project is licensed under AGPL-3.0-or-later; the project owner may separately offer commercial or proprietary licenses where they hold the necessary rights. See [CLA.md](CLA.md).
