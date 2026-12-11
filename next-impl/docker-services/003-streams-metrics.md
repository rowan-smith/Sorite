# DS-003 — Services streams and metric series

**Task identifier:** DS-003. **Queue:** Docker services extension, Stage A. **Priority:** P2.

## Objective

Add bounded line streams and metric series to the Services contract, reusing output channels, with backpressure, viewer-tied lifetimes and cancellation.

## Relevant architectural context

Plan and gap assessment: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md, ADR 0067, ADR 0068, ADR 0069 (accepted with amendments on 2026-12-11; the amendments bind this package). Owner proposal of 2026-12-11 (requirement ids R2 to R15 in the plan).

## Dependencies and prerequisites

- DS-002.

## Existing implementation to inspect or reuse

- `ide_core::output` (PF-011) channels and bounds
- Notifications (UI-006) for long operations

## Functional requirements

- Streams as output channels `services/<connection>/<stream>`; opened by a shown view or a follow action; closed when the last viewer leaves (bounded tail kept for logs).
- Backpressure: the provider sink drops oldest lines and marks the gap; never unbounded buffering.
- Metric rings of 120 samples, 32 series per connection; sampling only while shown, stopped within one interval of hiding.
- Native log view (follow, pause, search, timestamps, copy) and a small chart component built from shared tokens.

## Architectural and integration requirements

- Streams and samplers are owned by the Services subsystem and cancelled through `CancelToken`.
- Nothing Docker-specific in `ide-core`, `ide-contracts` or a frontend crate; Docker logic lives in the Docker package and its provider crate.
- Unified UI rules apply (/docs/docs/roadmap/unified-ui.md#rules): shared shell, tokens and components, one command path, real state only, shared progress and notifications.

## Performance and resource requirements

- A stream producing 50,000 lines per second keeps memory within channel bounds.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job, stream and output buffer has a stated bound and overload behaviour.
- Nothing runs, connects or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Stream lines pass through redaction before storage.
- Workspace trust and connection grants are enforced in the Rust host (ADR 0068 as approved), never in a frontend.
- Processes start only through `ide-process` with a structured argument list; no shell, no interpolation.
- Untrusted input (engine and CLI output, workspace files, provider replies) is size-, depth- and time-bounded.
- No secret reaches logs, notifications, diagnostics, previews, AI context or shared files.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Required automated and manual tests

- Flood, slow reader, viewer closes mid-stream, cancellation and revocation tests with the synthetic provider.

## Measurable acceptance criteria

- Hidden views run no sampler (test asserts zero sampler calls); a flood stays within 512 KiB per channel.

## Required documentation and ADR updates

- Services spec; output channel docs.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the plan. Load only the skills named here: platform-contracts, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for DS-003 to the ledger /docs/docs/roadmap/docker-services-validation.md: changed files, decisions, requirement-to-evidence trace (R-ids of the plan), measurements with environment, limitations and unverified behaviour.
- Commit as `ds(003): …` and delete this file and its line in the README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: owner approval

The owner approved the plan and ADRs 0067 to 0069 with amendments (/docs/docs/roadmap/docker-services.md#owner-decision-2026-12-11). In this package:

- Streams and samples are treated as potentially sensitive: known secrets masked, cached data dropped on revocation, and the documentation states that redaction of known secrets is not a guarantee about arbitrary output.
