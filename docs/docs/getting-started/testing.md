---
title: Running tests
---

# Running tests

The same commands run in CI:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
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
