# P4-042 — Cross-platform validation and compatibility matrix verification

**Task identifier:** P4-042. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Validate Phase 4 functionality on Windows x64, macOS Apple Silicon, macOS Intel where available and Linux x64, and bring the compatibility matrices to a verified state.

## Relevant architectural context

Phase 4 spec 21. Much evidence so far is Linux under Xvfb; physical-machine results are outstanding.

## Dependencies and prerequisites

P4-041.

## Existing implementation to inspect or reuse

ci.yml extended and other-platform jobs; native-benchmarks.md; compatibility data files.

## Functional requirements

- Run the corpus workflows and real-tool suites on each platform.
- Check path, case-sensitivity, process lifecycle, SDK discovery, WebView behaviour, international input and accessibility items specific to each OS.
- Label each result as CI runner, virtual machine or physical hardware.
- Fix platform defects or record them as limitations.
- Verify every matrix cell against evidence.

## Architectural and integration requirements

- Platform fixes go in shared code paths, not per-OS forks, where possible.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No signing or installers.

## Required automated and manual tests

- Extended tier on all platforms; documented manual protocols for physical checks.

## Measurable acceptance criteria

- Every matrix cell is verified, partial, unsupported or planned with a link or a reason.
- Unverified platforms are named plainly.

## Required documentation and ADR updates

- Compatibility matrices.
- limitations.md platform section.

## Known risks and limitations

- Physical hardware availability is the owner's; without it results stay marked unverified.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: cross-platform-testing, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-042 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(042): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Validation includes the unified shell on every platform: layout, scaling, keyboard and accessibility tree of the Phase 4 views.

## Amendment 2026-12-17: physical-hardware parts deferred (ADR 0098)

Standing owner decision ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). The physical-machine and owner-run parts of this package's acceptance move to the final Phase 5 production qualification checkpoint (FINAL-000). This package closes on its automated and CI evidence (CI runners and virtual machines, labelled as such). The deferred parts are deferred, not waived.

## Amendment 2026-12-23: verified hybrid intelligence

Run applicable extended differential fixtures on supported OS/provider versions; compare equivalent contexts and record independent expected-result evidence, scope and coverage, legitimate differences, unsupported, unresolved and verification failures separately. No raw JSON equality requirement or false pass for missing tool/runner. Update existing compatibility matrix and preserve physical deferrals under ADR 0098.

## Amendment 2026-12-23: carried from P4-026 (debugger security checks)

Verify on Windows and macOS hardware (CI runners count as runner evidence only): the 019 checks (loopback-only listeners; the attach policy with `tasklist` owners on Windows and `ps` user ids on macOS; detaching, or ending an attached adapter, never ends the process, including Windows native debugging) and the P4-026 endpoint checks (`ide_core::attach::check_endpoint`: loopback only, refusal when the port also listens beyond loopback; the listener-owner check is Linux-only and must be reported as unavailable elsewhere). Ledger: [P4-026 carried](../../docs/docs/roadmap/phase-4-validation.md#p4-026-carried).

## Amendment 2026-12-23: launched application monitoring and profiler integration

Verify P4-037A on Linux/Windows/macOS with real owned run and known CPU/allocation fixture, correct OS memory units/aggregation and sampler lease/cleanup; verify supported optional profiler attach/counters where real tools permit, unsupported states not passes. Include environment redaction, compound/wrapper limitations, tool discovery/provisioning and language-version fallback evidence. Preserve existing physical deferrals.

## Amendment 2026-12-23: carried from ADR 0108 stage 2

- Run the CI input `csharp_providers` on macOS and confirm `roslyn_language_server_refactorings_across_three_projects`. Its corrected test passes on Linux and Windows only.
- Find out why csharp-ls returns 182 references to `ReflectionUtils` (Newtonsoft.Json) on Windows and 191 on Linux and macOS. [Evidence](../../docs/docs/adr/0108-dotnet-intelligence-architecture.md#stage-2-platforms).

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Record development pilot transport/cleanup and same-tool behaviour across Linux, Windows and macOS where supported, using the deterministic client and real native view where available. Report existing platform class restrictions, actual Claude environment compatibility and runner/hardware gaps; no false pass or expansion of agent authority. Keep corpus and shipped-product validation independent.

## Amendment 2026-12-25: EM-016 follow-up

Repeat relevant fast and extended automated suites on Linux, Windows and macOS for the EM-016 timing findings and P4-034B lease/agent-wait changes. Record actual commit, job, attempt, failures and whether fixed or merely not reproduced; include deliberate delayed/reordered events and load where practical. Do not count cancelled or skipped jobs as passing. Track the unexplained Windows Git commit test, Linux watcher refresh anomaly and frozen WebView close failure with P4-040. Distinguish CI coverage from outstanding physical-machine/GPU/accessibility evidence under the existing FINAL-000 policy.

## Amendment 2026-12-25: agent, skill and capability management

Include P4-035A source/path scope and hostile metadata tests, shared contract compatibility, registry/adapter parity, native menu/list/detail keyboard/focus and light/dark scenes, lifecycle and disabled-no-work on applicable Linux/Windows/macOS CI. Distinguish actual external connection evidence from configuration, manual/hardware checks remain under FINAL-000.

## Amendment 2026-12-25: carried from P4-037 and P4-037A

Not verified on Windows and macOS: debugging a web page (Edge and Brave on any system, and a bundler's page), attaching to Node.js, Release runs with real tools and a Release build in a real debugger, the names of the functions a blocked thread waits in, the program monitor's figures, and recording a running Java program. On Windows also .NET workloads, the MSVC libraries and the Windows SDK in the health checks. Several Rust jobs on macOS were cancelled for want of a runner; they count as not verified ([record](../../docs/docs/roadmap/phase-4-validation.md#p4-037-close)).
