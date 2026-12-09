# 00. Executive summary

- Audit: Platform Architecture and Extensibility Audit
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`, 2026-12-09, "phase3(013): Markdown preview view in the WebView")
- Audit branch: `claude/project-thread-1mmru4`, created from the pinned commit; documentation only
- Scope: crate structure, extension architecture, AI integration and the contracts they share
- Method: read-only inspection. No product code was changed, nothing was built or benchmarked, and no runtime or protocol is chosen.

## Verdict

Sorite has a **healthy core and a closed platform**.

The engineering underneath is better than most projects at this stage: an acyclic crate graph, a UI-free core that two frontends already share, no `unsafe`, bounded resources everywhere, trust decisions with epochs that are re-checked before results apply, reviewed transactions for every non-typing change, and an AI boundary that only ever hands data to the model side.

What it does not have is extensibility. Today a third party can add a colour theme, map a file extension to a built-in grammar, add a regex highlight and add a command that inserts text. Everything else in the owner's table (language intelligence, tool windows, debuggers, test runners, AI tools, integrations) requires changing Sorite's source. That is a documented, deliberate position, not an oversight.

The risk is direction, not current quality. The contract table lists 30 capability contracts, but only two families (languages and version control) have a real provider trait and registry behind them. The rest are methods on one 70-field `Ide` struct. The next two phases add roughly fifteen more contracts in that same built-in style, and the evaluation of how extensions would execute is scheduled after them. If that order holds, Sorite arrives at Phase 5 as the monolith with an API attached that the owner wants to avoid.

The correction is small and mostly consists of decisions: three short rules adopted now, without pausing Phase 3 and without choosing a runtime.

## Health by workstream

| Workstream | Health | One-line reason |
|---|---|---|
| A. Crates and dependencies | Good, with one overloaded crate | Leaves are well shaped; `ide-core` (36,000 lines) owns everything and `ide-languages` mixes three concerns |
| B. Extension architecture | Sound foundation, no mechanism | Excellent manifest hygiene; no surface can run third-party logic; most contracts are names only |
| C. AI integration | Strong on safety, closed as a platform | Tools and context sources are closed enums; no events; no semantic actions |
| D. Shared contracts | Mostly present, locally and in duplicate | Transactions and stale-result rejection are exemplary; events are missing; cancellation exists four times |
| Security | Strong for today's threat model | No caller identity or extension permission model yet, because none was needed |
| Performance | Core is cheap; no idle headroom | WebView build idles at about 249 MiB against a 150 MiB objective, so any runtime must be on demand |

## The ten findings that matter

1. **Contracts are named, not implemented** (02 B-2). `crates/ide-extensions/src/contracts.rs` describes owners and consumers as text. Only `LanguageProvider` and `VcsProvider` are real contracts with registries.
2. **The runtime decision comes after the contracts it constrains** (02 B-9). P4-036 is late in Phase 4 at priority P2.
3. **The core does not say what changed** (04 D-2). It emits an unqualified `Changed`; the WebView adapter recomputes sixteen fingerprints after every job to produce typed events. No other consumer, including AI or a future native frontend, can observe state changes.
4. **`Ide` is a single owner of all state** (01 A-2). About 70 fields, 27 `impl` blocks and roughly 390 public methods. There is no internal boundary to confine anything to.
5. **Commands share metadata but not behaviour** (02 B-4). Dispatch is a `match` in the core and a second one in each frontend.
6. **AI tools and context are closed enums across two crates** (03 C-3). Eleven of each. The planned `sorite.ai.tools` and `sorite.ai.context` contracts have no methods yet.
7. **Four permission vocabularies and four cancellation types** (04 D-3, D-4). Each subsystem solved the same problem locally.
8. **Language knowledge has leaked into shared code in six places** (01 A-4), including the process supervisor's environment allowlist and both frontends.
9. **Views are a constant in the page** (02 B-3). A tool window cannot be contributed, even by first-party code, without editing a 2,827-line component.
10. **There is no memory headroom for an always-on extension runtime** (06 P-6). This constrains every execution model equally and argues for on-demand activation whatever is chosen.

## What is already right and should be copied

- **`ide-vcs`**: provider trait, capability negotiation, registry, a synthetic second provider in tests, provider-specific concepts kept inside the provider ([ADR 0034](../../docs/adr/0034-provider-neutral-version-control.md)). This is the pattern for every other contract.
- **Bundled language extensions use the public manifest**. First-party features consuming the same contribution contract as third parties already works for one surface.
- **The AI host boundary**: typed requests, data-only answers, scoped grants bound to epochs, proposals instead of writes. This is the model for extension permissions.
- **The transaction engine**: the write path for anything that is not typing.
- **The session host's event vocabulary**: coarse invalidations that carry identity, not content. It is the right event model in the wrong layer.
- **Proposed ADR 0042**: ecosystem crates, statically linked, extraction not rewrite. The audit supports it with three amendments.

## Recommendations in brief

Full detail, evidence and sequencing are in [07-recommendations.md](07-recommendations.md).

**P0, now, decisions only:**

- **R-01** Every contribution point gets a core registry that first-party features register through. Add one acceptance line to the remaining Phase 3 packages that introduce a contract.
- **R-02** The core emits typed invalidation events; new subsystems do so from now on.
- **R-03** Split P4-036 and write the runtime evaluation's requirements and measurement plan now, so contract shapes are constrained before they are built. The prototype and the choice stay later.

**P1, before any public extension API:** proceed with ADR 0042 with amendments (R-04); one home for shared contract types (R-05); one access classification with caller identity (R-06); command handler registration (R-07); open AI tool and context registries at 036 (R-08); a core view registry with data-driven extension UI (R-09); reserve manifest fields for permissions, activation and version ranges (R-10); an owner decision on declared protocol adapters, which would open third-party languages and debuggers with no new runtime (R-11); a plain-data proposal model (R-12); subsystem ownership inside the core without a crate split (R-13); resolve the 39 proposed ADRs (R-14); the SDK licensing question (R-15).

**P2 and P3:** eighteen smaller items, each tied to the phase package where it is cheapest.

## What the audit deliberately does not recommend

- Choosing WebAssembly, subprocesses, a JavaScript runtime or an AI tool protocol now.
- Splitting `ide-core` into many crates, or one crate per language.
- An event bus, a service locator or an asynchronous runtime.
- Anything on the typing path.
- Any change to ADR 0029 or to the status of the frontend feasibility experiment.

## Reconciling the three workstreams

The owner asked for one audit because separate ones might conflict. They converge instead:

- The crate work (ADR 0042) is about to move cancellation, ids and provider types. The extension and AI work need those same types in a neutral place. One decision at the 013E checkpoint serves all three (R-04, R-05).
- The extension surface and the AI tool surface are the same thing seen from two callers: a registry of classified, bounded, cancellable capabilities. Building it once at Phase 3 036 avoids an AI-only mechanism that extensions later duplicate (R-01, R-06, R-08).
- Events, wanted by AI, by extensions and by any second frontend, are one change in the core (R-02).

The single conflict found is with sequencing in the existing roadmap, not between workstreams: contracts are scheduled before the evaluation that should shape them (R-03).

## Limits of this audit

- Findings are from reading code at one commit. The branch has moved since; line numbers will drift.
- No performance number here is new. All are quoted from repository measurements taken in a container with software rendering.
- The extension runtime options were compared by reasoning, not by prototype.
- The TypeScript workbench, CI and dependency advisories were not audited in depth. GitHub reported open Dependabot alerts on the default branch during the push of this branch; they were not examined.
- These documents are in `docs/audits/platform/` as requested. [AGENTS.md](../../../AGENTS.md) places documentation under `docs/docs/`; moving them is a one-line decision for the owner.

## Documents

| Document | Purpose |
|---|---|
| [01-crate-architecture.md](01-crate-architecture.md) | Crate boundaries and dependency analysis |
| [02-extension-architecture.md](02-extension-architecture.md) | Extension capabilities, manifest and runtime options |
| [03-ai-integration.md](03-ai-integration.md) | AI hooks, tools and integration contracts |
| [04-platform-contracts.md](04-platform-contracts.md) | Shared infrastructure and ownership |
| [05-security-and-isolation.md](05-security-and-isolation.md) | Trust, permissions and execution boundaries |
| [06-performance-impact.md](06-performance-impact.md) | Memory, latency and start-up implications |
| [07-recommendations.md](07-recommendations.md) | Prioritised remediation and roadmap |
