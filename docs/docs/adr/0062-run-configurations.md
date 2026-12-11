# 0062: Run configurations owned by the core, stored shared, private and secret

- Status: Proposed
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

- Shared files are safe to commit; secrets stay on one machine in an owner-only file. The operating system's credential store is not used yet.
- Run and Debug go through one path, so what is previewed is what runs.
- The lasting-task limit rose from 2 to 4 so a compound of a backend and a frontend can run beside a build.
- Secret values are masked in kept task output.
- Attach and several debug sessions wait for 019; debug adapters do not get the configuration's environment yet.

## Alternatives considered

- **Reuse another editor's launch file format.** Rejected as the stored format: it mixes debugger-specific fields with shared ones and has no secret references. An importer can be added later.
- **Store secrets in the shared file, encrypted.** Rejected: the key would have to live somewhere, and a shared file is easy to leak.
- **Let frontends start compound components themselves.** Rejected: it would bypass trust and limits and break the single lifecycle.
