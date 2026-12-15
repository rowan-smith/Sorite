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
//!   them. Requests carry an id and a deadline; a request that does not
//!   finish in time is reported as failed, its change undone in the cache,
//!   and a late answer is ignored.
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
/// Store requests waiting at once.
const MAX_PENDING: usize = 64;

/// Which store an [`crate::IdeOptions`] asks for.
#[derive(Clone, Default)]
pub enum CredentialChoice {
    /// The operating system's store (and on Unix, the private file when
    /// there is none).
    #[default]
    System,
    /// A given store (tests; a session that keeps nothing).
    Store(Arc<dyn SecretStore>),
}

impl std::fmt::Debug for CredentialChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::System => f.write_str("System"),
            Self::Store(s) => write!(f, "Store({})", s.name()),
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
}

enum Request {
    Set {
        id: u64,
        account: String,
        value: Option<Secret>,
    },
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
    pending: BTreeMap<u64, Pending>,
    next: u64,
    requests: Sender<Request>,
    replies: Receiver<Reply>,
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
                },
                choice,
            }),
            legacy_path,
            backend: CredentialBackend::Opening,
            loaded: false,
            problem: None,
            values: BTreeMap::new(),
            shared: SharedValues::default(),
            pending: BTreeMap::new(),
            next: 1,
            requests,
            replies,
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
        if self.pending.len() >= MAX_PENDING {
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
                    // A late answer to an expired request is ignored.
                    if let Some(pending) = self.pending.remove(&id) {
                        if let Err(reason) = result {
                            self.undo(pending);
                            self.problem = Some(reason);
                        }
                        changed = true;
                    }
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

    /// Refresh the AI view after the values changed.
    fn publish(&self) {
        let view: BTreeMap<String, Secret> = self
            .values
            .range(SHARED_NAMESPACE.to_owned()..)
            .take_while(|(k, _)| k.starts_with(SHARED_NAMESPACE))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        *self
            .shared
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = view;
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
        if self.credentials.take_names_changed()
            && self
                .run_configs
                .set_secret_names(self.credentials.names(crate::run_configs::RUN_SECRETS))
        {
            self.mark(crate::invalidations::Invalidation::RunConfigurations);
        }
    }
}

/// The worker: opens the store, loads and migrates, then applies changes
/// in order.
struct Worker {
    index_path: PathBuf,
    fallback_path: PathBuf,
    legacy_path: PathBuf,
    replies: Sender<Reply>,
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl Worker {
    fn send(&self, reply: Reply) {
        if self.replies.send(reply).is_ok() {
            (self.waker)();
        }
    }

    fn run(self, choice: CredentialChoice, requests: Receiver<Request>) {
        let (store, backend) = self.open(choice);
        self.send(Reply::Opened(backend));
        let Some(store) = store else {
            self.send(Reply::Loaded {
                values: BTreeMap::new(),
                problem: self.legacy_left_note(),
            });
            // Nothing can be saved; answer every request with the refusal.
            for request in requests {
                let Request::Set { id, .. } = request;
                self.send(Reply::Done {
                    id,
                    result: Err("secrets cannot be saved on this computer".into()),
                });
            }
            return;
        };
        let mut index = self.read_index();
        let mut values = BTreeMap::new();
        let mut problem = None;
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
        if let Some(note) = self.migrate(store.as_ref(), &mut index, &mut values) {
            problem = Some(note);
        }
        self.write_index(&index);
        self.send(Reply::Loaded { values, problem });
        for request in requests {
            let Request::Set { id, account, value } = request;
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
                self.write_index(&index);
            }
            self.send(Reply::Done { id, result });
        }
    }

    fn open(&self, choice: CredentialChoice) -> (Option<Arc<dyn SecretStore>>, CredentialBackend) {
        match choice {
            CredentialChoice::Store(store) => {
                let name = store.name().to_owned();
                (Some(store), CredentialBackend::Store { name })
            }
            CredentialChoice::System => match ide_credentials::SystemStore::open() {
                Ok(store) => {
                    let name = store.name().to_owned();
                    (Some(Arc::new(store)), CredentialBackend::Store { name })
                }
                Err(e) => self.fallback(e),
            },
        }
    }

    #[cfg(unix)]
    fn fallback(&self, error: StoreError) -> (Option<Arc<dyn SecretStore>>, CredentialBackend) {
        log::warn!("no credential store ({error}); using the private file");
        (
            Some(Arc::new(PrivateFileStore {
                path: self.fallback_path.clone(),
            })),
            CredentialBackend::PrivateFile {
                path: self.fallback_path.clone(),
                reason: error.to_string(),
            },
        )
    }

    #[cfg(not(unix))]
    fn fallback(&self, error: StoreError) -> (Option<Arc<dyn SecretStore>>, CredentialBackend) {
        let _ = &self.fallback_path;
        log::warn!("no credential store ({error}); secrets are refused");
        (
            None,
            CredentialBackend::Unavailable {
                reason: error.to_string(),
            },
        )
    }

    fn read_index(&self) -> Index {
        let mut index: Index = crate::fsio::read_bounded(&self.index_path, 256 * 1024)
            .ok()
            .and_then(|(bytes, _)| String::from_utf8(bytes).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        let valid_profile =
            index.profile.len() == 16 && index.profile.bytes().all(|b| b.is_ascii_hexdigit());
        if !valid_profile {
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

    fn write_index(&self, index: &Index) {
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
    }

    impl SecretStore for TestStore {
        fn name(&self) -> &str {
            "test"
        }
        fn get(&self, account: &str) -> Result<Option<Secret>, StoreError> {
            self.inner.get(account)
        }
        fn set(&self, account: &str, value: &Secret) -> Result<(), StoreError> {
            let _held = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(StoreError::Denied("locked".into()));
            }
            self.inner.set(account, value)
        }
        fn delete(&self, account: &str) -> Result<(), StoreError> {
            self.inner.delete(account)
        }
    }

    fn state(dir: &Path, store: Arc<TestStore>) -> CredentialState {
        let paths = crate::config::ConfigPaths::at(dir);
        let mut state =
            CredentialState::new(&paths, CredentialChoice::Store(store), Arc::new(|| {}));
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

    #[test]
    fn a_stalled_store_times_out_and_its_late_answer_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(TestStore::default());
        let mut s = state(dir.path(), store.clone());
        let gate = store.gate.lock().unwrap();
        s.set("run/db", secret("one")).unwrap();
        assert_eq!(s.status().saving, 1);
        // The owner never waits: past the deadline the change is undone.
        assert!(s.tick(Instant::now() + STORE_DEADLINE + Duration::from_secs(1)));
        assert_eq!(s.value("run/db"), None);
        assert!(s.status().problem.unwrap().contains("did not answer"));
        assert_eq!(s.status().saving, 0);
        drop(gate);
        // The store finishes late; the answer is ignored.
        std::thread::sleep(Duration::from_millis(100));
        s.tick(Instant::now());
        assert_eq!(s.value("run/db"), None);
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
