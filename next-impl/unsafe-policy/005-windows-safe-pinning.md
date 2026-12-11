# UP-005: Windows safe path pinning for reads and saves (no `unsafe`)

**Approved 2026-12-11.** Runs alongside Phase 3 hardening, after UP-002. No exception. Review sections 2 and 3. Its findings decide whether E-03 is ever proposed.

## Requirements

- In `ide-core` (`fsio.rs` non-Unix `publish`, `workspace_fs.rs` non-Unix path): pin the workspace root and every folder down to the target by opening it with `custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)` and a share mode without `FILE_SHARE_DELETE`, checking through each handle that it is a directory and not a reparse point. Hold the chain for the duration of a read or a save; traversal keeps a handle stack.
- File identity on Windows through `winapi-util` (already locked) in `Fingerprint`.
- Saves: while verifying the target, hold it with `share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)`; a sharing violation is "busy", retried a bounded number of times, then a conflict.
- **Fail closed.** Security-sensitive reads (content shared with AI, agents, extensions, Find in Files results offered for sharing) are refused whenever pinning or a handle check cannot be completed. Saves fall back to the current protocol with the same checks, never weaker.
- Docs (security.md, ADR 0010): describe exactly what was demonstrated; do not describe the race as closed unless the tests below show it.

## Questions to demonstrate on real Windows (record answers in the ledger)

1. Do held handles prevent rename and deletion of each pinned folder? (NTFS, ReFS, Dev Drive, an SMB share.)
2. **Do held handles prevent an in-place reparse-point change** of a pinned folder (`FSCTL_SET_REPARSE_POINT` turning it into a junction or mount point without a rename), for intermediate folders and for the last folder, with and without `FILE_SHARE_WRITE` in the share mode? What about a reparse point set on the final file?
3. Does a rename-over by another program still replace the target in the check-to-rename window during a save? (Expected: yes; that is the case for E-03.)
4. How do Explorer and common tools behave while a folder is pinned; does antivirus change sharing?
5. Cost of Find in Files on a 100k-file tree before and after (advisory).

## Tests (windows-latest)

A helper process attempts each attack at each stage hook: rename or delete a pinned folder, replace it with a junction, convert it in place to a junction or mount point, swap the final file for a link or a pipe. Each attempt is either blocked or detected and the read refused; a case that is neither is recorded as an open race. No handle left open after reads, saves and cancellations.

## Outcome

A ledger recommendation: which races are demonstrably closed, which remain, whether E-03 is needed (rename-over race open), and whether section 3 needs any native call. E-03 or any `NtCreateFile` use goes to the owner as a new approval request, never started from here.
