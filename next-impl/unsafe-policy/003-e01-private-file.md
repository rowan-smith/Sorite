# UP-003: Bring E-01 (`ide-private-file`) under the policy

Review section 6. Owner approval exists (2026-12-11); this package changes no behaviour.

## Requirements

- Split the two blocks that hold two unsafe operations each (`clippy::multiple_unsafe_ops_per_block`).
- Add the module `# Safety` section: token and buffer ownership, alignment of `TOKEN_USER`, `LocalFree` responsibilities, thread safety, minimum Windows version.
- **Owner decision first:** set the access list through the open handle (`SetSecurityInfo` with `WRITE_DAC`) and take `&File`, so the exclusively created temporary file is restricted without a path lookup. Keep the path variant only for `is_owner_only` on load, or move that to the handle too. If not approved, record why the path form is acceptable.
- Failure-path tests: missing file, a read-only file system or access denied where CI allows, a handle without `WRITE_DAC`; resource cleanup (the test process's handle count, read safely through PowerShell `(Get-Process -Id <pid>).HandleCount`, is unchanged after 1,000 calls; no `unsafe` in tests).
- Record the sunset rule for Phase 3 036 in the register: Windows uses Credential Manager and the Windows fallback file is dropped, retiring E-01.

## Acceptance

Windows clippy with the new lints clean in CI; Windows tests pass on `windows-latest`; register updated.
