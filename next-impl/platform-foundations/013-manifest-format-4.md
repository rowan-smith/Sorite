# PF-013: Manifest format 4: permissions, activation, version ranges, ids and settings schema

**Task identifier:** PF-013. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** L (estimate). **Audit recommendations:** R-10, R-23, R-26, R-27. **Decisions:** ADR 0055 (direction approved; formal acceptance at 013E).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Reserve in the manifest, before more extensions are written, the fields every later tier needs: the host contract range, where the extension runs, permissions, activation events, dependencies and resource limits. Format 3 (Phase 3 005) declares capabilities and commands but has no permission, activation or compatibility model. First-party contributions use the same manifest shape so the contract is exercised daily.

## Prerequisites

- PF-005, PF-007, PF-010 and PF-011 complete. PF-003 read (its constraints may amend fields).
- ADR 0055 formally accepted at the 013E checkpoint (its direction is approved).

## Scope and affected components

- `crates/ide-extensions/src/manifest.rs`, `contracts.rs`, `lib.rs`; `crates/ide-core` extension loading and `builtin`; `crates/ide-schemas/schemas/` (the authored extension and settings schemas, existing); `crates/ide-core/src/config.rs`.
- Session-host `extensions.rs` and the extensions view.
- Docs: extension-platform.md, contracts.md, the extension authoring pages.

## Architectural changes

- Format 4 adds: `host` (contract version range), `runs_on` (ui or workspace), `permissions` (named, each with a reason string shown to the user), `activation` (events such as a language, a file pattern in the workspace, a command, a view becoming visible, start-up finished), `depends` (other extensions with version ranges), `limits` (declared ceilings the host may lower), and a richer settings schema (types, enumerations, ranges, scope, descriptions) from which a settings view can be generated.
- Lifecycle states with typed transitions: installed, resolved, inactive, activating, active, deactivating, failed, disabled. Tier 0 contributions activate by registering data; nothing executes.
- Resolution checks host range, dependencies (acyclic, bounded depth), contract versions and id uniqueness before anything registers; failure leaves the extension inactive with a diagnostic and never partially registered.
- Identifiers move to the `sorite.*` contract namespace and `publisher.name` extension ids consistently (the id part of R-26).
- Permissions map onto access classes and sensitivities from PF-005: an extension caller is granted exactly what the user approved, per workspace.
- Grants attach to a verified **installation identity and provenance** assigned by the host (`InstallId`, `Provenance`: source, content digest, verified signer when signing exists), never to the self-declared `publisher.name`, which is a display and addressing name only (ADR 0055 requirement).

## Implementation requirements

- Parse and validate format 4 with bounded sizes; keep reading format 3 by upgrading it in memory to format 4 with no permissions and eager declarative activation as today.
- Implement resolution, activation events and deactivation (unregister everything by origin, mark the registry invalidations).
- Consent: installing or enabling an extension that requests permissions asks the user through a native prompt listing permission and reason; grants are stored by the platform host against the `InstallId` and workspace; a new permission in an update asks again.
- Updates: grants carry over only when the host verifies the update continues the same installation (same source and, when available, same signer). Otherwise it is a new installation with no grants, even with an identical name. Two packages declaring the same name cannot both be active; the user resolves the clash and neither inherits the other's grants.
- A local folder installation is identified by location and digest; a change of content that alters permissions, declared executables or launch configuration asks again.
- `Caller::Extension` is constructed by the host from the `InstallId`; nothing in a manifest can set origin, caller or class.
- Convert the built-in contributions under `ide-core/src/builtin` to format 4 manifests registered at start-up as `Origin::BuiltIn` (trusted, no prompt).
- Generate the JSON Schema for format 4 and bundle it so manifests validate in the editor (existing structured-file support).
- A `validate` entry point usable by a future `sorite-ext` command returns all diagnostics with positions.
- Crash and failure handling for Tier 0: a manifest that fails validation after an update is disabled with its previous grants kept but unused.

## Migration and compatibility

- Format 3 manifests keep loading unchanged; a corpus test covers every existing manifest.
- Old identifiers are accepted as aliases for one format version with a diagnostic.
- P4-035 narrows to install, packaging, integrity, diagnostics view and the authoring guide.

## Security and performance requirements

- The manifest is untrusted input: size, depth, count and string bounds; fuzzed.
- An extension cannot grant itself anything; `Origin::BuiltIn` cannot be claimed by a file on disk outside the built-in set.
- Inactive extensions cost at most budget B-4 each; activation never runs on the typing path; nothing activates at start-up unless it declares the start-up event and is declarative.
- Dependency resolution is bounded and cannot loop.

## Required tests and benchmarks

- Parser unit tests and a fuzz target; format 3 corpus; resolution matrix (missing dependency, cycle, range mismatch, duplicate id).
- Activation event tests; deactivation leaves no registration behind (leak test by origin).
- Consent tests: new permission on update, per-workspace grants, denial.
- Identity tests: an unrelated package with the same `publisher.name` gets no grants; replacing a folder's content does not keep grants for changed permissions; a same-name clash is refused until resolved; a manifest claiming built-in origin is rejected.
- Idle memory with 0, 10 and 100 inactive synthetic extensions (B-4).

## Acceptance criteria

- Format 4 is documented with a bundled schema; built-ins use it.
- Lifecycle and resolution tests pass; no partial registration is possible.
- B-4 recorded; fuzz target in the scheduled tier.

## Explicit non-goals

- No executable code, no runtime, no packaging format, no signing, no registry, no update mechanism, no revocation: the owner deferred marketplace, distribution, signing and revocation. The identity record keeps room for a signer.
- No SDK and no SDK licence.
- No public stability promise: format 4 is experimental until P4-035.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: extensions-and-theming, security, architecture, fuzz-testing, platform-contracts.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-013 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(013): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
