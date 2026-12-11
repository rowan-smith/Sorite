# UP-006: E-03, Windows handle-based save publication

Review section 2. **Needs UP-005's result and the owner's approval of E-03.**

## Requirements

- `ide-sys` module `windows::fs`, `#[allow(unsafe_code)]` on that module only: `rename_by_handle(&File, new_name: &OsStr, replace: bool) -> io::Result<()>` using `SetFileInformationByHandle` with `FileRenameInfoEx` relative to the pinned folder handle; the `FILE_RENAME_INFO` buffer is built with correct size and alignment and owned by the function.
- Protocol in `fsio.rs` (Windows): open target with delete access and no write or delete sharing; verify content through it; rename it by handle to a hidden backup name in the pinned folder; publish the temporary file without replacing; on success remove the backup after an identity check; on any conflict restore the backup by handle and keep, never delete, anything not proven ours. Matches ADR 0010 hardening 002.
- NTFS and ReFS only (checked via the volume); other filesystems keep the UP-005 protocol.
- ADR 0010 amended; register E-03 Approved with date.

## Tests (windows-latest)

Mirror the Unix stage-hook tests: third version written during rollback survives; in-place write after publish detected; rename-over racer never loses data; folder swap refused; failure injected at each step leaves the original or a reported kept copy; handle counts stable; concurrent saves of different files.
