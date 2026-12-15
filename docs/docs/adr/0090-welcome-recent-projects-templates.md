# 0090: Recent projects shared by windows, file-only project templates, and context menus from the command registry

- Status: Accepted with amendments (2026-12-15, by the owner), Phase 3 035
- Date: 2026-12-15
- Builds on [0051](./0051-contribution-registries.md) (registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes), [0054](./0054-subsystem-ownership.md) (subsystems); design: [Welcome, projects and context menus](../architecture/welcome-and-projects.md)

## Context

Phase 3 035 asks for a welcome page that starts no services, recent projects (canonical identity, pin, label, availability, dedup, relocate, clear without deleting data), a startup policy, new projects from registered templates, clone, context menus through the command registry, settings import and export without secrets, multi-window conflict protection and clickable status items.

## Decision

1. **Recent projects are a core subsystem with their own file.** `RecentProjectsState` keeps `<config>/recent-projects.toml`, versioned, with entries keyed by canonical path. Every change re-reads and writes the file under a short lock (`create_new` lock file, stale after 10 s), so windows merge their changes. A newer format is read-only; a damaged file is set aside. The old `workbench.toml` list is migrated once. Changes mark `Invalidation::RecentProjects` (vocabulary 1.15).
2. **Startup is a plan, not an action.** `startup.mode` (`welcome`, `reopenLast`, `restoreSession`) and `Ide::startup_plan` say what to open; an explicit folder wins; only editor tabs are restored.
3. **Templates describe files and never run anything.** Contract `sorite.project.templates` 1.0 (provider trait and registry per ADR 0051). The core checks every scaffold (names, paths for every platform, bounds) and writes it into a staging folder renamed into place; the target must not exist.
4. **Cloning into a picked folder is allowed only for operations that create a new folder there.** Such a run is not decided by a folder's trust: the repository does not exist yet, and only the person's own Git configuration may run, which the reviewed plan lists. Caller rules still apply.
5. **Context menus come from command metadata.** Commands name their menus (new `MenuLocation::RecentProjectContext`) and a group from a fixed list. `Ide::context_menu` uses the same availability judgement as command dispatch.
6. **Settings move through the catalogue.** Export leaves out secret settings, credential-looking values and URLs with user information; import applies each value through its validated setter and never changes read-only settings.

## Consequences

- Recent projects work across windows without a coordinating process; the cost is one small file read and write per change.
- The WebView frontend gets none of the new menus or screens; it skips the new menu location.
- Window layout state in `workbench.toml` still has last-writer-wins semantics (an outstanding limitation).
- A core API is not a finished feature: the welcome page, project selector, context menus and status bar actions are complete only when the native frontend ships them.

## Owner decision (2026-12-15): amendments

1. **Tool-based templates are approved** (`cargo new`, `dotnet new` and other ecosystem-native generators), alongside file-only templates, in the same registry. They need explicit execution consent with a preview of the command, working folder and destination; registered providers and structured arguments; the existing task supervision; no implicit downloads, installations, dependency restoration or network access; staged creation where supported, never overwriting an existing project; bounded output, cancellation and clean-up; and no automatic trust or language-service activation that bypasses the trust policy. Ecosystem-native templates are preferred where they make more accurate projects than static scaffolds.
2. **Recent projects stay conflict-safe across windows**, and an active writer must never lose its lock to another window's stale-lock recovery.
3. Remaining last-writer-wins layout persistence is recorded as a limitation.
4. The welcome page, project selector, context menus, HTTP client and documentation views are coordinated with the native frontend thread.

## Alternatives considered

- **Keep recent folders in `workbench.toml`.** Rejected: that file holds layouts that change often, and a lock around it would serialise unrelated writes.
- **Require trust of the picked folder for a clone.** Rejected: trust is about a folder's own code, and the clone target does not exist yet; asking would train people to trust arbitrary parent folders.
