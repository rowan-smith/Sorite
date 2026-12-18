# 0029: Frontend roles after Phase 2.5H

- Status: Accepted 2026-12-09 by the owner, after reviewing the [Phase 2.5H report](../roadmap/phase-2-5h.md#h10--report-and-recommendation). Amended the same day: the WebView is also the production default.
- Date: 2026-12-09
- Superseded in part by [0044](./0044-native-workbench-and-editor.md) (owner, 2026-12-10): the rejection of another rendering framework migration, and the WebView as the place for new user-interface work once the Phase 3 parity freeze is reached. **Superseded 2026-12-17** ([below](#amendment-2026-12-17-native-default)): the native workbench is now the default desktop frontend and the WebView workbench is the browser and cloud version. **Previously in force:** the WebView workbench is the production default, buildable and available, until the owner explicitly approves the native default switch; the shared Rust core; no duplicate user-interface work. egui is no longer only a fallback: it is the initial toolkit of the native workbench. **Amended 2026-12-15** (owner, checkpoint C): both frontends are kept for good; after an approved switch the WebView workbench stays maintained, buildable, tested and available ([ADR 0044 amendment](./0044-native-workbench-and-editor.md#amendment-2026-12-15-both-frontends-are-kept)).
- Builds on [0027](./0027-webview-frontend-candidate.md) (WebView frontend) and [0028](./0028-rendering-runtime-independence.md) (Tauri 2 + Wry); amends the role of egui ([0002](./0002-ui-framework.md))

## Context

Tasks 005–013 brought the WebView workbench to functional parity with the egui app, and Phase 2.5H removed the costs that lived in Sorite's own code. The remaining gaps to the performance targets were all measured on a VM with software rendering. They are WebKit's fixed costs (about 233 MiB and 330 ms before any Sorite script runs) and painting, and only native hardware can show how large they really are. Keeping two full frontends feature-equal would double the cost of every UI change.

## Decision

| Question | Decision |
|---|---|
| WebView as the primary development frontend | **Approved** |
| WebView as the default experimental build | **Approved** |
| WebView as the default production frontend | **Approved** (2026-12-09, amending "pending native hardware benchmarks") |
| egui as a lightweight fallback | **Retained for now** |
| Developing every new UI feature twice | **Rejected** |
| Shared Rust core | **Retained** |
| Retiring egui immediately | **Rejected** |
| Another rendering framework migration | **Rejected** |

## Consequences

- **New UI work goes to the WebView frontend.** It lands in `apps/desktop-web`, over `sorite-session-host` and the shared core. It is not also built in egui.
- **The WebView workbench (`sorite-web`, `apps/desktop-web`) is the default frontend** in documentation, build instructions and any future distribution.
- **egui is kept as a working lightweight fallback, not a second product line.** It gets fixes, security updates and the changes the shared core needs. It keeps building and its tests keep passing. It may lack features added after this decision; that gap is accepted and documented, not closed by duplicate work.
- **Shared behaviour stays in Rust.** Text, undo, persistence, trust, AI approval, processes and language semantics remain in `ide-core` and the crates below it, so both frontends stay thin.
- **Experimental builds are WebView builds.** Development builds ([WebView development builds](../development/web-dev-builds.md)) are the WebView workbench. They stay unsigned and unpublished until distribution is approved separately.
- **Native hardware validation is still required.** The default was chosen before any physical-machine measurement. The [native-benchmark guide](../development/native-benchmarks.md) and the H09 builds remain the way to confirm it; the measured gaps on the VM (idle memory, warm start, tab switching) are known risks. Retiring egui, signing, installers and public releases each need a separate owner decision.
- **No other rendering framework migration.** This applies to new frameworks and engines, including Servo (already deferred in 0028) and a return to an immediate-mode UI as the primary frontend.

## Amendment 2026-12-17: native default {#amendment-2026-12-17-native-default}

The owner (Rowan, 2026-12-17 08:52Z, repeated 08:55Z, thread "Implement native frontend migration"):

> Remove any mandatory owner or hardware check until end of phase 5.
>
> Make native default, and webview as browser / cloud version

- The **native workbench** (`apps/desktop`) is the default desktop frontend: in documentation, build instructions and future distribution. This replaces "WebView as the default production frontend" above.
- The **WebView workbench** (`apps/desktop-web`) is kept, maintained, built and tested, with the role of the **browser and cloud version**. Until a browser deployment exists it ships as the WebView desktop build; the browser and cloud work is planned in NF-028 and P4-039.
- The switch was made before the physical-hardware, screen-reader and input-method checks, which move to [FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md) at the end of Phase 5. They are deferred, not waived.
- Development artifact names (`sorite-native-experimental-<target>`, `sorite-web-experimental-<target>`) and the internal `axiom` executable stay until the branding cleanup before the first public release (P2-6).

The owner's standing decision the same day (Rowan, 2026-12-17 08:56Z, recorded in full in [ADR 0098](./0098-verification-policy-and-frontend-roles.md)):

- **Native workbench:** Sorite's default desktop IDE and the primary local workbench.
- **WebView workbench:** the architectural foundation for the future browser-based and cloud-hosted IDE. That IDE will reuse the WebView frontend's components, adapted to a browser-compatible transport and remote workspace services. The existing WebView desktop host is **not** assumed to be cloud-ready, and authentication, workspace isolation, permissions and security boundaries are designed for it, not inherited.
- **Both frontends:** both stay maintained, buildable and tested over the same authoritative core and versioned contracts. Neither duplicates business logic or language intelligence.
- **Deferred checks:** owner-run, manual hardware and physical-machine checks are deferred, not waived. They gate no intermediate phase and are collected in the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and CI verification stay mandatory.
- **No release:** no public release is authorised.
