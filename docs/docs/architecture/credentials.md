# Credentials

The core keeps the person's secrets (run configuration secrets now, AI provider keys next) in one service, `credentials` ([ADR 0091](../adr/0091-credential-store.md)).

## Where secrets are kept

| Platform | Store | Without it |
|---|---|---|
| Windows | Credential Manager | Saving a secret is refused, with the reason |
| macOS | The login Keychain | Saving a secret is refused, with the reason |
| Linux and other Unix | The Secret Service (GNOME Keyring, KWallet and others) over D-Bus | A private file, `credentials-private.toml`, mode `0600`; the status says so and why |

`Ide::credential_status` reports the store in use (or that none is needed yet), whether values are loaded, how many changes are waiting, and the last problem. It never carries a value.

## How it works

- **Lazy.** The service starts when a run configuration refers to a secret, when the secrets editor is shown (`Ide::open_credentials`), or when an old `run-secrets.toml` waits to be moved. Before that there is no thread and no store connection.
- **Off the owner thread.** A worker thread talks to the store. Every change has a 20 second deadline. The new value is used at once; if the store refuses, or does not answer in time, the change is undone and the reason shown. A late answer is ignored.
- **Profiles.** Each configuration folder has a random profile id in `credentials.toml`, which prefixes every account (`<profile>/run/<name>`). The file lists account names only.
- **Migration.** An old `run-secrets.toml` is moved into the store on first start and deleted once every value is stored. If the store refuses, the file is left and the status says why.
- **Values.** Held as `Secret` (cleared from memory when dropped), never in logs, previews, diagnostics or notifications. At most 2,048 bytes each and 512 per profile.

## Run configurations

A configuration's `secret = "name"` entry reads `run/<name>` from the service when the run starts. References are checked once the service has loaded; before that, starting such a run says the secrets are still loading.

## Limitations

- A locked keychain or keyring may ask the person to unlock it; until they do, changes wait (and fail after the deadline).
- The Linux kernel keyring is not used: it does not survive a restart.
