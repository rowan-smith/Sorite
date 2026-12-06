---
title: Running tests
---

# Running tests

Run everything before you open a pull request:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI runs a subset chosen from what changed (see [CI tiers](../testing/ci-strategy.md#ci-tiers-in-this-repository)). To run exactly what CI's fast or deep tier would run:

```sh
python3 tools/ci/selection.py test --tier fast --packages "ide-core ide-text" --dry-run
python3 tools/ci/selection.py test --tier deep --packages "ide-core"
```

All tests run without a display, a network or a language-server installation. Language-service tests use `ide-fake-lsp`, a deterministic server built from `crates/ide-languages/src/bin/fake_lsp.rs`.

## Optional tests

```sh
# Against a real rust-analyzer (must be on PATH).
cargo test -p ide-core --test session -- --ignored real_rust_analyzer
```

## Licences and advisories

```sh
cargo install --locked cargo-deny
cargo deny check
```

See the [testing strategy](../development/testing.md) for what each suite covers.
