---
name: security
description: Review trust boundaries, execution, permissions, dependencies and vulnerabilities.
---
# security

- Map assets, actors, trust boundaries and plausible abuse cases. Treat workspace files, extensions, language servers, AI responses and external inputs as untrusted.
- Enforce least privilege, explicit consent for execution and sensitive actions, input validation, bounded resources and safe IPC. Do not rely on UI prompts alone as isolation.
- Protect credentials from logs, telemetry, prompts and commits. Review path traversal, symlinks, command injection and network egress where applicable.
- `unsafe` is a registered exception or nothing (ADR 0064): check that a change adds no `unsafe` or lint override outside a registered module, that calls stay within the entry's operations, and that failure paths never fall back to weaker storage or protection. `tools/ci/unsafe_check.py` is the supplementary check; the lints are primary.
- Check dependency provenance, maintenance, vulnerabilities and licence compatibility with AGPL plus commercial relicensing. A CLA does not grant rights to third-party code.
- Verify mitigations with focused negative tests; document residual risks and escalation paths. Avoid publishing exploitable details or secrets in public docs.
- Record non-sensitive security architecture under /docs/docs/ and proposed decisions as ADRs. Never execute untrusted code without authorization.
- Read /docs/docs/architecture/platform/security-model.md for platform, extension, AI or remote work. Say for each mechanism whether it is process fault isolation or an enforceable OS sandbox, and on which platforms it was verified; never describe the first as the second.
- Every entry into the core has a caller identity and an access class (event, query, command, proposal, privileged) checked in one place in the core. Callers are never taken from deserialised input. Privileged actions need user confirmation outside any web content.
- Network requests go through the single outbound module and secret masking through the single redaction module once PF-012 lands; do not add a client or a pattern list elsewhere. State what redaction cannot guarantee.
- Licensing of an SDK, a runtime, grammars or anything redistributed is an owner or counsel decision: list the question and its consequences, and make no commitment.
- Separate approval is required before selecting an executable extension runtime, a remote transport, an external AI protocol or an SDK licence. Missing physical hardware never blocks work: record pending verification and never claim what was not exercised.
