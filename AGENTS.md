# Engineering instructions

Read docs/docs/vision.md and docs/docs/architecture.md before changing architecture. Inspect existing code and accepted ADRs. Use the task-specific instructions in .skills/<name>/SKILL.md; this repository-local path is not assumed to be auto-discovered by any agent.

Prefer safe Rust for shared performance-critical code; evaluate alternatives. Keep language-specific semantics out of the shared core. Measure total resource use including subprocesses. Prefer bounded caches, incremental computation, cancellation and lazy loading. Keep UI responsive. Never fabricate benchmarks or test results. Preserve workspace trust and extension isolation. Work in small tested vertical slices; do not introduce frameworks or dependencies without justification. Update documentation and ADRs for significant decisions. Do not expose secrets or execute untrusted workspace code without consent. Report tests, limitations and unresolved decisions.
