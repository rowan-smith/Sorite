---
name: security
description: Review trust boundaries, execution, permissions, dependencies and vulnerabilities.
---
# security

- Map assets, actors, trust boundaries and plausible abuse cases. Treat workspace files, extensions, language servers, AI responses and external inputs as untrusted.
- Enforce least privilege, explicit consent for execution and sensitive actions, input validation, bounded resources and safe IPC. Do not rely on UI prompts alone as isolation.
- Protect credentials from logs, telemetry, prompts and commits. Review path traversal, symlinks, command injection and network egress where applicable.
- Check dependency provenance, maintenance, vulnerabilities and licence compatibility with AGPL plus commercial relicensing. A CLA does not grant rights to third-party code.
- Verify mitigations with focused negative tests; document residual risks and escalation paths. Avoid publishing exploitable details or secrets in public docs.
- Record non-sensitive security architecture under /docs/docs/ and proposed decisions as ADRs. Never execute untrusted code without authorization.
