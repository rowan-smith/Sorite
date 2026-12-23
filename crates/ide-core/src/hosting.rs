//! Hosted Git services (Phase 3 037): pull requests on GitHub, merge
//! requests on GitLab, through the providers of the `sorite.vcs.hosting`
//! contract ([`ide_hosting`]). The layer sits above the Git provider: it
//! reads a repository's remotes from Git and matches them to a known or
//! configured service instance. Design: ADR 0094 and the "Hosted Git
//! services" architecture page.
//!
//! What it does, and only when the person asks:
//!
//! - [`Ide::hosting_detect`] asks the Git provider for each open
//!   repository's remotes (local, nothing is sent);
//! - [`Ide::hosting_fetch`] reads change requests, changed files with
//!   their patches, comments and checks through the one outbound client
//!   (`Purpose::Hosting`), adding the person's token from the credential
//!   store when they signed in to that instance; answers are bounded,
//!   redirects are never followed and the token is masked in anything
//!   shown;
//! - [`Ide::hosting_prepare_action`] describes a comment, a review or a
//!   thread resolution exactly as it would be sent, and
//!   [`Ide::hosting_run_action`] sends that described action once, after
//!   the person confirmed it. A preview is bound to the repository, the
//!   signed-in account (a fingerprint of the saved token, kept in memory
//!   with a per-session key) and, for reviews and thread resolution, the
//!   change request's head: the head is read again just before sending,
//!   and a changed account or head voids the preview (ADR 0094 D2).
//!
//! Nothing polls in the background, and nothing pushes, merges, closes,
//! deletes or publishes: there is no such action.

use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use ide_credentials::Secret;
use ide_hosting::{
    Action, ActionKind, ActionOutcome, Answer, ApiRequest, ApiResponse, HostedRepo,
    HostingProvider, Instance, Method, Query, Registration, Registry, ReviewVerdict,
};
use ide_http::resolve::{Redactor, is_credential_header};
use ide_http::send::Cancel;
use ide_process::outbound::{self, Purpose, Timeouts};
use serde::{Deserialize, Serialize};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};

/// Largest answer read, in bytes; a longer one is refused, not guessed.
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
/// Reads kept for the session (finished ones are dropped first).
pub const MAX_FETCHES: usize = 32;
/// Reads in flight at once.
pub const MAX_IN_FLIGHT: usize = 4;
/// Described comments waiting for confirmation.
pub const MAX_PREVIEWS: usize = 8;
/// Sent comments kept for the session.
pub const MAX_ACTIONS: usize = 16;
/// Configured instances read from settings.
pub const MAX_CONFIGURED: usize = 16;
/// Hosted repositories listed.
pub const MAX_REPOSITORIES: usize = 64;
/// The credential namespace of sign-ins: `hosting/<host>`.
pub const TOKEN_NAMESPACE: &str = "hosting";

/// `[hosting]` settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HostingSettings {
    /// Off: nothing is detected or read, and the view says why.
    pub enabled: bool,
    /// Self-hosted instances (`[[hosting.instance]]`), besides github.com
    /// and gitlab.com.
    pub instance: Vec<InstanceSetting>,
}

impl Default for HostingSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            instance: Vec::new(),
        }
    }
}

/// One configured instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceSetting {
    /// `github` (GitHub Enterprise Server) or `gitlab` (self-managed).
    pub provider: String,
    /// The web address (`https://git.example.org`).
    pub url: String,
    /// The API base, when it is not the provider's usual path below
    /// `url`. It must be on the same host as `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<String>,
}

/// A repository of an open folder that a service hosts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedRepositoryView {
    /// The local repository's root.
    pub repository: PathBuf,
    /// The remote's name (`origin`).
    pub remote: String,
    /// The remote's address, credentials removed.
    pub address: String,
    pub hosted: HostedRepo,
    pub provider_label: String,
    /// `pull request` or `merge request`.
    pub noun: String,
    /// A token for this instance is in the credential store.
    pub signed_in: bool,
}

/// Where finding hosted repositories stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostingDetection {
    #[default]
    NotAsked,
    Detecting,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostingFetchState {
    Loading,
    Ready(Arc<Answer>),
    Failed(String),
    Cancelled,
}

/// One read the person asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingFetch {
    pub id: u64,
    pub repo: HostedRepo,
    pub query: Query,
    pub state: HostingFetchState,
}

/// A comment described exactly as it would be sent. Nothing has been
/// sent; [`Ide::hosting_run_action`] sends it once, after confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingActionPreview {
    pub id: u64,
    pub repo: HostedRepo,
    pub action: Action,
    /// For people: what it does and where.
    pub description: String,
    pub method: String,
    /// The full address it goes to (no credentials in it).
    pub url: String,
    /// The JSON body as it will be sent.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostingActionState {
    Sending,
    Done(ActionOutcome),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostingActionView {
    pub id: u64,
    pub kind: ActionKind,
    pub description: String,
    pub state: HostingActionState,
}

/// A token as sent: the header, its value, and the masker of the raw
/// token for everything reported.
struct Token {
    header: String,
    value: Secret,
    mask: Redactor,
    /// The account's fingerprint: the saved token hashed with the
    /// session's key.
    account: u64,
}

struct Fetch {
    view: HostingFetch,
    running: Option<(Cancel, Receiver<HostingFetchState>)>,
}

struct ActionRun {
    view: HostingActionView,
    running: Option<Receiver<HostingActionState>>,
}

/// The subsystem: admitted providers, detected repositories, reads and
/// comments of this session.
pub(crate) struct HostingState {
    registry: Registry,
    detection: HostingDetection,
    /// VCS choice lists asked for, with the repository each belongs to.
    pending: Vec<(u64, PathBuf)>,
    repositories: Vec<HostedRepositoryView>,
    fetches: VecDeque<Fetch>,
    /// Described actions with the fingerprint of the account they were
    /// described for.
    previews: VecDeque<(HostingActionPreview, u64)>,
    /// The per-session key of account fingerprints; never stored.
    account_key: RandomState,
    actions: VecDeque<ActionRun>,
    /// Comments whose outcome came in, to be reported through the
    /// notification service by [`Ide::hosting_tick`].
    finished: Vec<HostingActionView>,
    next: u64,
}

impl HostingState {
    pub(crate) fn new() -> Self {
        let mut registry = Registry::default();
        registry.register(Registration::built_in(Arc::new(ide_hosting_github::GitHub)));
        registry.register(Registration::built_in(Arc::new(ide_hosting_gitlab::GitLab)));
        Self {
            registry,
            detection: HostingDetection::NotAsked,
            pending: Vec::new(),
            repositories: Vec::new(),
            fetches: VecDeque::new(),
            previews: VecDeque::new(),
            account_key: RandomState::new(),
            actions: VecDeque::new(),
            finished: Vec::new(),
            next: 1,
        }
    }

    fn id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn provider(&self, repo: &HostedRepo) -> Result<Arc<dyn HostingProvider>, String> {
        self.registry
            .provider(&repo.instance.provider)
            .cloned()
            .ok_or_else(|| format!("no hosting provider `{}`", repo.instance.provider))
    }
}

impl Subsystem for HostingState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let mut changed = false;
        for fetch in &mut self.fetches {
            let Some((_, rx)) = &fetch.running else {
                continue;
            };
            let state = match rx.try_recv() {
                Ok(state) => state,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => {
                    HostingFetchState::Failed("the read stopped unexpectedly".into())
                }
            };
            fetch.running = None;
            fetch.view.state = state;
            changed = true;
        }
        for action in &mut self.actions {
            let Some(rx) = &action.running else {
                continue;
            };
            let state = match rx.try_recv() {
                Ok(state) => state,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => {
                    HostingActionState::Failed("sending stopped unexpectedly".into())
                }
            };
            action.running = None;
            action.view.state = state;
            self.finished.push(action.view.clone());
            changed = true;
        }
        if changed {
            cx.mark(Invalidation::Hosting);
        }
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        // Repositories of closed folders go; the person detects again.
        if !self.repositories.is_empty() || self.detection != HostingDetection::NotAsked {
            self.repositories.clear();
            self.pending.clear();
            self.detection = HostingDetection::NotAsked;
            cx.mark(Invalidation::Hosting);
        }
    }

    fn shutdown(&mut self) {
        for fetch in &mut self.fetches {
            if let Some((cancel, _)) = fetch.running.take() {
                cancel.cancel();
            }
        }
    }
}

/// The origin (`scheme://host[:port]`) of an address, lower case.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, host, port) = ide_http::send::origin(url)?;
    let default = matches!((scheme.as_str(), port), ("https", 443) | ("http", 80));
    Some(if default {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{port}")
    })
}

fn is_loopback_url(url: &str) -> bool {
    let host = outbound::host_of(url)
        .trim_start_matches('[')
        .trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Check a configured instance: HTTPS (plain HTTP to a loopback host
/// only), no credentials or path in the web address, an API base on the
/// same origin.
fn check_instance(
    setting: &InstanceSetting,
    provider: &dyn HostingProvider,
) -> Result<Instance, String> {
    let url = setting.url.trim().trim_end_matches('/');
    let what = |e: outbound::OutboundError| format!("{}: {e}", setting.url);
    outbound::check_destination(url, is_loopback_url(url)).map_err(what)?;
    let origin = origin_of(url).ok_or_else(|| format!("{}: not a web address", setting.url))?;
    if !url.eq_ignore_ascii_case(&origin) {
        return Err(format!(
            "{}: give the instance's address without a path ({origin})",
            setting.url
        ));
    }
    let api = match &setting.api {
        Some(api) => api.trim().trim_end_matches('/').to_owned(),
        None => provider.api_base(url),
    };
    outbound::check_destination(&api, is_loopback_url(&api)).map_err(what)?;
    if origin_of(&api).as_deref() != Some(origin.as_str()) {
        return Err(format!(
            "{}: the API address must be on the same host as the instance ({origin})",
            setting.url
        ));
    }
    Ok(Instance::new(provider.id(), &origin, &api))
}

/// Send one described request and read a bounded answer. Blocks; runs
/// on its own thread.
fn exchange(
    instance: &Instance,
    caller: &str,
    request: &ApiRequest,
    token: Option<(&str, Secret)>,
    redactor: &Redactor,
    cancel: &Cancel,
) -> Result<ApiResponse, String> {
    use std::io::Read;
    if !request.path.starts_with('/')
        || request.path.contains("://")
        || request.path.contains("..")
        || request.path.contains(char::is_whitespace)
    {
        return Err("the provider described an address Sorite does not send".into());
    }
    let url = format!("{}{}", instance.api, request.path);
    let method = match request.method {
        Method::Get => outbound::Method::Get,
        Method::Post => outbound::Method::Post,
        Method::Put => outbound::Method::Put,
    };
    let mut call = outbound::Request::new(Purpose::Hosting, caller, method, &url)
        .timeouts(Timeouts {
            connect: Some(Duration::from_secs(10)),
            response: Some(Duration::from_secs(30)),
            per_read: Some(Duration::from_secs(30)),
            body: None,
            global: Some(Duration::from_secs(120)),
        })
        .loopback_http(is_loopback_url(&url))
        .user_agent("Sorite");
    for (name, value) in &request.headers {
        if is_credential_header(name) {
            return Err("the provider asked to send a credential header itself".into());
        }
        call = call.header(name, value.clone());
    }
    if let Some((name, value)) = &token {
        call = call.header(name, value.expose().to_owned());
    }
    let call = outbound::prepare(call).map_err(|e| redactor.text(&e.to_string()))?;
    if !cancel.arm(call.canceller()) {
        return Err("cancelled".into());
    }
    let response = call
        .send(request.body.as_deref().map(str::as_bytes))
        .map_err(|e| {
            if cancel.is_cancelled() {
                "cancelled".to_owned()
            } else {
                redactor.text(&e.to_string())
            }
        })?;
    let status = response.status();
    if (300..400).contains(&status) {
        let to = response
            .location()
            .map(|l| redactor.text(&outbound::join(&url, l)))
            .unwrap_or_default();
        return Err(format!(
            "the service answered with a redirect ({status}) to {to}; Sorite does not follow it. Check the instance's address."
        ));
    }
    let headers = response.headers().to_vec();
    let mut reader = response.into_reader();
    let mut body = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let mut truncated = false;
    loop {
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let room = MAX_RESPONSE_BYTES - body.len();
                body.extend_from_slice(&chunk[..n.min(room)]);
                if n > room {
                    truncated = true;
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) if cancel.is_cancelled() => return Err("cancelled".into()),
            Err(e) => return Err(redactor.text(&format!("reading the answer failed: {e}"))),
        }
    }
    Ok(ApiResponse {
        status,
        headers,
        body,
        truncated,
    })
}

impl Ide {
    fn hosting_settings(&self) -> HostingSettings {
        self.settings().hosting.clone()
    }

    fn hosting_enabled(&self) -> Result<(), String> {
        if self.hosting_settings().enabled {
            Ok(())
        } else {
            Err("hosted Git services are turned off (`[hosting] enabled = false`)".into())
        }
    }

    /// Register another hosting provider (an extension, or a test's
    /// synthetic provider). Refused providers are listed by
    /// [`Self::hosting_refused`].
    pub fn register_hosting_provider(&mut self, registration: Registration) -> bool {
        let admitted = self.hosting.registry.register(registration);
        self.mark(Invalidation::Hosting);
        admitted
    }

    pub fn hosting_refused(&self) -> Vec<ide_hosting::Refusal> {
        self.hosting.registry.refused().to_vec()
    }

    /// The admitted providers: (local id, label).
    pub fn hosting_providers(&self) -> Vec<(String, String)> {
        self.hosting
            .registry
            .admitted()
            .iter()
            .map(|a| (a.provider.id().to_owned(), a.provider.label().to_owned()))
            .collect()
    }

    /// Every instance known (the providers' public ones, then the valid
    /// configured ones) and the problems of configured ones.
    pub fn hosting_instances(&self) -> (Vec<Instance>, Vec<String>) {
        let mut configured = Vec::new();
        let mut problems = Vec::new();
        for setting in self.hosting_settings().instance.iter().take(MAX_CONFIGURED) {
            match self.hosting.registry.provider(&setting.provider) {
                None => problems.push(format!(
                    "{}: no hosting provider `{}`",
                    setting.url, setting.provider
                )),
                Some(provider) => match check_instance(setting, provider.as_ref()) {
                    Ok(instance) => configured.push(instance),
                    Err(problem) => problems.push(problem),
                },
            }
        }
        (self.hosting.registry.instances(&configured), problems)
    }

    /// Find the hosted repositories of the open folders: asks the VCS
    /// provider each service sits on for every repository's remotes.
    /// Local only; nothing is sent to a service.
    pub fn hosting_detect(&mut self) -> Result<(), String> {
        self.hosting_enabled()?;
        self.vcs_activate();
        let bases: std::collections::BTreeSet<String> = self
            .hosting
            .registry
            .admitted()
            .iter()
            .map(|a| a.provider.vcs_provider().to_owned())
            .collect();
        let repos: Vec<(String, PathBuf)> = self
            .vcs_repositories()
            .into_iter()
            .filter(|r| r.initialised && bases.contains(&r.provider))
            .map(|r| (r.provider, r.root))
            .collect();
        self.hosting.pending.clear();
        self.hosting.repositories.clear();
        for (provider, root) in repos.into_iter().take(MAX_REPOSITORIES) {
            let target = crate::vcs::ops::OperationTarget {
                provider: provider.clone(),
                path: root.clone(),
                repository: true,
            };
            // `<provider>.remote-urls`: each remote with its address.
            let source = format!("{provider}.remote-urls");
            if let Ok(id) =
                self.vcs_operation_choices(&target, &source, ide_vcs::OperationRequest::new(""))
            {
                self.hosting.pending.push((id, root));
            }
        }
        self.hosting.detection = if self.hosting.pending.is_empty() {
            HostingDetection::Done
        } else {
            HostingDetection::Detecting
        };
        self.mark(Invalidation::Hosting);
        Ok(())
    }

    /// Collect remote lists that arrived (called each turn).
    pub(crate) fn hosting_tick(&mut self) {
        for view in std::mem::take(&mut self.hosting.finished) {
            self.notify_hosting_action(&view);
        }
        if self.hosting.pending.is_empty() {
            return;
        }
        let (instances, _) = self.hosting_instances();
        let signed_in = self.credentials.names(TOKEN_NAMESPACE);
        let mut still = Vec::new();
        let mut changed = false;
        for (id, root) in std::mem::take(&mut self.hosting.pending) {
            match self.vcs_choices(id).cloned() {
                Some(crate::vcs::ops::ChoicesState::Loading) => still.push((id, root)),
                Some(crate::vcs::ops::ChoicesState::Ready(choices)) => {
                    for choice in choices {
                        let Some(address) = choice.detail.as_deref() else {
                            continue;
                        };
                        let Some(hosted) = self.hosting.registry.match_remote(address, &instances)
                        else {
                            continue;
                        };
                        let Ok(provider) = self.hosting.provider(&hosted) else {
                            continue;
                        };
                        if self.hosting.repositories.len() >= MAX_REPOSITORIES {
                            break;
                        }
                        let view = HostedRepositoryView {
                            repository: root.clone(),
                            remote: choice.value.clone(),
                            address: ide_hosting::remote::shown(address),
                            signed_in: signed_in.contains(&hosted.instance.host()),
                            provider_label: provider.label().to_owned(),
                            noun: provider.change_request_noun().to_owned(),
                            hosted,
                        };
                        if !self.hosting.repositories.contains(&view) {
                            self.hosting.repositories.push(view);
                        }
                    }
                    changed = true;
                }
                // A failed or forgotten list: that repository shows nothing.
                Some(crate::vcs::ops::ChoicesState::Failed(_)) | None => changed = true,
            }
        }
        self.hosting.pending = still;
        if self.hosting.pending.is_empty() && self.hosting.detection == HostingDetection::Detecting
        {
            self.hosting.detection = HostingDetection::Done;
            changed = true;
        }
        if changed {
            self.mark(Invalidation::Hosting);
        }
    }

    /// Report a sent or failed comment through the notification service
    /// (the outcome also stays in [`Self::hosting_actions`]).
    fn notify_hosting_action(&mut self, view: &HostingActionView) {
        use crate::notifications as n;
        let (sent, not_sent) = match view.kind {
            ActionKind::Comment | ActionKind::LineComment => ("Comment sent", "Comment not sent"),
            ActionKind::Review(_) => ("Review sent", "Review not sent"),
            ActionKind::ResolveThread => ("Thread updated", "Thread not updated"),
        };
        let (level, title, text) = match &view.state {
            HostingActionState::Sending => return,
            HostingActionState::Done(_) => {
                (n::NotificationLevel::Info, sent, view.description.clone())
            }
            HostingActionState::Failed(why) => (
                n::NotificationLevel::Error,
                not_sent,
                format!("{}: {why}", view.description),
            ),
        };
        let mut spec = n::NotificationSpec::new(
            level,
            n::NotificationSource::Subsystem("hosting"),
            title,
            text,
        );
        spec.target = Some(n::NotificationTarget::View("changerequests".into()));
        spec.key = Some(format!("hosting-action:{}", view.id));
        self.notify(spec);
    }

    pub fn hosting_detection(&self) -> HostingDetection {
        self.hosting.detection
    }

    /// Hosted repositories found by the last [`Self::hosting_detect`];
    /// `signed_in` is current.
    pub fn hosting_repositories(&self) -> Vec<HostedRepositoryView> {
        let signed_in = self.credentials.names(TOKEN_NAMESPACE);
        self.hosting
            .repositories
            .iter()
            .cloned()
            .map(|mut r| {
                r.signed_in = signed_in.contains(&r.hosted.instance.host());
                r
            })
            .collect()
    }

    /// Save (or with `None` remove) the token for the instance at `web`
    /// in the credential store. Never written anywhere else, never shown.
    pub fn set_hosting_token(&mut self, web: &str, token: Option<String>) -> Result<(), String> {
        let (instances, _) = self.hosting_instances();
        let web = web.trim().trim_end_matches('/');
        let instance = instances
            .iter()
            .find(|i| i.web.eq_ignore_ascii_case(web))
            .ok_or_else(|| format!("{web} is not a known or configured instance"))?;
        let token = token.map(|t| t.trim().to_owned());
        if token.as_ref().is_some_and(String::is_empty) {
            return Err("the token is empty".into());
        }
        if token
            .as_ref()
            .is_some_and(|t| !t.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err("a token is printable characters without spaces".into());
        }
        let account = crate::credentials::account(TOKEN_NAMESPACE, &instance.host());
        self.credentials.set(&account, token.map(Secret::new))?;
        self.mark(Invalidation::Hosting);
        self.mark(Invalidation::Credentials);
        Ok(())
    }

    /// The token header for `repo`'s instance, if signed in. `Err` while
    /// the credential store has not loaded (a token might exist).
    fn hosting_token(
        &mut self,
        repo: &HostedRepo,
        provider: &dyn HostingProvider,
    ) -> Result<Option<Token>, String> {
        self.credentials.ensure_started();
        let status = self.credentials.status();
        if !status.loaded {
            return Err(
                "saved sign-ins are still loading from the credential store; try again in a moment"
                    .into(),
            );
        }
        let account = crate::credentials::account(TOKEN_NAMESPACE, &repo.instance.host());
        let key = &self.hosting.account_key;
        Ok(self.credentials.value(&account).map(|secret| {
            let (header, value) = provider.auth_header(secret.expose());
            Token {
                header,
                value: Secret::new(value),
                mask: Redactor::new(vec![secret.expose().to_owned()]),
                account: key.hash_one(secret.expose()),
            }
        }))
    }

    /// The repository the person picked, checked against what detection
    /// found or what the instances allow.
    fn hosting_check_repo(&self, repo: &HostedRepo) -> Result<Arc<dyn HostingProvider>, String> {
        self.hosting_enabled()?;
        let (instances, _) = self.hosting_instances();
        if !instances.contains(&repo.instance) {
            return Err(format!(
                "{} is not a known or configured instance",
                repo.instance.web
            ));
        }
        let provider = self.hosting.provider(repo)?;
        if !provider.valid_path(&repo.path) {
            return Err(format!("`{}` is not a repository path", repo.path));
        }
        Ok(provider)
    }

    /// Read `query` from `repo`'s service (the person asked). The answer
    /// arrives through [`Self::hosting_fetches`].
    pub fn hosting_fetch(&mut self, repo: &HostedRepo, query: Query) -> Result<u64, String> {
        let provider = self.hosting_check_repo(repo)?;
        if !provider.supports(query.kind()) {
            return Err(format!("{} does not offer this", provider.label()));
        }
        if query.page() == 0 || query.page() > ide_hosting::MAX_PAGES {
            return Err(format!(
                "pages are numbered 1 to {}",
                ide_hosting::MAX_PAGES
            ));
        }
        let running = self
            .hosting
            .fetches
            .iter()
            .filter(|f| f.running.is_some())
            .count();
        if running >= MAX_IN_FLIGHT {
            return Err("four reads are already running; wait or cancel one".into());
        }
        let request = provider.request(repo, &query).map_err(|e| e.to_string())?;
        if request.method != Method::Get || request.body.is_some() {
            return Err(format!(
                "{} described a read that changes something",
                provider.label()
            ));
        }
        let token = self.hosting_token(repo, provider.as_ref())?;
        let id = self.hosting.id();
        let cancel = Cancel::default();
        let worker_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let (worker_repo, worker_query) = (repo.clone(), query.clone());
        let caller = format!("sorite.hosting.{}", provider.id());
        std::thread::Builder::new()
            .name("hosting-read".into())
            .spawn(move || {
                // The token is masked in everything reported, the
                // service's own messages included.
                let mask = token.as_ref().map(|t| t.mask.clone()).unwrap_or_default();
                let header = token.as_ref().map(|t| (t.header.as_str(), t.value.clone()));
                let state = match exchange(
                    &worker_repo.instance,
                    &caller,
                    &request,
                    header,
                    &mask,
                    &worker_cancel,
                ) {
                    Err(_) if worker_cancel.is_cancelled() => HostingFetchState::Cancelled,
                    Err(e) => HostingFetchState::Failed(mask.text(&e)),
                    Ok(response) => match provider.parse(&worker_repo, &worker_query, &response) {
                        Ok(answer) => HostingFetchState::Ready(Arc::new(answer)),
                        Err(e) => HostingFetchState::Failed(mask.text(&e.to_string())),
                    },
                };
                let _ = tx.send(state);
                waker();
            })
            .map_err(|e| format!("could not start the read: {e}"))?;
        let fetches = &mut self.hosting.fetches;
        fetches.push_back(Fetch {
            view: HostingFetch {
                id,
                repo: repo.clone(),
                query,
                state: HostingFetchState::Loading,
            },
            running: Some((cancel, rx)),
        });
        while fetches.len() > MAX_FETCHES {
            match fetches.iter().position(|f| f.running.is_none()) {
                Some(i) => {
                    fetches.remove(i);
                }
                None => break,
            }
        }
        self.mark(Invalidation::Hosting);
        Ok(id)
    }

    /// Reads of this session, oldest first.
    pub fn hosting_fetches(&self) -> Vec<HostingFetch> {
        self.hosting
            .fetches
            .iter()
            .map(|f| f.view.clone())
            .collect()
    }

    pub fn hosting_fetch_state(&self, id: u64) -> Option<HostingFetchState> {
        self.hosting
            .fetches
            .iter()
            .find(|f| f.view.id == id)
            .map(|f| f.view.state.clone())
    }

    pub fn cancel_hosting_fetch(&mut self, id: u64) -> Result<(), String> {
        let fetch = self
            .hosting
            .fetches
            .iter_mut()
            .find(|f| f.view.id == id)
            .ok_or("no such read")?;
        let (cancel, _) = fetch.running.take().ok_or("the read has finished")?;
        // Stop the connection, and settle the read now rather than when its
        // thread notices: on Windows a blocked socket read can outlive the
        // cancel until its timeout (at most 2 minutes, `global` above), and
        // whatever it answers then goes to a closed channel.
        cancel.cancel();
        fetch.view.state = HostingFetchState::Cancelled;
        self.mark(Invalidation::Hosting);
        Ok(())
    }

    /// Whether the repository's provider describes actions of `kind`,
    /// and when it does not, why (for offering or labelling a control).
    pub fn hosting_offers(&self, repo: &HostedRepo, kind: ActionKind) -> Result<(), String> {
        self.hosting.provider(repo)?.offers(kind)
    }

    /// Describe `action` exactly as it would be sent. Nothing is sent.
    pub fn hosting_prepare_action(
        &mut self,
        repo: &HostedRepo,
        action: Action,
    ) -> Result<HostingActionPreview, String> {
        let provider = self.hosting_check_repo(repo)?;
        provider.offers(action.kind())?;
        action.check()?;
        let request = provider
            .action_request(repo, &action)
            .map_err(|e| e.to_string())?;
        if request.method == Method::Get {
            return Err(format!("{} described a change as a read", provider.label()));
        }
        let host = repo.instance.host();
        let token = self
            .hosting_token(repo, provider.as_ref())?
            .ok_or_else(|| {
                format!(
                    "sign in to {} first: changes are sent as you",
                    repo.instance.web
                )
            })?;
        let noun = provider.change_request_noun();
        let short = |head: &str| head.chars().take(7).collect::<String>();
        let what = match &action {
            Action::Comment { number, .. } => format!("Comment on {noun} {number}"),
            Action::LineComment {
                number, path, line, ..
            } => format!("Comment on line {line} of {path} in {noun} {number}"),
            Action::Review {
                number,
                head,
                verdict,
                ..
            } => {
                let verb = match verdict {
                    ReviewVerdict::Comment => "Submit a review of",
                    ReviewVerdict::Approve => "Approve",
                    ReviewVerdict::RequestChanges => "Request changes on",
                };
                format!("{verb} {noun} {number} at {}", short(head))
            }
            Action::ResolveThread {
                number,
                head,
                resolve,
                ..
            } => format!(
                "{} a thread of {noun} {number} at {}",
                if *resolve { "Resolve" } else { "Reopen" },
                short(head)
            ),
        };
        let id = self.hosting.id();
        let preview = HostingActionPreview {
            id,
            repo: repo.clone(),
            description: format!("{what} of {} on {host}", repo.path),
            method: request.method.name().into(),
            url: format!("{}{}", repo.instance.api, request.path),
            body: request.body.clone().unwrap_or_default(),
            action,
        };
        self.hosting
            .previews
            .push_back((preview.clone(), token.account));
        while self.hosting.previews.len() > MAX_PREVIEWS {
            self.hosting.previews.pop_front();
        }
        Ok(preview)
    }

    /// Send the action `preview` described: the person confirmed it. The
    /// preview must be the one this session described, unchanged, for the
    /// account signed in now; it is used once. A review or thread
    /// resolution is sent only when the change request's head, read again
    /// first, is still the one described. The outcome arrives through
    /// [`Self::hosting_actions`].
    pub fn hosting_run_action(&mut self, preview: &HostingActionPreview) -> Result<u64, String> {
        let at = self
            .hosting
            .previews
            .iter()
            .position(|(p, _)| p == preview)
            .ok_or(
                "this was not described here, or was changed or already sent; describe it again",
            )?;
        let provider = self.hosting_check_repo(&preview.repo)?;
        // Described again now: anything different is not what was shown.
        let request = provider
            .action_request(&preview.repo, &preview.action)
            .map_err(|e| e.to_string())?;
        if format!("{}{}", preview.repo.instance.api, request.path) != preview.url
            || request.body.as_deref().unwrap_or_default() != preview.body
            || request.method.name() != preview.method
        {
            return Err("this would no longer be sent as shown; describe it again".into());
        }
        let token = self
            .hosting_token(&preview.repo, provider.as_ref())?
            .ok_or("sign in first: changes are sent as you")?;
        if token.account != self.hosting.previews[at].1 {
            self.hosting.previews.remove(at);
            return Err(
                "the signed-in account changed since this was described; describe it again".into(),
            );
        }
        // Read before sending; refused like any read that changes something.
        let head_read = match preview.action.bound_head() {
            Some(head) => {
                let read = provider
                    .request(
                        &preview.repo,
                        &Query::ChangeRequest {
                            number: preview.action.number(),
                        },
                    )
                    .map_err(|e| e.to_string())?;
                if read.method != Method::Get || read.body.is_some() {
                    return Err(format!(
                        "{} described a read that changes something",
                        provider.label()
                    ));
                }
                Some((head.to_owned(), read))
            }
            None => None,
        };
        self.hosting.previews.remove(at);
        let id = self.hosting.id();
        let (tx, rx) = mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let (repo, action) = (preview.repo.clone(), preview.action.clone());
        let caller = format!("sorite.hosting.{}", provider.id());
        std::thread::Builder::new()
            .name("hosting-action".into())
            .spawn(move || {
                let cancel = Cancel::default();
                let auth = || Some((token.header.as_str(), token.value.clone()));
                let state = (|| {
                    if let Some((head, read)) = &head_read {
                        let response = exchange(
                            &repo.instance,
                            &caller,
                            read,
                            auth(),
                            &token.mask,
                            &cancel,
                        )
                        .map_err(|e| format!("the head could not be read again: {e}"))?;
                        let current = match provider.parse(
                            &repo,
                            &Query::ChangeRequest {
                                number: action.number(),
                            },
                            &response,
                        ) {
                            Ok(Answer::ChangeRequest(cr)) => cr.head,
                            Ok(_) => None,
                            Err(e) => {
                                return Err(format!("the head could not be read again: {e}"));
                            }
                        };
                        match current {
                            Some(current) if current == *head => {}
                            Some(current) => {
                                return Err(format!(
                                    "the head moved from {} to {} since this was described; nothing was sent, describe it again",
                                    &head[..head.len().min(7)],
                                    &current[..current.len().min(7)]
                                ));
                            }
                            None => {
                                return Err(
                                    "the service did not say what the head is now; nothing was sent"
                                        .into(),
                                );
                            }
                        }
                    }
                    let response = exchange(
                        &repo.instance,
                        &caller,
                        &request,
                        auth(),
                        &token.mask,
                        &cancel,
                    )?;
                    provider
                        .parse_action(&repo, &action, &response)
                        .map_err(|e| e.to_string())
                })();
                let state = match state {
                    Ok(outcome) => HostingActionState::Done(outcome),
                    Err(e) => HostingActionState::Failed(token.mask.text(&e)),
                };
                let _ = tx.send(state);
                waker();
            })
            .map_err(|e| format!("could not start sending: {e}"))?;
        self.hosting.actions.push_back(ActionRun {
            view: HostingActionView {
                id,
                kind: preview.action.kind(),
                description: preview.description.clone(),
                state: HostingActionState::Sending,
            },
            running: Some(rx),
        });
        while self.hosting.actions.len() > MAX_ACTIONS {
            match self
                .hosting
                .actions
                .iter()
                .position(|a| a.running.is_none())
            {
                Some(i) => {
                    self.hosting.actions.remove(i);
                }
                None => break,
            }
        }
        self.mark(Invalidation::Hosting);
        Ok(id)
    }

    /// Actions sent this session, oldest first.
    pub fn hosting_actions(&self) -> Vec<HostingActionView> {
        self.hosting
            .actions
            .iter()
            .map(|a| a.view.clone())
            .collect()
    }

    /// Compare one changed file between the change request's base and head
    /// with the version control diff view, when both commits are in the
    /// local repository. Nothing is fetched: when they are missing, the
    /// person fetches the branch first.
    pub fn hosting_compare_locally(
        &mut self,
        repository: &Path,
        base: &str,
        head: &str,
        file: &ide_hosting::ChangedFile,
    ) -> Result<u64, String> {
        if !ide_hosting::is_commit_id(base) || !ide_hosting::is_commit_id(head) {
            return Err("the change request's commits are not known; reload it".into());
        }
        let segments = file.path.split('/');
        if file.path.is_empty() || file.path.starts_with('/') || segments.clone().any(|s| s == "..")
        {
            return Err("the file path is not valid".into());
        }
        let path = segments.fold(repository.to_path_buf(), |p, s| p.join(s));
        let old = file.previous_path.as_ref().map(|old| {
            old.split('/')
                .fold(repository.to_path_buf(), |p, s| p.join(s))
        });
        self.vcs_compare_named(
            &path,
            old,
            crate::vcs::diff::DiffSide::Revision(base.to_owned()),
            crate::vcs::diff::DiffSide::Revision(head.to_owned()),
        )
    }
}

impl Ide {
    /// What turns revision messages of `repo_root` into review links
    /// (P4-032): the provider and hosted repository of its first detected
    /// remote (`origin` preferred). `None` until hosted repositories were
    /// detected (the person's action) or when none matches.
    pub(crate) fn hosting_review_linker(
        &self,
        repo_root: &Path,
    ) -> Option<(Arc<dyn ide_hosting::HostingProvider>, HostedRepo)> {
        let mut found: Vec<&HostedRepositoryView> = self
            .hosting
            .repositories
            .iter()
            .filter(|r| r.repository == repo_root)
            .collect();
        found.sort_by_key(|r| r.remote != "origin");
        let r = found.first()?;
        let provider = self
            .hosting
            .registry
            .provider(&r.hosted.instance.provider)?;
        Some((Arc::clone(provider), r.hosted.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_instances_are_checked() {
        let gitlab = ide_hosting_gitlab::GitLab;
        let setting = |url: &str, api: Option<&str>| InstanceSetting {
            provider: "gitlab".into(),
            url: url.into(),
            api: api.map(str::to_owned),
        };
        let ok = check_instance(&setting("https://git.example.org/", None), &gitlab).unwrap();
        assert_eq!(ok.api, "https://git.example.org/api/v4");
        let local = check_instance(&setting("http://127.0.0.1:8929", None), &gitlab).unwrap();
        assert_eq!(local.web, "http://127.0.0.1:8929");
        for (url, api) in [
            ("http://git.example.org", None),
            ("https://user:pw@git.example.org", None),
            ("https://git.example.org/group", None),
            (
                "https://git.example.org",
                Some("https://elsewhere.example.org/api/v4"),
            ),
            (
                "https://git.example.org",
                Some("http://git.example.org/api/v4"),
            ),
            ("ftp://git.example.org", None),
        ] {
            assert!(
                check_instance(&setting(url, api), &gitlab).is_err(),
                "{url} {api:?}"
            );
        }
    }
}
