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

## Requirements: a CI result that cannot pass on skipped validation (owner, 2026-12-11)

- **One stable aggregate check.** The existing `CI result` job (`.github/workflows/ci.yml`, job `result`) stays the single required check, with a stable name. It is extended, not replaced.
- **Skipped is not success when the job applied.** Today `result` accepts any `skipped` job as "not applicable", whatever the plan selected. Change it so the plan job publishes, for the affected changes, the list of jobs (and platform legs) that must run, and `result` fails when any of them is `skipped`, `cancelled` or missing. Only jobs the plan marked not applicable may be skipped, and `result` prints why for each.
- **The unsafe gates are always selected when relevant.** The boundary check runs on every push and pull request (it is cheap). Platform-specific Clippy on Windows and macOS is selected whenever a change touches Rust code, lint tables, the register, exception crates, `tools/ci/` or the workflows; on those changes it cannot be dropped by tier selection.
- **No silent passes inside jobs.** Steps that guard required validation must not be skippable by conditions that evaluate false by accident: required steps fail when their inputs are empty (for example an empty package list where the plan said Rust changed), and the check script fails if it found no crates or no source files to scan.
- **Tests for the aggregate.** Unit tests (with the existing `tools/ci` tests) for: a required job skipped makes `result` fail; a not-applicable job skipped passes; a missing platform leg fails; plan failure fails.

## Requirements: protected configuration

- Add `.github/CODEOWNERS` (owner: `rowan-smith`) covering: `.github/workflows/`, `.github/CODEOWNERS`, `tools/ci/`, every `Cargo.toml` lint table location (root `Cargo.toml`, each workspace root, exception crates' `Cargo.toml`), `.cargo/`, `clippy.toml` if added, `rust-toolchain.toml`, `deny.toml`, `unsafe-exceptions.toml`, `docs/docs/development/unsafe-exceptions.md`, `docs/docs/adr/0064-unsafe-rust-exception-policy.md`, `crates/ide-private-file/`, `crates/ide-sys/`.

## Requirements: owner approval, described honestly

Record in the register page section "How owner review is enforced":

- **Technically enforced:** changes reach `main` only through a pull request; force push and deletion are blocked; once configured, the `CI result` check (lints on every platform, boundary check, tests) must pass.
- **Procedural:** owner approval and independent review. Claude sessions push with the owner's GitHub credentials, so GitHub cannot distinguish a session from the owner and provides **no identity separation**; the single maintainer cannot approve their own pull request and merges with the acknowledged bypass. Independent soundness review (a reviewer who did not write the code, such as a separate review session) is a recorded process step in the ledger, not a GitHub-enforced approval.
- No extra repository administration (bot accounts, second maintainers, custom apps) is introduced to work around these limits.

## Requirements: the exact ruleset change for the owner

Once the extended `CI result` job has run green on a pull request (so GitHub knows the check name), write the steps in the register page and tell the owner. Expected text, to be confirmed against the live settings at the time:

1. Settings → Rules → Rulesets → "Main" (target: default branch).
2. Enable **Require status checks to pass**; add the check **`CI result`** with source **GitHub Actions**. Leave "Require branches to be up to date before merging" off (it adds rebases without adding safety here).
3. Keep the existing rules (pull request with code-owner review, block force pushes, restrict deletions) and the existing bypass entry, which the owner has acknowledged.
4. Optional: "Do not require status checks on creation" stays off.

Sessions do not change repository settings; they only verify afterwards (read-only API) that the rule is active and record it.

## Coordination with UP-003

Never knowingly leave the integration branch failing. Before enabling any new lint, run it on all three platforms (local cross-target Clippy, then the CI runners on a branch). Land the lint changes in the same commit or pull request as the fixes UP-003 makes in `ide-private-file` and any other findings; if a finding cannot be fixed in that change, do not enable that lint yet and record why.

## Acceptance

Check and lints pass on Linux, Windows and macOS CI; each seeded case fails as expected; `CI result` fails when a required job is skipped (tested); CODEOWNERS in place; the exact ruleset steps handed to the owner and, once applied, verified read-only and recorded.
