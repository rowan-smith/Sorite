# PF-014: Declared protocol adapters for user-installed language servers and debug adapters

**Task identifier:** PF-014. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** M (estimate). **Audit recommendations:** R-11. **Decisions:** ADR 0055 (direction approved); Tier 1 adapters approved by the owner 2026-12-10.

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Let a manifest declare how to start a language server or debug adapter that the user has installed, speaking the protocols Sorite already implements. This opens third-party languages and debuggers without choosing an executable extension runtime: the extension contributes data, and the process is one Sorite already knows how to supervise and distrust. The owner approved Tier 1 adapters on 2026-12-10 with the rules below.

## Prerequisites

- PF-011 and PF-013 complete; Phase 3 013E complete (ADR 0055 formally accepted there).

## Scope and affected components

- `crates/ide-language-api` and `ide-languages` registry (after 013D), `crates/ide-debug`, `crates/ide-process`, `crates/ide-toolchains` (discovery of the executable), `crates/ide-extensions/src/manifest.rs`.
- Docs: extension-platform.md, languages.md, security-model.md, the language compatibility matrix.

## Architectural changes

- A Tier 1 contribution: language id and file patterns, the executable name to find (never a path inside the workspace or the extension package), arguments, initialisation options as data, and the same for a debug adapter with its launch schema.
- The contribution registers a provider through the same registry and header as first-party providers, with `Origin::Extension` and the supervised-service policy from PF-011.
- The server is an untrusted process exactly as first-party servers are: bounded transports (ADR 0013), no client-side execution of server-named commands outside the allowlist, results validated.

## Implementation requirements

- Resolve the executable **only through the trusted toolchain service** (`ide-toolchains`, with the user's overrides). The manifest gives a tool name, never a path. A binary shipped in the package or found in the workspace is never run.
- Arguments are a **structured list** of bounded size. No shell, no command string, no interpolation beyond a fixed documented set of variables; initialisation options are data.
- Starting requires **explicit consent and workspace trust**: the root's execution permission and the extension's `process.languageServer` or `process.debugAdapter` permission, granted against its installation identity.
- The consent prompt is native and **discloses actual privileges**: the resolved executable path, its arguments, and that the program runs with the user's full privileges and is not sandboxed.
- **Reauthorisation on material change**: consent records the resolved path and content identity of the executable (digest, or size and modification stamp where hashing is too costly; record which), the launch configuration and the permissions. A change to any of them, including the tool resolving to a different executable, invalidates consent before the next start.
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
- Negative: executable inside the workspace or package, a path in the manifest, shell metacharacters in arguments (passed literally, never interpreted), missing permission, untrusted root, oversized options.
- Reauthorisation: executable replaced, tool resolving elsewhere, arguments changed, permission added; each blocks the start until the user consents again.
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
