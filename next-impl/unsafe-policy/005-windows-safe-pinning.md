# UP-005: Windows safe path pinning for reads and saves (no `unsafe`)

Review sections 2 and 3. No exception needed.

## Requirements

- In `ide-core` (`fsio.rs` non-Unix `publish`, `workspace_fs.rs` non-Unix path): pin the workspace root and every folder down to the target by opening it with `custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)` and `share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)`, checking through each handle that it is a directory and not a reparse point. Hold the chain for the duration of a read or a save; traversal keeps a handle stack.
- File identity on Windows through `winapi-util` (already locked) in `Fingerprint`.
- Saves: while verifying the target, hold it with `share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)`; a sharing violation is "busy", retried a bounded number of times, then a conflict.
- Fail closed, never worse than today: if pinning fails (sharing violation, unsupported filesystem), refuse the shared read or fall back to the current save protocol with the same checks.
- Update security.md and ADR 0010 Windows notes.

## Spike questions (record answers in the ledger)

Does pinning block rename, delete and junction replacement of each pinned folder on NTFS, ReFS, Dev Drive and an SMB share? How do Explorer and common tools behave while a folder is pinned? Does a rename-over by another program still replace the target in the check-to-rename window (expected: yes)? Cost of Find in Files on a 100k-file tree before and after (advisory).

## Tests (windows-latest)

Parent swapped for a junction at each stage hook is refused or blocked; rename-over during the window detected or recorded as the remaining race; FIFO/device paths refused; cleanup (no handle left open after reads, saves and cancellations).

## Outcome

A recommendation in the ledger: E-03 needed (rename-over race open) or not; and whether section 3 needs any native call (expected: no).
