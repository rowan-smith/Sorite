# Engineering instructions

## Before changing anything

Inspect the relevant implementation, requirements and accepted ADRs. Read /docs/docs/vision.md and /docs/docs/architecture.md for architectural work. Load only the relevant task skills from /.skills/; see /.skills/README.md. Repository-local skills may require agent-specific discovery configuration.

## Engineering rules

- Prefer safe Rust for performance-critical shared code, but evaluate alternatives. Keep language-specific semantics out of the shared core.
- Treat total process-tree memory, CPU, startup and input latency as requirements. Prefer incremental computation, bounded caches, cancellation and lazy loading. Never fabricate benchmark or test results.
- Preserve workspace trust, extension isolation and least privilege. Do not expose secrets or execute untrusted workspace code without consent.
- Deliver small tested vertical slices; justify dependencies, unsafe code and significant abstractions. Respect AGPL-3.0-or-later and commercial relicensing constraints.
- Distinguish accepted decisions from proposals. Record significant decisions as proposed ADRs and report tests, limitations and unresolved decisions.

## Documentation (mandatory)

All substantive project documentation belongs under /docs/docs/ in the Docusaurus website; ADRs under /docs/docs/adr/ and website assets under /docs/static/. Root README, legal files, repository instructions and skill files are operational exceptions. Do not scatter specs, plans or architecture documents across source directories.

Write simple, concise, human-readable documentation. Answer the reader's question early, use short sections, avoid text dumps, raw logs and duplication. Use Mermaid diagrams for architecture, processes, lifecycles and interactions when they improve understanding; keep diagrams small and accompany them with brief prose. Use native Docusaurus note, tip, info, warning and danger admonitions to highlight meaningful context, guidance and risks; use them sparingly and explain mitigations. Follow /.skills/documentation/SKILL.md and update existing canonical pages. Validate the docs build and diagram rendering where possible; never commit generated output.
