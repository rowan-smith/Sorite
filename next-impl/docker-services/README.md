# Docker services extension queue — Sorite

**Plan, D1 to D9 and ADRs 0067 to 0069 approved by the owner on 2026-12-11 with amendments (plan section "Owner decision"). This approves the plan and direction only: start each package only when its approved prerequisites are met, and never interrupt Phase 3 or the native frontend queue.** Prepared 2026-12-11 at the owner's request (proposal "Docker Services Extension"). Plan, gap assessment, placement and decisions: /docs/docs/roadmap/docker-services.md. Contracts: /docs/docs/architecture/platform/services.md and ADRs 0067, 0068 and 0069 (accepted with amendments). Evidence: /docs/docs/roadmap/docker-services-validation.md (created by DS-001).

## Who works it and when

- Inside Phase 4, as approved: Stage A (DS-001 to DS-006) immediately before P4-028 if the owner approves database tooling, otherwise after P4-035 and before P4-036; Stages B and C (DS-007 to DS-016) after P4-036; Stages D and E (DS-017 to DS-022) after P4-039 and before P4-040. DS-023 waits for the owner's runtime decision.
- The Phase 4 queue owner works Stage A (it changes `ide-core` and `ide-contracts`). Later stages change the Docker package and its provider crate; core changes they need go to the queue owner. Native views follow the native frontend ownership rules.
- **Within this directory, always take the lowest remaining numbered file.** Identifiers are DS-001 to DS-023, unique across queues.

## Standing rules

- **The Docker work never blocks the critical Phase 4 path.** While a DS checkpoint waits, Phase 4 packages that do not depend on it continue. A DS package whose prerequisite decision is open (P4-039 for 019, the ADR 0066 amendment for 018, a runtime for 023) keeps its file with a blocker note and the queue moves on. Packages not finished when Phase 4 reaches P4-040 move behind P4-043 with the owner's agreement.
- The owner's amendments of 2026-12-11 bind every package: effect-based permissions (an operation may need several classes; elevated containers need Execute), effective-endpoint validation, no redirection by environment, CLI configuration, plugins or workspace programs, bound and re-validated destructive confirmations, no engine access for third parties, no AI execution access, grants never bypass trust; honest cancellation (local process, daemon operation, rollback are different; uncertain outcomes reconciled); run configurations stop only what they created; revocation blocks, cancels and drops sensitive cache; Compose authoritative and cached against all inputs without unredacted secrets; shared credential store and Docker credential helpers only; global limits; measurements include subprocesses and attributable daemon overhead.
- Services stays generic and is shared with database tooling (P4-028, P4-029): no second connection manager, resource tree, stream mechanism or permission system.

- Docker-specific logic stays in the Docker package and its provider crate. The core, contracts and frontends gain only generic Services shapes.
- No executable extension runtime is selected or bypassed (ADR 0055); the provider runs as decided in ADR 0069.
- Engine access only through `ide-process` with structured arguments, on the connection's execution target; never a shell.
- Remote connection kinds wait for the owner's P4-039 decision. Development containers, Kubernetes and a web host are out of scope.
- New dependencies (a Dockerfile grammar, for example) are proposed with a licence, maintenance and size review and wait for approval.

## Checks

- `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them). Docs: `cd docs && npm ci && npm run build`.
- The fake Docker CLI runs in the fast tier on every platform; a real engine runs in the extended tier on Linux. Classify new targets in `tools/ci/test-tiers.toml`.
- Performance numbers are advisory and never a CI gate. Never fabricate a result.
- Commit as `ds(NNN): …`, deleting the completed file and its line below in the same commit. No merges to main, force pushes, tags, releases or signing.

## Order

- 001 — Reconcile the plan with the repository and record a baseline (`001-reconcile-baseline.md`)
- 002 — Services contracts: lazy resource trees, actions, filters and details (`002-services-view-contracts.md`)
- 003 — Services streams and metric series (`003-streams-metrics.md`)
- 004 — Service connections and service permission classes (`004-connections-permissions.md`)
- 005 — Provider terminals and provider run-configuration types (`005-execution-hooks.md`)
- 006 — Checkpoint A: Services foundations (`006-checkpoint-a.md`)
  - **Checkpoint: stop for owner review.**
- 007 — The `sorite.docker` package, provider crate and local connections (`007-docker-package-local.md`)
- 008 — Docker resource discovery and the live tree (`008-docker-inventory.md`)
- 009 — Container lifecycle, inspection, logs and terminals (`009-container-lifecycle-inspect-logs-terminal.md`)
- 010 — Checkpoint B: Docker management MVP (`010-checkpoint-b.md`)
  - **Checkpoint: stop for owner review.**
- 011 — Compose projects and services (`011-compose.md`)
- 012 — Images, builds and registries (`012-images-builds-registries.md`)
- 013 — Volumes and networks (`013-volumes-networks.md`)
- 014 — Dockerfile and Compose intelligence (`014-dockerfile-compose-intelligence.md`)
- 015 — Docker run configurations and container tasks (`015-run-task-integration.md`)
- 016 — Checkpoint C: Compose and development workflows (`016-checkpoint-c.md`)
  - **Checkpoint: stop for owner review.**
- 017 — Resource statistics (`017-statistics.md`)
- 018 — Port forwarding and container debugging (`018-ports-debugging.md`)
- 019 — Remote connections and multiple execution targets (`019-remote-connections.md`)
- 020 — Browser and cloud compatibility proof (`020-web-compatibility.md`)
- 021 — Validation: security, platforms, recovery and benchmarks (`021-validation-benchmarks.md`)
- 022 — Final checkpoint: Docker services extension (`022-checkpoint-final.md`)
  - **Checkpoint: stop for owner review.**
- 023 — Move the Docker provider to the approved extension runtime, conditional (`023-move-to-runtime.md`)

## Amendment 2026-12-11: extension management

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/extension-management.md; ADRs 0070 to 0072). `sorite.docker` is an ordinary bundled extension in the one Extensions view (format 5, category `services`, provenance-derived trust). It follows the disable contract of ADR 0072 as amended: once disabling begins, new work is rejected and late results of cancelled operations, streams or older activation generations are dropped; Sorite's own CLI processes, streams, samplers and sensitive caches are ended or released; shared Services infrastructure and persisted data stay; **user-owned containers, images, volumes, networks and daemons are never stopped or changed by disabling.** DS-007 builds on EM-002 and EM-008 where they exist, and otherwise records the gap for EM-008 to close. Services stays a core subsystem; no second extension manager.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). AG-016 (agent orchestration of Docker Services) depends on DS-016. Until AG-016 is accepted, "AI execution off unless approved" holds for every DS operation. When it lands, an agent may start, stop or restart only services created by its own approved configuration and only where the ADR 0068 service operation permissions are also granted; shared or pre-existing person's resources are never stopped or removed. No DS package changes order or scope.
