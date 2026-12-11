# 038 — Distribution, branded splash and first launch

Priority: P1/P2. Depends: 001, 018, 035, 036, 037.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 038 and global invariants. Skills: release-engineering,security,cross-platform-testing,performance. Inspect starting points (not exhaustive): apps/desktop-web src-tauri/app.rs and packaging; docs getting-started/downloads; ADR 0029; CI.

## Implementation requirements

Sorite branded splash/logo/version/channel/high-DPI/theme, actual startup stages only, disable option, transition to welcome/restored workspace, skip if ready, no artificial delay or eager services; measure first visible frame and usable interaction separately. First launch setup/toolchain detection/guidance and config migration. Proposed 0.1.0-alpha.1 subject to owner decision; Windows/Linux/macOS installable preview artifacts, architecture labels, SHA-256, third-party notices, licensing, reproducible instructions, release notes/limitations/install-uninstall, downloadable release artifacts. ADR 0029 separately gates installers, signing/notarisation and public releases: prepare packaging plan and nonpublishing build evidence, obtain explicit owner decision before installer/signing/release actions; never publish/tag automatically. WebView default; keep fallback buildable. Verify redistribution for tools, grammar/schema; no silent installation. P2 update notifications, channels, settings import, explicit opt-in crash reporting, no auto update/telemetry default.

## Acceptance and tests

Splash skip/disable/startup restore/CLI precedence, no eager services, DPI/native launch, packaging smoke on actual supported OS and checksum/license validation when approved; unsigned/unverified status honest. Do not delete package on unresolved mandatory approval.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-09

First-launch toolchain detection and guidance use the shared toolchain service and its consent rules: nothing is downloaded without approval. Whether any third-party tool is bundled inside Sorite's own archives is decided per tool from the 013C licence review and needs the owner's approval. Stripped binaries, installer architecture and the production distribution strategy are assessed in Phase 4H (P4H-012, P4H-015); keep this package to preview archives and the non-publishing packaging plan.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: splash and first launch carry the Sorite mark and "Intelligence by design" on the tokens (U3).** First-launch choices are real settings shown later in the settings dialog.
