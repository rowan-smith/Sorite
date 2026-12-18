---
title: Dependencies and packages
---

# Dependencies and packages

See what your projects depend on, find out why a package is there, and add, update, remove, audit or restore packages with each ecosystem's own package manager. Nothing is installed or changed until you review and confirm it.

## Look at the dependencies

Open the **Dependencies** tool window, or expand **Dependencies** under a project in the project tool window.

- The graph is read from the manifests and lock files without running anything (**Refresh Dependencies**). **Resolve Dependency Graph** asks the tool for the fully resolved graph where it has one (for example `cargo metadata`, Maven, Gradle); **Cancel Dependency Resolution** stops it.
- For each package: its version, depth, the paths that bring it in, and duplicates (one name at several versions) and cycles across the graph.
- Jump from a requirement in a manifest to its lock-file entry and back.
- A package's details (description, licence, links) come only from the files and tools on your machine, never looked up online. **Inspect** opens its installed folder, or an archive inside the open folders in the [artifact inspectors](./artifacts.md).

![The Dependencies view for a .NET test project: Shop.Tests with its project reference and three NuGet packages and their required versions.](/img/docs/guides/dependencies/dependencies-dark.png)

## Change packages

**Search Packages…**, **Add Package…**, **Update Package…**, **Remove Package…**, **Check for Outdated Packages**, **Audit Packages for Vulnerabilities** and **Restore Packages** work the same way:

1. Sorite **plans** the operation: which commands would run, which files change, whether it uses the network and whether project code (lifecycle scripts, build backends) could run. Planning runs nothing.
2. You **consent**: to the network if it is used, and separately to running code if it may. Operations run only in a [trusted folder](../architecture/security.md).
3. Changes run in a **copy** of the project; the files that differ come back as a proposal, with a summary of what changes in the dependencies, for you to review and apply.
4. Progress and the outcome appear in [notifications](./notifications.md); **Cancel Package Operations** stops a run.

:::warning[Restore installs]

**Restore Packages** is the only operation that installs packages into your project, and it says which code it runs (for example npm lifecycle scripts). Nothing runs on open, on a file change or on a timer.

:::

## Audits

An audit names its source (RustSec, the GitHub Advisory Database, OSV, PyPI, the NVD) and ends in one of four outcomes: **successful** (an empty list means the source knows of nothing), **incomplete** (some packages were not checked; never shown as clean), **unavailable** (says what is missing, such as a lock file or a tool) or **failed**. Maven, Gradle and Conan audits use only what your build already configures.

## What each ecosystem offers

Cargo, npm, pnpm, Yarn, uv, Poetry, requirements files, NuGet, Maven, Gradle, Conan and vcpkg are supported, each through its own commands. What is offered for each, and what is not (for example no outdated check for Gradle, no audit for Poetry), is listed in [Package operations](../architecture/package-operations.md#what-each-ecosystem-does).

Detail: [Dependency graphs](../architecture/dependencies.md).
