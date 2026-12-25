# 0114: Extension profiles and suggestions

- Status: Proposed (2026-12-25), implemented by P4-035 as the owner asked on 2026-12-23. The owner decides whether it is accepted.
- Date: 2026-12-25
- Builds on [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) (enablement scopes), [0055](./0055-extension-platform.md) (permissions), [0103](./0103-logical-project-model.md) (project model).

## Context

Someone who opens an Entity Framework or Minecraft project cannot tell which extensions help with it. The host already knows a lot about the project: its language, the packages its manifests name, the frameworks they show. What was missing is a place that says "this kind of project goes with these extensions", and rules that keep a suggestion from becoming a decision.

## Decision

1. **A profile is data.** It has an id, a name, a kind, conditions and three lists: *baseline* (needed for support), *recommended* and *optional*. It is neither an extension nor a dependency. The host's own catalogue is `/extensions/profiles.toml`; a person can keep more in their configuration.
2. **Conditions are facts, not expressions.** `any` and `all` over a project language, a framework module, a direct dependency (with a version range) or a file name. A file name is weak evidence and marked so.
3. **Unknown is not absent.** A source that could not be read makes the answer unknown, and the page says why.
4. **Detection does not need the suggested extension.** It reads what the enabled language providers and framework modules already read. It runs no tool, starts no server and uses no network.
5. **Only a person turns things on.** Their choice becomes an ordinary preference in the scope they pick. No profile, file or suggestion changes a setting, grants a permission or disables anything, and a suggestion that no longer applies leaves the extension as it is.
6. **A repository may advise.** `.sorite/extensions.toml` names profiles, recommended extensions and extensions not to suggest. It is untrusted text: any other key refuses the whole file, and what it says is shown as the repository's.
7. **Formats.** Profile and advice files have their own `format` number, 1. Unknown keys are refused, so a new key needs a new number. The extension manifest does not change, and formats 5 and 6 load as before. Profiles inside third-party manifests would need a manifest key, and with it a new manifest format, a visible origin and a limit on ids. That is left for later; ids starting with `sorite.` are refused in every file that is not Sorite's.
8. **Missing extensions are named, not fetched.** There is no marketplace, so the page says *Not installed*.

## Alternatives considered

- **Let each extension say when it is useful.** An extension that is not installed could not speak, and any extension could advertise itself.
- **A small expression language for conditions.** It would have to be bounded, explained and versioned. The facts above cover every profile in the plan.
- **Turn on baseline extensions automatically.** Fewer clicks, but opening a folder would then change what runs.
- **Keep dismissals in the settings.** They are about this computer's folders, and would travel with exported settings.

## Consequences

- A new framework module or bundled extension can be suggested by adding lines to one file. CI refuses names that are not part of Sorite and an outdated published table.
- Phase 4E adds its extensions to this catalogue when it delivers them.
- Dependencies that only a build tool can compute stay unknown until the person resolves the project's dependencies.

## Validation

`crates/ide-extensions/tests/profiles.rs`, `crates/ide-core/tests/extension_suggestions.rs`, `crates/ide-workbench/tests/extension_profiles.rs` and the native test `a_suggested_extension_is_turned_on_from_the_profiles_page`. Evidence: [Phase 4 validation](../roadmap/phase-4-validation.md#p4-035-profiles).
