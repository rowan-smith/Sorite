//! Connections to services and what each may be used for (ADR 0068).
//!
//! A connection belongs to the person: it is kept in
//! `service-connections.toml` in the configuration folder and never in a
//! workspace, which can only suggest one ([`ServiceSuggestion`]). Its
//! secrets are in the credential store; the file has their names.
//!
//! Nothing is reached until the person allows it. An [`Access`] is held by
//! one installation of the service's extension, for one connection, on one
//! target and one endpoint, and names the classes allowed. When any of
//! those is another one, the access is withdrawn and the person is asked
//! again: the endpoint is found out anew each time the connection is made
//! and before every operation. Withdrawing cancels what is running and
//! drops what was read.
//!
//! Several windows share the file. Each change reads it again under a
//! lock, and a window follows the others when Services is shown and before
//! every operation, so an access withdrawn in one ends in all.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_contracts::{ExecutionTarget, MAX_SIGN_INS, ServiceConnectionKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::*;

/// The file is never read past this.
const MAX_FILE: usize = 512 * 1024;
const FILE_VERSION: u32 = 1;
/// Longest endpoint text a provider gives.
const MAX_ENDPOINT: usize = 1024;
/// The file a workspace suggests connections in, and its bounds.
pub const SUGGESTIONS_FILE: &str = ".sorite/services.toml";
const MAX_SUGGESTIONS_FILE: usize = 64 * 1024;
pub const MAX_SUGGESTIONS: usize = 16;
/// After a failed connection the next try waits this long, doubled each
/// time.
pub const RETRY_FIRST: Duration = Duration::from_secs(2);
pub const RETRY_MOST: Duration = Duration::from_secs(60);
/// Longest secret for signing in, in bytes.
const MAX_SECRET: usize = 16 * 1024;
/// The namespace of secrets in the credential store.
pub(crate) const SECRETS: &str = "services";
/// Why a connection to another computer cannot be made.
pub const REMOTE_REFUSED: &str = "Services on other computers are not available yet.";
pub(super) const NOT_ALLOWED: &str = "Sorite was not allowed to use it yet.";

/// The person's permission to use one connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    /// The installation of the extension that declares the service.
    pub install: String,
    pub target: ExecutionTarget,
    /// Where it led when it was allowed; `None` when the provider cannot
    /// say, and then it may only be read.
    #[serde(default)]
    pub endpoint: Option<String>,
    /// Which service answered first after it was allowed, when the service
    /// says such a thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    pub classes: BTreeSet<ServiceClass>,
}

/// A connection as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stored {
    pub id: u64,
    pub name: String,
    pub service: String,
    pub kind: String,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// Secret fields that have a value.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub secrets: BTreeSet<String>,
    /// Places its service goes to, and the name there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sign_ins: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<Access>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    #[serde(default)]
    next: u64,
    #[serde(default)]
    connections: Vec<Stored>,
}

/// The connections file.
#[derive(Debug, Default)]
pub(super) struct Store {
    path: PathBuf,
    /// What the file was when it was last read.
    seen: Option<(SystemTime, u64)>,
    /// Why it cannot be read; then it is never written.
    pub problem: Option<String>,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    fn stamp(&self) -> Option<(SystemTime, u64)> {
        let meta = std::fs::metadata(&self.path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    fn read(&self) -> Result<File, String> {
        let bad = |why: String| format!("{} cannot be used: {why}", self.path.display());
        let bytes = match crate::fsio::read_bounded(&self.path, MAX_FILE) {
            Ok((bytes, _)) => bytes,
            Err(crate::fsio::ReadError::NotFound) => {
                return Ok(File {
                    next: 1,
                    ..File::default()
                });
            }
            Err(err) => return Err(bad(err.to_string())),
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| bad("it is not text".into()))?;
        let mut file: File = toml::from_str(text).map_err(|e| bad(e.message().to_owned()))?;
        if file.version > FILE_VERSION {
            return Err(bad("a newer Sorite wrote it".into()));
        }
        // A number is one connection, whoever edited the file.
        let mut seen = BTreeSet::new();
        file.connections
            .retain(|c| c.id > 0 && c.id < u64::MAX && seen.insert(c.id));
        file.connections.truncate(MAX_CONNECTIONS);
        file.next = file
            .next
            .max(file.connections.iter().map(|c| c.id + 1).max().unwrap_or(1))
            .max(1);
        Ok(file)
    }

    /// The connections when the file is another one than last time.
    pub fn changed(&mut self) -> Option<Vec<Stored>> {
        let now = self.stamp();
        if now == self.seen {
            return None;
        }
        self.seen = now;
        match self.read() {
            Ok(file) => {
                self.problem = None;
                Some(file.connections)
            }
            Err(why) => {
                self.problem = Some(why);
                None
            }
        }
    }

    /// Change the file as it is now. `change` gets the connections and the
    /// next free number.
    fn update<T>(
        &mut self,
        change: impl FnOnce(&mut Vec<Stored>, &mut u64) -> Result<T, String>,
    ) -> Result<T, String> {
        let lock = crate::file_lock::lock(&self.path, "the services")?;
        let mut file = self.read()?;
        let out = change(&mut file.connections, &mut file.next)?;
        file.version = FILE_VERSION;
        let text = toml::to_string_pretty(&file).map_err(|e| e.to_string())?;
        if !lock.held() {
            return Err("another Sorite window changed the services; try again".into());
        }
        crate::fsio::replace_owned_file(&self.path, text.as_bytes())
            .map_err(|e| format!("the services could not be saved: {e}"))?;
        self.problem = None;
        Ok(out)
    }
}

/// Where a connection leads and what it may be used for, for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRequest {
    pub id: u64,
    pub connection: ServiceConnectionId,
    pub connection_name: String,
    /// The service's title.
    pub service: String,
    pub target: ExecutionTarget,
    /// `None` when the provider cannot say.
    pub endpoint: Option<String>,
    /// The provider's own sentence on what access means.
    pub note: Option<String>,
    /// What can be allowed.
    pub offered: Vec<ServiceClass>,
    pub held: BTreeSet<ServiceClass>,
    /// Why an earlier permission no longer counts.
    pub withdrawn: Option<String>,
}

/// How asking for access stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessAsk {
    /// Finding out where the connection leads.
    Finding {
        id: u64,
        connection_name: String,
    },
    Ready(Box<AccessRequest>),
    Failed {
        connection_name: String,
        reason: String,
    },
}

pub(super) struct Asking {
    pub id: u64,
    pub connection: ServiceConnectionId,
    /// The settings it was asked for.
    pub revision: u64,
    pub view: AccessAsk,
}

/// What a person fills in for a connection.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConnectionDraft {
    /// The service, by its full id.
    pub service: String,
    pub connection_kind: String,
    pub name: String,
    pub settings: BTreeMap<String, String>,
    /// Secret fields that change: a new value, or `None` to forget it.
    pub secrets: BTreeMap<String, Option<String>>,
}

impl std::fmt::Debug for ConnectionDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionDraft")
            .field("service", &self.service)
            .field("connection_kind", &self.connection_kind)
            .field("name", &self.name)
            .field("secrets", &self.secrets.keys())
            .finish_non_exhaustive()
    }
}

/// A connection a workspace file suggests. Shown, never applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSuggestion {
    /// The folder that suggests it.
    pub root: PathBuf,
    pub name: String,
    pub service: String,
    pub connection_kind: String,
    pub settings: BTreeMap<String, String>,
    /// Why it cannot be added here.
    pub problem: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SuggestionsFile {
    #[serde(default)]
    suggest: Vec<Suggested>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suggested {
    name: String,
    service: String,
    kind: String,
    #[serde(default)]
    settings: BTreeMap<String, String>,
}

/// Looks a secret up in the credential store's cache, by account.
pub(crate) type SecretLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub(super) fn secret_name(id: ServiceConnectionId, field: &str) -> String {
    format!("{SECRETS}/{}.{field}", id.0)
}

/// The secret of a place somebody is signed in to. Its name is no secret,
/// but can hold what a store does not take.
pub(super) fn sign_in_name(id: ServiceConnectionId, place: &str) -> String {
    let hash = Sha256::digest(place.as_bytes());
    let hash: String = hash[..12].iter().map(|b| format!("{b:02x}")).collect();
    format!("{SECRETS}/{}.sign-in-{hash}", id.0)
}

impl Connection {
    pub(super) fn of(stored: Stored) -> Self {
        Self {
            name: service_line(&stored.name),
            kind: stored.service,
            connection_kind: stored.kind,
            settings: Arc::new(stored.settings),
            secrets: stored.secrets,
            sign_ins: Arc::new(stored.sign_ins),
            target: stored
                .access
                .as_ref()
                .map_or(ExecutionTarget::Local, |a| a.target.clone()),
            access: stored.access,
            withdrawn: None,
            unsaved: false,
            revision: 0,
            held: false,
            tested: None,
            tries: 0,
            retry_at: None,
            state: ConnectionState::Idle,
            epoch: 0,
            filter: ServiceFilter::default(),
            lists: HashMap::new(),
            details: VecDeque::new(),
            operations: VecDeque::new(),
            watch: None,
            unwatched: None,
            next_changes: None,
            reading_changes: false,
            changed_meanwhile: BTreeSet::new(),
            sampler: None,
        }
    }

    pub(super) fn holds(&self, class: ServiceClass) -> bool {
        self.access
            .as_ref()
            .is_some_and(|a| a.classes.contains(&class))
    }

    /// Whether the connection may be used for all of `classes`.
    pub(super) fn may(&self, classes: &[ServiceClass]) -> Result<(), ContractError> {
        // Reading is part of anything else.
        std::iter::once(&ServiceClass::Inspect)
            .chain(classes)
            .try_for_each(|class| {
                crate::access::service_use(&Caller::User, *class, self.holds(*class), &self.name)
            })
    }
}

impl ServicesState {
    pub(crate) fn load(path: PathBuf, files: PathBuf, runs: PathBuf) -> Self {
        let mut state = Self::default();
        state.files = super::files::Files::new(files);
        state.store = Store::new(path);
        if let Some(stored) = state.store.changed() {
            for s in stored {
                state
                    .connections
                    .insert(ServiceConnectionId(s.id), Connection::of(s));
            }
        }
        if !state.connections.is_empty() {
            super::exec::remove_left_over_of_calls();
        }
        let mut left = std::mem::take(&mut state.left);
        left.load(runs, || state.id());
        state.left = left;
        state
    }

    /// Write one connection as it is kept.
    fn keep(&mut self, id: ServiceConnectionId) -> Result<(), String> {
        let Some(now) = self.connections.get(&id).map(|c| Stored {
            id: id.0,
            name: c.name.clone(),
            service: c.kind.clone(),
            kind: c.connection_kind.clone(),
            settings: (*c.settings).clone(),
            secrets: c.secrets.clone(),
            sign_ins: (*c.sign_ins).clone(),
            access: c.access.clone(),
        }) else {
            return Ok(());
        };
        self.store.update(|all, _| {
            let kept = all.iter_mut().find(|s| s.id == id.0);
            *kept.ok_or("another window removed it")? = now;
            Ok(())
        })
    }

    /// Follow what another window saved.
    pub(super) fn follow_file(&mut self, cx: &mut Cx<'_>) {
        // A permission taken back that could not be saved: once more.
        let unsaved: Vec<_> = self
            .connections
            .iter()
            .filter(|(_, c)| c.unsaved)
            .map(|(id, _)| *id)
            .collect();
        for id in unsaved {
            self.keep_or_say(id);
        }
        let Some(stored) = self.store.changed() else {
            return;
        };
        let known: BTreeSet<u64> = stored.iter().map(|s| s.id).collect();
        let gone: Vec<_> = self
            .connections
            .keys()
            .filter(|id| !known.contains(&id.0))
            .copied()
            .collect();
        for id in gone {
            self.drop_connection(cx, id);
        }
        for mut s in stored {
            let id = ServiceConnectionId(s.id);
            if self.connections.get(&id).is_some_and(|c| c.unsaved) {
                // The file does not know yet.
                s.access = None;
            }
            let Some(c) = self.connections.get_mut(&id) else {
                self.connections.insert(id, Connection::of(s));
                // The first of its kind: nobody looked for its files yet.
                self.files.look_again();
                Self::changed(cx, id, Vec::new());
                continue;
            };
            let moved = c.kind != s.service
                || c.connection_kind != s.kind
                || *c.settings != s.settings
                || c.secrets != s.secrets;
            let access = c.access != s.access;
            if !moved && !access && c.name == s.name && *c.sign_ins == s.sign_ins {
                continue;
            }
            c.sign_ins = Arc::new(s.sign_ins);
            c.name = service_line(&s.name);
            if moved || access {
                c.kind = s.service;
                c.connection_kind = s.kind;
                c.settings = Arc::new(s.settings);
                c.secrets = s.secrets;
                c.access = s.access;
                c.revision += 1;
                c.tested = None;
                self.stop_everything(cx, id);
                self.let_go(id, ConnectionState::Idle);
            }
            Self::changed(cx, id, Vec::new());
        }
    }

    /// Cancel the operations of a connection, each as if the person had
    /// stopped it.
    pub(super) fn stop_everything(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        let live: Vec<u64> = self
            .connections
            .get(&id)
            .into_iter()
            .flat_map(|c| &c.operations)
            .filter(|o| o.view.state.is_live())
            .map(|o| o.view.id)
            .collect();
        for op in live {
            self.cancel_operation(cx, op);
        }
    }

    pub(super) fn drop_connection(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        self.let_go(id, ConnectionState::Idle);
        self.cancel_calls(id, true);
        if self.asking.as_ref().is_some_and(|a| a.connection == id) {
            self.asking = None;
        }
        if self.connections.remove(&id).is_some() {
            self.files.look_again();
            Self::changed(cx, id, Vec::new());
            cx.mark(Invalidation::Presentation);
        }
    }

    /// The permission no longer counts: nothing new starts, what runs is
    /// cancelled and what was read is dropped, now.
    pub(super) fn withdraw(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, why: String) {
        self.stop_everything(cx, id);
        self.let_go(id, ConnectionState::NeedsAccess(why.clone()));
        if let Some(c) = self.connections.get_mut(&id) {
            c.access = None;
            c.withdrawn = Some(why);
            c.tested = None;
            c.retry_at = None;
        }
        self.keep_or_say(id);
        Self::changed(cx, id, Vec::new());
    }

    fn keep_or_say(&mut self, id: ServiceConnectionId) {
        let kept = self.keep(id);
        if let Some(c) = self.connections.get_mut(&id) {
            c.unsaved = kept.is_err();
        }
        if let Err(why) = kept {
            self.store.problem = Some(why);
        }
    }

    /// Why a connection cannot be made now, before anything is asked of
    /// its provider.
    pub(super) fn not_ready(&self, id: ServiceConnectionId) -> Option<ConnectionState> {
        let c = self.connections.get(&id)?;
        let unavailable = |why: String| Some(ConnectionState::Unavailable(why));
        if let Err(why) = self.usable(&c.kind) {
            return unavailable(why);
        }
        let descriptor = self.descriptor(&c.kind)?;
        let Some(kind) = descriptor.connection_kind(&c.connection_kind) else {
            return unavailable(format!(
                "{} is no longer reached this way",
                descriptor.title
            ));
        };
        if let Err(why) = kind.check(&c.settings) {
            return unavailable(why);
        }
        if kind.remote {
            return unavailable(REMOTE_REFUSED.into());
        }
        if let Some(f) = kind.missing(&c.settings, &c.secrets) {
            return unavailable(format!("{} is missing", f.title));
        }
        if self.offline.contains(&c.target) {
            return unavailable("the computer it is reached from is not connected".into());
        }
        None
    }

    /// Whether the permission is still for this installation and target.
    pub(super) fn access_moved(&self, id: ServiceConnectionId) -> Option<String> {
        let c = self.connections.get(&id)?;
        let access = c.access.as_ref()?;
        if access.install != self.install_of(&c.kind) {
            return Some(
                "The extension was installed again since you allowed this. Look at it once more."
                    .into(),
            );
        }
        (access.target != c.target)
            .then(|| "It is reached from another computer than the one you allowed.".into())
    }

    pub(super) fn install_of(&self, kind: &str) -> String {
        self.kinds
            .get(kind)
            .map(|k| k.install.clone())
            .unwrap_or_default()
    }

    /// The provider says the connection leads somewhere else now.
    pub(super) fn moved(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, now: &str) {
        let before = self
            .connections
            .get(&id)
            .and_then(|c| c.access.as_ref())
            .and_then(|a| a.endpoint.clone())
            .unwrap_or_default();
        self.withdraw(
            cx,
            id,
            format!("It leads to {now} now. You allowed {before}."),
        );
    }

    /// Another service has taken the place of the one the person allowed.
    pub(super) fn exchanged(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        let at = self
            .connections
            .get(&id)
            .map(|c| c.allowed_place().to_owned())
            .unwrap_or_default();
        self.withdraw(
            cx,
            id,
            format!("Another service answers at {at} now than the one you allowed."),
        );
    }

    /// Whether the service that answered is the one the person allowed.
    /// The first that answers after they did is remembered.
    pub(super) fn recognised(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        identity: Option<String>,
    ) -> bool {
        let Some(access) = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.access.as_mut())
        else {
            return true;
        };
        match (&access.identity, identity) {
            (Some(known), now) if now.as_ref() != Some(known) => {
                self.exchanged(cx, id);
                false
            }
            (None, Some(now)) => {
                access.identity = Some(now);
                self.keep_or_say(id);
                true
            }
            _ => true,
        }
    }

    fn ask(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        let Some(c) = self.connections.get(&id) else {
            return;
        };
        let (name, revision) = (c.name.clone(), c.revision);
        let ask = self.id();
        let mut view = AccessAsk::Finding {
            id: ask,
            connection_name: name.clone(),
        };
        let refused = self.not_ready(id).map(|s| match s {
            ConnectionState::Unavailable(why) => why,
            _ => String::new(),
        });
        let called = match refused {
            Some(why) => Err(why),
            None => self
                .call(cx, id, Call::Endpoint { ask })
                .map(|_| ())
                .map_err(|e| e.to_string()),
        };
        if let Err(reason) = called {
            view = AccessAsk::Failed {
                connection_name: name,
                reason,
            };
        }
        self.asking = Some(Asking {
            id: ask,
            connection: id,
            revision,
            view,
        });
        Self::changed(cx, id, Vec::new());
    }

    pub(super) fn take_endpoint(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        ask: u64,
        result: Result<Option<String>, ContractError>,
    ) {
        let Some(c) = self.connections.get(&id) else {
            return;
        };
        let view = match result {
            Err(err) => AccessAsk::Failed {
                connection_name: c.name.clone(),
                reason: service_line(&err.to_string()),
            },
            Ok(endpoint) => {
                let Some(kind) = self.descriptor(&c.kind) else {
                    return;
                };
                let mut offered = BTreeSet::from([ServiceClass::Inspect]);
                // Without knowing where it leads, looking is all.
                if endpoint.is_some() {
                    for a in &kind.actions {
                        offered.extend(a.classes.iter().chain(&a.may_need));
                    }
                }
                AccessAsk::Ready(Box::new(AccessRequest {
                    id: ask,
                    connection: id,
                    connection_name: c.name.clone(),
                    service: kind.title.clone(),
                    target: c.target.clone(),
                    endpoint,
                    note: kind.access_note.clone(),
                    offered: offered.into_iter().collect(),
                    held: c
                        .access
                        .as_ref()
                        .map(|a| a.classes.clone())
                        .unwrap_or_default(),
                    withdrawn: c.withdrawn.clone(),
                }))
            }
        };
        if let Some(asking) = self.asking.as_mut().filter(|a| a.id == ask) {
            asking.view = view;
            Self::changed(cx, id, Vec::new());
        }
    }

    /// The person allowed exactly what the request showed.
    fn allow(
        &mut self,
        cx: &mut Cx<'_>,
        ask: u64,
        classes: &BTreeSet<ServiceClass>,
    ) -> Result<(), String> {
        const STALE: &str = "The service changed meanwhile. Look at it again.";
        let Some(asking) = self.asking.take_if(|a| a.id == ask) else {
            return Err(STALE.into());
        };
        let AccessAsk::Ready(request) = asking.view else {
            return Err(STALE.into());
        };
        let id = asking.connection;
        let c = self.connections.get(&id).ok_or(STALE)?;
        if c.revision != asking.revision || c.target != request.target {
            return Err(STALE.into());
        }
        if classes.iter().any(|k| !request.offered.contains(k)) {
            return Err("that was not offered".into());
        }
        let access = Access {
            install: self.install_of(&c.kind),
            target: request.target,
            // Allowing more for the same service keeps which it is.
            identity: c
                .access
                .as_ref()
                .filter(|a| a.endpoint == request.endpoint)
                .and_then(|a| a.identity.clone()),
            endpoint: request.endpoint,
            // Anything else needs reading too.
            classes: classes
                .iter()
                .copied()
                .chain([ServiceClass::Inspect])
                .collect(),
        };
        let narrower = c
            .access
            .as_ref()
            .is_some_and(|a| !a.classes.is_subset(&access.classes));
        if narrower {
            self.stop_everything(cx, id);
        }
        let c = self.connections.get_mut(&id).ok_or(STALE)?;
        let before = c.access.replace(access);
        c.withdrawn = None;
        c.unsaved = false;
        c.held = false;
        let same_place =
            before.as_ref().map(|a| &a.endpoint) == c.access.as_ref().map(|a| &a.endpoint);
        if let Err(why) = self.keep(id) {
            // Not saved: it does not count.
            if let Some(c) = self.connections.get_mut(&id) {
                c.access = before;
            }
            return Err(why);
        }
        if !same_place || !self.in_use(id) {
            self.let_go(id, ConnectionState::Idle);
        }
        if self.shown {
            self.connect_shown(cx);
        }
        Self::changed(cx, id, Vec::new());
        Ok(())
    }

    pub(super) fn in_use(&self, id: ServiceConnectionId) -> bool {
        self.connections.get(&id).is_some_and(|c| {
            matches!(
                c.state,
                ConnectionState::Connecting | ConnectionState::Connected(_)
            )
        })
    }

    /// Try again later, while somebody looks.
    pub(super) fn retry_later(&mut self, now: Instant, id: ServiceConnectionId) {
        if let Some(c) = self.connections.get_mut(&id) {
            let wait = RETRY_FIRST
                .saturating_mul(1 << c.tries.min(10))
                .min(RETRY_MOST);
            c.tries = c.tries.saturating_add(1);
            c.retry_at = Some(now + wait);
        }
    }

    pub(super) fn retry(&mut self, cx: &mut Cx<'_>) {
        if !self.shown {
            return;
        }
        let due: Vec<_> = self
            .connections
            .iter()
            .filter(|(_, c)| c.retry_at.is_some_and(|at| cx.now >= at))
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.connect(cx, id);
        }
    }

    /// Targets that went away or came back.
    fn follow_targets(&mut self, cx: &mut Cx<'_>, offline: BTreeSet<ExecutionTarget>) {
        if self.offline == offline {
            return;
        }
        let before = std::mem::replace(&mut self.offline, offline);
        let ids: Vec<_> = self
            .connections
            .iter()
            .filter(|(_, c)| before.contains(&c.target) != self.offline.contains(&c.target))
            .map(|(id, c)| (*id, self.offline.contains(&c.target)))
            .collect();
        for (id, gone) in ids {
            if gone {
                self.stop_everything(cx, id);
                if let Some(state) = self.not_ready(id) {
                    self.let_go(id, state);
                }
            } else {
                self.let_go(id, ConnectionState::Idle);
            }
            Self::changed(cx, id, Vec::new());
        }
        if self.shown {
            self.connect_shown(cx);
        }
    }

    /// What the kind says about a draft; the settings as they are kept.
    fn check_draft(&self, draft: &ConnectionDraft) -> Result<BTreeMap<String, String>, String> {
        let kind = self.connection_kind(&draft.service, &draft.connection_kind)?;
        if kind.remote {
            return Err(REMOTE_REFUSED.into());
        }
        if service_line(&draft.name).trim().is_empty() {
            return Err("Give it a name.".into());
        }
        for (id, value) in &draft.secrets {
            if kind
                .field(id)
                .is_none_or(|f| f.kind != ide_contracts::ConnectionFieldKind::Secret)
            {
                return Err(format!("`{}` is not a secret", service_line(id)));
            }
            if value.as_ref().is_some_and(|v| v.is_empty()) {
                return Err("a secret is not empty".into());
            }
        }
        kind.check(&draft.settings)
    }

    fn connection_kind(&self, service: &str, kind: &str) -> Result<&ServiceConnectionKind, String> {
        let descriptor = self
            .descriptor(service)
            .ok_or_else(|| format!("`{}` is not a service Sorite knows", service_line(service)))?;
        descriptor
            .connection_kind(kind)
            .ok_or_else(|| format!("{} has no `{}`", descriptor.title, service_line(kind)))
    }
}

/// Bound what a provider says about where a connection leads.
pub(super) fn clean_endpoint(
    result: Result<String, ContractError>,
) -> Result<Option<String>, ContractError> {
    match result {
        Err(ContractError::Unsupported) => Ok(None),
        Err(err) => Err(err),
        Ok(text) => {
            // Cutting it could make two places look the same.
            if text.trim().is_empty()
                || text.len() > MAX_ENDPOINT
                || text
                    .chars()
                    .any(|c| c.is_control() || ide_contracts::reorders_text(c))
            {
                return Err(ContractError::invalid(
                    "endpoint",
                    "the provider did not say clearly where this leads",
                ));
            }
            Ok(Some(text))
        }
    }
}

impl Ide {
    /// Add a connection. It is not used until the person allows it
    /// ([`Self::service_ask_access`]).
    pub fn add_service_connection(
        &mut self,
        kind: &str,
        connection_kind: &str,
        name: &str,
        settings: BTreeMap<String, String>,
    ) -> Result<ServiceConnectionId, String> {
        self.save_service_connection(
            None,
            &ConnectionDraft {
                service: kind.into(),
                connection_kind: connection_kind.into(),
                name: name.into(),
                settings,
                secrets: BTreeMap::new(),
            },
        )
    }

    /// Add a connection, or change one. A change of how it is reached lets
    /// go of what was read; where it leads is compared with what was
    /// allowed before it is used again.
    pub fn save_service_connection(
        &mut self,
        id: Option<ServiceConnectionId>,
        draft: &ConnectionDraft,
    ) -> Result<ServiceConnectionId, String> {
        let settings = self.service_connections.check_draft(draft)?;
        let name = service_line(&draft.name).trim().to_owned();
        let state = &mut self.service_connections;
        if let Some(id) = id
            && state
                .connections
                .get(&id)
                .is_none_or(|c| c.kind != draft.service)
        {
            return Err("this service is no longer there".into());
        }
        // The names of the secrets are saved first, then the values: a
        // name without a value says that something is missing.
        let mut secrets = id
            .and_then(|id| state.connections.get(&id))
            .filter(|c| c.connection_kind == draft.connection_kind)
            .map(|c| c.secrets.clone())
            .unwrap_or_default();
        for (field, value) in &draft.secrets {
            if value.is_some() {
                secrets.insert(field.clone());
            } else {
                secrets.remove(field);
            }
        }
        let forgotten: Vec<String> = id
            .and_then(|id| state.connections.get(&id))
            .map(|c| c.secrets.difference(&secrets).cloned().collect())
            .unwrap_or_default();
        let kept = state.store.update(|all, next| {
            let at = id.and_then(|id| all.iter().position(|s| s.id == id.0));
            if let Some(at) = at {
                let s = &mut all[at];
                if s.kind != draft.connection_kind {
                    s.access = None;
                }
                s.name.clone_from(&name);
                s.kind.clone_from(&draft.connection_kind);
                s.settings = settings;
                s.secrets = secrets;
                return Ok(s.clone());
            }
            if id.is_some() {
                return Err("another window removed it".into());
            }
            if all.len() >= MAX_CONNECTIONS {
                return Err(format!("at most {MAX_CONNECTIONS} services"));
            }
            let stored = Stored {
                id: *next,
                name: name.clone(),
                service: draft.service.clone(),
                kind: draft.connection_kind.clone(),
                settings,
                secrets,
                sign_ins: BTreeMap::new(),
                access: None,
            };
            *next += 1;
            all.push(stored.clone());
            Ok(stored)
        })?;
        let id = ServiceConnectionId(kept.id);
        for (field, value) in &draft.secrets {
            self.credentials.set(
                &secret_name(id, field),
                value.clone().map(crate::credentials::Secret::new),
            )?;
        }
        for field in &forgotten {
            if !draft.secrets.contains_key(field) {
                self.credentials.set(&secret_name(id, field), None)?;
            }
        }
        let new_secret = !draft.secrets.is_empty();
        self.with_services(|state, cx| {
            state.follow_file(cx);
            if new_secret && state.in_use(id) {
                state.let_go(id, ConnectionState::Idle);
            }
            if let Some(c) = state.connections.get_mut(&id) {
                c.retry_at = None;
                c.tries = 0;
            }
            if state.shown {
                state.connect_shown(cx);
            }
            ServicesState::changed(cx, id, Vec::new());
            cx.mark(Invalidation::Presentation);
        });
        if self.service_connections.shown {
            self.services_read_suggestions();
        }
        Ok(id)
    }

    /// Forget a connection, its permission and its secrets. Its work is
    /// cancelled; nothing in the service is touched.
    pub fn remove_service_connection(&mut self, id: ServiceConnectionId) {
        let secrets: Vec<String> = self
            .service_connections
            .connections
            .get(&id)
            .into_iter()
            .flat_map(|c| {
                let fields = c.secrets.iter().map(|f| secret_name(id, f));
                fields.chain(c.sign_ins.keys().map(|p| sign_in_name(id, p)))
            })
            .collect();
        let removed = self.with_services(|state, cx| {
            let gone = state.store.update(|all, _| {
                all.retain(|s| s.id != id.0);
                Ok(())
            });
            if let Err(why) = gone {
                // It would come back with the file: end what it may do,
                // and leave it where the person can try again.
                state.withdraw(cx, id, "It could not be removed.".into());
                state.store.problem = Some(why);
                return false;
            }
            state.stop_everything(cx, id);
            state.drop_connection(cx, id);
            true
        });
        if !removed {
            return;
        }
        for name in secrets {
            // Reported by the credential service when it fails.
            let _ = self.credentials.set(&name, None);
        }
    }

    /// Sign in to a place the service of a connection goes to, or change
    /// how. Only the credential store gets the secret; the place is
    /// contacted when something needs it.
    pub fn service_sign_in(
        &mut self,
        id: ServiceConnectionId,
        place: &str,
        user: &str,
        secret: &str,
    ) -> Result<(), String> {
        let state = &mut self.service_connections;
        let words = state
            .connections
            .get(&id)
            .and_then(|c| state.kinds.get(&c.kind))
            .and_then(|k| k.descriptor.sign_ins.clone())
            .ok_or("this service needs no signing in")?;
        let (place, user) = (place.trim(), user.trim());
        for (title, text) in [(&words.place, place), (&words.user, user)] {
            // Both become part of an argument.
            if text.is_empty()
                || text.starts_with('-')
                || text.contains(char::is_whitespace)
                || service_line(text) != text
            {
                return Err(format!("{title} is one word"));
            }
        }
        if secret.is_empty() || secret.len() > MAX_SECRET || secret.contains(['\n', '\r', '\0']) {
            return Err(format!("{} is one line", words.secret));
        }
        state.store.update(|all, _| {
            let c = all
                .iter_mut()
                .find(|s| s.id == id.0)
                .ok_or("another window removed it")?;
            if !c.sign_ins.contains_key(place) && c.sign_ins.len() >= MAX_SIGN_INS {
                return Err(format!("at most {MAX_SIGN_INS} of them"));
            }
            c.sign_ins.insert(place.to_owned(), user.to_owned());
            Ok(())
        })?;
        self.credentials.set(
            &sign_in_name(id, place),
            Some(crate::credentials::Secret::new(secret.to_owned())),
        )?;
        self.with_services(|state, cx| state.follow_file(cx));
        Ok(())
    }

    /// Forget how the person is signed in to a place.
    pub fn service_sign_out(&mut self, id: ServiceConnectionId, place: &str) -> Result<(), String> {
        self.service_connections.store.update(|all, _| {
            if let Some(c) = all.iter_mut().find(|s| s.id == id.0) {
                c.sign_ins.remove(place);
            }
            Ok(())
        })?;
        self.credentials.set(&sign_in_name(id, place), None)?;
        self.with_services(|state, cx| state.follow_file(cx));
        Ok(())
    }

    /// Why the connections cannot be read or saved, if so.
    pub fn service_connections_problem(&self) -> Option<&str> {
        self.service_connections.store.problem.as_deref()
    }

    /// Ask the person to allow a connection: finds out where it leads
    /// first. [`Self::service_access_request`] has what to show.
    pub fn service_ask_access(&mut self, id: ServiceConnectionId) {
        self.with_services(|state, cx| state.ask(cx, id));
    }

    pub fn service_access_request(&self) -> Option<&AccessAsk> {
        self.service_connections.asking.as_ref().map(|a| &a.view)
    }

    /// The person allowed `classes` in answer to the request `ask`. Only a
    /// prompt of Sorite itself calls this.
    pub fn service_allow(
        &mut self,
        ask: u64,
        classes: &BTreeSet<ServiceClass>,
    ) -> Result<(), String> {
        self.with_services(|state, cx| state.allow(cx, ask, classes))
    }

    /// The person did not answer the request: nothing changes.
    pub fn service_access_decline(&mut self) {
        self.service_connections.asking = None;
    }

    /// Take back everything a connection may be used for.
    pub fn service_withdraw_access(&mut self, id: ServiceConnectionId) {
        self.with_services(|state, cx| {
            if state
                .connections
                .get(&id)
                .is_some_and(|c| c.access.is_some())
            {
                state.withdraw(cx, id, "You took the permission back.".into());
            }
        });
    }

    /// Stop using a connection until the person connects it again.
    pub fn service_disconnect(&mut self, id: ServiceConnectionId) {
        self.with_services(|state, cx| {
            if let Some(c) = state.connections.get_mut(&id) {
                c.held = true;
                c.retry_at = None;
            }
            state.stop_everything(cx, id);
            state.let_go(id, ConnectionState::Disconnected);
            ServicesState::changed(cx, id, Vec::new());
        });
    }

    /// Connect now, also after [`Self::service_disconnect`] or a failure.
    pub fn service_connect(&mut self, id: ServiceConnectionId) {
        self.with_services(|state, cx| {
            if let Some(c) = state.connections.get_mut(&id) {
                c.held = false;
                c.tries = 0;
            }
            state.connect(cx, id);
        });
    }

    /// Ask a connected service whether it answers. [`ConnectionView::tested`]
    /// has the answer.
    pub fn service_test(&mut self, id: ServiceConnectionId) {
        self.with_services(|state, cx| {
            if let Some(c) = state.connections.get_mut(&id) {
                c.tested = None;
            }
            if let Err(err) = state.call(cx, id, Call::Test)
                && let Some(c) = state.connections.get_mut(&id)
            {
                c.tested = Some(Err(service_line(&err.to_string())));
            }
            ServicesState::changed(cx, id, Vec::new());
        });
    }

    /// What the open folders suggest and is not there yet.
    pub fn service_suggestions(&self) -> &[ServiceSuggestion] {
        &self.service_connections.suggestions
    }

    /// Read what the open folders suggest. When Services is shown, and
    /// when folders change while it is.
    pub(super) fn services_read_suggestions(&mut self) {
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        let state = &self.service_connections;
        let mut out: Vec<ServiceSuggestion> = Vec::new();
        for root in roots {
            for s in read_suggestions(&root) {
                if out.len() >= MAX_SUGGESTIONS {
                    break;
                }
                let draft = ConnectionDraft {
                    service: s.service,
                    connection_kind: s.kind,
                    name: service_line(&s.name),
                    settings: s.settings,
                    secrets: BTreeMap::new(),
                };
                let checked = state.check_draft(&draft);
                let there = state.connections.values().any(|c| {
                    c.kind == draft.service
                        && c.connection_kind == draft.connection_kind
                        && checked.as_ref().is_ok_and(|s| *s == *c.settings)
                });
                if !there {
                    out.push(ServiceSuggestion {
                        root: root.clone(),
                        name: draft.name,
                        service: draft.service,
                        connection_kind: draft.connection_kind,
                        settings: checked.clone().unwrap_or_default(),
                        problem: checked.err(),
                    });
                }
            }
        }
        self.service_connections.suggestions = out;
    }

    /// The parts of a turn that need the rest of the session: where the
    /// connections' computers are, and their secrets.
    pub(super) fn services_follow_session(&mut self) {
        let remote: BTreeSet<ExecutionTarget> = self
            .service_connections
            .connections
            .values()
            .map(|c| c.target.clone())
            .filter(|t| *t != ExecutionTarget::Local)
            .collect();
        if !remote.is_empty() || !self.service_connections.offline.is_empty() {
            let offline = remote
                .into_iter()
                .filter(|t| !self.target_status(t).is_some_and(|s| s.connected()))
                .collect();
            self.with_services(|state, cx| state.follow_targets(cx, offline));
        }
        let state = &self.service_connections;
        if (state.shown || state.runs.active())
            && state
                .connections
                .values()
                .any(|c| !c.secrets.is_empty() || !c.sign_ins.is_empty())
        {
            self.credentials.ensure_started();
            // What the person typed just now is used at once, also while
            // the store with the saved ones is still being opened.
            if self.service_connections.secrets.is_none() {
                let values = self.credentials.shared_services();
                self.service_connections.secrets =
                    Some(Arc::new(move |account| values.get(account)));
            }
            let ready = self.credentials.status().loaded;
            if ready && !self.service_connections.secrets_ready {
                self.with_services(|state, cx| {
                    state.secrets_ready = true;
                    state.connect_shown(cx);
                });
            }
        }
    }

    /// Reach a connection from another computer than this one.
    #[cfg(any(test, feature = "testing"))]
    pub fn service_set_target_for_test(
        &mut self,
        id: ServiceConnectionId,
        target: ExecutionTarget,
    ) {
        self.with_services(|state, cx| {
            if let Some(c) = state.connections.get_mut(&id) {
                c.target = target;
            }
            state.let_go(id, ConnectionState::Idle);
            if state.shown {
                state.connect_shown(cx);
            }
        });
    }

    /// Allow a class on a connection without the prompt.
    #[cfg(any(test, feature = "testing"))]
    pub fn service_allow_for_test(&mut self, id: ServiceConnectionId, class: ServiceClass) {
        self.with_services(|state, cx| {
            let Some(c) = state.connections.get(&id) else {
                return;
            };
            let install = state.install_of(&c.kind);
            let endpoint = state.providers.get(&c.kind).and_then(|p| {
                let call = CallContext::new(Caller::User, CancelToken::new(), Deadline::NONE);
                let to = state.context(id, c, call.cancel(), Vec::new());
                clean_endpoint(p.endpoint(&call, &to)).ok()?
            });
            let c = state.connections.get_mut(&id).expect("looked up above");
            let target = c.target.clone();
            c.access
                .get_or_insert_with(|| Access {
                    install,
                    target,
                    endpoint,
                    identity: None,
                    classes: BTreeSet::from([ServiceClass::Inspect]),
                })
                .classes
                .insert(class);
            state.keep(id).expect("the connections are saved");
            if state.shown {
                state.connect_shown(cx);
            }
        });
    }
}

fn read_suggestions(root: &Path) -> Vec<Suggested> {
    use crate::workspace_fs::WorkspaceFs;
    let read = || {
        let files = WorkspaceFs::open(root).ok()?;
        let rel = files.relative(Path::new(SUGGESTIONS_FILE)).ok()?;
        let bytes = files.read(&rel, MAX_SUGGESTIONS_FILE, &|| false).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        toml::from_str::<SuggestionsFile>(&text).ok()
    };
    let mut found = read().map(|f| f.suggest).unwrap_or_default();
    found.truncate(MAX_SUGGESTIONS);
    found
}
