# P4E-006 — Sorite Dev Environments (`sorite.environments`)

**Task identifier:** P4E-006. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Dev Environments", supplied by the owner on 2026-12-19 03:31 UTC in the thread "Plan first-party extensions phase", with an Environment Manager mock. Everything marked *Proposed* is the planner's.

## Objective

Manage development environments consistently across languages and projects, and make "works on my machine" problems visible: what differs between environments, what is missing, and what a run will actually get.

## Extension identity

- Id: `sorite.environments`. Display name: Sorite Dev Environments. Category (ADR 0070): *Proposed* an existing run or tools category. Directory (ADR 0078): `/extensions/run/environments/` (*Proposed*).
- Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on opening the Environment Manager, a `.env` file or an environment-related command.

## Owner requirements (from the mock and text)

- An **Environment Manager** listing environments with a kind and protection level, for example: Development · Local; Testing · Local containers; Staging · Remote; Production · Protected.
- Per environment: **configuration comparison, variables, services, toolchains**.
- Support **`.env` files**, **configuration hierarchies**, **environment comparisons**, **missing variable detection**, **secure credential references**, and **integration with run configurations**.

## Relevant architectural context (reuse, never duplicate)

- Run configurations ([ADR 0063](/docs/docs/adr/0063-run-configurations.md)): environment variables, secret references, toolchain selection and Run/Debug consistency already exist. Environments become a selectable layer that run configurations reference; they never replace or copy them.
- HTTP environments (`sorite.http.environments`, ADR 0089): *Proposed* one environment model shared with API Studio (P4E-003) through a provider, so "Staging" means the same thing for runs and requests.
- Toolchain service (013A to 013E) for per-environment toolchains and versions; project toolchain files (for example `rust-toolchain.toml`, `global.json`, `.python-version`, `.nvmrc`) are read, never rewritten silently.
- Docker services (DS queue, ADRs 0067 to 0069) for "local containers" services; remote environments are gated by P4-039 (remote development) and stay descriptive only until that is approved.
- Credential store (ADR 0091) for secret references; run-secrets handling from Phase 3 018.

## Functional requirements

- **Environment model:** named environments with a kind (local, local containers, remote) and a protection level (normal, protected). Defined in a version-controlled workspace file (*Proposed* `.sorite/environments.toml`), with per-user overrides kept outside the repository.
- **Sources and hierarchy:** `.env`, `.env.<name>`, `.env.local` and framework conventions (for example ASP.NET `appsettings.{Environment}.json` and `launchSettings.json`, Spring profiles, Vite and Next.js modes, Django settings modules), merged in a documented, framework-correct order; the effective value of every variable shows **which source set it**.
- **Variables view:** effective variables per environment, masked secrets, source and override chain.
- **Comparison:** side-by-side comparison of two environments (variables, services, toolchains): missing, extra, different; secrets compared by presence or reference, never by revealing values.
- **Missing variable detection:** variables referenced in code or configuration (from provider facts and framework intelligence where available, *Proposed* plus `.env.example` as the declared contract) but absent from an environment, reported as inspections with confidence labels.
- **Secure credential references:** values that point to the OS credential store (and later to vault providers through a provider contract) instead of holding secrets in files; detect plaintext secrets in committed `.env` files and offer to move them to a reference.
- **Services:** list services an environment expects (databases, queues, containers) with status where a provider reports it (DS extension for containers); never starts or stops anything without an explicit action.
- **Toolchains:** expected tool versions per environment versus what the toolchain service finds; mismatches shown ("this machine has .NET 8.0.4, the environment expects 9.0").
- **Run configuration integration:** a run configuration selects an environment; Run and Debug get the same effective environment; the run preview shows the merged variables (masked) and their sources.
- **"Works on my machine" report** (*Proposed*): export a redacted environment snapshot (tool versions, variable names and sources, no values) to compare with a colleague's.
- **Protected environments:** selecting or running against a protected environment requires confirmation each time, shows a persistent indicator, and is never the default.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Environment resolution that run configurations depend on must be a host contract (the core launches processes); the extension contributes sources, views and inspections. Any contract change is reviewed with the run-configuration owner.
- Native views on the unified UI components; settings declared (ADR 0074).

## Security and data-integrity requirements

- Secrets never shown unmasked by default, never logged, never sent to AI, never written to exports; reveal is an explicit, per-value action.
- Reading `.env` files is fine in any folder; using values in runs follows workspace trust and the execution permission, as run configurations already do.
- No network access; remote environments make no connection until P4-039 approves a transport.
- Files are edited through the normal editor or reviewed proposals, never rewritten silently.

## Exclusions and scope boundaries

- No provisioning of cloud environments, no deployment, no remote connection before P4-039, no vault integrations before a provider contract and owner decision.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Merge-order fixtures per framework convention; source attribution correct.
- Comparison and missing-variable fixtures; secrets masked in every view and export.
- Run and Debug receive the same effective environment (real adapters in the extended tier).
- Protected-environment confirmation cannot be bypassed by a command or AI tool.

## Measurable acceptance criteria

- For the fixture workspace, the effective value and source of every variable is shown correctly in each environment.
- Missing and mismatched variables and toolchains between two environments are listed exactly.
- No secret value appears in any view, log, export or AI context without an explicit reveal.

## Required documentation and ADR updates

- Product guide "Dev environments" with real screenshots, light and dark.
- Proposed ADR (next free number) for the environment model, merge order and its contract with run configurations and HTTP environments.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- One shared environment model for runs and API Studio (recommended).
- Workspace file name and location.
- Vault providers (which, and when).
