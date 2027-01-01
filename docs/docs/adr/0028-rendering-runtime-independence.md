# 0028: Rendering runtime independence; Wry as the WebView runtime, Servo deferred

- Status: Accepted 2026-12-07 (runtime selection only; the frontend migration itself remains governed by [0027](./0027-webview-frontend-candidate.md))
- Date: 2026-12-07

## Hardening decisions (2026-12-07, after 004K)

- **WebKitGTK sandbox:** carry the minimal reviewed Wry patch, pinned, until Wry or Tauri offers an option, and pursue that upstream. The sandbox is on by default on supported Linux systems. If it cannot start, the app fails with actionable diagnostics and never silently runs without it. Regression tests check real renderer isolation and repeat the functional tests as an unprivileged user. The network process and the X11 connection stay unisolated (documented limitation).
- **Allocator:** keep the default allocator. Do not cap glibc arenas or add unsafe allocator configuration on the strength of the large-document benchmark alone. Evaluate mimalloc once representative workbench, indexing and language-service workloads exist. Add open/close cycle tests with CodeMirror mounted.
- **Renderer:** keep automatic selection with explicit `gpu` and `software` overrides. Apply the policy before the WebView is created (with the same patch) so no unused renderer is initialised. Never disable DMA-BUF globally where it works. Improve GPU detection where a render node alone is not enough.

## Context

[0027](./0027-webview-frontend-candidate.md) proposed a WebView frontend (React and CodeMirror 6) over the Rust core, hosted by Tauri 2 with its default Wry runtime (WebKitGTK, WKWebView, WebView2). The owner asked whether the frontend can stay independent of the rendering runtime, and whether Tauri 3 or the Servo engine would be a better host. The extended feasibility tasks 004A–004J built and measured each option. Evidence: [Phase 2.5 feasibility](../roadmap/phase-2-5-feasibility.md#004j--extended-assessment-and-recommendation).

Measured facts that drive this decision:

- The same React/CodeMirror bundle, Tauri shell source and session host run unchanged on Tauri 2 + Wry, Tauri 3 (alpha) + Wry and Tauri 2 + Servo. Only the runtime selection in `main` differs.
- On WebKitGTK (both Tauri versions) every compatibility, real-input, CSP and capability check passed.
- On stock Servo through the only maintained integration (`tauri-runtime-servo` 0.1.0):
  - The app is blank under its CSP, because `tauri://` gets an opaque origin.
  - Storage is unavailable.
  - No real input reaches the page.
  - IPC replies larger than about 8 KiB never arrive.
  - The process crashes on exit.
  - The engine runs inside the privileged process.
  - The fixes exist only as a patch series on forks of Servo, Stylo and the CSP crate.
- No Servo runtime exists for Tauri 3.

## Decision

1. **The frontend is runtime-independent by construction.** Components use a typed `Host` client over a `Transport` interface. Only `src/bridge/tauri.ts` may import Tauri, and a test enforces this. The Rust session owner, document bridge and wire protocol live in `sorite-session-host`, which has no Tauri dependency. The shell (`app.rs`) is generic over `tauri::Runtime`. A future runtime or transport adds an adapter, not a fork of the frontend or the core.
2. **Wry (the system WebView) is the preferred runtime** for the WebView frontend, on **Tauri 2** until Tauri 3 is stable. Moving to Tauri 3 is a dependency upgrade, already shown to work (004B), to be done once 3.0 is stable and its underlying dependencies (Wry, Tao, the WebKit bindings) are at least as current as Tauri 2's. The Tauri 3 host was the migration reference; see the amendment.
3. **Servo is deferred and not a supported runtime.** No Servo host is shipped, built in CI, maintained or used for alpha builds. The experimental host was kept as a record until 2027-01-01; see the amendment. Re-evaluate when all of these hold, using the same 004D/004E/004H checks:
   - an integration supports the current Tauri and a current Servo release;
   - the app loads under its CSP from a custom scheme, with storage, using stock or upstreamed engine code;
   - real keyboard, pointer and IME input reach CodeMirror;
   - IPC replies are not size-limited;
   - the process exits cleanly;
   - no open advisories are pinned by the engine.
4. **This ADR does not approve migration.** Whether to replace egui at all is still governed by 0027. The owner asked for a final feasibility hardening task (004K) before 005–014, then an architectural review before the workbench migration. egui stays until the final frontend decision.

## Alternatives considered

| Option | Evidence | Why not (now) |
|---|---|---|
| A. Retain Tauri 2 + Wry | Passes every check run here; stable upstream; engine updated by the OS | **Chosen**, with the open items below |
| B. Tauri 3 + Wry | Runs unchanged (17/17 self-test, 36/36 compatibility); same performance as Tauri 2 | Alpha; pins an older wry/webkit2gtk than Tauri 2.13. Adopt when stable (part of the decision) |
| C. Servo for alpha builds | Blank under CSP; no input; IPC stalls over ~8 KiB | Not usable for editing; would ship without CSP |
| D. Servo optional, Wry fallback | Same blockers as C; doubles test matrix; 138 MiB binary, 21-minute build | Cost without a working benefit; in-process engine and open advisories |
| E. Defer Servo | — | **Chosen** for Servo, with re-evaluation criteria |
| F. Reconsider the web frontend | egui: ~130 ms startup, 103 MiB, zero idle CPU on the same VM | Remains open under 0027; this ADR only selects the runtime if the web frontend goes ahead |

## Consequences

- Positive: one bundle and one shell for all runtimes; no browser engine for Sorite to maintain; engine security updates come from the OS; capability and CSP enforcement verified.
- Negative: behaviour still differs across WebKitGTK, WKWebView and WebView2 (only WebKitGTK tested). On Linux, WebKitGTK's sandbox is currently off under Wry and should be enabled. The default WebKitGTK renderer was slow and idle-hungry on a GPU-less VM; DMA-BUF-off was much better, and real-hardware numbers are still missing. About 200 MiB stays held after repeated large-file open/close cycles; the cause is unknown.
- Servo's advantages (a Rust engine, a single process, faster startup on this VM) are not used. That is deliberate: being written in Rust is not a reason to select an engine.

## Validation

Tasks 004A–004J ([evidence](../roadmap/phase-2-5-feasibility.md#004a--bridge-correctness-fixes)). Before the frontend migration starts (005), the open items are:

- desktop hardware measurements: a Linux GPU, macOS and Windows;
- IME and screen-reader checks;
- enabling the WebKitGTK sandbox;
- explaining the memory retained after close.

## Amendment 2027-01-01: both experimental hosts removed

The owner decided to remove the Tauri 3 and the Servo host ([decision](../roadmap/phase-4h-validation.md#p4h-017-decided)). Both were never built by CI nor shipped, and their lockfiles held the last four dependency alerts of Sorite's own code.

**Nothing that is kept depends on them.** They used the product's shell, not the other way round: no product crate, test, CI job or tool built or started them. The browser and cloud work builds on `sorite-session-host` and the `Transport` interface, which stay, as does the shell that is generic over the runtime.

**What they showed stays valid and is kept here:**

- One frontend, one shell and one session host ran on three combinations; a host was about 30 lines that choose the runtime ([004B](../roadmap/phase-2-5-feasibility.md)).
- Going to Tauri 3 is an upgrade of a dependency. When its stable version is there, start from `src-tauri`.
- Servo failed on its content policy, on input and on large replies. The conditions for another look, in decision 3, are unchanged.

Their source is in the history: [the last commit that has them](https://github.com/rowan-smith/Sorite/tree/a26123e3/apps/desktop-web/hosts).
