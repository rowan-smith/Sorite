//! The operating system's credential store, for real (036): Windows
//! Credential Manager and the macOS Keychain must work; on Linux the
//! Secret Service is used when the session has one, and its absence is
//! reported as environmentally unavailable (the core then uses the private
//! file and tells the person). With `SYSTEM_STORE_REQUIRED=1` (the CI leg
//! that starts gnome-keyring in its own D-Bus session) Linux must work too.

use ide_credentials::{Secret, SecretStore, StoreError, SystemStore};

/// One at a time: a test that cuts the connections of this process cuts
/// those of the others too.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Linux may report the store unavailable unless a real service was started
/// for this run (independent review MV-9).
fn may_be_unavailable() -> bool {
    cfg!(all(unix, not(target_os = "macos")))
        && std::env::var_os("SYSTEM_STORE_REQUIRED").is_none_or(|v| v != "1")
}

#[test]
fn the_system_store_keeps_reads_and_deletes_a_secret() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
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

/// One message that the D-Bus library does not understand ends its
/// connection for good (RUSTSEC-2026-0724), as a bus that starts again does.
/// What is kept can be read afterwards, without starting Sorite again.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_lost_connection_to_the_store_is_made_again() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let store = match SystemStore::open() {
        Ok(store) => store,
        Err(StoreError::Unavailable(reason)) if may_be_unavailable() => {
            eprintln!("credential store: environment unavailable: {reason}");
            return;
        }
        Err(e) => panic!("the credential store should open here: {e}"),
    };
    let account = format!("test/lost-connection-{}", std::process::id());
    let value = Secret::new("plum".into());
    match store.set(&account, &value) {
        Err(StoreError::Denied(reason)) if may_be_unavailable() => {
            eprintln!("credential store: environment unavailable: {reason}");
            return;
        }
        other => other.unwrap(),
    }
    let cut = || {
        bus::cut_connections_of_this_process();
        // The library reads the message on its own time.
        std::thread::sleep(std::time::Duration::from_millis(300));
    };
    cut();
    let read = store.get(&account);
    cut();
    let changed = store.set(&account, &Secret::new("pear".into()));
    let read_again = store.get(&account);
    cut();
    let deleted = store.delete(&account);
    let after = store.get(&account);
    assert_eq!(read, Ok(Some(value)));
    assert_eq!(changed, Ok(()));
    assert_eq!(read_again, Ok(Some(Secret::new("pear".into()))));
    assert_eq!(deleted, Ok(()));
    assert_eq!(after, Ok(None));
}

/// Just enough D-Bus to send a message no library would.
#[cfg(all(unix, not(target_os = "macos")))]
mod bus {
    use std::io::{Read, Write};
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};

    /// Every connection to the session bus with a low number gets it: the
    /// bus of this test is its own, and other programs ignore the flag, as
    /// D-Bus asks.
    pub fn cut_connections_of_this_process() {
        let mut bus = connect();
        for (serial, n) in (2..).zip(0..60) {
            let to = format!(":1.{n}");
            // 0x80 is no flag that D-Bus knows, 0x1 wants no answer.
            let ping = call(serial, 0x81, &to, "org.freedesktop.DBus.Peer", "Ping");
            bus.write_all(&ping).unwrap();
        }
        // An answer means that the bus has passed the others on.
        let own = "org.freedesktop.DBus";
        bus.write_all(&call(99, 0, own, own, "GetId")).unwrap();
        let mut answer = [0; 4096];
        assert!(bus.read(&mut answer).unwrap() > 0);
    }

    fn connect() -> UnixStream {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        let part = |name: &str| {
            let rest = address.split_once(name)?.1;
            Some(rest.split([',', ';']).next().unwrap().to_owned())
        };
        let mut bus = match (part("path="), part("abstract=")) {
            (Some(path), _) => UnixStream::connect(path).unwrap(),
            (_, Some(name)) => {
                UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).unwrap()).unwrap()
            }
            _ => panic!("no address of a socket: {address}"),
        };
        // The person that the socket belongs to, without a number given.
        bus.write_all(b"\0AUTH EXTERNAL\r\nDATA\r\nBEGIN\r\n")
            .unwrap();
        let own = "org.freedesktop.DBus";
        bus.write_all(&call(1, 0, own, own, "Hello")).unwrap();
        bus
    }

    /// A method call without a body to `/`.
    fn call(serial: u32, flags: u8, to: &str, interface: &str, member: &str) -> Vec<u8> {
        let mut fields = Vec::new();
        for (code, kind, value) in [
            (1, b'o', "/"),
            (2, b's', interface),
            (3, b's', member),
            (6, b's', to),
        ] {
            fields.resize(fields.len().next_multiple_of(8), 0);
            fields.extend([code, 1, kind, 0]);
            fields.extend(u32::try_from(value.len()).unwrap().to_le_bytes());
            fields.extend(value.as_bytes());
            fields.push(0);
        }
        let mut message = vec![b'l', 1, flags, 1];
        for n in [0, serial, u32::try_from(fields.len()).unwrap()] {
            message.extend(n.to_le_bytes());
        }
        message.extend(fields);
        message.resize(message.len().next_multiple_of(8), 0);
        message
    }
}
