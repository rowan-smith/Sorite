# 0086: Package operations planned by providers, run with consent, changes previewed in a copy

- Status: Accepted with amendments (2026-12-15). Proposed 2026-12-14; implemented in Phase 3 029; amendments implemented 2026-12-15.
- Date: 2026-12-14
- Builds on [0053](./0053-caller-identity-and-access-classes.md) (access classes), [0054](./0054-subsystem-ownership.md) (subsystems), [0058](./0058-unified-proposals.md) (unified proposals) and [0085](./0085-dependency-graphs.md) (dependency graphs); design: [Package operations](../architecture/package-operations.md)

## Context

Phase 3 029 asks for package search, versions, add, update, remove, restore, outdated reports and vulnerability information across Cargo, NuGet, pip and uv, Maven and Gradle, npm, pnpm and Yarn, Conan and vcpkg, using each ecosystem's own package manager. It needs explicit network and execution permission, visible lifecycle hooks, previews of manifest and lockfile changes, no automatic installation or upgrade, protected credentials, and audits whose "unavailable" is distinct from "clean". The core must not learn any ecosystem.

## Decision

1. **Providers plan, the core runs** (contract 3.6, additive). `plan_package` returns a `PackagePlan`: up to 4 commands, up to 8 whole-file edits the provider makes itself, whether it reaches the network, which project or package code it may run (`hooks`), whether its changes can be previewed, and what it needs. `read_package_output` turns a command's output into an answer: packages found, versions, outdated packages, an audit report, or done. A request an ecosystem has no tool for is refused with the reason.
2. **Nothing runs without review.** Planning runs nothing. Running a plan needs a trusted folder, consent to the network when the plan uses it, and separate consent to run code when it has hooks. No operation starts on its own.
3. **Changes run in a copy and come back as a proposal.** Adds, updates and removes run in a bounded copy of the project (no build output, installed packages or version control; no symbolic links). The changed files become an `EditProposal` with each file's fingerprint, reviewed and applied as unsaved edits. A file changed since the preview is not overwritten. Restores and queries run in place.
4. **Changes use the tools' own no-install modes**: lockfile-only modes, `--no-sync`, `--no-restore` and `--ignore-scripts`. Ecosystems with no command for a change (Maven, Gradle, Conan text manifests, requirements files, vcpkg removals) use text edits that keep the file's layout.
5. **Audits come from established sources** (RustSec, the GitHub Advisory Database through npm and NuGet, OSV through uv, PyPI through pip-audit; configured Dependency-Check and Conan audits, see the owner decision) and name the source. An audit that did not produce its report is never empty: it is unavailable, failed or incomplete; an empty list means the source answered for every package.
6. **Credentials stay with the tools.** Sorite reads and passes none. Secrets are kept out of the environment, output is redacted and bounded, and it is not shared with AI features.
7. **State in the dependencies subsystem**, reported with `Invalidation::Dependencies` and through the notification service (progress, outcome, cancel). One change at a time per project. Revoking trust cancels runs.
8. **Commands:** `packages.outdated`, `packages.audit`, `packages.restore` (plan per project), `packages.cancel`, and the frontend's `packages.search`, `packages.add`, `packages.update`, `packages.remove`.

## Consequences

- Every change is reviewable before it touches the project, including what the tool itself would have written.
- Previews cost a copy of the project's sources (bounded to 20,000 files and 512 MiB).
- Some previews are not lockfile-only: Yarn 1 installs into the copy with scripts off, and `dotnet package update` restores in the copy, so it asks for consent to run code.
- Text edits do not update lockfiles; the plan says which goes stale.
- Several capabilities are refused where the ecosystem has no tool: listed in the design page.

## Owner decision (2026-12-15)

Approved with amendments; both open questions are answered.

1. **Configured audits.** Maven, Gradle and Conan audits are offered where the user has already configured the plugin, tooling or credentials. Sorite installs no plugin and changes no build configuration, asks for consent to the network and to running code, leaves credentials to the ecosystem's tooling (it never collects, stores or exposes tokens), keeps each audit's source and provenance, and runs no background audits. Audits report **unavailable, failed, incomplete and successful** distinctly. Implemented in contract 3.7: `AuditReport::unchecked` (incomplete), `PackagePlan::unavailable` (tool output that means "not set up here"), `PackagePlan::project_output`; the core's `PackageRunState::Unavailable` and `PackageRun::audit_status`; runs keep the commands that produced them.
2. **NuGet restore-based previews.** `dotnet package update` without a version is offered. The plan discloses the restore and the code it may run before consent. Every proposed change shows resolved versions, direct and transitive dependency changes, and the manifests and lockfiles it touches, where the files say them (`ChangeSummary`). Fingerprints and review stay; nothing is applied automatically; updates to a named version stay available.
3. **Preview security.** The copy is change isolation, not a sandbox: package managers, build scripts and lifecycle hooks can reach resources outside it. Documentation, every change plan and every proposal say so. Trust, consent, supervision, credential protection and cancellation on trust revocation stay; no sandbox runtime is introduced.
4. **Validation.** CI acceptance is unchanged. vcpkg results come from CI; Yarn 2+ stays unit-test-only until a real tool is available; Maven and Gradle discovery and edit tests are not counted as package-manager execution coverage.

Contract 3.6 was documented by 029 but its version constant stayed at 3.5; the amendments set it to 3.7.
