# Credentials

The core keeps the person's secrets (run configuration secrets now, AI provider keys next) in one service, `credentials` ([ADR 0091](../adr/0091-credential-store.md)).

## Where secrets are kept

| Platform | Store | Without it |
|---|---|---|
| Windows | Credential Manager | Saving a secret is refused, with the reason |
| macOS | The login Keychain | The private file, as on Linux (the Keychain is always present in a login session) |
| Linux and other Unix | The Secret Service (GNOME Keyring, KWallet and others) over D-Bus | Only when there is no store at all (no session bus, or no provider on it): a private file, `credentials-private.toml`, mode `0600`; the status says so and why |

`Ide::credential_status` reports the store in use (or that none is needed yet), whether values are loaded, how many changes are waiting, and the last problem. It never carries a value.

## How it works

- **Lazy.** The service starts when a run configuration refers to a secret, when the secrets editor is shown (`Ide::open_credentials`), or when an old `run-secrets.toml` waits to be moved. Before that there is no thread and no store connection.
- **Off the owner thread.** A worker thread talks to the store. Every change has a 20 second deadline. The new value is used at once; if the store refuses, or does not answer in time, the change is undone and the reason shown.
- **Late answers are reconciled.** A change that timed out may still be carried out by the store later. When its answer arrives, the core asks the store what it now holds for that account and uses that, telling the person; if a newer change to the same account is still on its way, that one decides. A timed-out change the worker had not started yet is skipped and never reaches the store. Changes run in order, so a late one can never overwrite a newer one.
- **Missing, locked and failing stores are told apart.** Only a store that is not there at all (no session bus, no Secret Service provider, a stale bus socket) may be replaced by the private file, and only for a profile that has never kept secrets in a store (`credentials.toml` records `backend`). A locked collection, a dismissed prompt, refused access, or a bus that does not answer now is *inaccessible*: saving is refused with the reason ("not saved anywhere weaker"), nothing moves, and the store is tried again on the next change (at most every 5 s).
- **A lost connection is made again.** On Linux the store is one connection to the session bus. When a call fails, it is tried once more on a new connection, because one that was cut never works again. A refusal (a locked keyring, a dismissed question) is not tried again.
- **Bounds.** Changes waiting for the store and timed-out changes still unanswered share one bound of 64; the worker's queue holds at most those plus one reconciliation each. At most 512 values of 2,048 bytes are cached per profile (1 MiB).
- **Profiles.** Each configuration folder has a random profile id in `credentials.toml`, which prefixes every account (`<profile>/run/<name>`). The file lists account names only.
- **Migration.** An old `run-secrets.toml` is moved into the store on first start and deleted once every value is stored. If the store refuses, the file is left and the status says why. An interrupted migration resumes on the next start and skips accounts already in the store, so a value changed since is never overwritten by the old file.
- **Moving out of the file.** A profile that used the private file moves its values into a store that appears later, keeping any value the store already holds, then deletes the file.
- **Values.** Held as `Secret` (cleared from memory when dropped), never in logs, previews, diagnostics or notifications. At most 2,048 bytes each and 512 per profile.

## Run configurations

A configuration's `secret = "name"` entry reads `run/<name>` from the service when the run starts. References are checked once the service has loaded; before that, starting such a run says the secrets are still loading.

## Limitations

- A locked keychain or keyring may ask the person to unlock it; until they do, changes wait (and fail after the deadline; a late success is then reconciled).
- The Secret Service cannot tell a temporarily stalled bus from a broken one: both refuse saving until the store answers, rather than fall back.
- The Linux kernel keyring is not used: it does not survive a restart.
