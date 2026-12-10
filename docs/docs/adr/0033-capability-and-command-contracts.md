# 0033: Versioned capability contracts and one command path

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0005](./0005-extension-execution-model.md) (declarative extensions) and [0029](./0029-frontend-roles-after-phase-2-5h.md); Phase 3 task 005

## Context

Phase 3 adds many shared services (version control, testing, packages, artifacts, profiling, schemas, AI tools). Language providers were bound by one format 2 `providers` table with a single contract version, and commands carried only a title and shortcut, so each surface (palette, menus, toolbar) decided for itself what to show and when. Without a plan, each service would either grow a giant provider trait or invent its own registration and version rules, and the page could run a command in a context the core never checked.

## Decision

**A table of narrow contracts.** `ide_extensions::contracts` lists every capability contract with a stable qualified id, a version, an owner and its consumers. Contracts that later tasks will implement are present as **Unsupported** with the task number, so a binding to them is reported, not ignored.

**Manifest format 3** adds `[[contributes.capabilities]]` bindings (contract, version, provider, languages) and command metadata (description, category, icon, default key, contexts, menus). Format 1 and 2 manifests load unchanged; format 2 provider tables are migrated to bindings. A binding is checked for a known contract, a supported version and a provider that offers the role; failures affect only that binding's language.

**Command metadata in the core registry**, including contexts, menus, permission and capabilities. Every surface uses one run path; the page reports only where a command was invoked (selection, Explorer item) and the core decides workspace, trust and editor itself before running it.

**Version skew is detected.** The generated bridge contract carries a digest; the host reports its digest in `hello` and a mismatched page refuses to connect.

**No new crates yet.** `ide-vcs`, `ide-test`, `ide-packages`, `ide-artifacts` and `ide-profiler` are created by the tasks that first need them. Creating empty crates now would add structure without behaviour and fix boundaries before their requirements are known.

## Consequences

- Every new service follows the same id, version, Unsupported and migration rules.
- Extensions still cannot run code; bindings only select compiled-in providers.
- The page cannot widen a command's context; a refused command says why.
- The contract table must be updated when a task implements a contract (tests check ids and versions).

## Alternatives considered

- **One provider trait for everything.** Simple to declare, but every provider would carry dozens of unsupported methods and every change would break all of them.
- **Per-service registration formats.** Flexible, but duplicates version, migration and error handling in each service.
- **Page-side command checks only.** Faster to build, but the page is untrusted for permission decisions.
