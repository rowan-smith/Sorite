# Repository-local agent skills

Load only skills relevant to the task; combine them when responsibilities overlap. AGENTS.md supplies mandatory repository-wide rules. Each skill contains a short workflow and verification expectations. Tool-specific skill discovery must be configured separately if needed.

| Skill | Use for |
|---|---|
| [documentation](documentation/SKILL.md) | Write or update specifications, guides, ADRs and Docusaurus pages. |
| [architecture](architecture/SKILL.md) | Design or change subsystem boundaries, interfaces and architectural decisions. |
| [platform-contracts](platform-contracts/SKILL.md) | Add or change a contribution point, registry, capability, command, event, proposal or provider contract. |
| [rust-engineering](rust-engineering/SKILL.md) | Implement, refactor or review Rust code. |
| [performance](performance/SKILL.md) | Investigate or improve latency, memory, startup, throughput and background resource use. |
| [language-intelligence](language-intelligence/SKILL.md) | Design language profiles, semantic services, navigation, refactoring or build integration. |
| [extensions-and-theming](extensions-and-theming/SKILL.md) | Design extension APIs, runtime isolation, themes, syntax tokens or editor decorations. |
| [ai-integration](ai-integration/SKILL.md) | Design AI features, coding agents, model providers and tool workflows. |
| [testing](testing/SKILL.md) | Plan, implement or review tests and regression coverage. |
| [security](security/SKILL.md) | Review trust boundaries, execution, permissions, dependencies and vulnerabilities. |
| [code-review](code-review/SKILL.md) | Review changes for correctness, architecture, performance, security and maintainability. |
| [unit-testing](unit-testing/SKILL.md) | Verify isolated behaviour, invariants and error handling. |
| [integration-testing](integration-testing/SKILL.md) | Validate subsystem contracts, protocols and real component interactions. |
| [end-to-end-testing](end-to-end-testing/SKILL.md) | Validate complete user workflows and application startup through real entry points. |
| [ide-dogfooding](ide-dogfooding/SKILL.md) | Exercise the current Sorite build through shared agent capabilities and the optional development MCP/CLI pilot. |
| [property-based-testing](property-based-testing/SKILL.md) | Generate inputs and operation sequences to test well-defined invariants. |
| [fuzz-testing](fuzz-testing/SKILL.md) | Exercise parsers, protocol decoders and untrusted inputs with bounded fuzz campaigns. |
| [concurrency-testing](concurrency-testing/SKILL.md) | Verify races, cancellation, ordering and shared state lifecycle. |
| [visual-testing](visual-testing/SKILL.md) | Check website and IDE rendering, layout, themes and visual regressions. |
| [accessibility-testing](accessibility-testing/SKILL.md) | Verify keyboard access, readable contrast and accessible interaction. |
| [cross-platform-testing](cross-platform-testing/SKILL.md) | Verify supported operating systems, architectures and platform-specific behaviour. |
| [ci-cd](ci-cd/SKILL.md) | Design efficient GitHub Actions validation, builds and deployment. |
| [test-selection](test-selection/SKILL.md) | Choose validation based on change impact without missing dependent subsystems. |
| [release-engineering](release-engineering/SKILL.md) | Prepare reproducible artifacts, packaging, release validation and publishing. |

All project documentation produced by skills belongs in /docs/docs/. Keep skill instructions here, not duplicated in the website.
