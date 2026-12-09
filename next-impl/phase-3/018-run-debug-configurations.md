# 018 — Persistent run/debug profiles and global execution toolbar

Priority: P1. Depends: 005, 011, 014, 015, 016, 017.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 018 and global invariants. Skills: architecture,security,integration-testing,accessibility-testing. Inspect starting points (not exhaustive): ide-core tasks/config; ide-debug; session-host; WebView TaskEditor/TasksPanel/DebugPanel/App.

## Implementation requirements

Separate run/debug configuration from application and language profiles. Named run/debug launch/attach/build/test/benchmark/profile/custom/compound/provider-defined types; description/root/project/provider/target/toolchain/build config/argv/cwd/env/secure secret refs/before tasks/adapter/platform overrides/console/browser/profile/dependencies. CRUD/duplicate/rename/delete/reorder/favourite/default/import supported, private vs shareable config with precedence and migration, no secrets persisted shared. Provider suggestions (Cargo binaries, .NET startup, Python module, Java main, Node scripts, CMake executable) without unauthorised evaluation. Validate at edit and execution boundary, invocation preview; persistent selected config and multiple variants same target. Toolbar active project/target, selector, Run (no debugger), Debug, Stop, Rerun, edit configs, status/session chooser, accessible shortcuts/icons/tooltips; meaningful disabled no workspace/target/tool/permission/capability/limit/invalid config. Compound ordered dependencies, parallel independent components, explicit readiness, cancel owned children, visible partial failure. Shared task/debug lifecycle, never direct commands in frontend. Integrate multiple debug sessions in 019.

## Acceptance and tests

Persist/restart multiple profiles, private override and malformed settings, invalid/untrusted refusal, distinct Run vs Debug, stop/rerun correct session, .NET API + TS frontend compound with failure/cancel, cross-language switching and secret redaction; toolbar and command parity.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.

## Amendment 2026-12-09

The toolchain field of a run or debug configuration refers to a requirement or an installation of the shared toolchain service, never to a raw path taken from a shared file. The invocation preview shows the resolved installation and environment.
