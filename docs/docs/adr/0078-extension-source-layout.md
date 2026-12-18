# 0078: Source layout for first-party extensions

- Status: Accepted (2026-12-12 01:29 UTC) as recommended, decisions D1 to D5 included; proposed earlier the same day.
- Date: 2026-12-12
- Builds on [0042](./0042-ecosystem-language-crates.md) (ecosystem crates), [0054](./0054-subsystem-ownership.md) (subsystems), [0055](./0055-extension-platform.md) (extension platform), [0071](./0071-first-party-functionality-as-bundled-extensions.md) (first-party functionality as bundled extensions) and [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) (deactivation); plan and audit: [Extension modularisation](../roadmap/extension-modularisation.md)

## Context

ADR 0071 made first-party features bundled extensions in the registry, but their source is split in two places: the manifest under `/extensions/<name>/extension.toml` and the Rust implementation under `/crates/ide-lang-*` (or inside a shared crate, as Git is inside `ide-vcs`). The owner asked (2026-12-12, "Architectural Refactor — Extension Modularisation") to co-locate each extension's manifest, crate, resources and tests under `/extensions/<category>/<name>`, to take the Git implementation out of `ide-vcs`, and to enforce the boundary between extensions and the host automatically, without any change to behaviour, identifiers, packaging or the single workspace.

## Decision

1. **One directory per bundled extension, under its primary category.** `/extensions/<category>/<name>/` holds `extension.toml` and, when the extension has compiled-in code, the crate (`Cargo.toml`, `src/`, `tests/`, fixtures and resources). The category directory is the extension's first declared category. A category directory exists only when at least one existing extension lives in it; none is created in advance.
2. **Package names, extension ids, provider ids, configuration keys, permissions and capability registration do not change.** Moves are path changes only. A new crate is created only where code is taken out of a shared crate (Git), and it gets a new package name, because the shared crate keeps its own.
3. **The shared crates stay in `/crates`.** Contracts, registries, the extension host, the core, process supervision, toolchains, VCS infrastructure, the debugger and terminal infrastructure, artifacts infrastructure and the language registry (`ide-languages`, which selects ecosystems at compile time through its Cargo features) are infrastructure, not extensions.
4. **Dependency boundary, enforced by a test over `cargo metadata`.** A package under `/extensions` may depend (normal, build and dev dependencies) only on the host contract crates listed in the plan (`ide-contracts`, `ide-language-api`, `ide-toolchains`, `ide-process`, `ide-text`, `ide-artifacts`, and `ide-vcs` for version-control providers) and on third-party crates. It never depends on `ide-core`, `ide-languages`, `ide-extensions`, `ide-ai`, an application crate, a frontend crate or another extension. No package under `/crates` depends on an extension crate except the aggregation points named in the plan (`ide-languages` for language ecosystems, `ide-core` for Git and the editor decoration providers, while those are still constructed by the session). The test replaces and widens the ADR 0042 dependency test.
5. **Still one workspace, one lockfile, one release.** The root `Cargo.toml` lists the new member paths; the WebView workspaces (`apps/desktop-web/session-host`, `apps/desktop-web/src-tauri`) and the native frontend experiment keep their own lockfiles and are refreshed in the same commit.
6. **Moves are commits of their own.** Each move commit contains only `git mv` renames plus the minimum path edits needed to build, so Git's rename detection carries other branches' edits across; documentation and tooling path updates follow in separate commits.

## Alternatives considered

- **Keep the split layout and only document it.** Leaves an extension's code and manifest in two trees; reviewers cannot see an extension's whole surface in one place.
- **A second Cargo workspace under `/extensions`.** Two lockfiles and two release processes; the owner ruled it out.
- **Rename packages to match the new paths** (for example `sorite-lang-rust`). Churns every `use` line, cache key and CI selection list for no behaviour; the owner asked to keep package names.
- **Create every category directory now.** Empty directories invite placeholder crates; the owner asked for categories only where implementations exist.
- **Move infrastructure crates under `/extensions`** (for example the VCS registry or `ide-languages`). Rejected by ADR 0071: infrastructure stays in the core.

## Consequences

- An extension's manifest, implementation, fixtures and tests are reviewed together, and the boundary test refuses a dependency on the core or another extension.
- Paths in CI, documentation, the queue files, the perf scripts and `.gitattributes` change once.
- Moving the source does not make anything newly disableable. Genuine deactivation for Git remains EM-009 (Stage B), as ADR 0071 and 0072 placed it; the plan records this as an explicit deferral.
- Branches that edit moved files merge through rename detection; the native frontend branch merges right after each move.

## Validation

Builds and the full functional, integration, security and real-toolchain suites pass at every move commit; the boundary test fails on a seeded forbidden dependency; startup, process-tree memory, idle CPU, typing latency and build times are measured before and after with the same harness and recorded in the plan's validation section without claiming an improvement the numbers do not show.

## Owner decision (2026-12-12)

The owner approved the plan and this ADR as recommended, with decisions D1 to D5 of the [plan](../roadmap/extension-modularisation.md#7-owner-decisions): the Git crate is `ide-vcs-git`; Git's "disabled is dead" behaviour stays in EM-009; rainbow brackets and indents stay one crate; AI model providers and native listings are deferred as listed; and the `next-impl` queue paths are updated in M6. The moves run between Phase 3 026 and 027.
