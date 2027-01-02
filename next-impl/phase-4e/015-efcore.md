# P4E-015 — Sorite EF Core (`sorite.dotnet.efcore`)

**Task identifier:** P4E-015. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite EF Core — Extension Specification", supplied by the owner on 2026-12-19 03:37 UTC in the thread "Plan first-party extensions phase". The requirements below are the owner's specification, condensed without dropping any item; wording marked *Proposed* is the planner's.

> **State (2027-01-02):** sequence 1, 2, 4, 5 and 6 are done, and of 3 the generation of migrations. Left: whatever needs a database (applying, going back, states, 7), which waits for the owner. See the ledger, `#p4e-015-left`. **Owner stop.**

## Objective

Integrated Entity Framework Core development: migration management, entity-model exploration and database schema workflows.

## Extension identity

- Id: `sorite.dotnet.efcore`. Display name: Sorite EF Core. Category (ADR 0070): Framework and Database Tools (*Proposed* category id; new category needs owner confirmation). Directory (ADR 0078): `/extensions/frameworks/efcore/` (*Proposed*).
- Distribution: bundled first-party extension. Default enablement: **enabled by default** (owner). Workspace enablement: yes.
- Activation: lazy, on detection of an EF Core project or explicit use.
- Dependencies (owner): .NET language module, process supervision, project model, and database services where required.

## Gating (read first)

Database-connected features require the database services to be **approved and implemented** (owner, section 17). P4-028 and P4-029 are still gated on the owner's database tooling decision. Therefore:

- **Without database services** (works on its own): discovery, Migration Manager with local migration history, add, remove (with safeguards), list, pending model change detection, SQL and idempotent script generation, migration bundles, Entity Model Explorer, ER diagrams, and *Proposed* apply/rollback against a connection the **project's own configuration** supplies, with the same previews and confirmations (owner decision, below).
- **With database services** (P4-028/029 and DS Stage A delivered): connections from Sorite's shared database connections and credential store, applied/pending states against a Sorite-selected target, schema comparison against the actual database, and scaffolding from a selected connection.
- If database tooling stays declined, the database-connected slices are recorded as deferred, not faked.

## Reconciliation with existing plans

- P4-020 plans read-only EF Core facts (entity and context relationships, migrations listing) for .NET framework intelligence, and the inspectors plan names a framework module `sorite.efcore` with an ORM inspector (entities, mappings, navigations, tracking, query composition, migrations). *Proposed:* those static facts are produced by the .NET provider in P4-020 and consumed here; this extension takes over the module id as `sorite.dotnet.efcore` (owner's identifier) and owns the interactive workflows. No second static analysis.
- LINQ translation, executed SQL capture and N+1 inspectors stay in the inspectors plan (P4-026, P4-028/029); out of scope here.
- Change review, diff, Problems, Git and Architecture (P4E-002) surfaces are reused.

## Owner requirements

### 1. Project and context discovery

Automatically discover: EF Core projects; DbContext implementations; migration assemblies and directories; startup projects; database providers; target frameworks; EF Core runtime and tooling versions; local and global `dotnet-ef` installations; design-time context factories. Support solutions with multiple contexts, migration projects and startup projects. **Static discovery where possible**; operations needing design-time application execution respect workspace trust and execution permissions.

### 2. Migration Manager

A dedicated interface showing: migration projects and contexts; selected startup project and target framework; selected environment and database connection; local migration history; **applied, pending, missing and unknown** states; migration identifiers and source locations; operation progress, results and diagnostics. States reflect the **selected database and context**, never global project state. Refresh, filtering, navigation to migration source.

### 3. Migration operations (through EF Core tooling only)

| Operation | Functionality |
|---|---|
| Add migration | Scaffold a named migration |
| Apply pending | Update the database to the latest migration |
| Apply selected | Update to a specific migration |
| Rollback | Revert to an earlier migration |
| Remove migration | Remove the latest migration with applicable safeguards |
| List migrations | Discover available migration history |
| Model changes | Detect pending model changes where supported |
| Generate SQL | SQL between selected migration versions |
| Idempotent script | Deployment-compatible idempotent scripts where supported |
| Migration bundle | Deployable migration executables |

Structured process arguments, existing toolchain resolution, Sorite's process supervisor. **Do not recreate EF Core migration execution or SQL generation.** Version-dependent operations are **capability-negotiated** (for example `has-pending-model-changes` needs EF Core 8+, bundles need 6+).

### 4. SQL preview and change review

Before any database-changing operation: resolve the intended target; show context, provider and environment; present the migration range and generated SQL where supported; highlight potentially destructive schema operations; identify affected tables, columns and constraints where reliably available; require explicit approval. Generated migration source changes go through the existing diff and change-review infrastructure. SQL previews are **not presented as guarantees** of exact runtime effects.

### 5. Database safety

Shared database connections, credential storage and permissions. Never persist or log plaintext connection credentials; redact sensitive arguments and output; **revalidate the effective execution target immediately before execution**; explicit confirmation for database-changing operations; additional safeguards for production, remote and unclassified databases (unknown targets treated restrictively); prevent concurrent migration operations on the same resolved target within Sorite; **never apply migrations automatically** on project open, build or activation; never assume cancellation reverses changes; reconcile migration history after failure, cancellation or uncertain outcomes. Destructive operations show clear warnings. **No agent-driven migration execution is authorised.** *Proposed:* environment protection levels come from Dev Environments (P4E-006) where it is enabled.

### 6. Entity Model Explorer

Interactive tree: entity types and properties; primary and foreign keys; navigations; relationships and cardinality; indexes and constraints; table and column mappings; owned and complex types; inheritance mappings; provider-specific metadata where supported. **Distinguish statically inferred information from evaluated EF Core model metadata** (evaluation runs the design-time model, so it needs trust and execution permission). Navigate between entity declarations, Fluent API configuration, data annotations and database objects.

### 7. Entity relationship diagrams

Through Sorite Architecture (P4E-002): entity relationships, table mappings, one-to-one, one-to-many, many-to-many, foreign keys, inheritance, model-to-database mappings. Shared graph rendering, **no EF-specific graph engine**. Model explorer and Migration Manager stay usable when Sorite Architecture is disabled.

### 8. Schema comparison (with database services)

Compare the evaluated model, the migration model snapshot, applied migration history and the actual database schema; identify missing or unexpected tables, columns, indexes and constraints; distinguish model changes, pending migrations and observed schema differences. **Never automatically generate or execute corrective SQL.**

### 9. Database scaffolding (with database services)

Reverse engineering through `dotnet ef dbcontext scaffold`: select connection, schemas and tables; output locations; namespaces and naming options; preview generated sources; review conflicts before replacing files, through the reviewed-change infrastructure.

### 10. Workbench integration

Through existing presentation contracts: EF Core contextual tool window; Migration Manager editor-workspace tab; Entity Model Explorer; SQL preview tabs; contextual project and DbContext actions; command palette entries; extension-specific settings (ADR 0074). Integrates with Project, Databases, Git, Problems and Architecture surfaces; no duplicate docking or navigation.

### 11. Shared migration-provider architecture

A **minimal** migration-provider contract informed by EF Core: migration sources and identifiers, execution targets, applied and pending states, supported operations, preview capabilities, execution permissions, progress and outcomes, uncertain state and reconciliation. Allows future Alembic, Prisma, Diesel, SQLx, Flyway and Liquibase integrations. **Do not prematurely generalise; stabilise only after a second provider is implemented and evaluated** (*Proposed:* the contract stays provisional in this package and is recorded as such in its ADR; the second provider is a later package).

### 12. Performance and lifecycle

Lazy activation; incremental project and context discovery; bounded metadata caches; cancellable background operations; no idle polling of database connections; no automatic design-time execution; no unnecessary database connections; reuse toolchain and process services; release extension resources when disabled. Disabling preserves .NET language intelligence, database connections owned by other services and existing migration files.

### 13. Compatibility

Representative supported EF Core versions and providers: SQLite, PostgreSQL, SQL Server, MySQL-compatible providers where supported. Linux, Windows and macOS under the existing verification policy (ADR 0098). Publish a capability matrix of EF Core versions, providers and operations.

## Implementation sequence (owner)

Slices, each its own commit `phase4e(015): …`:

1. EF Core discovery and tooling integration.
2. Migration Manager and migration history.
3. Migration generation, application and rollback safeguards.
4. SQL previews, scripts and deployment bundles.
5. Entity Model Explorer.
6. Architecture integration and relationship diagrams.
7. Schema comparison and database scaffolding (only with database services).
8. Security, performance and cross-platform validation.

**Stop for owner acceptance following validation** (owner). This is a stop of its own inside Phase 4E, before the next package.

## Dependencies and prerequisites

P4E-001; .NET language module and P4-020 EF Core facts; P4-007 to P4-009 project model; toolchain service and process supervision; reviewed-change and diff infrastructure; P4E-002 for diagrams (optional at runtime); P4-028/029 and DS Stage A for database-connected slices; P4E-006 for environment protection (optional).

## Required automated and manual tests (owner)

Multiple contexts and startup projects; separate migration assemblies; missing or incompatible `dotnet-ef`; migration generation and application; rollback and removal; pending model change detection; SQL and idempotent script generation; incorrect database target selection; credential redaction; untrusted workspace execution refusal; failed and interrupted migrations; concurrent operation rejection; schema comparison accuracy; extension disablement and resource cleanup. **Disposable database fixtures** (SQLite files; PostgreSQL, SQL Server and MySQL in containers in the extended tier). Record performance measurements, actual outcomes, platform coverage and limitations.

## Measurable acceptance criteria

- Every owner test above passes on its recorded platforms, or is recorded as a limitation with the reason.
- No database-changing operation runs without a resolved, revalidated target, a preview and explicit approval.
- Capability matrix published; disabled extension leaves .NET intelligence, connections and migration files untouched.

## Required documentation and ADR updates

- Product guide "Entity Framework Core" with real screenshots, light and dark (Migration Manager, SQL preview, model explorer, ER diagram; database-connected screens only when delivered).
- Capability matrix in the language compatibility pages.
- Proposed ADR (next free number) for the provisional migration-provider contract and database-operation safety rules.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Exclusions (owner)

Independent migration execution engine; automatic production deployment; autonomous migration remediation; automatic schema synchronisation; agent-controlled database mutations; general-purpose ORM replacement; new extension runtime.

## Open owner decisions

- Database tooling approval (P4-028/029): decides whether slices 7 and the Sorite-managed connection parts are delivered.
- Whether apply and rollback may use the project's own configured connection (through `dotnet ef --connection` or app configuration) before Sorite database services exist, with the same previews, target display and confirmations.
- Taking over the planned `sorite.efcore` module id as `sorite.dotnet.efcore`.
- New ADR 0070 category "Framework and Database Tools".

## Amendment 2026-12-23: contextual extension profiles and recommendations

Publish the `sorite.dotnet.efcore` profile using exact EF Core package/provider facts and version/target evidence from the existing .NET model. Show why detected and the migration/model workflows even if already enabled by default. Offer compatible SQL and injection companions; database-connected tooling remains gated by P4-028/029. Test direct/provider, multi-target, unresolved, unrelated and stale cases. Detection/application never connects, runs design-time tools or applies migrations.
