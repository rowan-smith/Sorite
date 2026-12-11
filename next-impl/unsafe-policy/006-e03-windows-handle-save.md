# UP-006: E-03, Windows handle-based save publication

**Gated: needs UP-005's findings and a separate owner approval of E-03.** Do not start before both. Review section 2.

## Requirements

- `ide-sys` module `windows::fs`, `#[allow(unsafe_code)]` on that module only, with operations named in the approval (expected: `SetFileInformationByHandle` with `FileRenameInfoEx`, the `FILE_RENAME_INFO` buffer built with correct size and alignment and owned by the function).
- Protocol in `fsio.rs` (Windows): open the target with delete access and no write or delete sharing; verify content through it; rename it by handle to a hidden backup name in the pinned folder; publish the temporary file without replacing; on success remove the backup after an identity check; on any conflict restore the backup by handle and keep, never delete, anything not proven ours.
- **Data preservation, not atomic publication.** Document plainly that every version stays recoverable but the name is briefly absent between steps; Linux exchange is atomic, this is not.
- **Crash recovery:** a backup or temporary file left by a crash or power loss is found on the next start (bounded scan of folders with open or recovered documents) and offered to the person; never deleted automatically unless proven identical to the published file.
- **Interruption between steps:** each step boundary has a test hook; failure or process kill at every boundary leaves the original, the new content or both, and a reported location.
- **Metadata preservation:** file attributes (read-only, hidden), timestamps as today, and documented limits for ACLs, alternate data streams and hard links (as ADR 0010 already lists).
- **Concurrent writers:** in-place writers blocked during verification; rename-over racers never lose data; two Sorite windows saving the same file.
- NTFS and ReFS only (checked via the volume); other filesystems keep the UP-005 protocol.
- ADR 0010 amended; register E-03 status; independent soundness review before Approved.

## Tests (windows-latest)

Mirror the Unix stage-hook tests of ADR 0010 hardening 002, plus a kill at each step boundary and a recovery-on-start test; handle counts stable; concurrent saves of different files.
