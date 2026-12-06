---
title: Phase 2 hardening
---

# Phase 2 hardening

:::note[Corrective pass before Phase 3]

A targeted source review of merged Phase 2 (`9cc2c89`) proposed twelve hardening tasks. Each entry below separates **confirmed** defects from **hypotheses** that did not reproduce and **accepted limitations**, and records the commands actually run. Findings came from static review, not reproduced exploits.

:::

| Task | Scope | Status |
|---|---|---|
| 001 | Workspace-safe file access | Done |

## Environment

Linux x86_64 container (4 CPUs), Rust 1.97.0, running as root (permission-denied cases cannot be exercised). macOS and Windows are covered by CI only.

## 001 — Workspace-safe file access

**Findings.**

- *Confirmed (check/use gap).* AI attachments canonicalised a path, then reopened it by path; agent listing and search, and Find in Files, enumerated entries and later opened them by path. A parent folder swapped for a link between the check and the open would have been followed. Not demonstrated as an exploit; closed by construction.
- *Confirmed.* Agent listing collected each whole folder and sorted it before checking its limit, and counted only entries, not depth; the deadline was checked only between files.
- *Confirmed.* AI edit plans read closed files with an unbounded `read_to_string`; debugger source hashing and prediction read by path without the no-link reader.

**Change.** One shared reader, `ide-core/src/workspace_fs.rs` (see [workspace-anchored reads](../architecture/security.md#workspace-anchored-reads)): lexical resolution under the root, every component opened relative to its parent handle on Unix (`openat`, `O_NOFOLLOW`), regular files only, at most the limit in bytes actually read, change-during-read refusal, and a traversal bounded by entries visited, depth and per-folder entries with per-entry cancellation. Used by AI file context, agent `read_range`/`list_files`/`search_text`, AI edit plans and Find in Files/quick open. Debugger hashing and prediction now use the existing bounded, no-link single-file reader. No `unsafe` and no new dependency.

**Behaviour change.** Links are no longer followed for shared or searched content even when they point inside the folder (previously an inside-pointing link was resolved and shared). Fail-closed and consistent with search, which already skipped links.

**Inventory (unchanged, local use only).** Provider discovery in `ide-languages` (manifests, SDK and virtual-environment probes) and toolchain detection read project files to configure local tools; they are not shared. Recovery, configuration and trust stores live in the user config directory (task 003). Answer links in the AI panel only check that a file exists.

**Tests.** `workspace_fs` unit tests use deterministic stage hooks: parent swapped for a link before each component, before and after the final open; final file swapped for a link or a FIFO after the check; growth past and within the limit after the size check; links and FIFOs; cancellation; traversal never entering a folder swapped for a link after listing; entry, depth and per-folder bounds on a 200-empty-folder tree and a 40-level empty chain. Integration tests add linked-parent and inside-pointing link refusals for attachments, agent read/list/search with a synthetic outside canary.

| Command | Result |
|---|---|
| `cargo test -p ide-core` | all pass (68 unit incl. 9 new; integration suites unchanged and passing) |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test -p axiom-desktop` | 22 passed, 4 ignored (real-tool acceptance) |
| `npm run build` (docs) | success |

**Residual risks.** Outside Unix, parent folders are checked by path before the open and after the read; a swap undone in between is not detected (no safe handle-relative open in `std`, and the workspace forbids `unsafe`). A hard link inside the folder to an outside file is read like any file. Cancellation cannot interrupt a blocked kernel call.
