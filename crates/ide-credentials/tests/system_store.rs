//! The operating system's credential store, for real (036): Windows
//! Credential Manager and the macOS Keychain must work; on Linux the
//! Secret Service is used when the session has one, and its absence is
//! reported as environmentally unavailable (the core then uses the private
//! file and tells the person). With `SYSTEM_STORE_REQUIRED=1` (the CI leg
//! that starts gnome-keyring in its own D-Bus session) Linux must work too.

use ide_credentials::{Secret, SecretStore, StoreError, SystemStore};

/// Linux may report the store unavailable unless a real service was started
/// for this run (independent review MV-9).
fn may_be_unavailable() -> bool {
    cfg!(all(unix, not(target_os = "macos")))
        && std::env::var_os("SYSTEM_STORE_REQUIRED").is_none_or(|v| v != "1")
}

#[test]
fn the_system_store_keeps_reads_and_deletes_a_secret() {
    let store = match SystemStore::open() {
        Ok(store) => store,
        Err(StoreError::Unavailable(reason)) if may_be_unavailable() => {
            eprintln!("credential store: environment unavailable: {reason}");
            return;
        }
        Err(e) => panic!("the credential store should open here: {e}"),
    };
    let account = format!("test/system-store-{}", std::process::id());
    let value = Secret::new("hunter2-ü".into());
    let result = (|| {
        store.set(&account, &value)?;
        let read = store.get(&account)?;
        store.delete(&account)?;
        let after = store.get(&account)?;
        // Deleting what is not there is not an error.
        store.delete(&account)?;
        Ok::<_, StoreError>((read, after))
    })();
    match result {
        Ok((read, after)) => {
            assert_eq!(read, Some(value));
            assert_eq!(after, None);
            eprintln!(
                "credential store: {} kept, read and deleted a secret",
                store.name()
            );
        }
        // A locked Linux keyring with nobody to unlock it (CI).
        Err(StoreError::Denied(reason)) if may_be_unavailable() => {
            eprintln!("credential store: environment unavailable: {reason}");
        }
        Err(e) => {
            let _ = store.delete(&account);
            panic!("{} failed: {e}", store.name());
        }
    }
}
