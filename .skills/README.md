# Repository-local agent skills

Load only skills relevant to the task; combine them when responsibilities overlap. AGENTS.md supplies mandatory repository-wide rules. Each skill contains a short workflow and verification expectations. Tool-specific skill discovery must be configured separately if needed.

| Skill | Use for |
|---|---|
| [documentation](documentation/SKILL.md) | Write or update specifications, guides, ADRs and Docusaurus pages. |
| [architecture](architecture/SKILL.md) | Design or change subsystem boundaries, interfaces and architectural decisions. |
| [rust-engineering](rust-engineering/SKILL.md) | Implement, refactor or review Rust code. |
| [performance](performance/SKILL.md) | Investigate or improve latency, memory, startup, throughput and background resource use. |
| [language-intelligence](language-intelligence/SKILL.md) | Design language profiles, semantic services, navigation, refactoring or build integration. |
| [extensions-and-theming](extensions-and-theming/SKILL.md) | Design extension APIs, runtime isolation, themes, syntax tokens or editor decorations. |
| [ai-integration](ai-integration/SKILL.md) | Design AI features, coding agents, model providers and tool workflows. |
| [testing](testing/SKILL.md) | Plan, implement or review tests and regression coverage. |
| [security](security/SKILL.md) | Review trust boundaries, execution, permissions, dependencies and vulnerabilities. |
| [code-review](code-review/SKILL.md) | Review changes for correctness, architecture, performance, security and maintainability. |

All project documentation produced by skills belongs in /docs/docs/. Keep skill instructions here, not duplicated in the website.
