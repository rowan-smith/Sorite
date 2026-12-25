# 0063: Run configurations owned by the core, stored shared, private and secret

- Status: Accepted by the owner on 2026-12-11, with the amendments below (proposed as 0062; renumbered because the native frontend queue took 0062)
- Date: 2026-12-11
- Builds on [0018](./0018-tasks-and-terminal.md) (tasks), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes) and [0054](./0054-subsystem-ownership.md) (subsystems); Phase 3 task 018

## Context

People run the same things every day: an API with a port and a database password, a frontend that must wait for that API, a test suite with a filter. Task settings lasted only for the session, and there was no way to start several programs together, to share a setup with a team without sharing passwords, or to debug the same thing that Run runs.

## Decision

- **The core owns run configurations.** A new subsystem (`run_configs`) loads, validates, edits and runs them; frontends show them and send commands. Changes are reported as the `RunConfigurations` invalidation.
- **Three stores with fixed precedence.** Shared `.sorite/run.toml` per folder (versioned TOML; can be committed; never a secret value), private `run-configurations.toml` per workspace in the user's configuration (overrides a shared entry with the same id, plus selection, default, favourites and order), and owner-only `run-secrets.toml` for secret values, referenced by name and read only when a run starts.
- **Nothing new runs programs.** Each component runs as a task through the shared task runner, or as a session of the shared debugger. Trust, limits, supervision, output parsing and the debugger's rules apply unchanged. A configuration names a toolchain as a requirement (`tool` or `tool>=version`), resolved to an installation, never as a path.
- **Validate twice.** At edit time each entry gets its issues; at the run boundary the same checks run again, with trust, secrets, toolchains and limits. A preview shows the resolved invocation with secrets masked.
- **Compounds are explicit.** Components start in the order their `after` lists give, independent ones together, each with a readiness rule (started, exited, output text, delay). A failure cancels what waits for it and leaves the rest visible. Stop ends only what the session owns.
- **Suggestions are derived, not a new provider method.** The `sorite.execution.suggestions` contract is served from the providers' discovered targets and tasks, so a provider gains suggestions without new code and nothing is evaluated to suggest.

## Consequences

- Shared files are safe to commit; secrets stay on one machine in a file only the person can read (see amendment 1). The operating system's credential store is not used yet.
- Run and Debug go through one path, so what is previewed is what runs.
- The lasting-task limit rose from 2 to 4 so a compound of a backend and a frontend can run beside a build.
- Secret values are masked in kept task output, whatever their length.
- Attach and several debug sessions wait for 019; debug adapters do not get the configuration's environment yet.

## Alternatives considered

- **Reuse another editor's launch file format.** Rejected as the stored format: it mixes debugger-specific fields with shared ones and has no secret references. An importer can be added later.
- **Store secrets in the shared file, encrypted.** Rejected: the key would have to live somewhere, and a shared file is easy to leak.
- **Let frontends start compound components themselves.** Rejected: it would bypass trust and limits and break the single lifecycle.

## Amendments 2026-12-11 (owner approval)

The owner kept the architecture: core ownership; separate shared, private and secret storage; the task runner and debugger as the only ways to run; suggestions derived from providers; execution contracts independent of language. The required improvements and who owns them:

| # | Requirement | Owner | Status |
|---|---|---|---|
| 1 | Secrets: private storage on Linux, Windows and macOS; never in logs, previews, diagnostics, notifications or shared files; no minimum length for masking; plan the operating-system credential store before production acceptance | 018 follow-up (storage, masking); Phase 3 036 (one shared credential store, also used by AI providers, and migration of `run-secrets.toml`); P4-041 verifies before production acceptance | Storage and masking done (below); credential store planned |
| 2 | Run and Debug consistent for environment, arguments, working folder, toolchain and secret references wherever the adapter supports them; unsupported options reported clearly | Phase 3 019 | Planned; today the preview notes that debug adapters do not get the environment |
| 3 | A custom command runs in its configuration's folder (its `root` label, or the folder whose file holds it), never implicitly the first one | 018 follow-up | Done |
| 4 | Compounds: bounded readiness timeouts, cancellation, cycle detection, clear failures, deterministic lifecycle; Stop ends only what the session owns | 018 follow-up (timeouts); cycles, cancellation, ownership already in 018 | Done |
| 5 | Keep the limit of four running tasks provisionally; review it in resource-management work | P4H-010 | Planned |
| 6 | Keep importers for other tools' formats and richer language-specific fields possible without changing the execution model | Any later importer (a reader into the existing import API); language fields come from providers through the native dialog | Constraint recorded |
| 7 | The configuration editor and toolbar through the unified UI and native frontend sequence; no new WebView features | Native frontend queue after UI-008 and NF-018 | Planned |

How 1, 3 and 4 were met:

- **Private secrets file.** Written through `ide-private-file`, which makes the new file private before any byte is written and checks every load; a file found readable by others is made private when loaded, with a warning to change the secrets. Unix (Linux, macOS): mode `0600`. Windows: a protected access list (nothing inherited from the folder) with one entry, full access for the current user, so the configuration folder can be anywhere.
- **Unsafe exception (owner decision 2026-12-11).** The Windows access list needs Win32 security calls, which are `unsafe`. This is register entry **E-01** of the [unsafe exception register](../development/unsafe-exceptions.md#e-01-owner-only-access-list-ide-private-file) under [ADR 0064](./0064-unsafe-rust-exception-policy.md): approved modules and operations, invariants, tests and exit (Phase 3 036) are recorded there.
- **Masking.** Every non-empty secret value is masked as `******` in kept output and in parsed lines, longest value first, in one pass. A long line kept in parts holds back enough bytes that a value is never cut in two, and a line is cut to its limit only after masking. A very short value may mask ordinary text too; that is the safe side.
- **Folders.** A custom command, and a configuration used as a step before, run in and relative to their configuration's folder, with that folder's trust.
- **Readiness timeouts.** A component that waits for output or for its exit has `timeout` seconds (default 300, 1 to 3600) to become ready; then it fails with "not ready within N s", its run is stopped and what waits for it is cancelled. The preview shows the time.

## Consequence note 2026-12-25 (DS-005)

Services joined as one more type, `service`, without a second way to run anything:

- What starts in a service is a task of the shared runner. Its command comes from the service's provider and is limited to what the extension declares ([ADR 0069](./0069-hosting-first-party-executable-providers.md)).
- "Stop ends only what the session owns" now covers what a run created in a service. Each run has a random mark, and only resources that carry it are removed.
- A new readiness rule, `healthy`, is answered by the service.
- The type needs the person's permission for the connection as well as the folder's trust. The first is not in any file, so a shared configuration cannot bring it along.
