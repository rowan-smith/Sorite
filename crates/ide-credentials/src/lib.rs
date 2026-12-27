//! The operating system credential store (Phase 3 036; ADR 0063
//! amendment 1, ADR 0064 E-01 retirement, ADR 0091).
//!
//! One interface over the store each platform has:
//!
//! - Windows: Credential Manager.
//! - macOS: the login Keychain.
//! - Linux and other Unix: the Secret Service over D-Bus (GNOME Keyring,
//!   KWallet and others), with an encrypted session.
//!
//! The platform code is in the `keyring-core` store crates; this crate has
//! no `unsafe` code. Every call may block (a locked keychain can ask the
//! person, D-Bus can stall), so callers run it off any thread that must
//! stay responsive; the core does this on its credential worker with a
//! deadline.
//!
//! Values are held in [`Secret`], which clears its memory when dropped,
//! and never appear in `Debug` output or errors.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use keyring_core::{CredentialStore, Entry, Error};

/// The service name every Sorite credential is filed under.
pub const SERVICE: &str = "dev.sorite";
/// Longest account name (namespace and key), in bytes.
pub const MAX_ACCOUNT: usize = 200;
/// Longest value, in bytes (Windows Credential Manager allows 2,560).
pub const MAX_VALUE: usize = 2_048;

/// A secret value: cleared from memory when dropped, never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(zeroize::Zeroizing<String>);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(zeroize::Zeroizing::new(value))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(••••)")
    }
}

/// Why a store call failed. Never carries a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No store on this computer, or it could not be reached.
    Unavailable(String),
    /// The store refused (locked, access denied).
    Denied(String),
    /// The account name or value is not acceptable.
    Invalid(String),
    /// Anything else the store reported.
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(m) => write!(f, "the credential store is not available: {m}"),
            Self::Denied(m) => write!(f, "the credential store refused: {m}"),
            Self::Invalid(m) | Self::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for StoreError {}

/// Where credentials are kept.
pub trait SecretStore: Send + Sync + fmt::Debug {
    /// A name for the person (`Windows Credential Manager`).
    fn name(&self) -> &str;
    fn get(&self, account: &str) -> Result<Option<Secret>, StoreError>;
    fn set(&self, account: &str, value: &Secret) -> Result<(), StoreError>;
    /// Removing a credential that is not there is not an error.
    fn delete(&self, account: &str) -> Result<(), StoreError>;
}

/// The account name rules: printable ASCII without spaces, bounded.
pub fn check_account(account: &str) -> Result<(), StoreError> {
    if account.is_empty()
        || account.len() > MAX_ACCOUNT
        || !account.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(StoreError::Invalid(
            "a credential name is 1 to 200 printable characters without spaces".into(),
        ));
    }
    Ok(())
}

fn check_value(value: &Secret) -> Result<(), StoreError> {
    if value.expose().len() > MAX_VALUE {
        return Err(StoreError::Invalid(format!(
            "a secret value is at most {MAX_VALUE} bytes"
        )));
    }
    Ok(())
}

/// Store errors without the platform's text when it could hold a value.
fn convert(error: Error) -> StoreError {
    match error {
        Error::NoStorageAccess(e) => StoreError::Denied(e.to_string()),
        Error::PlatformFailure(e) => {
            StoreError::Failed(format!("the credential store failed: {e}"))
        }
        Error::BadEncoding(_) | Error::BadDataFormat(..) => {
            StoreError::Failed("the stored value could not be read".into())
        }
        Error::TooLong(name, limit) => StoreError::Invalid(format!(
            "the {name} is longer than the store allows ({limit})"
        )),
        Error::Invalid(name, reason) => StoreError::Invalid(format!("{name}: {reason}")),
        Error::NoDefaultStore => StoreError::Unavailable("no store is set up".into()),
        other => StoreError::Failed(other.to_string()),
    }
}

/// The platform's store, through `keyring-core`.
pub struct SystemStore {
    name: &'static str,
    store: Mutex<Arc<CredentialStore>>,
}

impl fmt::Debug for SystemStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemStore")
            .field("name", &self.name)
            .finish()
    }
}

impl SystemStore {
    /// Open this platform's store. On Linux this connects to the Secret
    /// Service and fails when there is none (no D-Bus session, no keyring
    /// daemon).
    pub fn open() -> Result<Self, StoreError> {
        let (name, store) = Self::connect()?;
        Ok(Self {
            name,
            store: Mutex::new(store),
        })
    }

    fn connect() -> Result<(&'static str, Arc<CredentialStore>), StoreError> {
        #[cfg(windows)]
        let (name, store) = (
            "Windows Credential Manager",
            windows_native_keyring_store::Store::new().map_err(unavailable)?
                as Arc<CredentialStore>,
        );
        #[cfg(target_os = "macos")]
        let (name, store) = (
            "macOS Keychain",
            apple_native_keyring_store::keychain::Store::new().map_err(unavailable)?
                as Arc<CredentialStore>,
        );
        #[cfg(all(unix, not(target_os = "macos")))]
        let (name, store) = (
            "Secret Service",
            zbus_secret_service_keyring_store::Store::new().map_err(classify_open)?
                as Arc<CredentialStore>,
        );
        Ok((name, store))
    }

    /// Do `work` with the entry of `account`. On Linux the store is one
    /// connection to the session bus, and one that was cut (the bus started
    /// again, RUSTSEC-2026-0724) never works again: a failure is tried once
    /// more on a new connection. Every use of an entry may be repeated: it
    /// reads, sets the same value, or deletes. A refusal is not tried again.
    fn with_entry<T>(
        &self,
        account: &str,
        work: impl Fn(&Entry) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let store = |new: Option<Arc<CredentialStore>>| {
            let mut store = self.store.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(new) = new {
                *store = new;
            }
            Arc::clone(&store)
        };
        let attempt = |on: &Arc<CredentialStore>| {
            Entry::new_in_store(on, SERVICE, account).and_then(|entry| work(&entry))
        };
        match attempt(&store(None)) {
            Err(Error::PlatformFailure(why)) if cfg!(all(unix, not(target_os = "macos"))) => {
                let Ok((_, again)) = Self::connect() else {
                    return Err(Error::PlatformFailure(why));
                };
                attempt(&store(Some(again)))
            }
            other => other,
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn unavailable(error: Error) -> StoreError {
    StoreError::Unavailable(error.to_string())
}

/// Why the Secret Service could not be opened. Only a missing session bus
/// or no provider on it is `Unavailable` (the caller may then use its
/// fallback); a locked collection, a dismissed prompt or a refusal is
/// `Denied`, and anything else (a stalled bus, a daemon restarting) is a
/// transient `Failed`. Neither of those may downgrade the storage.
#[cfg(all(unix, not(target_os = "macos")))]
fn classify_open(error: Error) -> StoreError {
    let service = match &error {
        Error::PlatformFailure(e) | Error::NoStorageAccess(e) => {
            e.downcast_ref::<secret_service::Error>()
        }
        _ => None,
    };
    classify_service(service, &error.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn classify_service(service: Option<&secret_service::Error>, text: &str) -> StoreError {
    use secret_service::Error as S;
    const NO_PROVIDER: [&str; 2] = [
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.DBus.Error.NameHasNoOwner",
    ];
    match service {
        Some(S::Unavailable) => StoreError::Unavailable(text.to_owned()),
        Some(S::Zbus(zbus::Error::MethodError(name, _, _)))
            if NO_PROVIDER.contains(&name.as_str()) =>
        {
            StoreError::Unavailable(format!(
                "no Secret Service provider on the session bus ({name})"
            ))
        }
        // No session bus at its address (nothing there, or nobody
        // listening on a stale socket).
        Some(S::Zbus(zbus::Error::Connection(io, _) | zbus::Error::InputOutput(io)))
            if matches!(
                io.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            StoreError::Unavailable(format!("no D-Bus session: {text}"))
        }
        Some(S::Zbus(zbus::Error::Address(_) | zbus::Error::InterfaceNotFound)) => {
            StoreError::Unavailable(format!("no D-Bus session: {text}"))
        }
        Some(S::Zbus(zbus::Error::Connection(io, _) | zbus::Error::InputOutput(io)))
            if io.kind() == std::io::ErrorKind::PermissionDenied =>
        {
            StoreError::Denied(text.to_owned())
        }
        Some(S::Locked | S::Prompt | S::NoResult | S::PromptDisconnected) => {
            StoreError::Denied(text.to_owned())
        }
        _ => StoreError::Failed(format!(
            "the Secret Service could not be reached now: {text}"
        )),
    }
}

impl SecretStore for SystemStore {
    fn name(&self) -> &str {
        self.name
    }

    fn get(&self, account: &str) -> Result<Option<Secret>, StoreError> {
        check_account(account)?;
        match self.with_entry(account, Entry::get_password) {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(convert(e)),
        }
    }

    fn set(&self, account: &str, value: &Secret) -> Result<(), StoreError> {
        check_account(account)?;
        check_value(value)?;
        self.with_entry(account, |entry| entry.set_password(value.expose()))
            .map_err(convert)
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        check_account(account)?;
        match self.with_entry(account, Entry::delete_credential) {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(convert(e)),
        }
    }
}

/// A store in memory, for tests and for a session that must keep nothing.
#[derive(Debug, Default)]
pub struct MemoryStore {
    values: Mutex<std::collections::BTreeMap<String, Secret>>,
}

impl SecretStore for MemoryStore {
    fn name(&self) -> &str {
        "memory"
    }

    fn get(&self, account: &str) -> Result<Option<Secret>, StoreError> {
        check_account(account)?;
        Ok(self.lock().get(account).cloned())
    }

    fn set(&self, account: &str, value: &Secret) -> Result<(), StoreError> {
        check_account(account)?;
        check_value(value)?;
        self.lock().insert(account.to_owned(), value.clone());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        check_account(account)?;
        self.lock().remove(account);
        Ok(())
    }
}

impl MemoryStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<String, Secret>> {
        self.values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_never_print_and_names_are_checked() {
        let secret = Secret::new("hunter2".into());
        assert_eq!(format!("{secret:?}"), "Secret(••••)");
        assert!(check_account("run/token").is_ok());
        for bad in ["", "has space", "tab\there", &"x".repeat(201), "ü"] {
            assert!(check_account(bad).is_err(), "{bad:?}");
        }
        let store = MemoryStore::default();
        store.set("run/a", &secret).unwrap();
        assert_eq!(store.get("run/a").unwrap(), Some(secret));
        store.delete("run/a").unwrap();
        store.delete("run/a").unwrap();
        assert_eq!(store.get("run/a").unwrap(), None);
        let long = Secret::new("x".repeat(MAX_VALUE + 1));
        assert!(matches!(
            store.set("run/b", &long),
            Err(StoreError::Invalid(_))
        ));
    }

    /// No bus or no provider may use a fallback; locked, refused or a
    /// stalled bus may not (036 review: never downgrade a store that is
    /// only inaccessible now).
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_missing_secret_service_is_told_apart_from_a_locked_or_failing_one() {
        use secret_service::Error as S;
        let unknown = zbus::Error::MethodError(
            zbus::names::OwnedErrorName::try_from("org.freedesktop.DBus.Error.ServiceUnknown")
                .unwrap(),
            None,
            zbus::message::Message::method_call("/", "Ping")
                .unwrap()
                .build(&())
                .unwrap(),
        );
        let cases = [
            (S::Unavailable, "unavailable"),
            (S::Zbus(unknown), "unavailable"),
            (S::Locked, "denied"),
            (S::Prompt, "denied"),
            (S::PromptDisconnected, "denied"),
            (
                S::Zbus(zbus::Error::InputOutput(std::sync::Arc::new(
                    std::io::Error::from(std::io::ErrorKind::TimedOut),
                ))),
                "failed",
            ),
            (
                S::Zbus(zbus::Error::Failure("bus stalled".into())),
                "failed",
            ),
            (
                S::Zbus(zbus::Error::Connection(
                    std::sync::Arc::new(std::io::Error::from(std::io::ErrorKind::NotFound)),
                    "unix:path=/run/user/0/bus".parse().unwrap(),
                )),
                "unavailable",
            ),
            (
                S::Zbus(zbus::Error::Connection(
                    std::sync::Arc::new(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
                    "unix:path=/run/user/0/bus".parse().unwrap(),
                )),
                "denied",
            ),
        ];
        for (error, want) in cases {
            let text = error.to_string();
            let got = match classify_service(Some(&error), &text) {
                StoreError::Unavailable(_) => "unavailable",
                StoreError::Denied(_) => "denied",
                StoreError::Failed(_) => "failed",
                StoreError::Invalid(_) => "invalid",
            };
            assert_eq!(got, want, "{text}");
        }
        assert!(matches!(classify_service(None, "?"), StoreError::Failed(_)));
    }
}
