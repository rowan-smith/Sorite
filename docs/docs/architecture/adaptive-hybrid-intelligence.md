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

Owner decision of 2027-01-01: loading less ahead (`experiments.servers_load_less`) stays experimental and off, and is evaluated as part of Economy in [P4E-072](../roadmap/phase-4e.md#packages), which measures all three modes, the choice of provider for each ability and the idle life of servers. The modes can be chosen since then (`language_servers.mode`); Adaptive is what Sorite did before and stays the default ([results](../roadmap/phase-4e-validation.md#p4e-072)).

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

## Verified hybrid intelligence: differential verification and capability promotion

Owner-directed amendment, 2026-12-23. This is the correctness discipline for the existing adaptive hybrid architecture, not a second semantic subsystem. Apply to all languages incrementally. Retain Economy/Adaptive/Full names and approval rules. Resource policy never lowers required semantic authority.

### Comparative verification

Extend existing test suites, corpus, compatibility matrices, semantic facts and CI tiers with a small reusable test-only runner for fixture/snapshot, explicit build context, operation and capability-specific oracle. Start with C# native Rust syntax/index paths, csharp-ls, stock Microsoft Roslyn and Roslyn with the Stage 2 extension where applicable. Later adapters: rust-analyzer/rustc, JDT LS/javac, Python analysers, TypeScript/tsc, clangd/compiler fixtures, SQL dialect tools. No duplicate production engine, index, runtime or shadow querying. Run providers sequentially for resource comparisons, pinned versions, isolated fixture copies, matched source snapshots including unsaved changes, restored dependencies, target/configuration/features, trust and cache conditions. Only reviewed trusted fixtures may run code under existing supervised permissions; no customer source/secrets in CI artifacts.

Record supported capability, scope, authority, completeness, freshness, provider/grammar version, project context, revision/generation and canonical locations. Normalise UTF-8 byte offsets, root-relative paths, symbol kind/container/identity, type representation, ordering and duplicates only by capability-specific equivalence rules. Provider-local IDs are not cross-provider identities; never merge distinct overloads, locations or bindings. Ambiguous identity stays unresolved. Compare overlapping scope, not approximate candidates as if complete.

| Capability | Comparison |
|---|---|
| Declarations, outline, symbols | Expected locations/kinds/containers; precision and recall over declared scope |
| Definitions, references, implementations | Bound symbol and location sets, role, coverage and completeness |
| Completion | Required/forbidden candidates and applicable edits; ranking may differ |
| Hover, diagnostics, classifications | Bound type/signature, rule meaning/severity/range; wording/provider-only rules may differ |
| Folding, selection, embedded languages | Valid enclosing ranges, source maps, revision/provenance; alternatives allowed |
| Framework and LINQ facts | Bound identities/types/relationships and evidence; convention candidates separate |
| Refactorings/code actions | Target binding, reviewed resulting edits, compilation and behavioural/invariant checks; text need not match |

Agreement is not proof: both C# servers use Roslyn. Require independently reviewed golden expectations, compiler assertions on pinned fixtures, property/metamorphic tests (incremental versus fresh), behavioural and regression tests where applicable. Compiler fixture tooling is test-only, not a new production host. Never execute LINQ queries to establish static facts. No majority vote, automatic golden refresh or unsupported-as-pass. Classify verified equivalent, legitimate difference, native defect, reference-provider defect, unsupported, approximate/incomplete, stale/context mismatch, unresolved and verification failure. Record reproducer and expected/actual evidence, comparable-case denominator and coverage per capability/context. Unresolved correctness blocks promotion in affected scope. Deterministic required correctness/security failures gate CI; numeric performance remains advisory. Fast deterministic tests in normal CI, real tools and broad comparisons in extended tier. Required missing tools fail under existing policy; experimental unavailable platforms are unverified, not passed.

### Capability promotion

Use existing capability/compatibility metadata (no duplicate registry). Experimental → comparative → supplementary/approximate → verified within declared scope → native-preferred for that scope after owner-reviewed evidence. Record supported constructs, exclusions, authority floor, oracle/version, accuracy/coverage, regressions, fallback and meaningful matched latency/resource benefit. Never elevate ADR 0099 confidence because providers agree: native syntax can be exact for syntax, approximate for semantics. Retain compiler fallback where needed; absent authority means partial/unavailable and refusal of unsafe mutations. Version/context/grammar changes or regression invalidate/restrict eligibility pending revalidation. No automatic default-provider replacement.

Corpus: overloads, generics, extension/custom methods, partial/generated declarations, conditional compilation, multi-target/configuration, aliases/shadowing, nullable/conversions, cross-project, malformed/incomplete syntax, Unicode/encoding, unsaved edits, cancellation/restarts/stale replies and incremental consistency. Preserve discrepancies as focused regressions. Measure complete product and provider process trees, incremental native cost, cold/warm/edit latency, first useful/authoritative results, peak/retained/reclaimed memory, CPU, activation avoided, cancellation waste and correctness coverage. PSS/RSS not interchangeable.

### ADR 0108 Stage 2 bounded initial slice

After reconciliation of Stage 1 experiment into the Phase 4 working branch, retain csharp-ls default, Roslyn experimental/off by default. Stage 2 is one read-only extension assembly in selected Roslyn, same loaded workspace and compilation, existing snapshots/project contexts, pinned compatibility, revision/generation/cancellation and bounded fact replies. Test representative native declaration/structural capabilities and new LINQ operator chains, element types, IEnumerable/IQueryable, deferred execution and materialisation. Native candidates from existing syntax only remain approximate. Unknown/custom operators, runtime behaviour and provider translation stay unresolved where not proven. Stock servers do not expose all LINQ operation-tree facts: mark unsupported, use independent compiler/operation-tree fixtures and compare overlapping capabilities. No extra production process/index, query execution, Change Signature, Safe Delete or mutations. Measure incremental extension cost against stock servers and native path, larger/multi-target solutions and cross-platform evidence. Stage 3, default change and csharp-ls fork/new host remain separate approvals.

Record Stage 1's 10 s reference-search deadline in shared scheduling: operation-specific interactive/long-running deadlines, cancellable progress, partial results when supported, equivalent-request coalescing, bounded queues/backpressure, stale/generation protection; no global timeout increase or retry loops that restart expensive work. Cancellation does not guarantee server CPU stops. Record client code-action menus, version-pinned .NET context selection; Razor unverified. Investigate lower-cost csharp-ls hosting if evidence warrants, no fork/new production host without approval.

### Verification delivery trace

| Placement | Required work |
|---|---|
| ADR 0108 Stage 2 | Small C# differential slice, independent LINQ oracle, comparative cost report and owner review |
| P4-035/037 | Existing capability/context/version metadata, scope eligibility, no new runtime |
| P4-040 | Integrated deterministic discrepancies, incremental consistency and stale/failure regressions |
| P4-041 | Permission, provenance, no false authority, bounded comparison input/privacy; no product shadow providers |
| P4-042 | Cross-platform real-tool comparative evidence and compatibility matrix |
| P4-043 | Independent trace, unresolved discrepancies and promotion review |
| P4H-001/002/004/009/010/011/017 | Matched comparisons, deadlines/scheduling, adaptive activation/retention/cache tuning and owner-reviewed adoption |
| P4E-001/900 | Shared verified capabilities, stale/partial/unavailable and disabled-provider tests, no duplicate backends |
| P5-009/010/013/018/019, FINAL-000 | Existing validated Economy/Adaptive/Full modes, honest readiness, budget/physical recheck |

Do not reopen completed packages, renumber queue or expand current critical path. Use next existing applicable package for carried work. This owner-authorised planning amendment does not claim that the experimental branch is merged or Stage 2 delivered; preserve existing stage approvals.

## Analyser feature ownership and selectable runtimes

Owner request, 2026-12-23: progressively substitute verified native features for external analyser features, actually suppress redundant analyser work where supported, and let users configure analysers and choose their language runtime/environment. Applies to every language and supported OS. Extend the existing adaptive and verified hybrid architecture, provider capabilities, settings and toolchain registry; no second registry, scheduler or runtime manager.

### Feature ownership and substitution

Maintain a version/platform-aware capability-control matrix in existing provider metadata. For each feature record native eligibility scope and verification evidence, external capability, supported control and value/type, whether it only suppresses client requests/presentation, disables server computation or changes shared semantic state; dependency effects, reduced scope/coverage, dynamic reconfiguration versus restart, effective-state evidence, fallback and matched measurements. Inspect upstream version-specific documentation and real-tool behaviour; unknown settings remain unsupported. The absence of a client request does not establish that the server stopped computing or retaining shared data. Never promise savings without evidence.

Policy: automatically route to verified native for the relevant capability/context only when it satisfies the requested authority, freshness, scope and completeness. Then suppress redundant external requests; where a verified provider control exists, suppress its feature computation only when all consumers of that shared provider instance permit it, dependent semantic capabilities remain correct and measured benefit warrants adoption. Keep the provider available for deep queries. Near parity with meaningful missing capabilities is an explicit opt-in trade-off, with visible limitations and compiler fallback, not silent automatic substitution. Native experimental/partial features cannot be promoted by agreement alone. Retain macro expansion, build scripts, generated code, type/trait/overload binding and compiler checks needed by authoritative features. Explicit full checks remain available. No workspace narrowing or unapproved fork. Roll back suppression/restore the external capability if native eligibility, context, version or user policy changes; verify acknowledgement or restart, preserve unsaved documents, invalidate affected generations, reject stale responses and show warming/unavailable until ready. Never start two equivalent compiler workspaces or restart per query. Coalesce configuration transitions; use leases/hysteresis to avoid interruption/thrash. If server-side feature switching is impossible, retain native routing without claiming internal resource savings.

### User controls and provider configuration

Reuse Settings → Development Environment/Languages and existing provider settings contributions. Provide searchable common controls and provider-specific advanced settings: Auto (verified native when eligible), Prefer external, Native-only where supported, Off (optional feature only); explicitly distinguish display-only, request suppression, server computation and resource policy. Show current owner, fallback, requested/applied/verified state, supported versions, restart requirement, dependency warnings and measured effects where known. Economy/Adaptive/Full profiles select policy defaults; user explicit choices override optimisation suggestions within trust, authority and hard resource constraints. Respect existing user/workspace/project setting precedence, trust and per-project scope. If one server serves several projects, apply only compatible settings or retain required shared capabilities; report conflicts rather than silently splitting services. Native-only means honest unavailable for unsupported operations, never a fabricated result.

Expose typed, documented provider-specific knobs (e.g. Rust priming/concurrency/check/cache controls, Pyright diagnostic scope and type-checking mode), advanced JSON/TOML configuration with version-aware schema validation, preview effective config, source/precedence, reset/inherit and reversible apply. Treat unknown settings as unverified; reject malformed values and do not allow overrides of host-enforced permission, executable/transport, secret redaction or protocol invariants. Settings that launch executables/plugins, change environment/trust or access network require existing effect-specific approval, not a generic config bypass. Redact exports/logs; no raw secrets in project configuration or AI context. Preserve upstream project configuration semantics; show conflicts and effective source, no silent rewrite. Test supported/unsupported versions, restart and dynamic update, explicit overrides/reset, mixed projects, dependency safety, rollback, failure and AI-off.

### Runtime and environment selection

Reuse shared toolchain discovery/resolution, Development Environment and run configurations. Separate language version, implementation/distribution, installed executable/environment identity, architecture, manager, SDK/target/build configuration and analyser's own host runtime. Python first: present discovered CPython 3.12/3.13/3.14 (and other installed versions), PyPy where compatible, system/user-managed Python, project .venv/venv, named Conda environments, uv, Poetry and pyenv/pyenv-win, plus explicit interpreter path. Conda/uv/Poetry/pyenv are environment/version managers, not Python implementations. Label actual version, implementation (unknown until verified), environment name/path, architecture, origin, compatibility with requires-python/.python-version/environment.yml, dependencies and debugger/analysis support. Don't claim all implementation/version combinations supported; health-check per platform and publish evidence. No automatic downloads/activation scripts/package installs or PATH changes. Guided or approved managed provisioning follows existing catalogue. Preserve lexical venv interpreter path, not canonical base executable; detect missing/moved env and require explicit reselection rather than silently changing explicit selection.

One resolved project context is consumed consistently by project-model evaluation (fix first-environment discovery mismatch), analyser import/version/platform settings, run/debug/test/profile/REPL/package operations, inspections and terminal environment preview where applicable. Distinguish selected/requested/applied/verified under ADR 0110; verify actual interpreter and import paths through bounded approved probes, not filename or launch argument alone. Conda-specific activation/environment differences (including Windows library paths) must be handled through reviewed supervised environment plans; do not execute arbitrary shell hooks implicitly. Analyse and run use the same selected context unless explicit run configuration override is labelled; changing selection invalidates evaluated model/semantic generations and restarts only affected service if required, preserving unsaved buffers. Unsupported/mismatched context blocks dependent semantic mutations. Apply the shared model to rustup channels/targets/features, .NET SDK/runtime/TFM/configuration (separate language-server host runtime), Java JDK/toolchains/profiles, Node and TypeScript versions/package managers, C/C++ compiler/ABI/preset/compile database, and other contributed languages.

### Delivery and acceptance

P4-035 defines/reuses provider control metadata and declarative settings; P4-037 owns runtime selection consistency, especially Python evaluation mismatch and verified context. P4-040–043 cover substitution, configuration permissions, stale context, real-tool cross-platform validation and independent acceptance. P4H-009/010 own measured per-feature suppression, tuning and lifecycle; P4H-017 reviews promotions and default policy changes. P4E consumers use shared ownership and context; P5-009/010 polish the settings and interpreter selector with effective states. Existing policy/defaults remain until evidence and owner approval; no new package or reopened completed work. No implementation or new provider support claimed by this planning amendment.

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

Native capability eligibility additionally includes effective language version/edition, feature flags, compiler/toolchain, analyser and grammar versions and verified construct coverage. Detect configured language version (e.g. C# 15, new Rust edition, Python syntax or Java language level) from selected/evaluated project context, not SDK version alone. On a newer/unknown or changed context, retain only demonstrably applicable native capabilities; invalidate affected eligibility/facts and safely re-enable/route to the selected compatible external provider for unsupported syntax/semantics. Prefer compatible provider-backed diagnostics, semantic tokens, completion, navigation and other offered operations; suppress misleading native parser-error diagnostics or unsafe structural operations in unsupported regions. Basic editing remains available; native grammar-dependent features may stay partial until updated. LSP cannot supply every syntax/editor operation, and a server must demonstrably support the new version. If unavailable, show explicit missing/partial state and offer approved discovery/provisioning, never silently switch to Roslyn, change default server or launch both C# hosts. Re-enable a globally suppressed feature only through existing shared-provider dependency/configuration/lifecycle rules, not per keystroke. Reverify native support with version/construct fixtures (including unknown/future versions and rollback), compare against independent compiler/provider evidence, then promote under existing owner-reviewed policy. P4-035 capability metadata, P4-037 toolchain compatibility, P4-040–043 regression/security/OS evidence and P4H-009/010/017 tuning/adoption. No new compiler or automatic install.
