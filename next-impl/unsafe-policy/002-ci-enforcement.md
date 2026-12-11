# UP-002: CI enforcement of exception boundaries

## Objective

Make the register binding: CI fails on any `unsafe` outside an Approved entry, and exception code is linted on every platform it compiles for.

## Requirements

- `[workspace.lints]` in the root and each WebView workspace: keep `unsafe_code = "forbid"`; add `unsafe_op_in_unsafe_fn = "deny"`, clippy `undocumented_unsafe_blocks`, `missing_safety_doc`, `multiple_unsafe_ops_per_block`, `unnecessary_safety_comment`, `unnecessary_safety_doc` at `deny`. Exception crates copy the same set with `unsafe_code = "deny"`.
- `unsafe-exceptions.toml` (repository root): one table per entry with `id`, `status`, `crate`, `modules` (file paths), `platforms`, `approved` (date and source), `adr`. Seeded with E-01 Approved and E-02 to E-05 as Candidate.
- `tools/ci/unsafe_check.py` (standard library only), run in the plan or lint job on every push:
  - every `Cargo.toml` in every workspace resolves to `unsafe_code = "forbid"` unless the crate is registered;
  - first-party `.rs` files (src, tests, examples, benches, build.rs, tools) contain no `unsafe` block, fn, trait, impl, `unsafe extern`, `#[unsafe(...)]` attribute or `allow(unsafe_code)` outside registered module paths; vendored third-party trees are skipped, but `apps/desktop-web/patches/*.patch` may not add `unsafe` unless registered;
  - registered paths exist; Candidate, Suspended and Retired entries have no `unsafe` code;
  - unit tests with seeded violations (each rule fails on its seed).
- Clippy for exception crates on Windows and macOS: add `cargo clippy --locked --all-targets -p <exception crates> -- -D warnings` to the `other-platforms` job (today it only builds), selected when those crates change.
- `CODEOWNERS`: owner review for `unsafe-exceptions.toml`, the register page, `tools/ci/unsafe_check.py` and registered modules.
- Classify the check's tests in `tools/ci/test-tiers.toml`; update `tools/ci/test_selection.py` if it needs to know the new file.

## Acceptance

Check passes on the branch; each seeded violation fails it; Windows and macOS clippy run on `ide-private-file` in CI and pass (after UP-003 fixes, or with UP-003 merged first if the new lints flag it).
