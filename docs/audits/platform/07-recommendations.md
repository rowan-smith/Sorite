# 07. Recommendations and roadmap

- Audit: Platform Architecture and Extensibility Audit
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`)
- Status: recommendations for owner review. Nothing here is approved, and nothing was changed in product code. Any item that alters a boundary needs a proposed ADR and the owner's acceptance first ([AGENTS.md](../../../AGENTS.md)).

## How to read this

Priorities follow the owner's definitions:

- **P0**: architectural blockers. Here that means decisions which, if left open, cause the phases already queued to build more of the wrong shape. They are decisions and rules, not large builds.
- **P1**: address before stabilising any public extension API.
- **P2**: improvements during subsequent development.
- **P3**: optional future improvements.

Each item names its evidence (finding ids from documents 01 to 06), the smallest useful step, and where it fits the existing queues in [remaining-roadmap.md](../../docs/roadmap/remaining-roadmap.md). Effort is a rough size: S (days), M (one to two weeks), L (longer). Sizes are estimates, not commitments.

## What the audit does not recommend

Stated first, because the owner asked for restraint:

- No runtime choice. WebAssembly, native libraries, subprocess extensions, JavaScript runtimes and external AI protocols are all left open, except that native in-process libraries stay rejected as ADR 0005 and ADR 0042 already say.
- No break-up of `ide-core` into many crates.
- No event bus, service locator, dependency-injection container or asynchronous runtime.
- No hooks on the typing path.
- No frontend change. ADR 0029 stands; the feasibility experiment stays an investigation.
- No pause of Phase 3. The P0 items are sized to run beside it.

## P0: architectural blockers

### R-01. Adopt a registration rule for every contribution point

- **Evidence:** 02 B-2, 02 B-4, 04 D-1.
- **Problem:** `CONTRACTS` names 30 contracts; only languages and version control have a trait and a registry. Everything else is methods on `Ide` and `match` statements. Phase 3 018 to 036 adds eight more contract families.
- **Recommendation:** record, as a proposed ADR, the rule that every contribution point has a core registry which first-party features populate at start-up, and that registry items follow the shape rules of 02 (owned data, cancellable, generation-checked, classified, proposals for writes). Amend the remaining Phase 3 packages that introduce a contract (018, 021, 026 to 029, 031, 034, 035, 036) with one acceptance line: "the contract has a provider trait and registry, and the first-party implementation registers through it".
- **Smallest step:** the ADR and the queue amendments. No code.
- **Effort:** S. **Fits:** before 014, or at the 013E checkpoint with ADR 0042.

### R-02. Decide that the core emits typed invalidation events

- **Evidence:** 01 A-7, 04 D-2, 06 P-2, 03 C-4.
- **Problem:** the core emits `IdeEvent::Changed`; the session host derives about 25 typed events from sixteen fingerprints per job. No other consumer can observe changes, and each new subsystem adds another fingerprint.
- **Recommendation:** decide (ADR) that the session host's `Event` vocabulary moves into the core as coarse invalidations that carry identity and never content, and that new subsystems emit them directly from now on. Migrate existing subsystems opportunistically; the fingerprint code can be deleted one reporter at a time with the existing bridge tests as the safety net.
- **Smallest step:** the ADR, plus the rule for new subsystems. First migrations: tasks, terminals and AI, which already keep version counters.
- **Effort:** S for the decision; M spread over later packages. **Fits:** decision now; migrations inside the packages that touch each subsystem.

### R-03. Bring the paper half of the extension runtime evaluation forward

- **Evidence:** 02 B-9, 02 "Execution model options", 05 S-4, 06 P-6.
- **Problem:** P4-036 evaluates execution models near the end of Phase 4, priority P2, after about fifteen contracts have been written for in-process Rust consumers only.
- **Recommendation:** split P4-036. Part one, now, is a written evaluation with no prototype: requirements, the shape rules, the measurement plan of 06 P-6, the licensing question (05 S-11) and the candidate list. Its output is constraints on contract design, not a runtime. Part two, the measured prototypes and the choice, stays where it is or moves earlier at the owner's discretion.
- **Smallest step:** a roadmap amendment and the evaluation document under `docs/docs/roadmap/`.
- **Effort:** S to M. **Fits:** beside Phase 3; must finish before 026 (the first large new contract family) to be useful.

## P1: before stabilising public extension APIs

### R-04. Amend and proceed with ADR 0042 (ecosystem crates)

- **Evidence:** 01 A-3, A-4, A-5.
- **Recommendation:** accept the ADR's shape, with three amendments for 013D:
  1. Remove the leaks while extracting: named `ServerConfig` constructors move to their ecosystem crates; the provider contract gains the questions the core currently answers itself (manifest file names to watch, client-side lens command names, environment prefixes for a launch, whether a single file can be debugged), replacing `is_manifest` in `ide-core/src/watch.rs`, the server names in `CLIENT_LENS_COMMANDS`, `ALLOWED_PREFIXES` in `ide-process`, and the two `== "python"` checks in the frontends.
  2. Place cross-cutting types (cancellation, ids, capability header) in the shared contracts home of R-05, not in a language-named crate.
  3. Add the metadata test the ADR already plans, extended to assert that `ide-process`, `ide-text`, `ide-vcs`, `ide-debug`, `ide-terminal`, `ide-extensions` and `ide-ai` keep zero dependencies on language crates.
- **Effort:** already planned (013D); the amendments add S to M. **Fits:** 013D and 013E.

### R-05. Create one home for shared contract types

- **Evidence:** 01 A-5, 04 D-3, D-8.
- **Recommendation:** one dependency-free leaf holding the cancellation token (with deadline), qualified id and contract id validation, version and capability header, access class and caller identity, the typed event enum, and the plain-data proposal model. Types and validation only. Decide its location (grow `ide-extensions::contracts`, a new small crate, or a broader `ide-language-api`) at the 013E checkpoint. Replace the four cancellation types with it as crates are touched.
- **Effort:** M. **Fits:** with 013D.

### R-06. One access classification and caller identity

- **Evidence:** 03 C-5, 04 D-4, 05 S-2, S-3, S-7.
- **Recommendation:** define the five classes (event, query, command, proposal, privileged) and a small set of query sensitivities once; attach a class to every registry item; carry a caller on every registry invocation; keep the existing mechanisms (trust, epochs, `Authorization`, grants) as the enforcement. Map `ToolAccess`, `Operation` and `CommandPermission` onto it rather than adding a fifth vocabulary.
- **Smallest step:** an ADR with the mapping table from 04 D-4 and the caller rule.
- **Effort:** M. **Fits:** before 036 (AI expansion), which is the first consumer.

### R-07. Give commands registered handlers

- **Evidence:** 02 B-4.
- **Recommendation:** add a handler table to `CommandRegistry` so each subsystem registers its commands with their handlers; reduce the `match` in `Ide::execute_command` and the per-frontend fall-through for `NotHandledByCore` to UI-only commands declared as such.
- **Effort:** M, incremental by subsystem. **Fits:** any package that adds commands; 035 (desktop maturity) at the latest.

### R-08. Open the AI tool and context registries using R-01 and R-06

- **Evidence:** 03 C-3, C-2, 05 S-6.
- **Recommendation:** in 036, replace the closed `ToolInput` and `ContextRequest` enums with registered descriptors (schema, class, limits, handler). Register the existing eleven tools and eleven context sources first, unchanged in behaviour. Then add the semantic actions the core already has (rename, code action, organise imports as proposals; workspace symbols, outline, hierarchies as queries) and VCS history and blame. Apply the rules of 05 S-6 before any non-first-party registrant exists.
- **Effort:** M to L. **Fits:** 036, and P4-033.

### R-09. Move view and status contributions into the core

- **Evidence:** 02 B-3, B-8, 05 S-5.
- **Recommendation:** replace the `VIEWS` constant in the page with a core view registry (id, title, default dock, availability condition, kind). Add status items the same way. Adopt the rule that contributed UI is data rendered by first-party code, with isolated custom content as a separate, later decision. This also serves a native workbench if the feasibility work proceeds.
- **Effort:** M. **Fits:** 035, and before frontend feasibility Gate 2 so the experiment can assume it.

### R-10. Reserve manifest fields before promising a public format

- **Evidence:** 02 B-6, 05 S-3, S-10.
- **Recommendation:** in the next manifest format, reserve and validate (even if unused): `permissions`, activation events, per-contract version ranges, a host API version distinct from the manifest format, and resource limits. Settle one id namespace (`axiom.*` versus `sorite.*`, 01 A-6) with a documented migration, as formats 1 to 3 already do.
- **Effort:** S to M. **Fits:** P4-035 (extension API maturity), which should not be declared stable without them.

### R-11. Decide on declared protocol adapters

- **Evidence:** 02 B-5, 05 S-4.
- **Recommendation:** put to the owner, as a proposed ADR, whether a manifest may declare how to launch a user-installed language server or debug adapter (resolved through `PATH` or the toolchain service, started only in a trusted workspace, with one-time consent per tool, supervised like today's servers). This opens third-party languages and debuggers with no new runtime. It reverses a current rule and is a security decision, so it is the owner's call.
- **Effort:** M after approval. **Fits:** after 013E, when the toolchain service exists; independent of R-03 part two.

### R-12. Make the proposal model plain data and able to carry file operations

- **Evidence:** 04 D-6, 01 A-5.
- **Recommendation:** keep `lsp_types` at the LSP edge; make `EditProposal` Sorite's own serialisable type; add `ProposalSource::Extension`; allow one proposal to hold text edits and resource operations.
- **Effort:** M. **Fits:** 017 (existing languages) or P4 refactoring packages.

### R-13. Start owning state by subsystem inside `ide-core`

- **Evidence:** 01 A-2.
- **Recommendation:** no crate split. For new subsystems from 014 onward, and for existing ones when they are next changed, give each a struct that owns its fields and takes a narrow context (documents, trust, background, waker) instead of `&mut Ide`. `VcsState`, `TaskState`, `DebugState` and `SearchStateHolder` already exist as state holders; the step is moving their methods off `impl Ide`. Stop adding `#[path]` child modules of `session.rs`.
- **Effort:** continuous; S per subsystem. **Fits:** a rule in the Phase 3 README; P4-040 for the remainder.

### R-14. Resolve ADR statuses

- **Evidence:** 01 A-6.
- **Recommendation:** an owner pass over the 39 proposed ADRs to mark each accepted, superseded or still open. Until then no one outside the project can tell which boundaries are settled.
- **Effort:** S for the owner. **Fits:** the 013E checkpoint.

### R-15. Ask the SDK licensing question

- **Evidence:** 05 S-11.
- **Recommendation:** obtain a position on how AGPL-3.0-or-later and the contributor agreement apply to extensions under each candidate execution model. It is an input to R-03.
- **Effort:** owner. **Fits:** with R-03 part one.

## P2: during subsequent development

| Id | Recommendation | Evidence | Fits |
|---|---|---|---|
| R-16 | Route VCS background work through a bounded pool instead of 14 one-shot threads | 01 A-8 | Next VCS package (037) |
| R-17 | Extract the service lifecycle policy from the LSP manager when a second supervised service kind appears | 04 D-5, 02 B-7 | 013A, 026 or R-11 |
| R-18 | One outbound HTTP client and policy; one redaction module at the boundary | 03 C-9, 05 S-8 | 013C (managed downloads) adds the third client |
| R-19 | Environment allowlist from the launching provider, not a shared list | 05 S-9, 01 A-4 | With R-04 |
| R-20 | Core session owns and polls the AI session; frontends only render | 03 C-7 | 036 |
| R-21 | AI workflows as data (instruction, context recipe, answer kind) | 03 C-8 | P4-033, P4-034 |
| R-22 | Limits and snapshot reads for background callers of the owner thread | 06 P-3 | With R-08 |
| R-23 | Activation events honoured by the core; defer worker threads and `find_git` until first use | 06 P-4 | P4-035 |
| R-24 | Measure builds (both workspaces, clean and incremental) before and after 013D; consider Cargo features per ecosystem and a shared target directory | 01 A-9, 06 P-7 | 013D, 013E |
| R-25 | Generic bridge calls for registry-backed features instead of one command each | 04 D-9 | After R-01, R-02 |
| R-26 | Update `components.md` and the architecture overview to the real graph; rename remaining `axiom` crates and binaries | 01 A-6 | Any documentation pass |
| R-27 | Richer settings schema (enumerations, arrays, per-language scope) and a generated settings view | 02 B-3 | P4-035 |

## P3: optional future improvements

| Id | Recommendation | Evidence |
|---|---|---|
| R-28 | Third-party grammars in a sandboxed form, after measurement | 02 B-5, 01 A-4 |
| R-29 | Chrome theming within safe limits (trust and conflict banners excluded), icon themes, typography | 02 B-3 |
| R-30 | AI provider registry keyed by id, so new wire formats need no edit to `default_factory` | 03 C-6 |
| R-31 | Adapters between the tool registry and external agent or tool protocols, evaluated only after R-08 | 03 C-6 |
| R-32 | Extension identity, integrity, updates and revocation | 05 S-10; needs separate approval per the roadmap |
| R-33 | Extract `ide-lsp`, `ide-syntax`, `ide-structured` when a consumer needs them, as ADR 0042 says | 01 A-3 |
| R-34 | Debug visualisers and database drivers as provider contracts | 02 B-3; database tooling is gated on an owner decision |

## Suggested order

```mermaid
flowchart TD
  subgraph Now["Now, beside Phase 3 (decisions, no product code)"]
    R01[R-01 registration rule]
    R02[R-02 core events decision]
    R03[R-03 runtime evaluation, paper part]
    R15[R-15 licensing question]
  end
  subgraph E13["At 013D and 013E"]
    R04[R-04 ADR 0042 with amendments]
    R05[R-05 shared contract types]
    R14[R-14 ADR statuses]
    R24[R-24 build measurements]
  end
  subgraph Later3["Rest of Phase 3"]
    R06[R-06 access classes and caller]
    R07[R-07 command handlers]
    R09[R-09 view registry]
    R08[R-08 AI registries at 036]
    R11[R-11 protocol adapters, if approved]
  end
  subgraph P4["Phase 4"]
    R10[R-10 manifest fields at P4-035]
    R03b[R-03 part two: measured prototypes, P4-036]
  end
  Now --> E13 --> Later3 --> P4
  R06 --> R08
  R01 --> R07 & R09 & R08
  R03 --> R10 --> R03b
```

The first row is three short documents and one question. They cost days, change no product code, and decide whether the next sixty packages build toward a platform or away from one.

## Decisions requested from the owner

1. Accept, amend or reject R-01 and R-02 as rules for the remaining Phase 3 packages.
2. Approve splitting P4-036 and running its written evaluation now (R-03).
3. Confirm ADR 0042 with the amendments of R-04, and choose the home for shared contract types (R-05), at the 013E checkpoint.
4. Decide whether declared protocol adapters (R-11) are acceptable in principle.
5. Provide or commission the licensing position (R-15).
6. Decide where audit documents live. They are in `docs/audits/platform/` as requested, which is outside the Docusaurus site that AGENTS.md makes the home for documentation.

## Validation performed and not performed

- Performed: inspection of manifests, source, ADRs and roadmap pages at the pinned commit; counts by `wc` and `grep`, quoted with their locations.
- Not performed: builds, tests, benchmarks, prototypes, a Docusaurus build (these files are outside the site), and any review of branches other than the pinned one. The frontend feasibility branch was not inspected; its documents on the pinned branch were read.
- Not covered in depth: the TypeScript workbench beyond its structure, CI configuration, and dependency vulnerabilities.
