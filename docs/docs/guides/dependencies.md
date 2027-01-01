---
title: Dependencies and packages
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Dependencies and packages

See what your projects depend on, find out why a package is there, and add, update, remove, audit or restore packages with each ecosystem's own package manager. Nothing is installed or changed until you review and confirm it.

## Look at the dependencies

Open the **Dependencies** tool window, or expand **Dependencies** under a project in the project tool window.

- The graph is read from the manifests and lock files without running anything (**Refresh Dependencies**). **Resolve Dependency Graph** asks the tool for the fully resolved graph where it has one (for example `cargo metadata`, Maven, Gradle); **Cancel Dependency Resolution** stops it.
- For each package: its version, depth, the paths that bring it in, and duplicates (one name at several versions) and cycles across the graph.
- Jump from a requirement in a manifest to its lock-file entry and back.
- A package's details (description, licence, links) come only from the files and tools on your machine, never looked up online. **Inspect** opens its installed folder, or an archive inside the open folders in the [artifact inspectors](./artifacts.md).

![The Dependencies view for a .NET test project: Shop.Tests with its project reference and three NuGet packages and their required versions.](/img/docs/guides/dependencies/dependencies-dark.png)

## Versions beside the manifest (Dependency Version Lens) {#version-lens}

Turn on **Dependency Version Lens** in **Extensions** to see, at the end of each dependency's line in a manifest, what is known of it:

- the version in use, from the lock file, when the line does not say it itself, or why no package was found;
- a newer version, and whether the requirement allows it;
- advisories, as a warning.

<ThemedImage
  alt="A package.json with a note after each dependency: the version in use, the newest that fits and the newest of all, and a warning with the number of advisories"
  sources={{
    light: useBaseUrl('/img/docs/guides/dependencies/version-lens-light.png'),
    dark: useBaseUrl('/img/docs/guides/dependencies/version-lens-dark.png'),
  }}
/>

**Nothing is asked by itself.** Opening a manifest reads files only. Newer versions and advisories come from the last **Check for Outdated Packages** and **Audit Packages for Vulnerabilities** that you ran, and stay until you close Sorite. An answer older than a day says its age, and an answer about a version that you no longer use is not shown.

Click a note, or run **Show Dependency at Caret** from the command palette or the editor's context menu, for the whole of it. From there you can plan an update, ask for newer versions or advisories, and go to the lock file's entry. Each of these questions and changes is a plan in the **Dependencies** window that you read and confirm first, as [below](#change-packages).

<ThemedImage
  alt="The popup of a dependency: the version in use, the newest version, the advisories with links, and buttons to update, to check and to show the lock file's entry"
  sources={{
    light: useBaseUrl('/img/docs/guides/dependencies/version-lens-popup-light.png'),
    dark: useBaseUrl('/img/docs/guides/dependencies/version-lens-popup-dark.png'),
  }}
/>

It works in the manifests of every ecosystem [below](#what-each-ecosystem-offers) that Sorite reads, as far as that ecosystem's package manager can answer. A line you edit has no note until you save the file; the others keep theirs. In **Settings**, **Extensions**, **Dependency Version Lens** you choose which of the three parts are shown.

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
