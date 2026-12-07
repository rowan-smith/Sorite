# 004K — Final feasibility hardening
Depends: 004A–004J, ADR 0028 (accepted: Tauri 2 + Wry, Servo deferred). Skills: performance, security, accessibility.
Owner request 2026-12-07, before any of 005–014:
1. Memory retained after repeated large-document open/close: per process, allocator retention vs live allocations, 20/100/500 cycles, plateau or growth.
2. WebKitGTK sandbox enabled before renderer initialisation; verify OS-level isolation; rerun all security and compatibility tests.
3. Idle CPU breakdown: caret blink, animation scheduling, timers, syntax updates, rendering.
4. Startup breakdown: bare Wry window, React-only workbench, CodeMirror workbench, full candidate.
5. Reproducible native benchmark instructions for Windows, macOS and GPU Linux (instructions only; no invented numbers).
6. Real IME composition, accessibility, screen reader and native keyboard behaviour.
7. Renderer configuration that does not disable DMA-BUF globally where it works.
8. Keep the transport-independent frontend and sorite-session-host; keep the Tauri 3 host as reference; no Servo maintenance; keep egui.
No weakened security for performance; targets advisory. Document results, limitations and proposed changes. STOP for architectural review afterwards.
