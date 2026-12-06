# 011 — Repository, CI and documentation hygiene (P2)

- Remove tracked tools/ci/__pycache__/*.pyc and add appropriate ignore patterns. Check for other generated build outputs or accidental secrets without exposing contents. Keep fixtures small and source-only.
- Inventory remaining Axiom names (binary/package names, config paths, env vars, AI tool IDs, temp file prefixes, docs). Separate user-visible branding from internal stable identifiers and compatibility concerns. Do not blindly rename persisted configuration or wire names; plan migration/aliases if needed and document. Avoid disruptive name changes unless justified.
- Reconcile limitations.md claiming initial syntax parse runs on UI thread with performance.md saying task 005 moved it off; inspect current source, clarify remaining synchronous symbol/prediction parsing and measured vs unmeasured behavior. Update trust, process and AI docs to match actual hardening guarantees; ADRs remain proposed unless accepted.
- Review CI policy: required checks run for ready PR/merge/main as intended; cancelled/superseded runs are not misreported as passing; classification conservative, docs-only queue changes handled. Confirm deep checks, licenses/advisories and real-tool suites via existing strategy. No performance job hard gate.
- Keep long-lived evidence in docs/docs, not next-impl; clean stale queue only after completed.

Acceptance: git status clean after builds/tests (ignoring expected local outputs), docs build/links, selector tests, actual CI results, no silent compatibility break.
