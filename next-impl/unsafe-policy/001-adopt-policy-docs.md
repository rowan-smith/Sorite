# UP-001: Adopt the policy in the canonical documentation

**Approved 2026-12-11.** Runs together with UP-002 and UP-003 at the next safe integration point. Documentation only.

## Objective

Make the accepted policy the documented rule everywhere a contributor or agent looks.

## Requirements

- ADR 0064 already records "Accepted in principle ... with amendments"; when UP-002 and UP-003 land, add the date the enforcement went live. ADR index row: "Accepted in principle 2026-12-11 with amendments".
- ADR 0001: note under Decision that the `unsafe` sentence is superseded by ADR 0064 (do not rewrite history).
- ADR 0063: replace the exception paragraph with a pointer to register entry E-01.
- Coding standards, Rust section: "Safe Rust by default; `unsafe` only as an approved exception under ADR 0064, limited to the registered modules and operations" with a link. Avoid any wording that says safe Rust makes the application free of memory-safety bugs. Dependencies page step 1 links the policy for vendored code.
- Process supervision, security (workspace-anchored reads) and ADR 0010/0012 limitation notes: replace "the workspace forbids `unsafe`" with the current reason and a link to the register entry or the review. Do not describe any race as closed.
- AGENTS.md engineering rule on unsafe and `.skills/rust-engineering`, `.skills/security`, `.skills/code-review`: point to ADR 0064 and the register; the code-review skill checks `SAFETY` comments, one operation per block, and that every unsafe operation is in the register's allowed operations.
- **Phase 3 036** (`next-impl/phase-3/036-ai-expansion.md` amendment 2026-12-11 and `docs/docs/roadmap/phase-3.md` 036): on Windows the secrets file is replaced by Credential Manager and E-01 retires; if the store cannot be used, secrets are refused with a visible error, never silently stored in a weaker place. The private-file fallback "where no store is available" stays for Unix only (safe `0600`), and is itself visible to the person, not silent.

## Acceptance

Docs build passes; no page still says `unsafe` is forbidden without qualification, or that a Windows race is closed; no code changed.
