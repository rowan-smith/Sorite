# NF-021 — Preview host and Markdown preview

**Task identifier:** NF-021. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Build the on-demand WebView as a product component with the boundaries ADR 0044 section 5 defines, and deliver Markdown preview on it.

## Relevant architectural context

Measured on Linux: an in-process WebKitGTK keeps 93 MiB after closing; an isolated host returns everything, at about 170 ms more per open. Windows and macOS were not measured. A separate preview window on Wayland is an accepted fallback; integrated previews are preferred.

## Dependencies and prerequisites

NF-018.

## Existing implementation to inspect or reuse

`experiments/native-frontend/webview-lab` (in-process and host modes, checkpoints, sandbox); apps/desktop-web/vendor/wry (pinned patch, `EngineOptions`), sandbox.rs preflight, content policy; MarkdownPreview.tsx, markdownPreviewModel.ts; `ide-core` markdown_preview; Stage C ledger C4 and C5.

## Functional requirements

- A `PreviewHost` interface with the arrangements of ADR 0044: isolated host process with embedded window (X11), isolated host with integrated embedding where supported else a separate window beside the workbench (Wayland), in-process control or isolated host by measurement (Windows, macOS).
- Lifecycle: create on first show, end on close or after a hidden timeout, never warm; crash and hang detection with reload.
- The typed, versioned, bounded channel: content in; scroll position, link activation and size out; size and rate limits; the host is ended on violation.
- Scheme handler served by the core: read-only, inside the document's folder, subject to workspace trust; strict content policy; navigation refused except to served content.
- Sandbox verified before content loads; refusal with an explanation when it cannot be established.
- Markdown preview with scroll synchronisation and link handling as today.
- Focus and keyboard hand-over between workbench and preview; a preview is not focusable while a confirmation is open.
- Measure reclamation over 1, 20 and 100 cycles on every platform; choose the arrangement per platform from it.

## Architectural and integration requirements

- Keep the four terms of ADR 0044 apart in code and documentation: in-process control, browser subprocess, isolated host, enforceable sandbox.
- WebKitGTK is never loaded into the main process on Linux.

## Performance and resource requirements

- Memory returns to within 15 MiB of the earlier level 30 s after closing, on each platform; open time recorded.
- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Page content runs only in a sandboxed browser subprocess.
- No core access beyond the channel; fuzz the channel.
- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Channel fuzzing and limit tests.
- Sandbox tests as the WebView build has (including an unprivileged run).
- Reclamation cycles in the workload matrix on three systems.
- Port markdownPreviewModel.ts cases.

## Measurable acceptance criteria

- Markdown preview parity.
- A per-platform arrangement recorded with its measurements and its security properties; anything unmeasured is pending verification.

## Required documentation and ADR updates

- Architecture page: preview host, with the four-term table.
- Security page updated.
- ADR (next free number, proposed) for the per-platform arrangement.
- Ledger section for NF-021.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Embedding across processes on Wayland and macOS; focus hand-over everywhere.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, rust-engineering, security, cross-platform-testing, fuzz-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-021 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(021): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Shared contracts are defined by Phase 3A and built by the Phase 3 queue owner; this package consumes them and defines none. One security model with /docs/docs/architecture/platform/security-model.md (custom content and preview surfaces): an in-process WebView control, a browser subprocess, an isolated preview host and an enforceable sandbox are different things, and each surface states which it is. Untrusted executable extension content must have an enforceable boundary on every platform. Containment is never weakened to accommodate an embedding limitation: a separate window is an acceptable presentation fallback, and where containment cannot be enforced the feature is unavailable on that platform. Contributions rendered here come from the presentation registry and manifest format 4 (PF-010, PF-013); grants attach to the installation identity.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-003. **Place: preview as an editor-workspace tab or split (U8).** The native frame around web content (header, toolbar, loading, error and unavailable states) uses tokens and shared components; web content receives the theme tokens as data so previews follow light and dark.

## Amendment 2026-12-11: Markdown preview as a bundled extension

Owner decision with ADR 0073 (/docs/docs/roadmap/extension-management.md#amendment-after-nf-013). Markdown preview is a bundled extension, **enabled by default**, listed in the Extensions view and following the disable contract of ADR 0072: disabling it closes its previews, ends its preview host process if it owns it exclusively, drops its caches and leaves Markdown editing (a core supporting language) unaffected. The manifest and the binding are added with EM-002 and EM-008 where they exist; otherwise this package records the gap for them.
