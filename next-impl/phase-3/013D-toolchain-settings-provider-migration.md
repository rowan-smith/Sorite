# 013D — Development-environment settings and migration of existing providers

**Task identifier:** 013D. **Phase:** Phase 3 (amendment). **Priority:** P0.

## Objective

Put one development-environment page in front of the user and move Rust, .NET, Python, Git and the debug adapters onto the shared toolchain service, removing their private discovery.

## Relevant architectural context

After 013A–013C the service exists but nothing uses it. Three real language slices and the Git provider each carry their own lookup and their own "not found on PATH" messages. Java, JS/TS and C/C++ (014–016) must start on the shared service.

## Dependencies and prerequisites

013A, 013B, 013C, 011 (docked views and commands).

## Existing implementation to inspect or reuse

ide-languages provider/{rust,dotnet,python}.rs discovery and adapter lookup; ide-core toolchains.rs and tasks.rs; ide-vcs git command discovery; session-host commands and wire types; apps/desktop-web settings and status bar; guides/setup-and-capabilities.md.

## Functional requirements

- A unified Development Environment view: per project and per ecosystem the required tools, the resolved installation, origin, version, architecture, health and the explanation; actions to select another installation, set an override, install, update, repair, remove and rediscover.
- Missing or incompatible tools appear as actionable notifications and in the Problems view with the same text and the same actions.
- Rust (cargo, rustc, rust-analyzer, lldb-dap), .NET (SDK, C# server and its own runtime, netcoredbg), Python (interpreters and environments, Pyright or its runtime, debugpy) and Git are resolved only through the service.
- Tasks, run and debug launches receive an explicit, previewable environment built from the resolved installations.
- Old settings that name executables are migrated to overrides.
- The egui fallback gets the shared-core behaviour and a plain list only (ADR 0029).

## Architectural and integration requirements

- Delete provider-private `PATH` searches; keep one implementation. A grep test in CI forbids new direct `PATH` reads outside `ide-toolchains` and ide-process.
- The UI is one data-driven view for all ecosystems; no per-language panels.
- Bridge commands are typed and bounded; install and removal are confirmed natively.

## Performance and resource requirements

- Opening a Rust-only workspace performs no .NET, Python or Node discovery.
- Compare warm startup and time to first diagnostics with the 010 checkpoint numbers and record the difference.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Overrides that point inside a workspace folder need that folder's execution permission and are stored user-locally, never in shareable settings.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new language support.
- No visual redesign (Phase 5 008 refines the page).

## Required automated and manual tests

- Existing real-tool suites for Rust, .NET and Python pass with `PATH` reduced to system directories.
- Vitest and in-page tests for the view, including keyboard use.
- Migration tests for old settings.
- Real-app script: missing tool, install from the local fixture, tool becomes healthy, language service starts without restart.

## Measurable acceptance criteria

- No `find_on_path` call remains outside the shared service and ide-process.
- The .NET 8 project and .NET 10 server fixture works end to end with real tools in the extended tier.
- A desktop-launched build on each OS runs the Rust fixture without terminal environment (recorded as CI-runner or physical evidence).

## Required documentation and ADR updates

- guides/setup-and-capabilities.md rewritten around the page.
- getting-started/prerequisites.md and troubleshooting.md.
- Limitations: remove the `PATH` caveats that no longer hold.
- Compatibility matrices: toolchain rows for Rust, .NET, Python.

## Known risks and limitations

- Behaviour change for users who relied on `PATH` order; precedence is documented and an override restores any choice.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-3.md. Load only the skills named here: language-intelligence, end-to-end-testing, accessibility-testing, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for 013D to the ledger /docs/docs/roadmap/phase-3-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase3(013D): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
