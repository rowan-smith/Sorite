# Sorite development instructions

Read [AGENTS.md](AGENTS.md) before changing anything. It is the canonical repository-wide instruction file; do not maintain a separate Claude-specific engineering policy. Read [the skills index](.skills/README.md) and load relevant skills.

For relevant changes, follow [.skills/ide-dogfooding/SKILL.md](.skills/ide-dogfooding/SKILL.md): use the current Sorite build through its optional local MCP adapter when available, using the existing agent capabilities and approval rules. See [external-agent dogfooding](docs/docs/architecture/platform/external-agent-dogfooding.md). Until the pilot is available, or if this Claude environment cannot register it, use the documented fallback and report the blocker. Never auto-approve, auto-install, open a live user session, or claim an unperformed workflow. Keep independent tests and existing phase checkpoints.
