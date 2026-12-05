<!-- For a specific type, use ?template=feature.md, bugfix.md, documentation.md, performance.md or architecture.md. Answer "n/a" where something does not apply. -->

## Linked issue

Closes #

## Summary

## Scope

What changes, and what deliberately does not.

## Tests

Commands run and results (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, …).

## Performance and security

## Documentation and decisions

Pages updated; ADRs followed, added or superseded.

## Breaking changes

## Reviewer checklist

- [ ] Code sits in the crate that owns the state it changes
- [ ] Errors are handled and visible; no unsaved work can be lost
- [ ] Tests cover the change; nothing was skipped or weakened to pass
- [ ] Docs describe what is implemented, not what is planned
- [ ] Third-party code and licences disclosed

Contribution rights: by opening this PR you confirm you may submit it. This is not a CLA signature (see CLA.md).
