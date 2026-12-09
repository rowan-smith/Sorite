---
name: performance
description: Investigate or improve latency, memory, startup, throughput and background resource use.
---
# performance

- Define a representative workload, environment, baseline and target before changing code. Distinguish cold/warm startup, idle/active CPU, input latency, indexing and total process-tree memory; avoid double-counting shared memory.
- Measure end-to-end responsiveness and tail latency (e.g. p95/p99 where sample size supports it), not just microbenchmarks. Record hardware, OS, versions, dataset, commands, sample count and variability.
- Profile first; identify bottlenecks. Prefer incremental computation, bounded caches, lazy activation, batching and cancellation. Avoid duplicated state, polling and unnecessary allocations.
- Protect correctness, security and UI responsiveness. Compare before/after under equivalent conditions; disclose trade-offs and regressions.
- Add reproducible benchmark or regression coverage when justified. Store readable methodology and summaries under /docs/docs/; keep raw generated outputs out of documentation and Git by default.
- Never invent measurements or assert speedups from theoretical reasoning. Mark unmeasured hypotheses explicitly.

- Performance targets, budgets and regression reports are advisory, not required CI checks. Never fail or block a merge, deployment or release because of benchmark thresholds or benchmark job failure. Keep automated benchmark reporting separate from hard correctness gates. Prepare a reproducible human-reviewed performance assessment before releases; the maintainer decides what to do with findings.
- Read /docs/docs/architecture/platform/performance-budgets.md. Invariants I-1 to I-10 are deterministic tests and may gate; budgets B-1 to B-9 are advisory and relative to the PF-001 baseline.
- Attribute every result to a layer (frontend overhead, core document costs, platform overhead, language services, complete workspace) and record display resolution, scale factor, refresh rate, renderer and whether the display was virtual. Do not compare virtual-display with physical-hardware results.
- No synchronous extension, AI, adapter, registry-observer or remote call on the typing or rendering path. Registry and access-check cost must be constant in the number of registered items; measure with 0, 10 and 100 synthetic contributions and count the whole process tree.
- Platform-foundation budgets do not cover, and must not be used to draw conclusions about, the separate investigation into language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency. B-2 to B-4 are provisional until the PF-001 baseline.
