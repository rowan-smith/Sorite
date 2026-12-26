# DS-007 — The `sorite.docker` package, provider crate and local connections

**Task identifier:** DS-007. **Queue:** Docker services extension, Stage B. **Priority:** P2.

## Objective

Create the Docker package and its provider crate under the hosting rules of ADR 0069, resolve the Docker CLI through the toolchain service, and support local connections: Unix socket, Windows named pipe, Docker Desktop and contexts that resolve to those.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-006 approved.
- ADR 0069 decided (if option B was chosen, this package waits for the runtime).

## Existing implementation to inspect or reuse

- `extensions/*` bundled manifests; `ide-toolchains` probes as data (013A)
- ADR 0042 crate layout and composition by feature

## Functional requirements

- `extensions/docker/extension.toml` (format 4): kinds, actions, connection kinds, settings, icons, activation `onView:services`, `onWorkspaceContains:compose.yaml` and the other Compose names, `onCommand`.
- Provider crate (working name `ide-svc-docker`) depending only on contract crates and `ide-process`; dependency test.
- Toolchain probe for `docker` and `docker compose`; minimum supported CLI and engine versions recorded; older ones reported as unsupported.
- Connection kinds: socket (`DOCKER_HOST=unix://…`), named pipe (`npipe://…`), Docker Desktop (detected), context (`docker context ls --format json`, only contexts resolving to local endpoints).
- Every call passes the connection explicitly (`--host` or `--context`), never the ambient default.
- Fake Docker CLI for the fast tier on every platform.

## Architectural and integration requirements

- Bundled and labelled "built in until the extension runtime exists" (ADR 0069).
- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- Inactive: no process, thread or connection; activation cost measured.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- The `DOCKER_HOST`, `DOCKER_CONTEXT` and `DOCKER_CONFIG` of the IDE's own environment are not inherited silently; the connection decides.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- SSH, TCP with TLS and engines inside WSL without Docker Desktop (DS-019).

## Required automated and manual tests

- Lifecycle tests: activation events, idle release, disable removes contributions, revocation cancels.
- Fake CLI tests for each connection kind; real engine on Linux in the extended tier.

## Measurable acceptance criteria

- With the extension disabled, start-up and idle memory equal the DS-001 baseline within noise.
- The dependency test fails if the crate depends on `ide-core`.

## Required documentation and ADR updates

- Guide: Docker (connections); extensions docs (bundled list).

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-007 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(007): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- If the owner has approved a suitable extension runtime before this package starts, build the provider on that runtime instead of compiling it in (ADR 0069 amendment).
- ADR 0069 hosting is interim and not containment: documentation and the extensions view must not claim containment, install or uninstall.
- The CLI, Compose and Buildx plugins are resolved by the toolchain service; `DOCKER_*` variables and CLI configuration cannot redirect a call; each call names its endpoint.
- Deliver manifest `[[contributes.services]]` here if Stage A ran before P4-035.
- Dockerfile grammar and language server go through the normal dependency, licence and security review (DS-014).

## Amendment 2026-12-25: found at checkpoint A (DS-006, /docs/docs/roadmap/docker-services-validation.md#ds-006)

- A service's program gets a clean environment, but the CLI still reads its own configuration under the person's home: plugins in `cli-plugins`, the current context, proxies and credential stores. Give each call a configuration folder of Sorite's own, or show with a test that nothing in the person's folder can change what an allowed call reaches or runs. Compose and Buildx are named by the toolchain service and never searched for by the CLI.
- The program is passed only its own folder on `PATH`. If the CLI needs another program (a credential helper, for example), declare it so that the toolchain service finds it; do not pass the launch `PATH` on.

## Amendment 2026-12-26: owner decision at DS-006 (/docs/docs/roadmap/docker-services-validation.md#ds-006-owner)

- The provider is compiled in, although a runtime direction now exists (ADR 0116); the first bullet of the amendment of 2026-12-11 does not apply.
- Address here: configuration, contexts, plugin discovery and redirection of the program; which engine an address really is and a permission bound to it; credentials and environment kept apart.
- **One limit for started programs over all connections**, before real work is enabled (today 32 calls of 4 programs each).
- Use a real engine, and check the security limits independently of the provider's own tests.
- No contract for action inputs or tables here; each comes with its first real use.
