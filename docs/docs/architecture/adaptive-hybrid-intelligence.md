---
title: Adaptive hybrid intelligence
---

# Adaptive hybrid intelligence

Owner-authorised specification, 2026-12-23. Implementation, settings defaults and performance outcomes are not yet established. Rust first; shared policy for all languages.

## Evidence and objective

The [Phase 4 baseline](../roadmap/phase-4-validation.md#p4-001-baseline) measured 4,006 MiB whole-tree PSS at semantic readiness on Sorite itself (rust-analyzer and descendants included); a separate small-document native idle workload used 129 MiB. Different workloads, Linux VM, not an attribution to the server alone. The [P4-006 declaration index](../roadmap/phase-4-validation.md#p4-006) already serves approximate symbols without LSP: the large Rust fixture stored 40,502 declarations in 9.5 MiB and looked them up in 13–20 ms. Reuse this foundation. Reduce unnecessary computation and retained processes while keeping normal active development responsive and semantic operations correct.

## Shared routing and ownership

Extend existing semantic entry points, provider registries, facts, index store, workers, lifecycle and invalidations. No parallel semantic subsystem, duplicated registry, frontend routing or new crate without demonstrated need. Language-specific capability declarations and configuration translation stay in language modules. Both frontends share core decisions.

Three paths: native text/syntax; persistent workspace declarations/project graph and validated provider exports; deep live LSP or approved compiler host. These are not new confidence classes. [ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md) governs Authoritative, Derived, Approximate and Textual; LSP is Derived, compiler-model facts may be Authoritative. [ADR 0110](../adr/0110-build-selection-reaches-language-servers.md) governs build-context readiness. Freshness, authority, scope and completeness are independent.

A deterministic operation policy chooses the least costly eligible source satisfying required authority, freshness, scope and completeness. Reuse existing types; carry request identity, revision, root/project, provider/version/generation, build target/features/toolchain context, cancellation and deadline. Return provenance, completeness and ready/partial/stale/unavailable reason. If cheap results suffice, do not query or start deep services. Otherwise provide labelled provisional results only where permitted and escalate asynchronously. Merge only current compatible results, conservatively deduplicate identities, and coalesce equivalent in-flight requests. Never silently substitute an approximation for a required semantic answer.

| Operation | Fast path | Deep path |
|---|---|---|
| Highlighting, brackets, syntax folds/selection, keywords/snippets | Existing syntax/text | Optional enrichment |
| Outline, symbols, structural search | Syntax/index | Label approximate; generated symbols may be absent |
| Completion | Keywords/snippets, labelled declaration candidates | Type/member/trait/auto-import/postfix results and edits |
| Definition, hover, references, hierarchies | Validated facts if sufficient, else labelled candidates | Exact resolution and complete semantic scope; never jump to guessed definition as exact |
| Diagnostics, semantic tokens, hints | Syntax diagnostics and colouring | Current provider/compiler results; never imply clean build while pending |
| Rename, safe delete, extract, import edits | Existing transaction/preview | Require provider-supported semantics and current required build context; refuse partial/stale/ambiguous facts, revalidate before applying |
| AI, impact, extensions | Bounded indexed context | Escalate only for required evidence and within permissions |

Do not mark unsupported operations implemented. Compiler checks remain necessary for compiler-only diagnostics. Do not reconstruct Rust type inference, trait resolution, macro expansion or borrow checking.

## Progressive requests and lifecycle

First editable frame never waits for analysis. Prioritize explicit interactive requests over speculative background work; debounce churn, cancel superseded requests, bound pending count/bytes/lifetime, reuse existing workers and service leases. Do not assume LSP cancellation interrupts server computation or viewport requests limit internal analysis. Immediate completion candidates must not steal focus, reset selected items or apply stale edits when deep results arrive. Explicit deep requests start/await an eligible service with cancellable progress and actionable failure; automatic decorations need not queue indefinitely. Protect current buffers, undo and revisions across restarts.

Extend [existing lifecycle](./lazy-loading.md). Start only for trusted/permitted roots and enabled providers. Browsing and sufficient local requests need not start a server; anticipate active language editing asynchronously where measured benefit justifies it. Share compatible root/server/context services; avoid per-file/per-crate servers and duplicate dependency graphs. Dormant, warming, active, retained, stopping reuse existing state machinery. Keep active/recently used servers warm; measured minimum residence, grace periods, hysteresis, bounded concurrency and backoff prevent restart thrash. Reclaim eligible cold services under memory pressure, never evict a leased service mid-request, kill arbitrary processes or interrupt debug/task ownership. If nothing eligible, report resource limits. Trust revocation and workspace close override retention; terminate owned descendants. Rehydrate current unsaved buffers and reject previous generations. Upstream semantic caches are not assumed to survive shutdown.

### Proposed policy modes

| Mode | Resource behaviour |
|---|---|
| Economy | Demand-oriented activation, less speculative warming, shorter measured idle retention; explicit reduced automatic checking only |
| Adaptive | Anticipatory activation, resource-aware retention, normal active-development semantic scope |
| Full | Eager permitted active workspace analysis, longer retention, full configured checking |

Reuse existing settings/profiles (not extension recommendation profiles). Persist explicit reversible choice, display actual readiness/scope and explain latency trade-offs. All modes retain trust, full explicit semantic actions on demand and identical mutation safety. Power Save Mode, provider disables and user resource constraints take precedence; document exact precedence. Keep baseline defaults until matched evidence and owner approval justify Adaptive. No guarantee of identical first semantic latency.

## Rust-first experiments

Use upstream rust-analyzer; identify installed versions and verify supported options against [configuration](https://rust-analyzer.github.io/book/configuration.html) and [LSP extensions](https://rust-analyzer.github.io/book/contributing/lsp-extensions.html). Independently test cache priming and thread counts, worker concurrency, syntax/query LRU capacities and automatic check scheduling. Verify effective configuration; distinguish requested/applied/verified and report unsupported settings. LRU is not a hard total memory ceiling. Test linked projects only with validated complete dependency context; do not split workspaces or silently exclude members, targets, features, macros, build scripts or generated code. Scoped automatic checks are explicit policy, not a substitute for full workspace checks on demand; Cargo check scope does not bound the internal semantic graph. Preserve build selection and correctness. Attribute Cargo, rustc, proc-macro workers and other descendants; coordinate equivalent concurrent checks only if input/scope/lifecycle match. No upstream fork, private API integration or custom analysis host authorised; separate evidence-backed ADR and approval required.

## Caches, security and recovery

Reuse persistent index and fact model. No arbitrary LSP reply persistence or cross-restart reuse of session identities. Semantic exports require provider-supported stable identities, dependency coverage, versions, schema, build context, revision/content and generation validation; invalidate on edits, toolchain/dependency/feature changes, trust changes and provider replacement. If inputs/provenance cannot be verified, query live. No new cache layer in Phase 4H; inventory existing cache bounds/eviction/duplicate data/reclamation. Handle missing, slow, crashed or refused providers and cancellation with honest partial status and nonblocking editing. Clear stale actionable diagnostics/edits. Preserve trust, no implicit installation, network or workspace-controlled execution, no unauthorized AI context transfer; bounded untrusted input.

## Validation and adoption

Compare A: post-Phase-4 baseline; B: native routing with unchanged server configuration; C: individual upstream tuning; D: adaptive lifecycle. Match repository, toolchain/server version, build context, trust, cache state, platform and workflow. Record cold/warm distributions (median/p95, peak), raw traces, failures and semantic coverage. Workloads: small/large Rust, Sorite itself, mixed-language/multi-root, browsing without semantic demand, active editing, first/warm completion, navigation, diagnostics, rename, trait/macro/generated code, feature switches, unsaved edits, repeated language switching, idle/memory pressure and long sessions. Prove shared routing using a second language fixture.

Measure first frame/editable document, first useful/full configured semantic readiness, input/frame and completion/navigation latency, CPU/IO, per-process and whole-tree memory (PSS where available; document differing platform metrics), peak/retained/reclaimed memory, restart count and warm-up penalty, queue cancellation and cache footprint. Never equate different memory metrics or compare reduced semantic workloads as equal.

Automated acceptance: no-start sufficient fast path, demand escalation, compatible sharing, stale revision/context/generation races, bounded/coalesced requests, stable completion selection, real-tool semantic reference/rename parity including traits/macros, refusal of mutations on partial facts, trust/revocation, no orphaned children, pressure/lease/hysteresis and failure recovery, both frontend contracts. Test real rust-analyzer and deterministic fakes. Required correctness/security CI remains mandatory; performance advisory, no numeric CI gate. Default changes require owner review of matched evidence demonstrating savings without unacceptable interactive or semantic regression; otherwise baseline or opt-in. Record limitations, compatibility and evidence; physical checks remain FINAL-000.

## Delivery trace

| Package | Required work |
|---|---|
| P4-023 | Reuse fast editor paths, progressive completion within remaining scope; if closed, carry to P4H-004/009 |
| P4-030/033/034 | Evidence authority and index-first context, no needless AI-triggered activation |
| P4-035/037 | Existing provider capability and version-aware configuration contracts; no new runtime |
| P4-040/041/042/043 | Lifecycle/failure, security, real-tool cross-platform validation and requirement trace |
| P4H-001/002 | Matched baseline and regression instrumentation |
| P4H-004/009 | Activation, query scheduling and duplicate-work elimination |
| P4H-010/011 | Whole-tree attribution, Rust tuning, retention and existing cache audit |
| P4H-017 | Independent comparison and owner default/opt-in decision |
| P5-009/010/013/018/019, FINAL-000 | Unified settings/status, budget recheck, dogfooding and physical qualification |

Phase 4 adds safe seams and small slices; Phase 4H owns policy experiments. Do not reopen completed packages or change checkpoint order. Phase 5 polishes existing UI, not a new workbench.
