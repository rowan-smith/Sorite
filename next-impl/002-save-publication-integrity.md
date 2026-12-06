# 002 — Safe save publication and rollback (P0)

Inspect fsio.rs:260–438 and 545–554. Linux RENAME_EXCHANGE verifies displaced content then exchanges back on mismatch. Another writer can modify the destination between exchanges; unconditional rollback and NamedTempFile cleanup may discard a third version. check_parent is path-based; non-Unix identity() returns None. Portable publish_rename is a metadata check followed by rename, not CAS.

- Reproduce with explicit deterministic hooks around exchange, displaced read, rollback and cleanup; cover path and parent replacement at every boundary.
- Design a publication protocol which never knowingly destroys an unacknowledged conflicting version. Anchor operations to stable directory handles where possible; validate opened file identity and the published file. If ownership cannot be established, preserve conflicting versions and surface a recovery location/error rather than unconditionally swapping/deleting. Do not claim portable atomic compare-and-swap against non-cooperating writers.
- Windows: use stable volume/file identifiers and reparse-point-safe handling if supported by safe APIs; if unsupported, document and choose a conservative fail-closed alternative. Compare content where metadata cannot prove identity. Keep no-clobber creation and permission checks.
- Review crash durability (file + directory sync and error reporting), metadata preservation, and failure handling; do not silently mark a failed or uncertain publish as saved. Explicitly document ACL/hardlink limitations; no universal promise on arbitrary filesystems.

Acceptance: competing writes at each hook, three distinct versions, restore failure, directory replacement, save-as creation race, permission/owner failures, timestamp/size collision, Windows file replacement/reparse tests where possible, existing save tests and Linux fallback path. Verify no version lost in tested cases. Preserve document dirty state and actionable UI errors.
