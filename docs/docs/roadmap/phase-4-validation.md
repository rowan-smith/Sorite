---
title: Phase 4 validation
---

# Phase 4 validation

:::info[In progress]

Authorised by the owner on 2026-12-18 ([owner brief](./phase-4.md#authorisation)). Baseline: `main` at `b2cf944c`, the Phase 3 squash merge. Requirements: [Phase 4](./phase-4.md); inherited items: [Phase 4 handoff](./phase-4-handoff.md). A package is marked done only with the evidence in its section below. Performance figures are advisory and never a gate.

:::

## Integrated baseline {#baseline}

| Item | Value |
|---|---|
| Integrated baseline | `b2cf944c2a8f9222fab51e27af05fb42ac0dc802` on `main`: "Phase 3: Feature expansion, native workbench, platform foundations and Sorite branding (#5)", squash-merged by the owner on 2026-12-18 |
| Phase 3 pull request head | `ec123255` (pull request #5); its tree is identical to `b2cf944c`'s |
| Accepted Phase 3 revision | `29b47db9` ([acceptance](./phase-3-acceptance.md#owner-final-acceptance)) |
| Difference between `29b47db9` and `ec123255` | One commit, the owner-acceptance closeout: 11 documentation and queue files (103 insertions, 109 deletions), no source code |
| Phase 4 branch | `claude/project-thread-d20nhx`, created from `b2cf944c` |
| Development history | Preserved, not rewritten: the full Phase 3 history is reachable from the pull request ref `refs/pull/5/head`; pre-rewrite hashes in earlier evidence map through `/evidence/history-rewrite-2026-12-17.txt` |

Equivalence check (2026-12-18):

```sh
git fetch origin main refs/pull/5/head:refs/remotes/pr5
test "$(git rev-parse pr5^{tree})" = "$(git rev-parse origin/main^{tree})" && echo SAME   # SAME
git log --oneline 29b47db9..pr5                                                           # ec123255 only
git diff --stat 29b47db9 pr5                                                              # 11 files, docs and queue only
```

Post-merge CI on `main`: see [post-merge CI](#post-merge-ci).

## Reconciliation (2026-12-18) {#reconciliation}

Reviewed: AGENTS.md, `.skills/README.md`, ADR 0098 and the frontend ADRs it amends, the [handoff](./phase-4-handoff.md), the Phase 4 queue and its DS, EM, AG and AW queues, and the [remaining roadmap](./remaining-roadmap.md).

**Outdated frontend statements corrected.** Pages that still described the WebView as the default or the native app as "the egui fallback":

| Page | Correction |
|---|---|
| [Phase 4](./phase-4.md) | Status in progress; principle now names the native workbench as default and the WebView as the browser and cloud foundation; owner brief added |
| `next-impl/phase-4/README.md` | Invariant on frontends follows ADR 0098; amendment 2026-12-18 with the owner's standing requirements |
| `next-impl/README.md` | Phase 4 marked authorised; the frontend feasibility track marked historical |
| `next-impl/native-frontend/README.md` | Default-frontend rule records the 2026-12-17 switch |
| [Remaining roadmap](./remaining-roadmap.md) | State table, decision table and confirmed decisions follow ADR 0098 |
| [Platform overview](../architecture/platform/overview.md), [extension platform](../architecture/platform/extension-platform.md) | Frontend roles |
| [History and file operations](../architecture/history-and-file-operations.md), [toolchains](../architecture/toolchains.md) | The native workbench has the Local History view and the Development Environment page |
| [Limitations](./limitations.md) | Native editor section renamed (anchor kept); engineering line names the native snapshot tests |

The rest of the [limitations](./limitations.md) page is still organised around the WebView editor; restructuring it around the native default belongs to the Phase 4 documentation pass (P4-001 review, [debt list](#p4-001)).

**Carried forward.** Every item in the [handoff](./phase-4-handoff.md#carried-requirements-and-approved-deferrals) keeps its destination. In addition:

- Unsafe-policy packages UP-004 to UP-007 (`next-impl/unsafe-policy/`) remain open and are taken by the owner of the shared crates when their prerequisites are met ([ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)).
- The known defects listed in the handoff are triaged in P4-001.

## Post-merge CI {#post-merge-ci}

Pending; recorded before the first Phase 4 push.

## P4-001: Phase 3 reconciliation, architecture review and dogfooding corpus {#p4-001}

In progress.
