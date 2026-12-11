# UP-002: Compiler-first enforcement of exception boundaries

**Approved 2026-12-11.** Lands together with UP-003 (see "Coordination"). ADR 0064 section 6.

## Objective

The compiler lints are the primary control and reach all first-party code on every platform; a supplementary boundary check covers what lints cannot see; the owner's review is enforced by repository rules, not `CODEOWNERS` alone.

## Requirements: compiler lints (primary)

- `[workspace.lints]` in every Cargo workspace (root, `apps/desktop-web/src-tauri`, `session-host`, `hosts/*`, `experiments/native-frontend`): keep `unsafe_code = "forbid"`; add `unsafe_op_in_unsafe_fn = "deny"`, Clippy `undocumented_unsafe_blocks`, `missing_safety_doc`, `multiple_unsafe_ops_per_block`, `unnecessary_safety_comment`, `unnecessary_safety_doc` at `deny`. Exception crates copy the set with `unsafe_code = "deny"`.
- Fix the gaps found in the review: `tools/perf` does not inherit `[lints] workspace = true`; `experiments/native-frontend` has no lint table. Re-check every `Cargo.toml` at the time of the change; language-tool fixtures (`fixtures/`) are excluded by name.
- Clippy with `-D warnings` on **Windows and macOS runners** for every crate with platform-conditional code (today the `other-platforms` job only builds), and on Linux for all; feature combinations as CI already uses, plus `--all-features` where additive. Keep the cost bounded with the existing affected-package selection; record run time.
- Seeded lint tests (a small fixture crate or `trybuild`-style cases run by the check's tests) prove the lints fire for: a local `macro_rules!` expanding to `unsafe`, an external macro, a proc-macro attribute, code from a build script via `include!`, and a `#[cfg(windows)]` block (on the Windows runner).

## Requirements: boundary check (supplementary)

- `unsafe-exceptions.toml` (repository root): per entry `id`, `status` (`candidate`, `approved-in-principle`, `approved`, `suspended`, `retired`), `crate`, `modules`, `operations` (allowed foreign functions and unsafe operations), `platforms`, `approved` (date, source), `adr`, `suspend_feature` where applicable. Seeded with E-01 Approved, E-02 Approved in principle, E-03 to E-05 Candidate.
- `tools/ci/unsafe_check.py` (standard library only), on every push:
  - every first-party crate in every workspace resolves to `unsafe_code = "forbid"`, or `deny` if registered;
  - no `unsafe` block, fn, trait, impl, `unsafe extern`, `#[unsafe(...)]` attribute, and no lint override (`allow`/`expect` of the lints above, `-A`, `--cap-lints`, `RUSTFLAGS` or `.cargo/config.toml` lowering) outside registered modules, in src, tests, examples, benches, build scripts and tools;
  - in a registered module, foreign imports and calls are within its `operations`;
  - `apps/desktop-web/patches/*.patch` adds no `unsafe` unless registered; vendored trees are otherwise skipped;
  - registered paths exist; `candidate` and `retired` entries have no code; `approved-in-principle` code is not reachable from product crates until approved; a `suspend_feature` is not enabled by any product crate;
  - unit tests with one seeded violation per rule.
- Classify the tests in `tools/ci/test-tiers.toml`; update `tools/ci/test_selection.py` so changes to the register, lint tables or exception crates select the cross-platform Clippy jobs.

## Requirements: owner review

- Add `.github/CODEOWNERS` for the register page, `unsafe-exceptions.toml`, registered modules, lint tables and `tools/ci/unsafe_check.py`.
- **Owner action (sessions do not change repository settings):** in the "Main" ruleset add the boundary check and the cross-platform Clippy jobs as required status checks, ideally without bypass for status checks; keep merges to the default branch owner-only. Record the configuration and its limits (single maintainer cannot self-approve; sessions act with the owner's access) in the register page section "How owner review is enforced".

## Coordination with UP-003

Never knowingly leave the integration branch failing. Before enabling any new lint, run it on all three platforms (local cross-target Clippy, then the CI runners on a branch). Land the lint changes in the same commit or pull request as the fixes UP-003 makes in `ide-private-file` and any other findings; if a finding cannot be fixed in that change, do not enable that lint yet and record why.

## Acceptance

Check and lints pass on Linux, Windows and macOS CI; each seeded case fails as expected; required checks requested from the owner and the outcome recorded.
