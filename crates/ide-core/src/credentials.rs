//! The shared credential service (Phase 3 036; ADR 0063 amendment 1,
//! ADR 0064 E-01 retirement, ADR 0091).
//!
//! One place for the person's secrets: run configuration secrets now, AI
//! provider keys and others through the same service.
//!
//! - **Where.** The operating system's store ([`ide_credentials`]):
//!   Windows Credential Manager, the macOS Keychain, the Secret Service on
//!   Linux. On Unix without a store (no D-Bus session or keyring daemon),
//!   a private file (`credentials-private.toml`, mode `0600`) is used, and
//!   the status says so; it is never silent. On Windows there is no
//!   fallback: without Credential Manager, saving a secret is refused with
//!   the reason.
//! - **Never on the owner thread.** Store calls can block (a locked
//!   keychain asks the person; D-Bus can stall), so a worker thread makes
//!   them, one at a time, in the order they were made. Requests carry an
//!   id and a deadline; a request that does not finish in time is reported
//!   as not saved and its change undone in the cache.
//! - **Late answers are reconciled, never trusted blindly.** A timed-out
//!   request the worker has not started yet is skipped, so it can never
//!   land later. One already inside the store may still finish: when its
//!   answer arrives late, the worker reads back what the store now holds
//!   for that account and the cache adopts it, unless a newer change to the
//!   account is still on its way (that change comes after it in the
//!   worker's order, so a stale change never overwrites a newer one).
//! - **Unavailable is not inaccessible.** A Unix computer with no store at
//!   all uses the private file. A store that was used before but cannot be
//!   reached now, or that is locked or refuses access, is never replaced
//!   by the file: saving is refused with the reason and the store is tried
//!   again. When a store appears where the file was used, the file's
//!   values move into the store.
//! - **Profiles.** Each configuration folder has its own random profile id
//!   (`credentials.toml`), the prefix of every account name, so two
//!   profiles, or two test runs, never see each other's secrets.
//! - **Names only on disk.** `credentials.toml` holds the profile id and
//!   the account names (no values), so the secrets a configuration refers
//!   to can be listed without asking the store.
//! - **Migration.** An old `run-secrets.toml` is moved into the store once
//!   and deleted when every value is stored. If the store cannot take
//!   them, the file is left as it is and the status says why.
//!
//! Values are [`Secret`]s: cleared from memory when dropped and never
//! printed.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

pub use ide_credentials::{MemoryStore, Secret, SecretStore, StoreError};
use serde::{Deserialize, Serialize};

/// How long a store request may take before it is reported as failed.
pub const STORE_DEADLINE: Duration = Duration::from_secs(20);
/// Credentials one profile keeps.
pub const MAX_CREDENTIALS: usize = 512;
/// Store requests waiting at once, counting timed-out ones the worker has
/// not answered yet (so a hung store cannot grow the queue).
const MAX_PENDING: usize = 64;
/// How often an inaccessible store is tried again, at most.
const REOPEN_EVERY: Duration = if cfg!(test) {
    Duration::from_millis(20)
} else {
    Duration::from_secs(5)
};

/// Which store an [`crate::IdeOptions`] asks for.
#[derive(Clone, Default)]
pub enum CredentialChoice {
    /// The operating system's store (and on Unix, the private file when
    /// there is none).
    #[default]
    System,
    /// A given store (tests; a session that keeps nothing).
    Store(Arc<dyn SecretStore>),
    /// A store opened by this function, standing in for the operating
    /// system's (tests of stores that cannot be reached, are locked or
    /// appear later).
    Opener(Arc<StoreOpener>),
}

/// Opens a store, as [`ide_credentials::SystemStore::open`] does.
pub type StoreOpener = dyn Fn() -> Result<Arc<dyn SecretStore>, StoreError> + Send + Sync;

impl std::fmt::Debug for CredentialChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::System => f.write_str("System"),
            Self::Store(s) => write!(f, "Store({})", s.name()),
            Self::Opener(_) => f.write_str("Opener"),
        }
    }
}

/// Where credentials are kept, for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialBackend {
    /// Not needed yet: nothing has asked for a secret this session.
    NotStarted,
    /// Still opening the store.
    Opening,
    /// The operating system's store (or a given one), by name.
    Store { name: String },
    /// Unix without a store: the private file, and why.
    PrivateFile { path: PathBuf, reason: String },
    /// The store this profile uses cannot be reached now, is locked or
    /// refuses access. Nothing moves to a weaker place: saving is refused
    /// and the store is tried again.
    Inaccessible { reason: String },
    /// Nothing can keep secrets; saving is refused.
    Unavailable { reason: String },
}

/// The service's state, for the settings page and status checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialStatus {
    pub backend: CredentialBackend,
    /// Values are loaded and usable.
    pub loaded: bool,
    /// Changes not yet confirmed by the store.
    pub saving: usize,
    /// The last problem (a refused change, a migration left undone).
    pub problem: Option<String>,
}

/// The names file: the profile id and the account names, no values.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    profile: String,
    #[serde(default)]
    accounts: Vec<String>,
    /// Where this profile's secrets were last kept: `system` (an
    /// operating-system store) or `private-file`; empty before first use.
    #[serde(default)]
    backend: String,
    /// What the person is told when the file could not be read.
    #[serde(skip)]
    damage: Option<String>,
    /// The damaged file has no copy yet, so it is not replaced.
    #[serde(skip)]
    not_kept: bool,
}

const BACKEND_SYSTEM: &str = "system";
const BACKEND_FILE: &str = "private-file";

enum Request {
    Set {
        id: u64,
        account: String,
        value: Option<Secret>,
    },
    /// Read back what the store holds for an account (after a late answer).
    Reconcile { account: String },
}

enum Reply {
    Opened(CredentialBackend),
    Loaded {
        values: BTreeMap<String, Secret>,
        problem: Option<String>,
    },
    Done {
        id: u64,
        result: Result<(), String>,
    },
    /// What the store holds for an account now (`None`: nothing).
    Actual {
        account: String,
        value: Result<Option<Secret>, String>,
    },
}

/// A read-only view of the AI keys (`ai/…`), refreshed on every change.
#[derive(Clone, Default)]
pub(crate) struct SharedValues(Arc<std::sync::RwLock<BTreeMap<String, Secret>>>);

impl SharedValues {
    /// A stored value by account.
    pub(crate) fn get(&self, account: &str) -> Option<String> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .map(|v| v.expose().to_owned())
    }
}

/// Accounts the AI registry may read.
const SHARED_NAMESPACE: &str = "ai/";
/// Accounts the connections to services may read.
const SERVICES_NAMESPACE: &str = "services/";

struct Start {
    worker: Worker,
    choice: CredentialChoice,
}

struct Pending {
    account: String,
    previous: Option<Secret>,
    deadline: Instant,
}

/// The service, owned by [`crate::Ide`].
pub(crate) struct CredentialState {
    /// What the worker needs, until it starts.
    start: Option<Start>,
    legacy_path: PathBuf,
    backend: CredentialBackend,
    loaded: bool,
    problem: Option<String>,
    values: BTreeMap<String, Secret>,
    /// The values under `ai/`, for the AI registry's key lookup, which
    /// runs where the owner's state cannot be borrowed.
    shared: SharedValues,
    /// The values under `services/`, for calls on workers.
    shared_services: SharedValues,
    pending: BTreeMap<u64, Pending>,
    /// Timed-out requests the worker has not answered yet, by id: their
    /// account. Counted against [`MAX_PENDING`].
    expired: BTreeMap<u64, String>,
    /// Requests the owner gave up on; the worker skips any it has not
    /// started.
    abandoned: Arc<std::sync::Mutex<std::collections::BTreeSet<u64>>>,
    next: u64,
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    /// AI keys on their way from a variable into the store: the provider
    /// and the key. Its settings change once the store has it.
    moves: Vec<(String, Secret)>,
    /// Names changed since the owner last looked (loaded, or a change
    /// undone): run configurations recheck their secret references.
    names_changed: bool,
    /// Anything the person sees changed (for the invalidation).
    changed: bool,
}

impl std::fmt::Debug for CredentialState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialState")
            .field("backend", &self.backend)
            .field("credentials", &self.values.len())
            .finish()
    }
}

impl CredentialState {
    /// Nothing starts until the service is first needed
    /// ([`Self::ensure_started`]): no thread, no store connection.
    pub(crate) fn new(
        paths: &crate::config::ConfigPaths,
        choice: CredentialChoice,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        // Placeholder channels until the worker starts.
        let (requests, _) = mpsc::channel();
        let (_, replies) = mpsc::channel();
        let legacy_path = paths.run_secrets();
        Self {
            start: Some(Start {
                worker: Worker {
                    index_path: paths.credentials_index(),
                    fallback_path: paths.credentials_fallback(),
                    legacy_path: legacy_path.clone(),
                    replies: mpsc::channel().0,
                    waker,
                    abandoned: Arc::default(),
                },
                choice,
            }),
            legacy_path,
            backend: CredentialBackend::Opening,
            loaded: false,
            problem: None,
            values: BTreeMap::new(),
            shared: SharedValues::default(),
            shared_services: SharedValues::default(),
            pending: BTreeMap::new(),
            expired: BTreeMap::new(),
            abandoned: Arc::default(),
            next: 1,
            requests,
            replies,
            moves: Vec::new(),
            names_changed: false,
            changed: false,
        }
    }

    /// Start the worker (open the store, load, migrate) if it has not
    /// started. Called when secrets are first needed: a configuration
    /// refers to one, the person edits them, or an old secrets file waits
    /// to be moved.
    pub(crate) fn ensure_started(&mut self) {
        let Some(Start { mut worker, choice }) = self.start.take() else {
            return;
        };
        let (requests, worker_requests) = mpsc::channel();
        let (worker_replies, replies) = mpsc::channel();
        worker.replies = worker_replies;
        worker.abandoned = Arc::clone(&self.abandoned);
        self.requests = requests;
        self.replies = replies;
        self.changed = true;
        if let Err(e) = std::thread::Builder::new()
            .name("credentials".into())
            .spawn(move || worker.run(choice, worker_requests))
        {
            self.backend = CredentialBackend::Unavailable {
                reason: format!("could not start the credential worker: {e}"),
            };
            self.loaded = true;
            self.names_changed = true;
        }
    }

    /// The worker has started (or could not).
    pub(crate) fn started(&self) -> bool {
        self.start.is_none()
    }

    /// An old secrets file waits to be moved into the store.
    pub(crate) fn legacy_waiting(&self) -> bool {
        !self.started() && self.legacy_path.exists()
    }

    /// A value, when loaded and set.
    pub(crate) fn value(&self, account: &str) -> Option<&Secret> {
        self.values.get(account)
    }

    /// Names under `namespace/`, without the prefix.
    pub(crate) fn names(&self, namespace: &str) -> Vec<String> {
        let prefix = format!("{namespace}/");
        self.values
            .keys()
            .filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned))
            .collect()
    }

    pub(crate) fn status(&self) -> CredentialStatus {
        CredentialStatus {
            backend: if self.started() {
                self.backend.clone()
            } else {
                CredentialBackend::NotStarted
            },
            loaded: self.loaded,
            saving: self.pending.len(),
            problem: self.problem.clone(),
        }
    }

    /// Set (or with `None` remove) a credential. The cache changes now, so
    /// the value is used at once; the store confirms later, and a refusal
    /// undoes the change and reports it.
    pub(crate) fn set(&mut self, account: &str, value: Option<Secret>) -> Result<(), String> {
        ide_credentials::check_account(account).map_err(|e| e.to_string())?;
        self.ensure_started();
        // While the store opens, changes queue behind the load; a store
        // that turns out to be missing refuses them, and they are undone.
        if let CredentialBackend::Unavailable { reason } = &self.backend {
            return Err(format!(
                "secrets cannot be saved on this computer: {reason}"
            ));
        }
        if let Some(v) = &value
            && v.expose().len() > ide_credentials::MAX_VALUE
        {
            return Err(format!(
                "a secret value is at most {} bytes",
                ide_credentials::MAX_VALUE
            ));
        }
        if value.is_some()
            && !self.values.contains_key(account)
            && self.values.len() >= MAX_CREDENTIALS
        {
            return Err("too many secrets are saved; remove one first".into());
        }
        if self.pending.len() + self.expired.len() >= MAX_PENDING {
            return Err("too many changes are waiting for the credential store".into());
        }
        let id = self.next;
        self.next += 1;
        let previous = match &value {
            Some(v) => self.values.insert(account.to_owned(), v.clone()),
            None => self.values.remove(account),
        };
        let previous_kept = previous.clone();
        if self
            .requests
            .send(Request::Set {
                id,
                account: account.to_owned(),
                value,
            })
            .is_err()
        {
            self.undo(Pending {
                account: account.to_owned(),
                previous,
                deadline: Instant::now(),
            });
            return Err("the credential worker has stopped".into());
        }
        self.publish();
        self.changed = true;
        self.pending.insert(
            id,
            Pending {
                account: account.to_owned(),
                previous: previous_kept,
                deadline: Instant::now() + STORE_DEADLINE,
            },
        );
        Ok(())
    }

    /// Owner turn: take the worker's answers and expire late requests.
    /// `true` when anything changed.
    pub(crate) fn tick(&mut self, now: Instant) -> bool {
        if !self.started() {
            return false;
        }
        let mut changed = false;
        loop {
            match self.replies.try_recv() {
                Ok(Reply::Opened(backend)) => {
                    self.backend = backend;
                    changed = true;
                }
                Ok(Reply::Loaded { values, problem }) => {
                    // Changes made meanwhile win over what was loaded.
                    for (k, v) in values {
                        if !self.pending.values().any(|p| p.account == k) {
                            self.values.entry(k).or_insert(v);
                        }
                    }
                    self.loaded = true;
                    self.names_changed = true;
                    self.publish();
                    if problem.is_some() {
                        self.problem = problem;
                    }
                    changed = true;
                }
                Ok(Reply::Done { id, result }) => {
                    if let Some(pending) = self.pending.remove(&id) {
                        if let Err(reason) = result {
                            self.undo(pending);
                            self.problem = Some(reason);
                        }
                        changed = true;
                    } else if let Some(account) = self.expired.remove(&id) {
                        // A late answer (done, refused or skipped): ask
                        // what the store holds rather than guess.
                        let _ = result;
                        let _ = self.requests.send(Request::Reconcile { account });
                    }
                }
                Ok(Reply::Actual { account, value }) => {
                    changed |= self.reconcile(account, value);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !matches!(self.backend, CredentialBackend::Unavailable { .. }) {
                        self.backend = CredentialBackend::Unavailable {
                            reason: "the credential worker stopped".into(),
                        };
                        changed = true;
                    }
                    break;
                }
            }
        }
        let expired: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, p)| p.deadline <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            if let Some(pending) = self.pending.remove(&id) {
                self.abandoned
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(id);
                self.expired.insert(id, pending.account.clone());
                self.problem = Some(format!(
                    "the credential store did not answer within {} s; the change to `{}` was not saved",
                    STORE_DEADLINE.as_secs(),
                    pending.account.split_once('/').map_or("", |(_, n)| n)
                ));
                self.undo(pending);
                changed = true;
            }
        }
        changed
    }

    /// Refresh the shared views after the values changed.
    fn publish(&self) {
        for (namespace, shared) in [
            (SHARED_NAMESPACE, &self.shared),
            (SERVICES_NAMESPACE, &self.shared_services),
        ] {
            let view: BTreeMap<String, Secret> = self
                .values
                .range(namespace.to_owned()..)
                .take_while(|(k, _)| k.starts_with(namespace))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            *shared
                .0
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = view;
        }
    }

    /// The services' view of their secrets.
    pub(crate) fn shared_services(&self) -> SharedValues {
        self.shared_services.clone()
    }

    /// The AI registry's view of stored keys.
    pub(crate) fn shared(&self) -> SharedValues {
        self.shared.clone()
    }

    fn undo(&mut self, pending: Pending) {
        match pending.previous {
            Some(v) => {
                self.values.insert(pending.account, v);
            }
            None => {
                self.values.remove(&pending.account);
            }
        }
        self.names_changed = true;
        self.publish();
    }

    /// Adopt what the store holds for `account` after a late answer,
    /// unless a newer change to it is still on its way (it comes later in
    /// the worker's order and decides). `true` when the cache changed.
    fn reconcile(&mut self, account: String, value: Result<Option<Secret>, String>) -> bool {
        if self.pending.values().any(|p| p.account == account) {
            return false;
        }
        let value = match value {
            Ok(value) => value,
            Err(reason) => {
                self.problem = Some(format!(
                    "a late change to `{}` could not be checked: {reason}",
                    account.split_once('/').map_or("", |(_, n)| n)
                ));
                return true;
            }
        };
        if self.values.get(&account) == value.as_ref() {
            return false;
        }
        self.problem = Some(format!(
            "the credential store finished a change to `{}` late; the value it holds now is used",
            account.split_once('/').map_or("", |(_, n)| n)
        ));
        match value {
            Some(v) => {
                self.values.insert(account, v);
            }
            None => {
                self.values.remove(&account);
            }
        }
        self.names_changed = true;
        self.publish();
        true
    }

    /// The providers whose key the store has confirmed. One it refused is
    /// dropped; [`CredentialStatus`] says why.
    fn moved(&mut self) -> Vec<String> {
        let mut arrived = Vec::new();
        for (provider, key) in std::mem::take(&mut self.moves) {
            let account = crate::config::ai_key_account(&provider);
            if self.pending.values().any(|p| p.account == account) {
                self.moves.push((provider, key));
            } else if self.values.get(&account) == Some(&key) {
                arrived.push(provider);
            }
        }
        arrived
    }

    /// Names changed since the last call (loaded, or a change undone).
    pub(crate) fn take_names_changed(&mut self) -> bool {
        std::mem::take(&mut self.names_changed)
    }
}

impl CredentialState {
    /// Wait up to `limit` for changes the store has not confirmed yet, so
    /// a change made just before closing reaches the store before the
    /// next session reads it.
    pub(crate) fn settle(&mut self, limit: Duration) {
        let end = Instant::now() + limit;
        while !self.pending.is_empty() && Instant::now() < end {
            match self.replies.recv_timeout(Duration::from_millis(20)) {
                Ok(Reply::Done { id, result }) => {
                    if let Some(pending) = self.pending.remove(&id)
                        && let Err(reason) = result
                    {
                        self.undo(pending);
                        self.problem = Some(reason);
                    }
                    self.expired.remove(&id);
                }
                Ok(Reply::Actual { account, value }) => {
                    self.reconcile(account, value);
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
}

impl crate::subsystem::Subsystem for CredentialState {
    fn poll(&mut self, cx: &mut crate::subsystem::Cx<'_>) {
        if self.tick(cx.now) || std::mem::take(&mut self.changed) {
            cx.mark(crate::invalidations::Invalidation::Credentials);
        }
    }

    fn shutdown(&mut self) {
        self.settle(Duration::from_secs(2));
    }
}

impl crate::Ide {
    /// Where secrets are kept, whether they are loaded, changes waiting
    /// for the store and the last problem. Never a value.
    pub fn credential_status(&self) -> CredentialStatus {
        self.credentials.status()
    }

    /// Start the credential service now (the secrets editor is shown).
    /// It loads in the background; [`Self::credential_status`] says when.
    pub fn open_credentials(&mut self) {
        self.credentials.ensure_started();
    }

    /// Save (or with `None` remove) an AI provider's key in the credential
    /// store, for a provider configured with `api_key_store`. Requests
    /// already running keep the key they started with; new ones use this
    /// one (the AI clients are rebuilt, which cancels running requests).
    pub fn set_ai_key(&mut self, provider: &str, value: Option<String>) -> Result<(), String> {
        ide_ai::registry::AiProviderId::new(provider).map_err(|e| e.to_string())?;
        if value.as_ref().is_some_and(|v| v.trim().is_empty()) {
            return Err("the key is empty".into());
        }
        self.credentials.set(
            &crate::config::ai_key_account(provider),
            value.map(Secret::new),
        )?;
        self.ai_keys_changed();
        self.mark(crate::invalidations::Invalidation::Credentials);
        Ok(())
    }

    /// Providers with a key saved in the credential store (never the
    /// keys).
    pub fn ai_key_names(&self) -> Vec<String> {
        self.credentials.names("ai")
    }

    /// Copy `provider`'s key from its environment variable into the
    /// credential store. Its settings name the store once the store has
    /// confirmed the key ([`Self::ai_key_moving`]); until then, and when the
    /// store refuses it, the variable stays in use. Sorite cannot take the
    /// variable out of the person's environment.
    pub fn move_ai_key_to_store(&mut self, provider: &str) -> Result<(), String> {
        let ai = self.settings().ai.as_ref();
        let variables = ai.map(crate::config::AiSettings::key_variables);
        let (_, name) = variables
            .unwrap_or_default()
            .into_iter()
            .find(|(id, _)| id == provider)
            .ok_or_else(|| format!("`{provider}` does not take its key from a variable"))?;
        let key = ide_ai::process_env(&name)
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("the environment variable `{name}` is not set"))?;
        self.set_ai_key(provider, Some(key.clone()))?;
        self.credentials.moves.retain(|(id, _)| id != provider);
        let moving = (provider.to_owned(), Secret::new(key));
        self.credentials.moves.push(moving);
        Ok(())
    }

    /// The store has not answered yet about moving `provider`'s key.
    pub fn ai_key_moving(&self, provider: &str) -> bool {
        self.credentials.moves.iter().any(|(id, _)| id == provider)
    }

    /// Settings of providers whose key arrived in the store name the store.
    fn finish_key_moves(&mut self) {
        let arrived = self.credentials.moved();
        let Some(mut ai) = self.settings().ai.clone().filter(|_| !arrived.is_empty()) else {
            return;
        };
        for provider in &arrived {
            ai.key_in_store(provider);
        }
        if let Err(e) = self.save_ai_settings(ai) {
            self.credentials.problem = Some(format!(
                "the key is in the credential store, but the settings still name the variable: {e}"
            ));
        }
    }

    /// Clients built with an earlier key are dropped.
    fn ai_keys_changed(&mut self) {
        let config = self.settings().ai.as_ref().map(|s| s.to_config());
        if let Some(Ok(config)) = config
            && self.ai.as_ref().is_some_and(|ai| ai.has_service())
            && let Some(service) = self.ai_mut().service_mut()
        {
            let _ = service.set_config(config);
        }
    }

    /// Start the service when secrets are first needed; when it loaded or
    /// undid a change, run configurations recheck their references.
    pub(crate) fn credentials_tick(&mut self) {
        let ai_needs_keys = || {
            self.ai.as_ref().is_some_and(|ai| ai.has_service())
                && self
                    .settings()
                    .ai
                    .as_ref()
                    .is_some_and(|ai| !ai.stored_key_providers().is_empty())
        };
        if !self.credentials.started()
            && (self.run_configs.uses_secrets()
                || self.credentials.legacy_waiting()
                || ai_needs_keys())
        {
            self.credentials.ensure_started();
            self.mark(crate::invalidations::Invalidation::Credentials);
        }
        self.finish_key_moves();
        if self.credentials.take_names_changed()
            && self
                .run_configs
                .set_secret_names(self.credentials.names(crate::run_configs::RUN_SECRETS))
        {
            self.mark(crate::invalidations::Invalidation::RunConfigurations);
        }
    }
}

fn is_profile(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The worker: opens the store, loads and migrates, then applies changes
/// in order.
struct Worker {
    index_path: PathBuf,
    fallback_path: PathBuf,
    legacy_path: PathBuf,
    replies: Sender<Reply>,
    waker: Arc<dyn Fn() + Send + Sync>,
    abandoned: Arc<std::sync::Mutex<std::collections::BTreeSet<u64>>>,
}

/// What the worker could open.
enum Opened {
    Store(Arc<dyn SecretStore>, CredentialBackend, &'static str),
    /// A store this profile depends on cannot be used now: retry later.
    Inaccessible(String),
    /// Nothing can keep secrets here (Windows without Credential Manager).
    #[cfg_attr(unix, allow(dead_code))]
    Unavailable(String),
}

impl Worker {
    fn send(&self, reply: Reply) {
        if self.replies.send(reply).is_ok() {
            (self.waker)();
        }
    }

    fn run(self, choice: CredentialChoice, requests: Receiver<Request>) {
        let mut index = self.read_index();
        let mut opened = self.open(&choice, &index);
        let mut tried = Instant::now();
        let mut announced = false;
        // Refuse every change until a store opens (retried at most every
        // REOPEN_EVERY while it is only inaccessible).
        let (store, kind) = loop {
            match opened {
                Opened::Store(store, backend, kind) => {
                    self.send(Reply::Opened(backend));
                    break (store, kind);
                }
                Opened::Inaccessible(_) | Opened::Unavailable(_) if announced => {}
                Opened::Inaccessible(ref reason) => {
                    announced = true;
                    self.send(Reply::Opened(CredentialBackend::Inaccessible {
                        reason: reason.clone(),
                    }));
                    self.send(Reply::Loaded {
                        values: BTreeMap::new(),
                        problem: Some(format!(
                            "saved secrets cannot be read now: {reason}. They were not moved anywhere else; Sorite tries the store again when a secret is saved."
                        )),
                    });
                }
                Opened::Unavailable(ref reason) => {
                    announced = true;
                    self.send(Reply::Opened(CredentialBackend::Unavailable {
                        reason: reason.clone(),
                    }));
                    self.send(Reply::Loaded {
                        values: BTreeMap::new(),
                        problem: self.legacy_left_note(),
                    });
                }
            }
            let retry = matches!(opened, Opened::Inaccessible(_));
            // Wait for a request; answer it with the refusal unless the
            // store opens now.
            let Ok(request) = requests.recv() else {
                return;
            };
            if retry && tried.elapsed() >= REOPEN_EVERY {
                tried = Instant::now();
                opened = self.open(&choice, &index);
                if let Opened::Store(store, backend, kind) = opened {
                    self.send(Reply::Opened(backend));
                    // Load, then carry out the request that woke us.
                    let store = self.load(store, kind, &mut index);
                    self.apply(store.as_ref(), &mut index, request);
                    return self.serve(store.as_ref(), &mut index, requests);
                }
            }
            match request {
                Request::Set { id, .. } => self.send(Reply::Done {
                    id,
                    result: Err(match &opened {
                        Opened::Inaccessible(reason) => format!(
                            "the credential store cannot be used now ({reason}); the secret was not saved, and not saved anywhere weaker"
                        ),
                        _ => "secrets cannot be saved on this computer".into(),
                    }),
                }),
                Request::Reconcile { account } => self.send(Reply::Actual {
                    account,
                    value: Err("the credential store cannot be used now".into()),
                }),
            }
        };
        let store = self.load(store, kind, &mut index);
        self.serve(store.as_ref(), &mut index, requests);
    }

    /// Read the profile's values (and move the old secrets file, and a
    /// private file the store now replaces, into it).
    fn load(
        &self,
        store: Arc<dyn SecretStore>,
        kind: &str,
        index: &mut Index,
    ) -> Arc<dyn SecretStore> {
        let mut values = BTreeMap::new();
        let mut problem = index.damage.clone();
        let mut kept = Vec::new();
        for account in &index.accounts {
            match store.get(&format!("{}/{account}", index.profile)) {
                Ok(Some(v)) => {
                    values.insert(account.clone(), v);
                    kept.push(account.clone());
                }
                Ok(None) => {}
                Err(e) => {
                    problem = Some(format!("a saved secret could not be read: {e}"));
                    kept.push(account.clone());
                }
            }
        }
        index.accounts = kept;
        #[cfg(unix)]
        if kind == BACKEND_SYSTEM
            && index.backend == BACKEND_FILE
            && let Some(note) = self.move_private_file(store.as_ref(), index, &mut values)
        {
            problem = Some(note);
        }
        if let Some(note) = self.migrate(store.as_ref(), index, &mut values) {
            problem = Some(note);
        }
        // Only a profile that is not waiting to move out of the file
        // switches what it records.
        if !(kind == BACKEND_SYSTEM && index.backend == BACKEND_FILE && self.fallback_path.exists())
        {
            index.backend = kind.to_owned();
        }
        self.write_index(index);
        self.send(Reply::Loaded { values, problem });
        store
    }

    /// Carry out requests in order until the owner goes away.
    fn serve(&self, store: &dyn SecretStore, index: &mut Index, requests: Receiver<Request>) {
        for request in requests {
            self.apply(store, index, request);
        }
    }

    fn apply(&self, store: &dyn SecretStore, index: &mut Index, request: Request) {
        match request {
            Request::Set { id, account, value } => {
                // The owner gave up on it before it started: it never
                // lands, so nothing the person was told is contradicted.
                if self
                    .abandoned
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&id)
                {
                    self.send(Reply::Done {
                        id,
                        result: Err("given up before it started".into()),
                    });
                    return;
                }
                let full = format!("{}/{account}", index.profile);
                let result = match &value {
                    Some(v) => store.set(&full, v),
                    None => store.delete(&full),
                }
                .map_err(|e| e.to_string());
                if result.is_ok() {
                    index.accounts.retain(|a| a != &account);
                    if value.is_some() {
                        index.accounts.push(account);
                    }
                    index.accounts.sort();
                    self.write_index(index);
                }
                self.abandoned
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&id);
                self.send(Reply::Done { id, result });
            }
            Request::Reconcile { account } => {
                let value = store
                    .get(&format!("{}/{account}", index.profile))
                    .map_err(|e| e.to_string());
                self.send(Reply::Actual { account, value });
            }
        }
    }

    /// Open the store. A profile that kept its secrets in the system store
    /// before, or a store that is locked or refuses access, is never
    /// replaced by the private file.
    fn open(&self, choice: &CredentialChoice, index: &Index) -> Opened {
        let result = match choice {
            CredentialChoice::Store(store) => Ok(Arc::clone(store)),
            CredentialChoice::Opener(open) => open(),
            CredentialChoice::System => {
                ide_credentials::SystemStore::open().map(|s| Arc::new(s) as Arc<dyn SecretStore>)
            }
        };
        match result {
            Ok(store) => {
                let name = store.name().to_owned();
                Opened::Store(store, CredentialBackend::Store { name }, BACKEND_SYSTEM)
            }
            Err(error) => {
                // Only a store that is not there at all (no session bus, no
                // provider) may be replaced, and only for a profile that has
                // not kept secrets in one. Locked, refused or failing now
                // (a stalled bus, a restarting daemon) never downgrades.
                let used_before = index.backend == BACKEND_SYSTEM
                    && (!index.accounts.is_empty() || index.damage.is_some());
                if used_before || !matches!(error, StoreError::Unavailable(_)) {
                    log::warn!(
                        "the credential store cannot be used now ({error}); not falling back"
                    );
                    Opened::Inaccessible(error.to_string())
                } else {
                    self.fallback(error)
                }
            }
        }
    }

    #[cfg(unix)]
    fn fallback(&self, error: StoreError) -> Opened {
        log::warn!("no credential store ({error}); using the private file");
        Opened::Store(
            Arc::new(PrivateFileStore {
                path: self.fallback_path.clone(),
            }),
            CredentialBackend::PrivateFile {
                path: self.fallback_path.clone(),
                reason: error.to_string(),
            },
            BACKEND_FILE,
        )
    }

    #[cfg(not(unix))]
    fn fallback(&self, error: StoreError) -> Opened {
        let _ = &self.fallback_path;
        log::warn!("no credential store ({error}); secrets are refused");
        Opened::Unavailable(error.to_string())
    }

    /// The store now exists where the private file was used: move the
    /// file's values of this profile into it, then delete the file. Values
    /// the store already holds for an account are kept (they are newer).
    #[cfg(unix)]
    fn move_private_file(
        &self,
        store: &dyn SecretStore,
        index: &mut Index,
        values: &mut BTreeMap<String, Secret>,
    ) -> Option<String> {
        let file = PrivateFileStore {
            path: self.fallback_path.clone(),
        };
        let held = match file.read() {
            Ok(held) => held,
            Err(e) => return Some(format!("the private secrets file could not be read: {e}")),
        };
        let prefix = format!("{}/", index.profile);
        for (full, value) in &held.values {
            let Some(account) = full.strip_prefix(&prefix) else {
                continue;
            };
            if values.contains_key(account) {
                continue;
            }
            let secret = Secret::new(value.clone());
            if let Err(e) = store.set(full, &secret) {
                return Some(format!(
                    "{} was kept: its secrets could not be moved into the credential store ({e})",
                    self.fallback_path.display()
                ));
            }
            if !index.accounts.iter().any(|a| a == account) {
                index.accounts.push(account.to_owned());
            }
            values.insert(account.to_owned(), secret);
        }
        index.accounts.sort();
        index.backend = BACKEND_SYSTEM.to_owned();
        self.write_index(index);
        match std::fs::remove_file(&self.fallback_path) {
            Ok(()) => None,
            Err(e) => Some(format!(
                "the secrets were moved into the credential store, but {} could not be deleted: {e}",
                self.fallback_path.display()
            )),
        }
    }

    fn read_index(&self) -> Index {
        let read = crate::fsio::read_bounded(&self.index_path, 256 * 1024);
        let mut index = match read {
            Err(crate::fsio::ReadError::NotFound) => Index::default(),
            // It is there: Sorite never writes one without a profile.
            Ok((bytes, _)) => std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| toml::from_str(text).ok())
                .filter(|index: &Index| is_profile(&index.profile))
                .unwrap_or_else(|| self.salvage(&bytes)),
            Err(_) => self.salvage(&[]),
        };
        if !is_profile(&index.profile) {
            index.profile = new_profile_id();
            index.accounts.clear();
        }
        index
            .accounts
            .retain(|a| ide_credentials::check_account(a).is_ok());
        index.accounts.sort();
        index.accounts.dedup();
        index.accounts.truncate(MAX_CREDENTIALS);
        index
    }

    /// What a damaged names file still tells. The profile is part of every
    /// secret's name in the store: with another one none would be found.
    /// The damaged file is copied before anything replaces it.
    fn salvage(&self, bytes: &[u8]) -> Index {
        let text = String::from_utf8_lossy(bytes);
        let quoted = |from: &str| -> Vec<String> {
            let part = text.split_once(from).map_or("", |(_, rest)| rest);
            let part = part.split(['\n', ']']).next().unwrap_or_default();
            part.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect()
        };
        let first = |from| quoted(from).into_iter().next().unwrap_or_default();
        let mut index = Index {
            profile: first("profile = "),
            // One that is damaged itself names nothing in the store.
            accounts: quoted("accounts = "),
            backend: first("backend = "),
            ..Index::default()
        };
        if index.backend != BACKEND_SYSTEM && index.backend != BACKEND_FILE {
            // Never the weaker store because of a damaged file.
            index.backend = if self.fallback_path.exists() {
                BACKEND_FILE.to_owned()
            } else {
                BACKEND_SYSTEM.to_owned()
            };
        }
        let what = if is_profile(&index.profile) {
            "Secrets whose names were lost have to be entered again"
        } else {
            "Saved secrets have to be entered again"
        };
        index.damage = Some(match crate::config::keep_damaged(&self.index_path) {
            Ok(aside) => format!(
                "the list of saved secrets was damaged; a copy is {}. {what}",
                aside.display()
            ),
            Err(e) => {
                index.not_kept = true;
                format!("the list of saved secrets cannot be read and is not changed ({e}). {what}")
            }
        });
        index
    }

    fn write_index(&self, index: &Index) {
        if index.not_kept {
            return;
        }
        let text = match toml::to_string(index) {
            Ok(text) => text,
            Err(e) => {
                log::warn!("could not write the credential names: {e}");
                return;
            }
        };
        if let Err(e) = crate::fsio::replace_owned_file(&self.index_path, text.as_bytes()) {
            log::warn!("could not write the credential names: {e}");
        }
    }

    /// Move an old `run-secrets.toml` into the store; delete it only when
    /// every value was stored.
    fn migrate(
        &self,
        store: &dyn SecretStore,
        index: &mut Index,
        values: &mut BTreeMap<String, Secret>,
    ) -> Option<String> {
        let (bytes, _) = crate::fsio::read_bounded(&self.legacy_path, 1024 * 1024).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let legacy = crate::runconfig::Secrets::parse(&text);
        let mut failed = None;
        for (name, value) in legacy.entries() {
            let account = format!("run/{name}");
            // Moved by an earlier, interrupted migration (or changed since):
            // what the store holds is newer than the old file.
            if index.accounts.contains(&account) {
                continue;
            }
            let secret = Secret::new(value.to_owned());
            match store.set(&format!("{}/{account}", index.profile), &secret) {
                Ok(()) => {
                    if !index.accounts.contains(&account) {
                        index.accounts.push(account.clone());
                    }
                    values.insert(account, secret);
                }
                Err(e) => {
                    failed = Some(e.to_string());
                    break;
                }
            }
        }
        index.accounts.sort();
        match failed {
            None => {
                self.write_index(index);
                match std::fs::remove_file(&self.legacy_path) {
                    Ok(()) => {
                        log::info!("run secrets moved into the credential store");
                        None
                    }
                    Err(e) => Some(format!(
                        "the secrets were moved into the credential store, but {} could not be deleted: {e}",
                        self.legacy_path.display()
                    )),
                }
            }
            Some(e) => Some(format!(
                "{} was left as it is: its secrets could not be moved into the credential store ({e})",
                self.legacy_path.display()
            )),
        }
    }

    fn legacy_left_note(&self) -> Option<String> {
        self.legacy_path.exists().then(|| {
            format!(
                "{} was left as it is and is not used: there is no credential store to move its secrets into",
                self.legacy_path.display()
            )
        })
    }
}

/// A random profile id: 16 hex digits.
fn new_profile_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    hasher.write_u32(std::process::id());
    format!("{:016x}", hasher.finish())
}

/// Unix without a credential store: a private file (mode `0600`).
#[cfg(unix)]
#[derive(Debug)]
struct PrivateFileStore {
    path: PathBuf,
}

#[cfg(unix)]
#[derive(Debug, Default, Serialize, Deserialize)]
struct PrivateValues {
    #[serde(default)]
    values: BTreeMap<String, String>,
}

#[cfg(unix)]
impl PrivateFileStore {
    fn read(&self) -> Result<PrivateValues, StoreError> {
        crate::fsio::make_private(&self.path)
            .or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(false)
                } else {
                    Err(e)
                }
            })
            .map_err(|e| StoreError::Failed(format!("{}: {e}", self.path.display())))?;
        match crate::fsio::read_bounded(&self.path, 1024 * 1024) {
            Ok((bytes, _)) => String::from_utf8(bytes)
                .ok()
                .and_then(|t| toml::from_str(&t).ok())
                .ok_or_else(|| StoreError::Failed(format!("{} is damaged", self.path.display()))),
            Err(crate::fsio::ReadError::NotFound) => Ok(PrivateValues::default()),
            Err(e) => Err(StoreError::Failed(format!("{}: {e}", self.path.display()))),
        }
    }

    fn write(&self, values: &PrivateValues) -> Result<(), StoreError> {
        let text = toml::to_string(values).map_err(|e| StoreError::Failed(e.to_string()))?;
        crate::fsio::replace_private_file(&self.path, text.as_bytes())
            .map_err(|e| StoreError::Failed(format!("{}: {e}", self.path.display())))
    }
}

#[cfg(unix)]
impl SecretStore for PrivateFileStore {
    fn name(&self) -> &str {
        "private file"
    }

    fn get(&self, account: &str) -> Result<Option<Secret>, StoreError> {
        Ok(self
            .read()?
            .values
            .get(account)
            .map(|v| Secret::new(v.clone())))
    }

    fn set(&self, account: &str, value: &Secret) -> Result<(), StoreError> {
        ide_credentials::check_account(account)?;
        let mut values = self.read()?;
        values
            .values
            .insert(account.to_owned(), value.expose().to_owned());
        self.write(&values)
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        let mut values = self.read()?;
        if values.values.remove(account).is_some() {
            self.write(&values)?;
        }
        Ok(())
    }
}

/// The path a value of `namespace` is listed under.
pub(crate) fn account(namespace: &str, name: &str) -> String {
    format!("{namespace}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Mutex;

    /// A store that can be made to stall or refuse.
    #[derive(Debug, Default)]
    struct TestStore {
        inner: MemoryStore,
        /// Held while set calls should stall.
        gate: Mutex<()>,
        refuse: std::sync::atomic::AtomicBool,
        /// Refuse sets after this many have succeeded (0: never).
        refuse_after: std::sync::atomic::AtomicUsize,
        sets: std::sync::atomic::AtomicUsize,
        /// Every key the store holds now (MemoryStore can't be listed).
        keys: Mutex<std::collections::BTreeSet<String>>,
        /// Calls that reached set or delete (stalled ones included).
        entered: std::sync::atomic::AtomicUsize,
    }

    impl SecretStore for TestStore {
        fn name(&self) -> &str {
            "test"
        }
        fn get(&self, account: &str) -> Result<Option<Secret>, StoreError> {
            self.inner.get(account)
        }
        fn set(&self, account: &str, value: &Secret) -> Result<(), StoreError> {
            self.entered
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            use std::sync::atomic::Ordering::SeqCst;
            let after = self.refuse_after.load(SeqCst);
            if self.refuse.load(SeqCst) || (after > 0 && self.sets.load(SeqCst) >= after) {
                return Err(StoreError::Denied("locked".into()));
            }
            self.sets.fetch_add(1, SeqCst);
            self.inner.set(account, value)?;
            self.keys.lock().unwrap().insert(account.to_owned());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<(), StoreError> {
            self.entered
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            self.inner.delete(account)?;
            self.keys.lock().unwrap().remove(account);
            Ok(())
        }
    }

    fn state(dir: &Path, store: Arc<TestStore>) -> CredentialState {
        state_with(dir, CredentialChoice::Store(store))
    }

    fn state_with(dir: &Path, choice: CredentialChoice) -> CredentialState {
        let paths = crate::config::ConfigPaths::at(dir);
        let mut state = CredentialState::new(&paths, choice, Arc::new(|| {}));
        assert!(
            !state.started() && !state.tick(Instant::now()),
            "nothing until needed"
        );
        state.ensure_started();
        let end = Instant::now() + Duration::from_secs(10);
        while !state.loaded {
            assert!(Instant::now() < end, "not loaded");
            state.tick(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        state
    }

    fn settle(state: &mut CredentialState) {
        let end = Instant::now() + Duration::from_secs(10);
        while !state.pending.is_empty() {
            assert!(Instant::now() < end, "not settled");
            state.tick(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn secret(v: &str) -> Option<Secret> {
        Some(Secret::new(v.into()))
    }

    #[test]
    fn a_refused_change_is_undone_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        s.set("run/db", secret("one")).unwrap();
        settle(&mut s);
        store
            .refuse
            .store(true, std::sync::atomic::Ordering::SeqCst);
        s.set("run/db", secret("two")).unwrap();
        assert_eq!(s.value("run/db").unwrap().expose(), "two", "used at once");
        settle(&mut s);
        assert_eq!(s.value("run/db").unwrap().expose(), "one", "undone");
        assert!(s.status().problem.unwrap().contains("locked"));
        assert!(s.take_names_changed());
    }

    /// Tick until `done` (answers from the worker arrive).
    fn until(state: &mut CredentialState, what: &str, done: impl Fn(&CredentialState) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(state) {
            assert!(Instant::now() < end, "timed out: {what}");
            state.tick(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn past_deadline() -> Instant {
        Instant::now() + STORE_DEADLINE + Duration::from_secs(1)
    }

    /// Wait until `n` calls reached the store (so one is stalled inside).
    fn stalled(store: &TestStore, n: usize) {
        let end = Instant::now() + Duration::from_secs(10);
        while store.entered.load(std::sync::atomic::Ordering::SeqCst) < n {
            assert!(Instant::now() < end, "the store was never called");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn held(store: &TestStore, account: &str) -> Option<String> {
        // Accounts are filed under the profile id; find by suffix.
        let suffix = format!("/{account}");
        let key = store
            .keys
            .lock()
            .unwrap()
            .iter()
            .find(|k| k.ends_with(&suffix))
            .cloned()?;
        store
            .inner
            .get(&key)
            .unwrap()
            .map(|v| v.expose().to_owned())
    }

    #[test]
    fn a_late_write_is_reconciled_with_what_the_store_holds() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        let gate = store.gate.lock().unwrap();
        s.set("run/db", secret("one")).unwrap();
        assert_eq!(s.status().saving, 1);
        // The owner never waits: past the deadline the change is undone.
        stalled(&store, 1);
        assert!(s.tick(past_deadline()));
        assert_eq!(s.value("run/db"), None);
        assert!(s.status().problem.unwrap().contains("did not answer"));
        assert_eq!(s.status().saving, 0);
        // The store finishes late: the cache adopts what it holds.
        drop(gate);
        until(&mut s, "reconciled", |s| s.value("run/db").is_some());
        assert_eq!(s.value("run/db").unwrap().expose(), "one");
        assert_eq!(held(&store, "run/db").as_deref(), Some("one"));
        assert!(s.status().problem.unwrap().contains("late"));
        assert!(s.expired.is_empty());
        // And a restart sees the same.
        drop(s);
        let again = state(dir.path(), store.clone());
        assert_eq!(again.value("run/db").unwrap().expose(), "one");
    }

    #[test]
    fn a_change_given_up_before_it_started_never_lands() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        let gate = store.gate.lock().unwrap();
        s.set("run/a", secret("one")).unwrap(); // inside the store, stalled
        s.set("run/b", secret("two")).unwrap(); // queued behind it
        stalled(&store, 1);
        s.tick(past_deadline());
        assert_eq!((s.value("run/a"), s.value("run/b")), (None, None));
        drop(gate);
        until(&mut s, "answers", |s| s.expired.is_empty());
        // `a` was already in the store and is reconciled; `b` was skipped.
        until(&mut s, "reconciled", |s| s.value("run/a").is_some());
        assert_eq!(held(&store, "run/b"), None, "skipped, never written");
        assert_eq!(s.value("run/b"), None);
    }

    #[test]
    fn a_newer_change_is_never_overwritten_by_a_late_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        let gate = store.gate.lock().unwrap();
        s.set("run/db", secret("one")).unwrap();
        stalled(&store, 1);
        s.tick(past_deadline());
        // The person changes it again while the first change is stuck.
        s.set("run/db", secret("two")).unwrap();
        assert_eq!(s.value("run/db").unwrap().expose(), "two");
        drop(gate);
        until(&mut s, "settled", |s| {
            s.pending.is_empty() && s.expired.is_empty()
        });
        std::thread::sleep(Duration::from_millis(50));
        s.tick(Instant::now());
        assert_eq!(s.value("run/db").unwrap().expose(), "two");
        assert_eq!(held(&store, "run/db").as_deref(), Some("two"));
    }

    #[test]
    fn a_late_deletion_is_reconciled() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        s.set("run/db", secret("one")).unwrap();
        settle(&mut s);
        let gate = store.gate.lock().unwrap();
        s.set("run/db", None).unwrap();
        stalled(&store, 2);
        s.tick(past_deadline());
        assert_eq!(s.value("run/db").unwrap().expose(), "one", "undone");
        drop(gate);
        until(&mut s, "reconciled", |s| s.value("run/db").is_none());
        assert_eq!(held(&store, "run/db"), None);
        drop(s);
        assert_eq!(
            state(dir.path(), store).value("run/db"),
            None,
            "after a restart"
        );
    }

    #[test]
    fn waiting_and_timed_out_changes_share_one_bound() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        let gate = store.gate.lock().unwrap();
        for n in 0..MAX_PENDING {
            s.set(&format!("run/k{n}"), secret("v")).unwrap();
        }
        assert!(s.set("run/more", secret("v")).is_err(), "bounded");
        stalled(&store, 1);
        s.tick(past_deadline());
        assert_eq!(s.status().saving, 0);
        // Timed out but unanswered still count: a hung store cannot grow
        // the queue.
        assert!(s.set("run/more", secret("v")).is_err());
        drop(gate);
        until(&mut s, "answers", |s| s.expired.is_empty());
        s.set("run/more", secret("v")).unwrap();
    }

    #[test]
    fn an_interrupted_migration_resumes_without_overwriting_newer_values() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("run-secrets.toml"),
            "[secret]\na = \"a1\"\nb = \"b1\"\n",
        )
        .unwrap();
        let store = Arc::new(TestStore::default());
        store
            .refuse_after
            .store(1, std::sync::atomic::Ordering::SeqCst);
        let mut s = state(dir.path(), store.clone());
        assert!(s.status().problem.unwrap().contains("was left as it is"));
        assert!(dir.path().join("run-secrets.toml").exists());
        let moved: Vec<String> = s.names("run");
        assert_eq!(moved.len(), 1, "{moved:?}");
        // The person changes the moved one; then the store works again.
        store
            .refuse_after
            .store(0, std::sync::atomic::Ordering::SeqCst);
        let first = moved[0].clone();
        s.set(&format!("run/{first}"), secret("newer")).unwrap();
        settle(&mut s);
        drop(s);
        let s = state(dir.path(), store);
        assert_eq!(s.value(&format!("run/{first}")).unwrap().expose(), "newer");
        assert_eq!(s.names("run").len(), 2);
        assert!(!dir.path().join("run-secrets.toml").exists());
    }

    fn opener(
        result: impl Fn() -> Result<Arc<dyn SecretStore>, StoreError> + Send + Sync + 'static,
    ) -> CredentialChoice {
        CredentialChoice::Opener(Arc::new(result))
    }

    #[test]
    fn a_store_used_before_is_never_replaced_by_the_file_when_inaccessible() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        s.set("run/db", secret("one")).unwrap();
        settle(&mut s);
        drop(s);
        // Now the store cannot be reached (a stalled bus, a daemon restart).
        let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (flag, kept) = (Arc::clone(&up), Arc::clone(&store));
        let mut s = state_with(
            dir.path(),
            opener(move || {
                if flag.load(std::sync::atomic::Ordering::SeqCst) {
                    Ok(kept.clone() as Arc<dyn SecretStore>)
                } else {
                    Err(StoreError::Unavailable(
                        "no session bus after a restart".into(),
                    ))
                }
            }),
        );
        until(&mut s, "opened", |s| {
            matches!(s.backend, CredentialBackend::Inaccessible { .. })
        });
        assert!(
            s.status()
                .problem
                .unwrap()
                .contains("not moved anywhere else")
        );
        s.set("run/db", secret("two")).unwrap();
        settle(&mut s);
        assert!(
            s.status()
                .problem
                .unwrap()
                .contains("not saved anywhere weaker")
        );
        assert!(!dir.path().join("credentials-private.toml").exists());
        // It comes back: the next change opens it, loads and saves.
        up.store(true, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(REOPEN_EVERY * 2);
        s.set("run/db", secret("three")).unwrap();
        settle(&mut s);
        until(&mut s, "store", |s| {
            matches!(s.backend, CredentialBackend::Store { .. })
        });
        assert_eq!(s.value("run/db").unwrap().expose(), "three");
        assert_eq!(held(&store, "run/db").as_deref(), Some("three"));
    }

    #[test]
    fn a_locked_or_failing_store_on_first_use_is_not_replaced_by_the_file() {
        for error in [
            StoreError::Denied("the keyring is locked".into()),
            StoreError::Failed("the bus did not answer".into()),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let error = Arc::new(error);
            let mut s = state_with(
                dir.path(),
                opener(move || {
                    Err(match &*error {
                        StoreError::Denied(r) => StoreError::Denied(r.clone()),
                        other => StoreError::Failed(other.to_string()),
                    })
                }),
            );
            until(&mut s, "opened", |s| {
                matches!(s.backend, CredentialBackend::Inaccessible { .. })
            });
            s.set("run/db", secret("x")).unwrap();
            settle(&mut s);
            assert_eq!(s.value("run/db"), None);
            assert!(!dir.path().join("credentials-private.toml").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn no_store_uses_the_file_visibly_and_moves_into_a_store_that_appears() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = state_with(
            dir.path(),
            opener(|| Err(StoreError::Unavailable("no session bus".into()))),
        );
        until(&mut s, "opened", |s| {
            matches!(s.backend, CredentialBackend::PrivateFile { .. })
        });
        s.set("run/db", secret("one")).unwrap();
        settle(&mut s);
        assert!(dir.path().join("credentials-private.toml").exists());
        drop(s);
        let store = Arc::new(TestStore::default());
        let s = state(dir.path(), store.clone());
        assert_eq!(s.value("run/db").unwrap().expose(), "one");
        assert_eq!(held(&store, "run/db").as_deref(), Some("one"));
        assert!(
            !dir.path().join("credentials-private.toml").exists(),
            "moved"
        );
    }

    #[test]
    fn nothing_is_saved_while_unavailable_and_values_never_print() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = state(dir.path(), Arc::new(TestStore::default()));
        s.set("run/db", secret("hunter2")).unwrap();
        settle(&mut s);
        let shown = format!("{s:?} {:?} {:?}", s.status(), s.value("run/db"));
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(s.set("bad name", secret("x")).is_err());
        assert!(
            s.set(
                "run/long",
                secret(&"x".repeat(ide_credentials::MAX_VALUE + 1))
            )
            .is_err()
        );
        s.backend = CredentialBackend::Unavailable {
            reason: "no store".into(),
        };
        let err = s.set("run/other", secret("x")).unwrap_err();
        assert!(err.contains("no store"), "{err}");
        assert_eq!(s.value("run/other"), None);
    }

    #[test]
    fn profiles_keep_their_secrets_apart() {
        let store = Arc::new(TestStore::default());
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut a = state(one.path(), store.clone());
        a.set("run/db", secret("a")).unwrap();
        settle(&mut a);
        let b = state(two.path(), store.clone());
        assert_eq!(b.value("run/db"), None);
        drop(a);
        let a = state(one.path(), store);
        assert_eq!(a.value("run/db").unwrap().expose(), "a");
    }

    /// The names file is what leads to the secrets in the store (P4H-014).
    #[test]
    fn a_damaged_names_file_does_not_cost_the_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        s.set("ai/a", secret("one")).unwrap();
        s.set("run/db", secret("two")).unwrap();
        settle(&mut s);
        drop(s);
        let path = dir.path().join("credentials.toml");
        let whole = std::fs::read_to_string(&path).unwrap();
        // One name is unreadable, and the end is missing.
        let at = whole.find("run/db").unwrap();
        let mut damaged = whole.clone().into_bytes();
        damaged[at] = 0xff;
        damaged.truncate(at + 9);
        std::fs::write(&path, &damaged).unwrap();
        let mut s = state(dir.path(), store.clone());
        assert_eq!(s.value("ai/a").unwrap().expose(), "one");
        assert_eq!(s.value("run/db"), None);
        let said = s.status().problem.unwrap();
        let copy = dir.path().join("credentials.toml.damaged");
        assert!(said.contains(&copy.display().to_string()), "{said}");
        assert_eq!(std::fs::read(&copy).unwrap(), damaged);
        s.set("run/db", secret("three")).unwrap();
        settle(&mut s);
        drop(s);
        let s = state(dir.path(), store);
        assert_eq!(s.value("run/db").unwrap().expose(), "three");
        assert_eq!(s.status().problem, None);
    }

    /// A store that is away now is not replaced by a file because the note
    /// that it was used is lost.
    #[test]
    fn a_damaged_names_file_never_leads_to_the_weaker_store() {
        for damage in [&b""[..], &[0; 200], b"profile = \"0123"] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("credentials.toml"), damage).unwrap();
            let mut s = state_with(
                dir.path(),
                opener(|| Err(StoreError::Unavailable("no session bus".into()))),
            );
            until(&mut s, "opened", |s| {
                s.backend != CredentialBackend::Opening
            });
            assert!(
                matches!(s.backend, CredentialBackend::Inaccessible { .. }),
                "{:?}",
                s.backend
            );
            assert!(!dir.path().join("credentials-private.toml").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_unix_fallback_file_is_private_and_made_private_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("credentials-private.toml");
        let store = PrivateFileStore { path: path.clone() };
        store
            .set("p/run/db", &Secret::new("hunter2".into()))
            .unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(store.get("p/run/db").unwrap().unwrap().expose(), "hunter2");
        assert_eq!(mode(&path), 0o600, "made private on read");
        // A link is never read through.
        let link = dir.path().join("link.toml");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(!crate::fsio::make_private(&link).unwrap());
        store.delete("p/run/db").unwrap();
        assert_eq!(store.get("p/run/db").unwrap(), None);
    }
}
