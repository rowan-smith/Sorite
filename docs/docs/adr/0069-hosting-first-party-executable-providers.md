# 0069: Hosting a first-party executable provider before a runtime exists

- Status: Accepted by the owner on 2026-12-11 with the amendments below (option A, interim). It selects no runtime. Before: Proposed (2026-12-11).
- Date: 2026-12-11
- Builds on [0005](./0005-extension-execution-model.md), [0042](./0042-ecosystem-language-crates.md) (ecosystem crates), [0055](./0055-extension-platform.md) (tiers) and [0068](./0068-service-connections-and-privileged-service-permissions.md); plan: [Docker services extension](../roadmap/docker-services.md)

## Context

The proposal makes `sorite.docker` a first-party extension whose Docker integration is Tier 2 (executable logic), and forbids selecting or bypassing the runtime without approval. No Tier 2 runtime exists: ADR 0055 leaves it to P4-036. Today the only way first-party logic serves a contract is a provider compiled into Sorite and bound by a manifest's `[[contributes.capabilities]]`, as every bundled language extension does (ADR 0042). Such a provider can be disabled and unloaded but not installed or uninstalled as a package.

## Options

| Option | What happens | For | Against |
|---|---|---|---|
| **A. Interim compiled-in provider** (recommended) | `sorite.docker` ships as a bundled extension: manifest with Tier 0 data and Tier 1 adapter declarations, plus a provider crate compiled in and bound to `sorite.services.resources` | Delivers on the planned schedule; uses an existing, accepted mechanism; no runtime chosen | Not installable or uninstallable until moved; first-party trust instead of containment |
| B. Wait for the runtime | Stages B and C start after the owner approves a runtime | The reference implementation is a true Tier 2 extension from the start | Docker waits for an open-ended decision |
| C. Docker as the P4-036 prototype | The runtime prototype is built around the Docker provider | Strong evidence for the runtime choice | Couples a product feature to an experiment; pressures the runtime decision |

## Decision (proposed): option A, with rules

1. **Contract-only boundary.** The provider crate (working name `ide-svc-docker`) may depend on `ide-contracts`, `ide-process` and serialisation crates only, never on `ide-core`, a frontend crate or another provider. A dependency test enforces it. It reaches the host only through the `ServiceProvider` trait and the context the core hands it.
2. **Same lifecycle as an extension.** It is registered from the bundled manifest, activates only on declared events, deactivates on idle, disable, revocation or loss of trust, and releases every process and cache when inactive. Disabling the extension removes all its contributions.
3. **Same permissions as an extension.** It holds the grants of ADR 0068 against its installation identity; being first party grants nothing implicitly.
4. **Labelled honestly.** The extensions view and the documentation say "bundled, built in until the extension runtime exists". Acceptance criterion R14 ("installed, enabled, disabled and unloaded through the standard lifecycle") is recorded as met for enable, disable and unload, and **not met for install and uninstall** until the move.
5. **Moved when a runtime is approved.** Package DS-023 moves the provider to the approved runtime without changing the contract. If the owner approves no runtime, the interim status is reviewed at Phase 4's final acceptance.
6. **Useful to P4-036.** The Services contract and a reduced Docker provider are offered to P4-036 as one of its measured workloads (streams, events, cancellation), without making Docker depend on the outcome.
7. **No precedent for third parties.** Compiled-in providers remain first party only; this record grants nothing to third-party code.

## Consequences

- Docker can ship in Phase 4 without a runtime decision.
- Until the move, the "reference implementation" proves the contracts, permissions, lifecycle and isolation from the core, but not packaging or containment.
- One more crate (justified by ADR 0042's rule that ecosystem logic stays out of shared crates).

## Validation

DS-007 adds the dependency test and lifecycle tests (activation, idle release, disable removes contributions, revocation cancels); DS-022 records which acceptance criteria are met; DS-023 closes the interim status.

## Owner decision (2026-12-11)

The owner approved the Docker services plan, decisions D1 to D9 and this record on 2026-12-11, subject to amendments. This is approval of the plan and the architectural direction only: implementation waits for the approved prerequisites (see the [plan](../roadmap/docker-services.md#owner-decision-2026-12-11)). No executable extension runtime is selected or approved by it. The amendments that bind this record:

- **Interim hosting, not containment.** This arrangement hosts a first-party provider; it is not a security containment mechanism and must never be described as one.
- **Boundary and supervision stay.** The contract-only dependency boundary and supervised execution through `ide-process` are kept.
- **Brokered execution interface.** The provider asks the host to run engine commands through a narrow, typed execution interface (connection, operation, argument list), so that it can move to a brokered runtime without ever being granted arbitrary process or engine access.
- **DS-023 stays explicit.** Full install and uninstall through the extension lifecycle, and runtime containment, are not claimed until demonstrated.
- **Prefer an approved runtime.** If the owner approves a suitable runtime before DS-007 starts, the provider is built on it rather than built in first and moved later.
