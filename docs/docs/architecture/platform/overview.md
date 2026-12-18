---
title: Platform foundations (specification)
sidebar_label: Overview
---

# Platform foundations: master specification

:::info[Status: Stage A to C delivered; checkpoint PF-016 on 2026-12-11]

The owner approved Phase 3A on 2026-12-10 and accepted ADRs 0050 to 0058 (0055 to 0057 at the 013E checkpoint). PF-001 to PF-015 are **Existing**; the [Phase 3A validation ledger](../../roadmap/phase-3a-validation.md) has the evidence and the PF-016 checkpoint. Still not selected, and each needing separate approval: an executable extension runtime, a remote transport, an external AI protocol and an SDK licence.

:::

Sorite's core is sound, but its platform is closed: almost every feature is wired by direct calls into one session object, so nothing outside Sorite's own source can extend it. This specification describes the foundations that turn it into a modular platform, where first-party features, extensions and AI integrations use the same narrow contracts, without giving up speed, memory, security or frontend independence.

It follows the [Platform Architecture and Extensibility Audit](https://github.com/rowan-smith/Sorite/tree/claude/project-thread-yyz7ay/docs/audits/platform) and answers each of its 34 recommendations in the [traceability matrix](../../roadmap/phase-3a.md#audit-recommendation-traceability).

## How to read the status words

| Word | Meaning |
|---|---|
| **Existing** | In the source at the commits below |
| **Accepted** | Decided by the owner (an accepted ADR or a recorded owner decision) |
| **Proposed** | Designed here or in a proposed ADR; needs approval |
| **Open** | Deliberately undecided; the page says what would decide it |

## Sources

| Source | Commit | Used for |
|---|---|---|
| Phase 3 working branch `claude/project-thread-yyz7ay` | `60f625a1c10c269fdb715904ddb527405d0439fc` (2026-12-09, Phase 3 013A, second commit) | Current implementation, queues and ADRs 0001 to 0043 |
| Audit pin | `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` | Findings and evidence |
| Native frontend plan, written on `claude/project-thread-hkfn62` and merged into the working branch at `e37d5bc` | `ada8ea816cf9307139e5ab8241530e0133540da1` | ADR 0044 as amended and accepted in direction, the migration specification and the NF queue; read only |
| `main` | `77b2f9398066446c4978b8052d33bad625fdb9dc` | Baseline |

### What changed since the audit

| Change | Effect on this plan |
|---|---|
| Phase 3 013 closed: `editorconfig.rs` and `linefiles.rs` joined `ide-core` (about 1,100 lines); [ADR 0043](../../adr/0043-supporting-files-in-the-core.md) proposed; the `sorite.files.*` contracts are implemented | Confirms audit finding A-2: features keep landing in the session. No recommendation changes. |
| Phase 3 013A added `crates/ide-toolchains` (about 2,300 lines). It depends only on `ide-process`, takes ecosystem probes **as data**, and runs discovery against a replaceable `Host` | A good model for a leaf crate. Its `Host` is the first execution-target abstraction in the code and is reused in [remote development](./remote.md). |
| Phase 3 013A second commit (`60f625a`): ecosystem probe files are data owned by each language provider and by the Git provider; `ide-core/src/tool_discovery.rs` (about 390 lines) activates ecosystems lazily and runs one cancellable worker per generation that produces an immutable snapshot | The probe data follows the registration rule already (providers contribute data, the core holds none). The discovery worker is a good example of the snapshot pattern required of subsystems, and is one more module on the session until [subsystem ownership](./crates.md) applies. |
| **ADR 0044 accepted in direction by the owner on 2026-12-10, with amendments** (native frontend branch): a native egui workbench, a toolkit-independent workbench model (`ide-workbench`) and editor view (`ide-editor-view`), and WebViews only on demand. The WebView workbench stays the production default, buildable and available, until the owner approves the switch. Migration has not started. | This plan stays frontend-neutral and now names the native workbench as its main consumer. The owner asked that shared crate changes be coordinated with this review: the native frontend queue consumes the decisions here (events, registries, contract types, command handlers, view contributions) and does not pre-empt them. See [ownership and coordination](../../roadmap/phase-3a.md#ownership-and-coordination-with-the-native-frontend-queue). |
| The owner's amendments to ADR 0044 strengthen remote readiness (environment-aware paths, document identities, revision synchronisation, unsaved changes, asynchronous workspace services, reconnection; the local editor never waits synchronously on a remote operation), require an enforceable security boundary for untrusted extension content on every platform, and ask for performance budgets split by layer | Reflected in [remote development](./remote.md), the [security model](./security-model.md#custom-content-and-preview-surfaces) and [performance budgets](./performance-budgets.md#budgets-by-layer). |

## The design in one page

```mermaid
flowchart TB
  subgraph callers[Callers, each with an identity]
    user[User through a frontend]
    first[First-party subsystems]
    ext[Extensions]
    agent[AI agents and workflows]
  end
  subgraph core[ide-core on the owner thread]
    access[Access check: caller, class, scope, epoch]
    reg[Typed registries: commands, providers, capabilities, presentation]
    subs[Subsystems that own their state]
    tx[Proposals and transactions]
    ev[Typed invalidation events]
  end
  callers --> access --> reg --> subs
  reg -- changes as proposals --> tx --> subs
  subs -- mark --> ev -- filtered, pulled --> callers
  edit[Typing and rendering: direct calls] --> subs
```

Six ideas carry the whole design.

1. **One small contracts crate.** `ide-contracts` holds the types every layer shares: ids, versions, cancellation and deadlines, caller identity, access classes, the invalidation enum, the plain-data proposal model and error kinds. It has no behaviour. See [crate architecture](./crates.md).
2. **Subsystems own their state.** `Ide` becomes a composition root. Each subsystem is a struct with its own fields that receives a narrow context, not `&mut Ide`. No break-up into many crates.
3. **Four typed registries.** Commands, providers, capabilities and presentation. First-party code registers native handlers at start-up with no isolation cost; extensions later register through the same registries as proxies. See [shared contracts](./shared-contracts.md).
4. **The core says what changed.** Coarse invalidation events carry identity, never content. Consumers pull data through permission-checked queries.
5. **Every call has a caller and a class.** Event, query, command, proposal or privileged, decided once in the core against trust, epochs and grants. AI and extensions cannot bypass it because there is no other way in. See [security](./security-model.md).
6. **Nothing new on the typing or rendering path.** Edits stay direct method calls. Contributions observe after the fact and answer asynchronously. See [performance budgets](./performance-budgets.md).

## Pages

| Page | Covers |
|---|---|
| [Crate architecture](./crates.md) | Current and proposed crates, every change, dependency rules, ownership, concurrency |
| [Shared contracts](./shared-contracts.md) | Registries, events, access, cancellation, versions, transactions, lifecycle, errors |
| [Interface definitions](./interfaces.md) | Proposed Rust shapes for the contracts |
| [Extension platform](./extension-platform.md) | Tiers, manifest, activation, permissions, limits, recovery, distribution, SDK, runtime candidates |
| [AI platform](./ai-platform.md) | Providers, agents, tools, context, events, workflows, interoperability |
| [Remote development](./remote.md) | Local frontend, local platform host, remote workspace host |
| [Security model](./security-model.md) | Trust boundaries, identity, isolation, integrity, injection, exfiltration, licensing questions |
| [Performance budgets](./performance-budgets.md) | Invariants, budgets, how regressions are judged |
| [Phase 3A roadmap](../../roadmap/phase-3a.md) | Packages, order, traceability, reconciliation with Phases 3 to 5, decisions |

Proposed decisions are recorded as ADRs [0050](../../adr/0050-platform-contracts-crate.md) to [0058](../../adr/0058-unified-proposals.md). Numbers 0045 to 0049 are left free for the Phase 3 and frontend threads.

## What stays as it is

- The shared Rust core, authoritative documents, one owner thread, explicit threads and channels, no async runtime in the core (Existing).
- Workspace trust, per-root epochs, authorise then re-check ([ADR 0011](../../adr/0011-trust-decisions-and-permission-epochs.md), Existing).
- Review before apply for every non-typing change ([ADR 0016](../../adr/0016-shared-edit-transactions.md), Existing).
- Declarative manifests with strict validation; native dynamic libraries rejected ([ADR 0005](../../adr/0005-extension-execution-model.md), [ADR 0042](../../adr/0042-ecosystem-language-crates.md)).
- Frontend roles: the native workbench of ADR 0044 is the default desktop IDE since 2026-12-17, and the WebView workbench is the foundation for the future browser and cloud IDE; both consume the same core and contracts ([ADR 0098](../../adr/0098-verification-policy-and-frontend-roles.md), [ADR 0029 amendment](../../adr/0029-frontend-roles-after-phase-2-5h.md#amendment-2026-12-17-native-default)).

## What this plan does not cover

A separate investigation looks at language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency (the indexing and project-model packages of Phase 4 and the measurement and efficiency packages of Phase 4H). Phase 3A is foundational platform work and **does not supersede that investigation**. It sets no memory target for language services, chooses no index or store, and designs no scheduler beyond the bounded worker pool its own subsystems need. Where the two meet (per-service accounting, the supervised-service policy, snapshot reads), Phase 3A provides the seam and the investigation decides how to use it.

## What is deliberately not designed

- No executable extension runtime is selected. Requirements and candidates are in the [extension platform](./extension-platform.md#execution-model-candidates).
- No external AI agent or tool protocol is selected. Interoperability is a requirement on the registries, not a protocol choice.
- No service locator, generic event bus, dependency-injection framework or universal provider trait.
- No remote implementation. Only the boundaries that keep it possible.
- No licensing commitment. Questions for the owner or counsel are listed in the [security model](./security-model.md#licensing-questions-for-the-owner-or-counsel).
