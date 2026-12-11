# UI-006 — Notification service, notification centre and shared progress

**Task identifier:** UI-006. **Queue:** unified UI integration. **Priority:** P1.

## Objective

One notification service for every subsystem, a notification centre on the right activity bar, selective transient notifications and shared progress reporting.

## Relevant architectural context

Unified UI U13. The core already keeps a bounded `notices` output channel (level, time, text) and output channels with invalidations (PF-011); the native application announces notices as live regions (NF-005). There is no notion yet of actions, unread state, deduplication or progress.

## Dependencies and prerequisites

UI-004.

## Existing implementation to inspect or reuse

crates/ide-core/src/output.rs (`NOTICES`), invalidations (ADR 0052); `ide_workbench::model::{output, status}`; the capability-contract rules of Phase 3A for a notification source contract.

## Functional requirements

- A notification: level (information, success, warning, error), source, title, text, time, optional actions (registered commands with arguments), optional target (file location or tool window), optional progress (determinate or not, cancellable through the operation's own cancellation).
- The service is requested from the Phase 3 owner as a core subsystem or an extension of the notices channel (ADR 0054, invalidations, bounded, typed); the model in `ide-workbench` holds unread state, grouping and the view.
- Sources wired from what exists: tasks and builds, version-control operations, language services (start, crash, restart), toolchains, extensions, file operations, local history, AI runs. Later subsystems (indexing, database) register when they arrive.
- Notification centre: right tool window listing notifications newest first with level icon, time, actions, dismiss and dismiss all; unread badge on the activity-bar entry; activating a notification navigates to its target.
- Transient notifications only for results the user is waiting on and for errors; routine background activity goes to the centre and the status-bar progress, never over the editor. A user setting chooses which levels may appear transiently.
- Repeats are deduplicated with a count; history is bounded with a stated limit; nothing persists secrets or unredacted tool output (the redaction rules of PF-012 apply).
- Status-bar contextual progress shows the running operations and opens the centre.

## Architectural and integration requirements

- Notification actions run registered commands under the caller's restrictions; an extension-provided notification is attributed to its extension and cannot imitate first-party trust or approval chrome.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- High-frequency sources are batched; the centre is virtualised; a closed centre costs nothing per notification beyond the bounded store.
- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Notification text from tools and providers is untrusted: size-bounded, shaped as plain text, redacted.
- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No operating-system notifications in this package.
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Service tests: bounds, deduplication, ordering, progress lifecycle, cancellation, redaction.
- Model and kittest: unread badge, dismiss, dismiss all, action invocation, navigation, keyboard-only use, live-region announcement.
- A flood test: ten thousand notifications from one source keep typing responsive and stay within the bound.

## Measurable acceptance criteria

- Every long operation the inventory lists reports progress and its outcome through the service.
- No transient notification appears for routine background work in the test workloads.

## Required documentation and ADR updates

- architecture page for notifications; guide; the contract documented with the platform contracts.

## Known risks and limitations

- The core part is the Phase 3 owner's: agree the shape first; until it lands, the model adapts the existing notices channel and says what is missing.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: platform-contracts, rust-engineering, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-006 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(006): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
