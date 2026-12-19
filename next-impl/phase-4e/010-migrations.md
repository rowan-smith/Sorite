# P4E-010 — Sorite Migrations (`sorite.migrations`)

**Task identifier:** P4E-010. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Migrations", supplied by the owner on 2026-12-19 03:33 UTC in the thread "Plan first-party extensions phase". The owner sees serious differentiating potential. Everything marked *Proposed* is the planner's.

## Objective

Guided, verifiable code migrations (framework, library, language-version and API upgrades) built on semantic analysis, ecosystem migration tooling, transactional refactoring and affected-test discovery.

## Extension identity

- Id: `sorite.migrations`. Display name: Sorite Migrations. Category (ADR 0070): *Proposed* the Architecture and Analysis category or a refactoring category (owner confirmation). Directory (ADR 0078): `/extensions/refactoring/migrations/` (*Proposed*).
- Default enablement: *Proposed* enabled; nothing runs until a migration is started. Workspace enablement: yes.
- Activation: lazy, on a Migrations command or opening the Migrations view.

## Owner requirements

- Use **semantic analysis, ecosystem migration tooling, transactional refactoring and affected-test discovery**.
- Workflow: **identify impacted code → preview proposed changes → allow review → verify the migration**.
- **No autonomous mass refactoring because an LLM reckons it has immaculate vibes.** Every change is deterministic or reviewed; AI may at most suggest, through the existing reviewed proposal path, never apply in bulk.

## Relevant architectural context (reuse, never duplicate)

- Workspace refactoring transactions with journal and recovery (P4-013) and refactoring operations (P4-014): migrations apply through these, never through ad hoc file writes.
- Change-impact analysis and affected tests (P4-030), semantic fact model with confidence classes (P4-002, ADR 0099), indexes (P4-003 to P4-006), project model (P4-007 to P4-009).
- Package operations (ADR 0086): dependency version changes are planned and previewed there, in a copy, never auto-applied.
- Test explorer and providers (ADR 0079) for verification runs; build tasks for compile verification.
- Agentic operation (AG queue) and AI isolation (ADR 0092): AI participation is bounded by the existing approval and proposal rules.

## Proposed migration sources (existing tooling first)

| Ecosystem | Tools to host (each reviewed for licence and accuracy) |
|---|---|
| Rust | `cargo fix --edition`, `cargo fix` for lint migrations, clippy machine-applicable suggestions, crate upgrade with `cargo update` via ADR 0086 |
| .NET | .NET Upgrade Assistant, Roslyn analyzers and code fixes with fix-all, `dotnet format` |
| Java | OpenRewrite recipes (Maven and Gradle plugins), with execution consent since they run the build |
| JavaScript / TypeScript | codemods (jscodeshift-based framework codemods, `ts-migrate`), ESLint fixers |
| Python | `pyupgrade`, `ruff --fix` rules, `lib2to3`-style fixers where still relevant, `django-upgrade` |
| C / C++ | clang-tidy `modernize-*` fix-its |

Plus Sorite's own **semantic rewrite rules** (*Proposed*): declarative, provider-backed symbol-level rewrites (rename API, change call shape, replace type) using the structural search of P4-019 and the refactoring engine, for migrations no tool covers.

## Functional requirements (workflow)

1. **Choose a migration:** from a catalogue of detected opportunities (outdated framework, deprecated APIs in use, edition or language level behind) or by picking a tool recipe or rule set; shows what it does, which tool, which version, and whether it runs project code.
2. **Identify impacted code:** list every affected file, symbol and project with confidence class, plus affected tests (P4-030) and dependencies (ADR 0086 plan), before any change.
3. **Preview:** run the tool in a bounded copy or in dry-run mode (as ADR 0086 does) and collect the changes as one workspace transaction proposal; Sorite rules produce the proposal directly. Changes are grouped (by rule, project, file) with a diff per item.
4. **Review:** accept or reject per group, file or hunk; edit in the preview; partial migrations allowed and recorded; nothing touches the workspace before the person applies.
5. **Apply:** through the refactoring transaction engine with journal and recovery (P4-013); one undoable unit; dependency changes through package operations.
6. **Verify:** build, run affected tests first then optionally the full suite, re-run the tool's analyser to confirm nothing remains, and compare diagnostics before and after; a migration report lists what changed, what was verified and what failed. Rollback through the transaction journal or Git.
7. **Stepwise migrations:** long migrations as ordered steps, each with its own preview, apply and verify, resumable across sessions (*Proposed*).

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Tool adapters inside the extension; transactions, impact, tests and package plans through host contracts. Any missing contract (for example a transaction proposal from an external tool's dry run) is added by its owner.
- Native Migrations view and review UI on the unified UI components (reusing the refactoring preview); settings declared (ADR 0074).

## Security and data-integrity requirements

- Planning and impact analysis run no project code. Tools that execute the build (OpenRewrite, Upgrade Assistant) need a trusted folder and separate execution consent, disclosed before start, and run in the bounded copy where possible.
- No network without consent (recipe downloads, package metadata). No silent writes: everything goes through reviewed transactions with recovery.
- **No AI bulk application.** AI-suggested edits, if offered, are individual proposals under the agentic approval rules and are labelled as AI-generated.

## Exclusions and scope boundaries

- No autonomous or AI-driven mass refactoring. No migrations without a preview. No commits or pushes on the person's behalf.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Per ecosystem, at least one real migration on a fixture project (for example Rust edition 2021 to 2024, a .NET target framework upgrade, a Java OpenRewrite recipe, a Python `pyupgrade` run, a clang-tidy modernize fix): impacted list, preview, partial apply, verification, rollback.
- Interrupted apply recovers through the journal; tools failing or timing out leave the workspace untouched.

## Measurable acceptance criteria

- Every applied change was in a reviewed preview; the migration report matches the transaction journal.
- Verification results (build, affected tests, analyser re-run) are recorded for each migration on the fixtures.

## Required documentation and ADR updates

- Product guide "Migrations" with real screenshots of impact, preview, review and verification, light and dark.
- Proposed ADR (next free number) for the migration model (tool adapters, semantic rewrite rules, transaction proposals from dry runs).
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md; differentiation.md entry.

## Open owner decisions

- Which ecosystems and tools are in the first delivery (proposed: Rust, .NET, Java via OpenRewrite).
- Whether Sorite semantic rewrite rules are in scope or a later package.
