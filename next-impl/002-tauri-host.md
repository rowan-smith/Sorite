# 002 — Minimal Tauri 2 + React host
Depends: 001. Skills: rust-engineering, security, performance.
Existing: ide-core::Ide (single-owner &mut API, IdeOptions::waker, poll/next_wakeup), metrics::process_tree_memory.
Implement: apps/desktop-web (Vite + React + strict TypeScript) and apps/desktop-web/src-tauri as a separate Cargo workspace excluded from the root (WebKitGTK system libraries must not become a requirement of the existing CI jobs). One session-owner thread holding Ide, bounded command channel, replies per request, events with session generation. Window, minimal workbench, workspace from argv, shutdown that calls Ide::shutdown. Narrow capabilities (app commands only, no plugins), CSP. --perf-startup and --perf-idle-memory equivalents counting WebView processes.
Tests: owner-thread command round trip and overload; capability file contains no plugin permissions; production build.
