# 0086: Package operations planned by providers, run with consent, changes previewed in a copy

- Status: Proposed (2026-12-14), implemented in Phase 3 029, for the owner's review at the next checkpoint.
- Date: 2026-12-14
- Builds on [0053](./0053-caller-identity-and-access-classes.md) (access classes), [0054](./0054-subsystem-ownership.md) (subsystems), [0058](./0058-unified-proposals.md) (unified proposals) and [0085](./0085-dependency-graphs.md) (dependency graphs); design: [Package operations](../architecture/package-operations.md)

## Context

Phase 3 029 asks for package search, versions, add, update, remove, restore, outdated reports and vulnerability information across Cargo, NuGet, pip and uv, Maven and Gradle, npm, pnpm and Yarn, Conan and vcpkg, using each ecosystem's own package manager. It needs explicit network and execution permission, visible lifecycle hooks, previews of manifest and lockfile changes, no automatic installation or upgrade, protected credentials, and audits whose "unavailable" is distinct from "clean". The core must not learn any ecosystem.

## Decision

1. **Providers plan, the core runs** (contract 3.6, additive). `plan_package` returns a `PackagePlan`: up to 4 commands, up to 8 whole-file edits the provider makes itself, whether it reaches the network, which project or package code it may run (`hooks`), whether its changes can be previewed, and what it needs. `read_package_output` turns a command's output into an answer: packages found, versions, outdated packages, an audit report, or done. A request an ecosystem has no tool for is refused with the reason.
2. **Nothing runs without review.** Planning runs nothing. Running a plan needs a trusted folder, consent to the network when the plan uses it, and separate consent to run code when it has hooks. No operation starts on its own.
3. **Changes run in a copy and come back as a proposal.** Adds, updates and removes run in a bounded copy of the project (no build output, installed packages or version control; no symbolic links). The changed files become an `EditProposal` with each file's fingerprint, reviewed and applied as unsaved edits. A file changed since the preview is not overwritten. Restores and queries run in place.
4. **Changes use the tools' own no-install modes**: lockfile-only modes, `--no-sync`, `--no-restore` and `--ignore-scripts`. Ecosystems with no command for a change (Maven, Gradle, Conan text manifests, requirements files, vcpkg removals) use text edits that keep the file's layout.
5. **Audits come from established sources** (RustSec, the GitHub Advisory Database through npm and NuGet, OSV through uv, PyPI through pip-audit) and name the source. An audit that did not produce its report fails with "the audit is unavailable"; an empty list means the source answered.
6. **Credentials stay with the tools.** Sorite reads and passes none. Secrets are kept out of the environment, output is redacted and bounded, and it is not shared with AI features.
7. **State in the dependencies subsystem**, reported with `Invalidation::Dependencies` and through the notification service (progress, outcome, cancel). One change at a time per project. Revoking trust cancels runs.
8. **Commands:** `packages.outdated`, `packages.audit`, `packages.restore` (plan per project), `packages.cancel`, and the frontend's `packages.search`, `packages.add`, `packages.update`, `packages.remove`.

## Consequences

- Every change is reviewable before it touches the project, including what the tool itself would have written.
- Previews cost a copy of the project's sources (bounded to 20,000 files and 512 MiB).
- Some previews are not lockfile-only: Yarn 1 installs into the copy with scripts off, and `dotnet package update` restores in the copy, so it asks for consent to run code.
- Text edits do not update lockfiles; the plan says which goes stale.
- Several capabilities are refused where the ecosystem has no tool: listed in the design page.

## Open questions for the owner

- **Audits that need a plugin or an account.** Maven and Gradle audits need a plugin such as OWASP Dependency-Check with its own database, and `conan audit` needs a personal token. Should Sorite offer them when the project or the user has configured them?
- **Previews that restore.** Should `dotnet package update` (which restores in the copy) be offered at all, or should NuGet updates always name a version?
