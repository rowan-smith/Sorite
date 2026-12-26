---
title: Package operations
---

# Package operations

Sorite searches registries, lists versions, reports outdated packages, audits for known vulnerabilities, and adds, updates, removes and restores packages, all through each ecosystem's own package manager. Every operation is planned first and runs only after you review it. Changes come back as a proposal you apply like any other edit. Phase 3 029 built it on the [dependency graphs](./dependencies.md); the design is [ADR 0086](../adr/0086-package-operations.md), accepted with amendments on 2026-12-15.

## How an operation runs

```mermaid
sequenceDiagram
    participant V as View or command
    participant C as Core (package operations)
    participant P as Language provider
    participant T as Package manager
    V->>C: plan(project, request)
    C->>P: plan_package(files' text)
    P-->>C: plan: commands, edits, network, hooks, preview
    C-->>V: plan to review (nothing ran)
    V->>C: run(plan, consent)
    C->>T: in a copy (changes) or in place (queries, restores)
    T-->>C: output (redacted, bounded)
    C->>P: read_package_output
    C-->>V: answer, proposal, or failure; notification
```

1. **Plan.** The provider says which commands it would run, which files it would edit itself, whether it reaches the network, and which project or package code may run (lifecycle scripts, build backends, recipes). Planning runs nothing.
2. **Consent.** A plan runs only in a trusted folder. It needs your consent to the network when it uses it, and separately to running code when it may. A refusal keeps the plan so you can try again.
3. **Run.** Changes (add, update, remove) run in a bounded copy of the project, without build output, installed packages or version control folders. The files that differ become a reviewed [proposal](../adr/0058-unified-proposals.md) with a summary of what the change does to the dependencies; applying it opens the files as unsaved edits. A file changed after the preview is not overwritten. Nothing is applied automatically. Queries and restores run in the project.
4. **Report.** Progress and the outcome go through the notification service, which can also cancel the run.

:::warning Nothing runs by itself
No operation starts on open, on a file change or on a timer. Nothing is installed, resolved or upgraded automatically. A restore is the only operation that installs packages, and it says which code it runs.
:::

## What each ecosystem does

| Ecosystem | Search, versions | Outdated | Audit | Add, update, remove | Restore |
|---|---|---|---|---|---|
| Cargo | `cargo search`; versions refused (Cargo prints only the newest) | `cargo update --dry-run` | `cargo audit` (RustSec) | `cargo add`, `cargo update`, `cargo remove` | `cargo fetch --locked` |
| npm | `npm search`, `npm view` | `npm outdated` | `npm audit` | `--package-lock-only --ignore-scripts` | `npm ci` (scripts) |
| pnpm | `npm search`, `pnpm view` | `pnpm outdated` | `pnpm audit` | `--lockfile-only` | `pnpm install --frozen-lockfile` (scripts) |
| Yarn 1 | `npm search`, `yarn info` | `yarn outdated` | `yarn audit` | `--ignore-scripts` (installs into the copy) | `yarn install --frozen-lockfile` (scripts) |
| Yarn 2+ | `npm search`, `yarn npm info` | refused | `yarn npm audit` | `--mode=update-lockfile` | `yarn install --immutable` |
| uv | versions by `pip index` | `uv tree --outdated` | `uv audit` (OSV) | `uv add`, `uv lock --upgrade-package`, `uv remove`, all `--no-sync` | `uv sync --frozen` |
| Poetry | versions by `pip index` | `poetry show --outdated` | refused | `poetry add/update/remove --lock` | `poetry install --no-root` |
| requirements files | versions by `pip index` | `pip list --outdated` in the project's environment | `pip-audit` (pinned lines) | text edit | `pip install -r` into the project's environment only |
| NuGet | `dotnet package search` | `dotnet list package --outdated` | `dotnet list package --vulnerable` | `dotnet add/remove package --no-restore`; latest by `dotnet package update` | `dotnet restore` |
| Maven | refused | Versions Maven Plugin | OWASP Dependency-Check, when the pom declares it | text edit of `pom.xml` | `dependency:resolve` |
| Gradle | refused | refused | OWASP Dependency-Check, when the build applies it and asks for JSON | text edit of the build script | refused |
| Conan | `conan search` | `conan graph outdated` | `conan audit scan`, with a token set up in Conan | text edit of `conanfile.txt` | `conan install` |
| vcpkg | `vcpkg search`; versions refused | refused | refused | `vcpkg add port`; remove by text edit | `vcpkg install` |

Search is refused for Python because PyPI has no search API. A refusal always says why, so the view can show it instead of a disabled button.

## Audits

An audit names its source and the command that produced it (RustSec, the GitHub Advisory Database through the npm registry or NuGet, OSV through uv, PyPI through pip-audit, the NVD through Dependency-Check, the Conan audit provider) and lists each advisory with its id, severity when the source gives one, affected and fixed versions, and a link. Audits run only when you ask: there are no background audits.

Every audit ends in one of four outcomes, reported differently:

| Outcome | Meaning | Examples |
|---|---|---|
| Successful | The source answered for every package. An empty list means it knows of nothing. | |
| Incomplete | The source answered, but some packages were not checked. Never shown as clean. | pip-audit skipped a package; Conan's provider does not know a package; a Dependency-Check analyzer failed |
| Unavailable | The tool, its plugin, its credentials or a prerequisite is missing. Says what would make it available. | no lockfile for npm or pnpm; no restore for NuGet; no Conan token; the tool is not installed; the build does not declare Dependency-Check |
| Failed | It ran and broke. | a malformed manifest; a rate limit; output that does not parse |

**Configured audits.** Maven, Gradle and Conan audits run only with what you have already set up. Sorite never installs a plugin, edits the build or its plugin configuration, or overrides settings the build fixes (Dependency-Check's report formats or folder). It never collects, stores, reads or passes a token: Conan keeps its own (`conan audit provider auth`), and an NVD API key stays in the plugin's configuration. These audits need consent to the network and to running code (build plugins, build scripts, recipes).

Refused audits, with the reason shown: Poetry (no command, and pip-audit cannot read `poetry.lock`) and vcpkg (no audit).

## What a change does to the dependencies

With every proposed change comes a summary, read by the provider's own reader from the project's dependency files and from the copy's:

- packages added, removed or moved, with their versions before and after;
- whether each is a direct dependency of the project or a transitive one;
- the manifests and lockfiles the change touches.

Resolved versions and transitive packages are known only when the project has a lockfile (for NuGet, `packages.lock.json`); otherwise the summary shows requirements and says so. The summary also appears in the proposal's evidence.

## Safety

:::warning The copy isolates changes; it is not a sandbox
Changes are made in a temporary copy, in a [folder only you can open](./security.md#shared-temporary-folder), so that the project's files stay as they are until you apply the reviewed change. That is change isolation, not a security boundary: the package manager, build scripts and lifecycle hooks it runs can still reach files, the network and credentials outside the copy. That is why running code needs its own consent, and why workspace trust, process supervision, credential protection and cancellation on trust revocation all still apply. Every change plan and proposal says this.
:::

- **Credentials.** Sorite never reads or passes registry credentials. Tools use their own configuration. Secrets are kept out of the environment, and output is redacted before it is kept or shown. Output is not shared with AI features.
- **Validation.** Names and versions are checked per ecosystem so they cannot pass for options, paths or URLs. Edits must stay inside the project.
- **Bounds.** 4 commands and 8 edited files per plan, 4 MiB per edit, 10 minutes per command, 16 MiB of output, 200 kept output lines, 1,000 results, 8 kept runs and 16 waiting plans. A copy holds at most 20,000 files and 512 MiB.
- **One change at a time** per project.
- **Trust.** Revoking trust cancels runs in that folder.

## Commands

`packages.outdated`, `packages.audit` and `packages.restore` plan the operation for every project and leave the plans for review. `packages.cancel` stops running operations. `packages.search`, `packages.add`, `packages.update` and `packages.remove` are carried out by the frontend, which asks for the project, the package and the version.

## Limits

- **Previews:** Yarn 1 has no lockfile-only mode, so it installs into the preview copy (with scripts off). `dotnet package update` (an update without a version) restores in the copy, and so may run MSBuild targets; it asks for consent to run code. An update with a version is still offered.
- **Configured audits** are tested against the tools' documented report formats. Conan's "no token" path is verified with the real tool; a scan with a token, and Dependency-Check runs (which need the plugin and NVD data), are not run in CI. Dependency-Check's first run downloads its data and can exceed the 10-minute command limit: run it once from the command line.
- **Text edits** (Maven, Gradle, Conan, requirements files, vcpkg removals) do not update lockfiles. The plan says which lockfile goes stale.
- **NuGet** queries read the last restore and pass `--no-restore`, which needs the .NET 10 SDK or newer.
- **Not offered:** versions for Cargo and vcpkg, outdated for Yarn 2+, Gradle and vcpkg, audits for Poetry and vcpkg, search for Python, Maven and Gradle, restore for Gradle, edits of `conanfile.py`, updates of vcpkg ports.
- **Frontends:** the actions on the Dependencies nodes and in the dependency tool window, and the review of changes, are built by the native workbench. The WebView workbench is not extended.
