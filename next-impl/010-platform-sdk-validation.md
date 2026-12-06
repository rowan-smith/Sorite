# 010 — Real platform and .NET SDK validation (P1)

Phase 2 ledger: extended CI passed real Rust/C#/Python workflows on Linux, macOS/Windows used fake tools/headless tests. A first dotnet build under SDK 11.0.100 failed once (restore lines only; direct invocation worked); SDK 10 passes. Latest extended pass used SDK 10, not a fix for SDK 11.

- Reproduce SDK 11 on a suitable runner if available. Pin explicit test matrix (SDK 10 and SDK 11 where supported), preserve existing fixture and diagnostic evidence. Compare supervised vs direct invocation with identical cwd/args/environment/stdin/process group, capture exit code/stdout/stderr safely; investigate restore, SDK selection and first-run cache. Do not print secrets, weaken tests or silently pin away the failure. If unavailable, record blocker and actionable reproduction instructions.
- Add opt-in/manual real-tool smoke on Windows/macOS for supported rust-analyzer/LLDB, C# LSP/netcoredbg, Pyright/debugpy where packages exist; validate path mapping, process termination, save safety and platform-specific behavior. Use pinned/verified sources, no secrets, bounded jobs. Do not make unavailable third-party tooling a silent pass or mandatory every-push burden.
- Validate actual desktop launch and basic editing/IME/font/accessibility on supported OSs where feasible; distinguish headless egui from native GUI. Prioritize data correctness, keep broader UI polish in Phase 3.
- Hosted AI adapters: fixture tests are appropriate in CI; document opt-in manual smoke with user-owned credentials, no automatic live calls.

Acceptance: actual run results with versions and platform, SDK 11 root cause/fix or explicit unresolved blocker, CI selection classification. No unsupported platform claim or fabricated successful run.
