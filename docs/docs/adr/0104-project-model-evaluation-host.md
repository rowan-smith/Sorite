# 0104: Evaluated project models and the evaluation host

- Status: Accepted (owner, 2026-12-20, at the P4-010 checkpoint; proposed P4-008, 2026-12-19)
- Date: 2026-12-19
- Builds on: [0103](./0103-logical-project-model.md) (logical project model), [0054](./0054-subsystem-ownership.md) (subsystems), [0020](./0020-dotnet-vertical-slice.md) (.NET slice)

## Context

Static reading cannot answer everything about a project. MSBuild applies conditions, imports, `Directory.Build.*`, central package management and SDK-computed properties, and a multi-targeted project has different references per target framework. Cargo resolves targets, features and build scripts. Only the ecosystem's own tool gets these right, and running it executes logic the project controls. Phase 3 017 added a trusted `evaluate` task for .NET that wrote a result file into `obj/` and fed a few properties back to discovery. P4-008 needs evaluated facts in the shared project model, for Rust and .NET now and for Java, JavaScript, Python and C++ in P4-009.

## Decision

1. **Providers drive, the core runs.** A project provider that can evaluate says so with `evaluation_consent` (the text shown before it runs) and drives the evaluation one command at a time: `evaluation_step(project, outputs so far)` returns the next command or none, and `read_evaluation(project, outputs)` turns every output into `ProjectFacts` with origin `Evaluated` and the list of files the evaluation read (provider contract 3.17). The provider sees outputs only; it never starts a process itself.
2. **The host is the project's own tool, run one-shot under supervision.** Each step is a supervised process (the shared `tool_runs` path: no input, captured output of at most 16 MiB, standard error tail, a 120 s deadline, cancellation, secrets kept out of the environment, the toolchain service's PATH). One worker thread per evaluation runs the steps; at most 64 steps, at most 2 evaluations at once (a third is refused with a message). No resident evaluation service is kept: when the last step ends nothing stays loaded, which is the strongest form of "unloaded when idle". The process supervisor itself is created on the first evaluation.
3. **.NET: MSBuild through the project's SDK, evaluation only.** `dotnet msbuild <project> -getProperty:… -getItem:… -nodeReuse:false` with MSBuild server and node reuse off. `dotnet` follows `global.json` from the project folder, so the project's own SDK evaluates it (013B selection, never changed). No `-t`, `-restore` or `build`: no target runs, nothing is restored, downloaded or written. A project whose `TargetFrameworks` lists several frameworks is evaluated again once per framework (`-p:TargetFramework=…`), giving one variant per framework with its own references, packages (central versions applied) and defines. The exchange is MSBuild's own JSON (`Properties`, `Items`), versioned by the property and item lists in the provider. The runtime requirement is the project SDK itself; there is no separate evaluation runtime to resolve, unlike csharp-ls whose `service` runtime is resolved apart from the project SDK.
4. **Rust: `cargo metadata --format-version 1 --no-deps --offline`, then `rustc --print cfg`.** No dependency resolution or download, no build, no build script. Features become variants (the default set, then each feature) carrying their `cfg` values; build scripts and proc-macro crates are marked in metadata.
5. **Permission and consent.** Evaluation needs the workspace execution permission of the project's root, checked when it starts; it is refused (and the provider is not even asked for a step) in a restricted folder, stops when the permission is withdrawn, and is never started by opening a folder or by discovery. Frontends show the provider's consent text before calling `evaluate_project`.
6. **Freshness without polling.** A result names the files it read (at most 256, absolute). A watcher change to one of them, or one seen while the evaluation ran, marks it stale: the model then shows the static facts again with "changed since the evaluation: evaluate again", never a mix of old evaluated and new static facts. A failed evaluation shows the static facts with the failure as the first unresolved note. Results are kept per project (at most 256, oldest dropped), dropped with their project or folder, and not persisted across restarts.
7. **Static facts are honest.** Without evaluation, Cargo facts are marked partial; .NET facts are static unless something depends on a condition, a property or `Directory.Build.*`, in which case they are partial and each case is listed.

## Consequences

- P4-009 ecosystems plug in the same way (Gradle, Maven, CMake file API, `tsc --showConfig`, Python build backends) without core changes.
- The Phase 3 `evaluate` task stays for tasks and test discovery that read its file; the model no longer depends on it. Retiring it is a follow-up once those consumers read the model.
- Evaluating a large solution costs one MSBuild start per project (about 0.5 s each on the development VM) and one more per extra framework. Sixty-four steps cap a single evaluation; larger solutions list the projects left out as unresolved.
- Defines computed by targets (for example `NET8_0`) are not in evaluation results; only those set by properties are.

## Alternatives considered

- **A resident MSBuild host (MSBuildLocator plus the MSBuild API in a .NET process speaking a Sorite protocol).** More precise (design-time builds, items with full metadata) and faster for many projects, but it needs a shipped .NET helper, a runtime choice for that helper, loading the project SDK's MSBuild assemblies across versions, and a long-lived process with project code loaded. Deferred: the one-shot `-getProperty` interface is stable since SDK 8 and needs nothing shipped. Revisit if large-solution measurements (P4H-009) show the per-project start cost matters.
- **Run evaluation at discovery in trusted folders.** Rejected: opening a folder must never execute project logic, and trust alone is not consent to start build tools on every manifest change.
- **Design-time build (`-t:ResolveAssemblyReferences` and friends).** Rejected for P4-008: it runs targets, may restore and write `obj/`.
