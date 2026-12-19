# P4E-005 — Sorite Security (`sorite.security`)

**Task identifier:** P4E-005. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Security", supplied by the owner on 2026-12-19 03:31 UTC in the thread "Plan first-party extensions phase". The owner's brief is short; the scope below is *Proposed* by the planner within it and is confirmed at P4E-001 or by the owner.

## Objective

An integrated security and software supply-chain analysis extension. **Reuse established scanners and ecosystem tooling rather than pretending we can write a universal security analyser from scratch** (owner).

## Extension identity

- Id: `sorite.security`. Display name: Sorite Security. Category (ADR 0070): *Proposed* `security` (new category, owner confirmation). Directory (ADR 0078): `/extensions/security/security/` (*Proposed*).
- Default enablement: *Proposed* enabled, with no scan running until the person asks or opts in to scan-on-save per workspace. Workspace enablement: yes.
- Activation: lazy, on opening the Security tool window or a Security command.

## Owner requirements

- Security and software supply-chain analysis integrated into the IDE.
- Built on established scanners and ecosystem tools; **no home-grown universal analyser**.

## Relevant architectural context (reuse, never duplicate)

- **Dependency audits already exist:** Phase 3 029, [ADR 0086](/docs/docs/adr/0086-package-operations.md) decision 5 runs audits from established sources (RustSec, GitHub Advisory Database through npm and NuGet, OSV through uv, pip-audit, configured OWASP Dependency-Check and Conan audits), names the source and never reports a failed audit as empty. The extension presents and aggregates these; it does not run a second audit engine.
- Toolchain service (013A to 013E): scanners are discovered or installed through it; managed downloads stay opt-in from the reviewed catalogue.
- Inspection framework (P4-016) and Problems panel for findings in code; framework analysers already hosted by language providers (for example Roslyn security analysers, clippy) surface through the same path.
- Supervised processes, execution permission and workspace trust for every tool run (ADR 0086 decisions 2 and 6).
- Credential store (ADR 0091); AI isolation (ADR 0092) if findings are explained by AI.
- Docker services (DS queue) for container images, if container image scanning is in scope.

## Proposed scope (each area through existing tools only)

| Area | Candidate tools (each needs licence, maintenance and accuracy review before adoption) |
|---|---|
| Vulnerable dependencies | Existing ADR 0086 audits; OSV-Scanner as a cross-ecosystem option |
| Static security analysis (SAST) | Tools per ecosystem that the person has or installs: Roslyn security analysers, Bandit, clippy and cargo-geiger, ESLint security plugins, SpotBugs with Find Security Bugs, Semgrep (licence of engine and rules to review) |
| Secret detection | Gitleaks (MIT) on the working tree and, on request, history; never uploads |
| Licence compliance | cargo-deny and ecosystem licence tools; policy file in the workspace |
| SBOM | CycloneDX generators per ecosystem, or Syft; export only to a path the person picks |
| Container images and IaC | Trivy or Grype for images and Dockerfiles; only with the DS extension and explicit action |

Licences of tools that restrict use (for example CodeQL's terms) are recorded and such tools are not integrated without the owner's decision.

## Functional requirements

- Security tool window: one findings list across tools, grouped by area, severity and file or package, each finding naming its **tool, rule, version and run time**; filters, suppression with a reason stored in a version-controlled file, and navigation to code or manifest.
- Findings in code also appear as inspections and in the Problems panel through the inspection framework, de-duplicated against the same rule from a language provider.
- Explicit scan commands per area and for all configured tools; optional scan-on-save or scan-on-change per workspace for fast tools only.
- Tool status: found, version, not installed (with install route through the toolchain service), failed (with output), never "no issues" when a tool did not run.
- Fix guidance from the tool (upgrade version, rule docs); dependency upgrades go through the existing package operations with preview (ADR 0086), never auto-applied.
- Export: SARIF and SBOM (CycloneDX) to a picked path, with a disclosure of what is included.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. A scanner adapter contract inside the extension (tool, area, invocation, SARIF or tool-native output parser); SARIF preferred where the tool emits it.
- Native views on the unified UI components; settings declared (ADR 0074); colours and severity icons from roles and icon packs (ADR 0065).

## Security and data-integrity requirements

- Running any scanner needs a trusted folder and the execution permission; network use (advisory database updates) needs consent and is disclosed per tool.
- Scanner output is untrusted: size-, depth- and time-bounded, parsed defensively.
- Secrets found are shown masked; never logged, sent to AI or included in exports without explicit choice.
- No code from the workspace is executed by scanning except where the tool requires a build, which is disclosed and separately consented.

## Exclusions and scope boundaries

- No home-grown vulnerability database or universal analyser. No DAST or penetration testing. No cloud security services or uploads. No automatic fixes.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Fixture workspaces with a known vulnerable dependency, a planted fake secret, a licence violation and SAST findings per ecosystem; each tool's real output parsed (extended tier with real tools).
- Tool missing, tool failed and tool timed out are reported honestly; suppression round trip; SARIF export validated against the schema.

## Measurable acceptance criteria

- Every finding names the tool and rule that produced it; no finding is produced by Sorite itself.
- A failed or missing tool never appears as a clean result.
- Disabled: no processes, watchers or caches.

## Required documentation and ADR updates

- Product guide "Security and supply chain" with real screenshots, light and dark, of populated findings from the fixture workspaces.
- Tool licence and provenance records (dependencies.md and the toolchain catalogue).
- Proposed ADR (next free number) for the scanner adapter contract and finding model.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Which areas are in the first delivery (proposed: dependencies, secrets, SAST via existing analysers, licences, SBOM; containers later with DS).
- Which tools are in the reviewed catalogue for managed install.
- Scan-on-save availability.
