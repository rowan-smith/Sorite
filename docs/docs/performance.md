# Performance

Establish reproducible baseline scenarios for cold and warm startup, typing latency, large-file editing, indexing, idle CPU and total process-tree memory. Record hardware, OS, workload, versions and methodology. Define numerical budgets after baseline measurement. Use cancellation, bounded caches and incremental updates; avoid blocking the UI thread. No measured results exist yet.

## Release assessments

Performance budgets are engineering targets, not automated acceptance thresholds. Prepare a human-reviewed assessment before release. Benchmark results and benchmark job status must not block merges, CI, deployments or releases. See the [testing and CI strategy](./testing/ci-strategy.md).
