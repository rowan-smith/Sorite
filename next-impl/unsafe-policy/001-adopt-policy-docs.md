# UP-001: Adopt the policy in the canonical documentation

**Prerequisite:** owner accepts ADR 0064 (with any amendments applied to the ADR first).

## Objective

Make the accepted policy the documented rule everywhere a contributor or agent looks, without changing code.

## Requirements

- ADR 0064 status to Accepted with date; ADR index row updated.
- ADR 0001: note under Decision that the `unsafe` sentence is superseded by ADR 0064 (do not rewrite history).
- ADR 0063: replace the exception paragraph with a pointer to register entry E-01.
- Coding standards, Rust section: "Safe Rust by default; `unsafe` only as an approved exception under ADR 0064, listed in the register" with a link; dependencies page step 1 links the policy for vendored code.
- Register page: drop the "proposed" banner; statuses as the owner decided.
- Process supervision, security (workspace-anchored reads) and ADR 0010/0012 limitation notes: replace "the workspace forbids `unsafe`" with the current reason and a link to the register entry or the review.
- AGENTS.md engineering rule on unsafe and `.skills/rust-engineering`, `.skills/security`, `.skills/code-review`: point to ADR 0064 and the register; the code-review skill checks `SAFETY` comments and register membership.

## Acceptance

Docs build passes; no page still says `unsafe` is forbidden without qualification; no code changed.
