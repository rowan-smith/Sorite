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

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted). Run and debug services use the supervised-service policy and carry an execution target (PF-011). AI control of the debugger stays excluded.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: the run and debug configuration dialog (U15) and the toolbar run controls (U5).** A modal editor with the configuration list on the left (create, duplicate, delete) and, on the right, name, project or target, environment variables, arguments, working directory, runtime or SDK, executable or entry point, terminal or console, and tasks before and after launch. Fields are provided per configuration type by language modules and the execution infrastructure; nothing ecosystem-specific in the shared shell. Validation with actionable errors before execution. Shared, local and secret parts are stored separately. This package replaces the interim run selector of UI-005: selector, Run, Debug, contextual Stop and Restart, and Edit configurations.
