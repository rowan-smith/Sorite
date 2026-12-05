---
name: concurrency-testing
description: Verify races, cancellation, ordering and shared state lifecycle.
---
# concurrency testing

- Specify ownership, synchronization invariants and allowed ordering before testing. Cover stale responses, shutdown, concurrent edits and cancellation races.
- Prefer deterministic synchronization, injected scheduling or explicit barriers over arbitrary sleep durations.
- Exercise contention, bounded queues, backpressure, lock ordering and failure cleanup. Use bounded stress runs and model checking when justified.
- Record seeds or schedules and preserve reproducible regressions. Consider loom and Miri where applicable without assuming dependencies.
- Run fast deterministic tests on pushes and extended stress/model checks on demand or scheduled CI.
