# UP-003: E-01 (`ide-private-file`): handle-based access lists and policy gaps

**Approved 2026-12-11** (temporary exception kept; handle-based operations approved). Lands together with UP-002. Review section 6.

## Requirements

- **Handle-based operations.** Set and read the access list through the open file: `SetSecurityInfo` on a handle opened with `WRITE_DAC`, and `GetSecurityInfo` with `READ_CONTROL`, verifying through the same handle that exactly the intended list was applied. API takes `&File` (the exclusively created temporary file from `fsio::replace_private_file`); keep a path form only where a caller has no handle (checking an existing file on load opens it first, without following reparse points). Remove the path-based calls when no caller needs them, and update the register's allowed operations in the same commit.
- Split the blocks that hold two unsafe operations (`clippy::multiple_unsafe_ops_per_block`).
- Module `# Safety` section: token and buffer ownership, alignment of `TOKEN_USER`, descriptor and list lifetimes, `LocalFree` responsibilities, thread safety, minimum Windows version.
- Failure paths never write a secret: if restricting or verifying fails, the caller refuses with an error (as today). No silent fallback to weaker storage.
- Tests (windows-latest): existing suite; handle without `WRITE_DAC` refused; verification failure surfaces as an error; missing file; access denied where CI allows; resource cleanup (the test process's handle count, read safely through PowerShell `(Get-Process -Id <pid>).HandleCount`, unchanged after 1,000 calls; no `unsafe` in tests); concurrent use.
- Register: E-01 operations updated; exit rule restated (retire when 036 replaces the Windows secrets file; never fall back silently to weaker storage).

## Acceptance

Windows Clippy with the new lints clean in CI; Windows tests pass on `windows-latest`; independent review of every changed `unsafe` block recorded.
