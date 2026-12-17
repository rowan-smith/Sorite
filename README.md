# Sorite

A modular, performance-first IDE platform with a shared core and deeply integrated language services.

- [Documentation source and local setup](docs/README.md)
- [Engineering agent instructions](AGENTS.md)
- [Contributing](CONTRIBUTING.md)
- [License](LICENSE): AGPL-3.0-or-later

Status: pre-release, no published builds. The desktop editor has Rust, C# and Python language services, tasks, debugging, predictions and optional AI.

- **Default frontend:** the native workbench (`apps/desktop`: an egui shell with Sorite's own editor view over the shared Rust core; [ADR 0029 amendment](docs/docs/adr/0029-frontend-roles-after-phase-2-5h.md#amendment-2026-12-17-native-default)).
- **Browser and cloud version:** the WebView workbench (`apps/desktop-web`: React and CodeMirror 6, today in Tauri 2 + Wry). Both frontends are kept and maintained for good.
- **Validation:** both pass their checks in CI on Linux, Windows and macOS. Physical-hardware, screen-reader and input-method verification is scheduled for the end of Phase 5. See [Phase 2.5H](docs/docs/roadmap/phase-2-5h.md) and [known limitations](docs/docs/roadmap/limitations.md).

The public project is licensed under AGPL-3.0-or-later; the project owner may separately offer commercial or proprietary licenses where they hold the necessary rights. See [CLA.md](CLA.md).
