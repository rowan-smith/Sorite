# 0091: One credential service over the operating system's store

- Status: Proposed (2026-12-15), Phase 3 036
- Date: 2026-12-15
- Builds on [0054](./0054-subsystem-ownership.md) (subsystems), [0063](./0063-run-configurations.md) amendment 1 (shared credential store), [0064](./0064-unsafe-rust-exception-policy.md) (E-01 retirement); design: [Credentials](../architecture/credentials.md)

## Context

Run configuration secrets lived in `run-secrets.toml`: mode `0600` on Unix, and on Windows a protected access list set through `unsafe` Win32 calls in `ide-private-file` (exception E-01, temporary). Phase 3 036 needs one secure place for secrets that AI provider keys and run secrets both use, and the owner asked for E-01 to retire when Windows Credential Manager replaces the file, with no silent fallback to weaker storage.

## Decision

1. **One core service.** `credentials` is a core subsystem (ADR 0054). Accounts are namespaced (`run/<name>`, later `ai/<provider>`); every account name is prefixed with a random per-configuration profile id, so profiles and test runs never see each other's secrets.
2. **The operating system's store, through `keyring-core` 1.** New crate `ide-credentials` (no `unsafe`) wraps the store crates of the `keyring` project: `windows-native-keyring-store` (Credential Manager), `apple-native-keyring-store` with the `keychain` feature (login Keychain), `zbus-secret-service-keyring-store` (Secret Service over D-Bus, pure Rust crypto, `zbus` already in the tree). All are MIT or Apache-2.0, maintained together, and keep their own FFI; the Linux kernel keyring is not used because it does not survive a restart.
3. **Never on the owner thread.** A worker thread opens the store, loads, migrates and applies changes in order. Each change has an id and a 20 s deadline; the cache changes at once, a refusal or a missed deadline undoes it and reports why, and a late answer is ignored. Changes still waiting at shutdown are given up to 2 s.
4. **Lazy.** Nothing starts (no thread, no D-Bus connection) until a configuration refers to a secret, the person edits secrets, or an old secrets file waits to be moved.
5. **Fallbacks are visible and platform-bound.** Unix without a store uses a private file (`credentials-private.toml`, `0600`, made private again if widened) and the status names it and why. Windows has no fallback: without Credential Manager, saving a secret is refused with the reason.
6. **Migration once.** `run-secrets.toml` is moved into the store and deleted only after every value is stored; otherwise it stays and the status says why.
7. **Names only on disk.** `credentials.toml` holds the profile id and account names, never values. Values are `Secret` (zeroized on drop, never printed).
8. **E-01 retires.** `crates/ide-private-file` is deleted, and its Unix-only helpers (`O_NOFOLLOW` open, `fchmod`, `0600` create) move into the core's file module through `rustix` with no `unsafe`.

## Alternatives considered

- **`keyring` 3 (the older single crate).** It carries every platform backend behind features and is being replaced by the split `keyring-core` crates; choosing the split crates keeps the dependency set smaller.
- **Our own Win32 or Security.framework calls.** Would need new `unsafe` exceptions, which the owner asked to retire rather than add.
- **Keep the Windows access-list file as a fallback.** Refused by the owner: no silent fallback to weaker storage.

## Consequences

- Secrets are protected by the operating system on all three platforms, and the only `unsafe` the core needed for them is gone.
- A Linux desktop without a keyring daemon keeps working, through a visible `0600` file.
- A secret value is limited to 2,048 bytes (Credential Manager stores at most 2,560).
- Locked keychains can make a change fail after the person typed it; the change is undone and the reason shown.

## Validation

- Unit tests: a stalled store times out and its late answer is ignored; a refused change is undone and reported; profiles stay apart; unavailable stores refuse; values never print; the Unix fallback file is private and made private again; links are not followed.
- `run_configs` tests: secrets persist across sessions through the store, the old file is migrated and deleted, removals persist.
- `ide-credentials` `system_store`: the real store on Windows and macOS CI must keep, read and delete a secret; on Linux an absent Secret Service is reported as environmentally unavailable.
- `foundations`: no credential thread or D-Bus connection until needed.
