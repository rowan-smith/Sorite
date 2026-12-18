---
name: platform-contracts
description: Add or change a contribution point, registry, capability, command, event, proposal or provider contract.
---
# platform contracts

- Read /docs/docs/architecture/platform/shared-contracts.md and interfaces.md, the ADRs they cite, and /docs/docs/roadmap/phase-3a.md. Check ADR status and read the owner clarifications at the end of each accepted ADR (0050 to 0054, 0058); 0055 to 0057 are approved in direction, formal acceptance at 013E. Inspect the current registries in the code; names in the specification are proposals unless marked Existing.
- Every contribution point has a typed registry in the core. First-party code registers through the same path as any other origin, with a native handler and no isolation overhead. Do not add a `match` on ids, a fixed list or a frontend-only registration.
- Give each entry: a qualified id, contract id and version, origin, access class and sensitivity, enablement, and a handler kind (native, declarative, frontend, endpoint). Reject duplicates and shadowing of built-ins. Removal unregisters by origin and marks a registry invalidation.
- Shape rules: owned serialisable data in and out; asynchronous with a ticket; cancellable; deadline and size bounded; bound to a revision, epoch or generation with late results dropped; writes only as a proposal; no handles, callbacks or absolute paths across the contract; an execution target where a process or file is involved.
- State changes are reported as coarse, coalesced, content-free invalidations marked at the point of mutation; consumers pull. Never add a fingerprint, a payload-carrying event or a string-topic subscription.
- Route every call through the single access check with the caller identity. Classify each new entry in the classification fixture; a missing classification must fail a test.
- Nothing registered may run on the typing or rendering path. Background callers use bounded snapshots and per-caller limits and are served after user work.
- Test with a synthetic second registrant (including a slow, an oversized and a hostile one), a snapshot of the registered list before and after, access-matrix cases and a stale-result case. Record per-origin counters.
- Do not build a universal service locator, generic event bus, dependency-injection framework or abstraction without a second real user. Do not select an executable runtime, external AI protocol or remote transport.
- Update the architecture page and the contract table, mark statuses accurately, and record evidence in the queue's ledger.
- Identity is established by the trusted host at the entry boundary, never by request data. Pass the call context through every nested call, delegated command and first-party handler; effective authority is the intersection over the chain; any elevation is named, tabled and audited. Add confused-deputy and privilege-escalation tests for each new path.
- Keep `ide-contracts` minimal. Serialisable `wire` types and process-local `runtime` objects (cancel token, deadline, call context) stay in separate modules and never mix. A type in that crate is internal, not a public extension contract.
- Never describe a mixed text and filesystem change as atomic. Follow ADR 0058: fixed order, stop on first failure, roll back where safe, journal before the first filesystem step, user-driven recovery.
- Event delivery is bounded per consumer; overflow becomes a `Resync` that the consumer answers with a fresh pull; results carry their revision.
