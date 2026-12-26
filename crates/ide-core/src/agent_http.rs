//! Saved HTTP requests sent by agent sessions (AG-017). Glue at the
//! composition root: it joins the agent sessions subsystem with the HTTP
//! client subsystem through their existing entry points.
//!
//! - **Saved requests only.** An agent names a request of an `.http` file
//!   as saved on disk (by name or position); it never supplies a URL,
//!   header or body.
//! - **Loopback of its own launch** (D12). The destination must be this
//!   computer, and the session must have a live debug session it launched.
//!   Loopback is not trusted on its own: every request needs the person's
//!   approval too.
//! - **Approval binds the request.** The person approves exactly the
//!   resolved request: scheme, host, port, path and query, method,
//!   headers, body and the environment values it uses, credentials
//!   included. A later send whose resolution differs in any of these is
//!   refused and asked for again.
//! - **Redirects end the call.** Agent requests never follow a redirect;
//!   the response says where it pointed, and nothing more is sent.
//! - **Credentials stay out.** Approval views, results, evidence and the
//!   audit carry masked values only.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError, EvidenceId, OperationClass};
use serde::Serialize;

use crate::Ide;
use crate::access::{AccessClass, Privilege, Request, agent_refusal_error};
use crate::agent_sessions::{AgentRefusal, OwnedResource};
use crate::debug::Holder;
use crate::http_client::{HttpExchangeId, HttpState};

/// Approvals one session keeps; the oldest decided one goes first, and
/// while all are waiting a new one is refused.
pub const MAX_HTTP_APPROVALS: usize = 16;
/// Exchanges one session keeps for reading.
pub const MAX_AGENT_EXCHANGES: usize = 16;
/// Largest `.http` file an agent request is read from.
pub const MAX_HTTP_FILE_BYTES: u64 = 1024 * 1024;
/// Response body bytes an agent reads (masked text).
pub const MAX_AGENT_BODY: usize = 16 * 1024;
/// Response headers an agent reads.
pub const MAX_AGENT_HEADERS: usize = 32;
/// Request body bytes the approval shows (masked).
const SHOWN_BODY: usize = 4 * 1024;

/// Where an approval is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HttpApprovalState {
    Waiting,
    Approved,
    Declined,
    /// The request changed after it was approved; a new approval was
    /// asked for.
    Superseded,
}

/// A saved request an agent asked to send, as the person approves it.
/// Values are masked; the binding itself is kept private.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HttpApproval {
    pub id: u64,
    pub file: PathBuf,
    pub index: usize,
    pub name: Option<String>,
    pub method: String,
    /// The destination, secrets masked.
    pub url: String,
    /// Headers, credential and secret values masked.
    pub headers: Vec<(String, String)>,
    /// The body, masked and cut to a few KiB.
    pub body: Option<String>,
    pub body_bytes: usize,
    /// The environment whose values it uses.
    pub environment: Option<String>,
    pub state: HttpApprovalState,
    #[serde(skip)]
    binding: u64,
}

/// What a session's agent sent, for reading back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentExchange {
    exchange: HttpExchangeId,
    approval: u64,
    evidence: Option<EvidenceId>,
}

/// A session's HTTP approvals and exchanges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionHttp {
    pub(crate) approvals: Vec<HttpApproval>,
    exchanges: Vec<AgentExchange>,
    /// Test builds only: the UI tests and screenshots have no language
    /// provider that launches a program, so they waive that one check.
    #[cfg(feature = "testing")]
    launch_waived: bool,
}

/// What a send did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum AgentHttpStart {
    /// The person has to approve it first.
    Waiting {
        approval: u64,
    },
    Sent {
        exchange: u64,
    },
}

/// An agent's view of its exchange: masked and bounded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentHttpResult {
    pub exchange: u64,
    /// `sending`, `done`, `failed` or `cancelled`.
    pub state: String,
    pub status: Option<u16>,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub body_bytes: usize,
    pub truncated: bool,
    /// Why the call ended without following a redirect, or failed.
    pub ended: Option<String>,
    pub evidence: Option<EvidenceId>,
}

fn refused(why: impl Into<String>) -> ContractError {
    agent_refusal_error(&AgentRefusal::Denied(why.into()))
}

fn bound_session(cx: &CallContext) -> Result<AgentSessionId, ContractError> {
    cx.agent_session()
        .map(|b| b.session)
        .ok_or_else(|| refused("this is made only in an agent session"))
}

/// Whether `host` names this computer.
fn loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The binding of a resolved request: everything that decides what is
/// sent and with which credentials.
fn binding(resolved: &ide_http::Resolved, environment: Option<&str>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    resolved.method.as_str().hash(&mut h);
    resolved.url.hash(&mut h);
    resolved.headers.hash(&mut h);
    resolved.body.hash(&mut h);
    resolved.no_redirect.hash(&mut h);
    resolved.timeout.hash(&mut h);
    environment.hash(&mut h);
    h.finish()
}

fn cut(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

impl Ide {
    /// Send request `request` (its name, or its position from 0) of the
    /// saved `.http` file `file` (workspace-relative). Sends only what
    /// the person approved; otherwise asks for the approval.
    pub fn agent_http_send(
        &mut self,
        cx: &CallContext,
        file: &str,
        request: &str,
    ) -> Result<AgentHttpStart, ContractError> {
        let session = bound_session(cx)?;
        let path = crate::agent_vcs::tool_path_of(self, file);
        let mut access = Request::new(AccessClass::Privileged(Privilege::Network))
            .agent_operation(OperationClass::HttpSend);
        if let Some(path) = path.as_deref() {
            access = access.at(path);
        }
        self.agent_call(cx, access, "http.send")?;
        let path = path.ok_or_else(|| {
            refused(format!(
                "`{file}` must be a relative path inside the workspace"
            ))
        })?;
        let relative = self.relative_in_root(&path).unwrap_or_default();
        if let Some(reason) = self.ai_exclusion(&relative) {
            return Err(refused(format!("`{file}`: refused ({reason})")));
        }
        self.not_personal(&path)
            .map_err(|e| refused(format!("`{file}`: refused ({e})")))?;
        if !crate::http_client::is_request_file(&path) {
            return Err(refused(format!("`{file}` is not an .http file")));
        }
        let text = read_saved(&path).map_err(refused)?;
        let parsed = ide_http::parse(&text);
        let index = request
            .parse::<usize>()
            .ok()
            .filter(|i| *i < parsed.requests.len())
            .or_else(|| {
                parsed
                    .requests
                    .iter()
                    .position(|r| r.name.as_deref() == Some(request))
            })
            .ok_or_else(|| refused(format!("`{file}` has no saved request `{request}`")))?;
        let (mut resolved, _) = self
            .resolve_http_in(&path, &parsed, index)
            .map_err(refused)?;
        // Agent calls end at a redirect.
        resolved.no_redirect = true;
        let (_, host, _) = ide_http::send::origin(&resolved.url)
            .ok_or_else(|| refused("the request has no destination Sorite can check"))?;
        if !loopback(&host) {
            return Err(refused(
                "agents send only to this computer (a loopback destination)",
            ));
        }
        if !self.agent_has_live_launch(session) {
            return Err(refused(
                "agents send only to a program they launched: launch the configuration first",
            ));
        }
        let environment = self.selected_http_environment().map(str::to_owned);
        let bound = binding(&resolved, environment.as_deref());
        let r = resolved.redactor();
        let shown_body = resolved
            .body
            .as_deref()
            .map(|b| cut(&r.text(b), SHOWN_BODY).0);
        let approval = HttpApproval {
            id: 0,
            file: path.clone(),
            index,
            name: resolved.name.clone(),
            method: resolved.method.as_str().to_owned(),
            url: r.text(&resolved.url),
            headers: resolved
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), r.header(k, v)))
                .collect(),
            body: shown_body,
            body_bytes: resolved.body.as_ref().map_or(0, String::len),
            environment,
            state: HttpApprovalState::Waiting,
            binding: bound,
        };
        enum Next {
            Send(u64),
            Wait(u64),
            Changed,
        }
        let next = self
            .with_agent_sessions(|a, cx| {
                let http = a.http_mut(session)?;
                let same = |x: &HttpApproval| x.file == path && x.index == index;
                let next = if let Some(ok) = http
                    .approvals
                    .iter()
                    .find(|x| same(x) && x.state == HttpApprovalState::Approved)
                {
                    if ok.binding == bound {
                        Next::Send(ok.id)
                    } else {
                        Next::Changed
                    }
                } else if let Some(w) = http.approvals.iter().find(|x| {
                    same(x) && x.state == HttpApprovalState::Waiting && x.binding == bound
                }) {
                    Next::Wait(w.id)
                } else {
                    Next::Wait(0)
                };
                if matches!(next, Next::Changed) {
                    for x in http.approvals.iter_mut().filter(|x| {
                        same(x)
                            && matches!(
                                x.state,
                                HttpApprovalState::Approved | HttpApprovalState::Waiting
                            )
                    }) {
                        x.state = HttpApprovalState::Superseded;
                    }
                }
                if matches!(next, Next::Wait(0) | Next::Changed) {
                    if http.approvals.len() >= MAX_HTTP_APPROVALS {
                        let done = http
                            .approvals
                            .iter()
                            .position(|x| x.state != HttpApprovalState::Waiting)?;
                        http.approvals.remove(done);
                    }
                    let id = http.approvals.iter().map(|x| x.id).max().unwrap_or(0) + 1;
                    let mut fresh = approval.clone();
                    fresh.id = id;
                    http.approvals.push(fresh);
                    cx.mark(crate::invalidations::Invalidation::AgentSessions);
                    return Some(match next {
                        Next::Changed => Next::Changed,
                        _ => Next::Wait(id),
                    });
                }
                Some(next)
            })
            .flatten()
            .ok_or_else(|| {
                refused(format!(
                    "{MAX_HTTP_APPROVALS} requests are waiting for the person's approval"
                ))
            })?;
        match next {
            Next::Wait(id) => Ok(AgentHttpStart::Waiting { approval: id }),
            Next::Changed => Err(refused(
                "the request changed since the person approved it (destination, method, content or credentials); it was asked for again",
            )),
            Next::Send(approval) => {
                let exchange = self.send_resolved_http(path, resolved).map_err(refused)?;
                let sending = self.http_sending();
                self.with_agent_sessions(|a, _| {
                    if let Some(http) = a.http_mut(session) {
                        // One still being sent stays listed, because the
                        // session's end cancels what it finds here. Fewer
                        // can be sent at once than are kept.
                        if http.exchanges.len() >= MAX_AGENT_EXCHANGES
                            && let Some(done) = http
                                .exchanges
                                .iter()
                                .position(|x| !sending.contains(&x.exchange))
                        {
                            http.exchanges.remove(done);
                        }
                        http.exchanges.push(AgentExchange {
                            exchange,
                            approval,
                            evidence: None,
                        });
                    }
                });
                Ok(AgentHttpStart::Sent {
                    exchange: exchange.0,
                })
            }
        }
    }

    /// Cancel what the ended session `session` is still sending, once: a
    /// line for its report each. The program may already have acted on it.
    pub(crate) fn agent_end_http(&mut self, session: AgentSessionId) -> Vec<String> {
        let mine: Vec<HttpExchangeId> = self
            .with_agent_sessions(|a, _| {
                a.http_mut(session)
                    .map(|h| h.exchanges.drain(..).map(|x| x.exchange).collect())
            })
            .flatten()
            .unwrap_or_default();
        let sending = self.http_sending();
        mine.into_iter()
            .filter(|x| sending.contains(x) && self.cancel_http_request(*x).is_ok())
            .map(|x| {
                format!(
                    "HTTP request {}: cancelled; the program may have received it",
                    x.0
                )
            })
            .collect()
    }

    fn http_sending(&self) -> Vec<HttpExchangeId> {
        self.http_history()
            .into_iter()
            .filter(|e| e.state == HttpState::Sending)
            .map(|e| e.id)
            .collect()
    }

    /// Whether session `session` holds a live debug session it launched.
    /// Test builds only: treat `session` as having launched its program,
    /// for UI tests and screenshots of the approval card (the desktop has
    /// no provider whose launch plan a test can run everywhere). The other
    /// checks stay.
    #[cfg(feature = "testing")]
    pub fn agent_http_waive_launch_for_test(&mut self, session: AgentSessionId) {
        self.with_agent_sessions(|a, _| {
            if let Some(http) = a.http_mut(session) {
                http.launch_waived = true;
            }
        });
    }

    fn agent_has_live_launch(&self, session: AgentSessionId) -> bool {
        #[cfg(feature = "testing")]
        if self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.http_ref(session))
            .is_some_and(|h| h.launch_waived)
        {
            return true;
        }
        self.agent_session(session).is_some_and(|s| {
            s.ledger.iter().any(|r| match r {
                OwnedResource::DebugSession(d) => {
                    self.debug_session_live(*d)
                        && self.debug_holder(*d) == Some(Holder::AgentSession(session.0))
                }
                _ => false,
            })
        })
    }

    /// The state of approval `id`, for the agent.
    pub fn agent_http_approval_state(
        &mut self,
        cx: &CallContext,
        id: u64,
    ) -> Result<HttpApprovalState, ContractError> {
        let session = bound_session(cx)?;
        self.agent_call(
            cx,
            Request::new(AccessClass::Query(ide_contracts::Sensitivity::Structure)),
            "http.approvalState",
        )?;
        self.agent_http_approval_now(session, id)
    }

    /// The approval's state, for an admitted call.
    pub(crate) fn agent_http_approval_now(
        &mut self,
        session: AgentSessionId,
        id: u64,
    ) -> Result<HttpApprovalState, ContractError> {
        self.agent_session(session)
            .and_then(|s| s.http.into_iter().find(|a| a.id == id))
            .map(|a| a.state)
            .ok_or_else(|| refused(format!("no HTTP approval {id} in this session")))
    }

    /// The masked, bounded result of the session's own exchange; a
    /// finished one is recorded once as observed evidence (subsystem
    /// `http`).
    pub fn agent_http_result(
        &mut self,
        cx: &CallContext,
        exchange: u64,
    ) -> Result<AgentHttpResult, ContractError> {
        let session = bound_session(cx)?;
        self.agent_call(
            cx,
            Request::new(AccessClass::Query(ide_contracts::Sensitivity::Runtime)),
            "http.result",
        )?;
        self.agent_http_result_now(session, exchange)
    }

    /// Whether the person decided on approval `id` (or it is gone).
    pub(crate) fn agent_http_decided(&self, session: AgentSessionId, id: u64) -> bool {
        self.agent_session(session)
            .and_then(|s| s.http.into_iter().find(|a| a.id == id))
            .is_none_or(|a| a.state != HttpApprovalState::Waiting)
    }

    /// Whether exchange `id` of `session` ended (or is gone).
    pub(crate) fn agent_http_finished(&self, _: AgentSessionId, id: u64) -> bool {
        self.http_history()
            .into_iter()
            .find(|e| e.id.0 == id)
            .is_none_or(|e| e.state != HttpState::Sending)
    }

    /// The exchange's result, for an admitted call.
    pub(crate) fn agent_http_result_now(
        &mut self,
        session: AgentSessionId,
        exchange: u64,
    ) -> Result<AgentHttpResult, ContractError> {
        let kept = self
            .with_agent_sessions(|a, _| {
                a.http_mut(session).and_then(|h| {
                    h.exchanges
                        .iter()
                        .find(|x| x.exchange.0 == exchange)
                        .cloned()
                })
            })
            .flatten()
            .ok_or_else(|| refused(format!("exchange {exchange} was not sent by this session")))?;
        let entry = self
            .http_history()
            .into_iter()
            .find(|e| e.id == kept.exchange)
            .ok_or_else(|| refused(format!("exchange {exchange} is no longer kept")))?;
        let mut result = AgentHttpResult {
            exchange,
            state: match &entry.state {
                HttpState::Sending => "sending",
                HttpState::Done => "done",
                HttpState::Failed(_) => "failed",
                HttpState::Cancelled => "cancelled",
            }
            .into(),
            status: entry.status,
            headers: Vec::new(),
            body: None,
            body_bytes: entry.size.unwrap_or(0),
            truncated: false,
            ended: match &entry.state {
                HttpState::Failed(why) => Some(why.clone()),
                _ => None,
            },
            evidence: kept.evidence,
        };
        if entry.state == HttpState::Sending {
            return Ok(result);
        }
        if let Some(x) = self.http_exchange(kept.exchange)
            && let ide_http::Outcome::Response(r) = &x.outcome
        {
            result.headers = r.headers.iter().take(MAX_AGENT_HEADERS).cloned().collect();
            let text = String::from_utf8_lossy(&r.body);
            let (body, cut_here) = cut(&text, MAX_AGENT_BODY);
            result.body = Some(body);
            result.truncated = cut_here || r.truncated || r.headers.len() > MAX_AGENT_HEADERS;
            if let Some(why) = &r.not_followed {
                result.ended = Some(format!(
                    "{why} Agent requests end at a redirect; nothing more was sent."
                ));
            }
        }
        if result.evidence.is_none() {
            let summary = format!(
                "{} {} -> {}{}",
                entry.method,
                entry.url,
                entry
                    .status
                    .map_or_else(|| result.state.clone(), |s| s.to_string()),
                if result.ended.is_some() {
                    ", ended at a redirect"
                } else {
                    ""
                }
            );
            let value = serde_json::json!({
                "status": result.status,
                "bytes": result.body_bytes,
            });
            let id = self.record_observation(
                session,
                "http",
                &format!("http exchange {exchange}"),
                kept.approval,
                &summary,
                &value,
            );
            if let Some(id) = id {
                self.with_agent_sessions(|a, _| {
                    if let Some(x) = a
                        .http_mut(session)
                        .and_then(|h| h.exchanges.iter_mut().find(|x| x.exchange.0 == exchange))
                    {
                        x.evidence = Some(id);
                    }
                });
                result.evidence = Some(id);
            }
        }
        Ok(result)
    }

    /// The person approves HTTP request `id` of session `session`: the
    /// agent may then send exactly that request, unchanged.
    pub fn approve_agent_http(&mut self, session: AgentSessionId, id: u64) -> bool {
        self.set_http_approval(session, id, HttpApprovalState::Approved)
    }

    /// The person declines it.
    pub fn decline_agent_http(&mut self, session: AgentSessionId, id: u64) -> bool {
        self.set_http_approval(session, id, HttpApprovalState::Declined)
    }

    fn set_http_approval(
        &mut self,
        session: AgentSessionId,
        id: u64,
        state: HttpApprovalState,
    ) -> bool {
        self.with_agent_sessions(|a, cx| {
            let Some(x) = a
                .http_mut(session)
                .and_then(|h| h.approvals.iter_mut().find(|x| x.id == id))
                .filter(|x| x.state == HttpApprovalState::Waiting)
            else {
                return false;
            };
            x.state = state;
            cx.mark(crate::invalidations::Invalidation::AgentSessions);
            true
        })
        .unwrap_or(false)
    }
}

/// The `.http` file as saved on disk, bounded.
fn read_saved(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read it: {e}"))?;
    if meta.len() > MAX_HTTP_FILE_BYTES {
        return Err(format!(
            "the file is larger than {} KiB",
            MAX_HTTP_FILE_BYTES / 1024
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("cannot read it: {e}"))
}
