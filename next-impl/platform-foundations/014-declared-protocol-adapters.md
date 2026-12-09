# PF-014: Declared protocol adapters (gated on the owner's decision)

**Task identifier:** PF-014. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** M (estimate). **Audit recommendations:** R-11. **Decisions:** ADR 0055 (proposed); owner decision 4.

**Status:** proposed. Not started. Requires the owner's approval of the Phase 3A plan and of the ADRs named above before any work begins.

## Objective and rationale

Let a manifest declare how to start a language server or debug adapter that the user has installed, speaking the protocols Sorite already implements. This opens third-party languages and debuggers without choosing an executable extension runtime: the extension contributes data, and the process is one Sorite already knows how to supervise and distrust. **This package runs only if the owner approves decision 4.** Without approval, delete it and continue.

## Prerequisites

- Owner decision 4 approved.
- PF-011 and PF-013 complete; Phase 3 013E complete.

## Scope and affected components

- `crates/ide-language-api` and `ide-languages` registry (after 013D), `crates/ide-debug`, `crates/ide-process`, `crates/ide-toolchains` (discovery of the executable), `crates/ide-extensions/src/manifest.rs`.
- Docs: extension-platform.md, languages.md, security-model.md, the language compatibility matrix.

## Architectural changes

- A Tier 1 contribution: language id and file patterns, the executable name to find (never a path inside the workspace or the extension package), arguments, initialisation options as data, and the same for a debug adapter with its launch schema.
- The contribution registers a provider through the same registry and header as first-party providers, with `Origin::Extension` and the supervised-service policy from PF-011.
- The server is an untrusted process exactly as first-party servers are: bounded transports (ADR 0013), no client-side execution of server-named commands outside the allowlist, results validated.

## Implementation requirements

- Resolve the executable through toolchain discovery on the user's PATH or a user setting; show the resolved path in the consent prompt; never run a binary shipped inside an extension or found in the workspace.
- Starting the process requires the root's execution permission and the extension's `process.languageServer` or `process.debugAdapter` permission.
- Arguments and options are data with bounded size; no shell, no interpolation beyond a fixed set of documented variables.
- Label results as coming from a third-party server in status and diagnostics.
- A reference extension in the test corpus uses the fake language server and fake debug adapter.

## Migration and compatibility

- First-party languages are unchanged and continue to take precedence for their language ids; an extension cannot replace a built-in provider.
- The compatibility matrix gains a row type for declared adapters, marked unverified by Sorite.

## Security and performance requirements

- This is process fault isolation, not a sandbox: the server runs with the user's privileges, as every language server does today. The consent text says so.
- Crash loops, memory and output are bounded by the policy; idle servers stop.
- No start at session creation: activation is by language or debug request only.
- Per-service memory is reported under the language services layer.

## Required tests and benchmarks

- Integration tests with the fake server and adapter: discovery, consent, start, crash, restart cap, idle stop, deactivation.
- Negative: executable inside the workspace or package, missing permission, untrusted root, oversized options.
- Hostile server suite reused from the first-party tests.

## Acceptance criteria

- A declared language server and debug adapter work end to end under test with no first-party code specific to them.
- All negative cases are refused with typed diagnostics.
- Documentation states the trust model plainly.

## Explicit non-goals

- No bundled binaries, no downloads, no executable extension logic.
- No middleware over protocol messages.
- No claim of support for any particular third-party server.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: extensions-and-theming, language-intelligence, security, integration-testing.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-014 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(014): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
