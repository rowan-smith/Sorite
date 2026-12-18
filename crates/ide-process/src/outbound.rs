//! The one outbound HTTP client (PF-012, ADR 0053).
//!
//! Every network request of the IDE goes through [`prepare`] and
//! [`Call::send`]: AI provider calls, schema downloads, toolchain
//! downloads, requests the person sends from an `.http` file and
//! documentation they ask to fetch (Phase 3 034), and pull and merge
//! requests they ask to read or comment on (Phase 3 037). A request names its purpose and caller; the module applies
//! one policy:
//!
//! - HTTPS only; plain HTTP only to a loopback host and only when the
//!   request allows it (a local endpoint the person configured);
//! - no credentials in URLs, and URL user information is never logged;
//! - redirects are never followed automatically; a caller that follows
//!   one builds the next request with [`Request::redirected`], which drops
//!   credential headers when the host changes;
//! - optional refusal of private, link-local and loopback addresses after
//!   resolving the name ([`Request::public_only`]);
//! - no cookies and no ambient credentials: only the headers the caller
//!   sets are sent;
//! - connect, response and read time limits from the caller; body size
//!   limits are the caller's (it reads the body);
//! - proxy settings from the environment (`HTTPS_PROXY`, `NO_PROXY`, read
//!   once per request) and the TLS roots built into the client.
//!
//! Each request is recorded in a bounded per-process log ([`log`]):
//! purpose, caller, host, bytes, outcome. Never a body, a header value or
//! a path.
//!
//! Who may make a request is decided before it is prepared: the core
//! checks the caller's access (PF-005) and takes the destination from
//! configuration the person consented to (an AI provider endpoint, a
//! schema URL they confirmed, an enabled toolchain source).

use std::collections::VecDeque;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Why a request is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Purpose {
    AiProvider,
    SchemaDownload,
    ToolchainDownload,
    /// A request the person sent from an `.http` file (Phase 3 034).
    HttpClient,
    /// Documentation the person asked to fetch (Phase 3 034).
    Documentation,
    /// A hosted Git service the person asked to read or comment on
    /// (Phase 3 037).
    Hosting,
}

impl Purpose {
    pub fn label(self) -> &'static str {
        match self {
            Purpose::AiProvider => "AI provider",
            Purpose::SchemaDownload => "schema download",
            Purpose::ToolchainDownload => "toolchain download",
            Purpose::HttpClient => "HTTP client",
            Purpose::Documentation => "documentation",
            Purpose::Hosting => "hosted Git service",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl Method {
    /// The method named `name` (case-insensitive). `CONNECT` and `TRACE`
    /// are not offered.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "PATCH" => Method::Patch,
            "DELETE" => Method::Delete,
            "HEAD" => Method::Head,
            "OPTIONS" => Method::Options,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
        }
    }
}

/// Response headers kept; later ones are dropped.
pub const MAX_RESPONSE_HEADERS: usize = 128;
/// Longest response header value kept, in bytes; longer ones are cut.
pub const MAX_HEADER_VALUE: usize = 8 * 1024;

/// Time limits of one request; `None` leaves that phase unlimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timeouts {
    pub connect: Option<Duration>,
    /// Until the response headers arrive.
    pub response: Option<Duration>,
    /// Between two reads of the body.
    pub per_read: Option<Duration>,
    /// For the whole body.
    pub body: Option<Duration>,
    /// For everything.
    pub global: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboundError {
    /// The policy refused the request (scheme, credentials, address).
    Refused(String),
    /// The host could not be reached (no network, name not found,
    /// connection refused).
    Offline(String),
    Timeout(String),
    Network(String),
}

impl std::fmt::Display for OutboundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Offline(why) | Self::Timeout(why) | Self::Network(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for OutboundError {}

/// Header names that carry credentials: dropped when a redirect leaves
/// the host.
const CREDENTIAL_HEADERS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "api-key",
    "cookie",
];

/// One request, before it is sent.
#[derive(Clone)]
pub struct Request {
    purpose: Purpose,
    caller: String,
    method: Method,
    url: String,
    loopback_http: bool,
    public_only: bool,
    headers: Vec<(String, String)>,
    timeouts: Timeouts,
    user_agent: Option<String>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Header values may be credentials: names only.
        f.debug_struct("Request")
            .field("purpose", &self.purpose)
            .field("caller", &self.caller)
            .field("method", &self.method)
            .field("host", &host_of(&self.url))
            .field(
                "headers",
                &self.headers.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl Request {
    pub fn new(purpose: Purpose, caller: &str, method: Method, url: &str) -> Self {
        Self {
            purpose,
            caller: caller.to_owned(),
            method,
            url: url.to_owned(),
            loopback_http: false,
            public_only: false,
            headers: Vec::new(),
            timeouts: Timeouts::default(),
            user_agent: None,
        }
    }

    pub fn get(purpose: Purpose, caller: &str, url: &str) -> Self {
        Self::new(purpose, caller, Method::Get, url)
    }

    pub fn post(purpose: Purpose, caller: &str, url: &str) -> Self {
        Self::new(purpose, caller, Method::Post, url)
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    pub fn timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    pub fn user_agent(mut self, agent: &str) -> Self {
        self.user_agent = Some(agent.to_owned());
        self
    }

    /// Allow plain HTTP when the host is a loopback address (a local
    /// server the person configured).
    pub fn loopback_http(mut self, allow: bool) -> Self {
        self.loopback_http = allow;
        self
    }

    /// Resolve the host first and refuse private, link-local and (unless
    /// the URL names a loopback host) loopback addresses.
    pub fn public_only(mut self, refuse_private: bool) -> Self {
        self.public_only = refuse_private;
        self
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// The request to follow a redirect to `location`: same purpose,
    /// caller, policy and limits; credential headers are dropped when the
    /// host changes.
    pub fn redirected(&self, location: &str) -> Self {
        let url = join(&self.url, location);
        let mut next = self.clone();
        if !host_of(&url).eq_ignore_ascii_case(host_of(&self.url)) {
            next.headers
                .retain(|(k, _)| !CREDENTIAL_HEADERS.contains(&k.to_ascii_lowercase().as_str()));
        }
        next.url = url;
        next
    }
}

/// A destination that passed the policy (without resolving names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub host: String,
    pub loopback: bool,
}

/// Check `url` against the scheme and credential policy.
pub fn check_destination(url: &str, loopback_http: bool) -> Result<Destination, OutboundError> {
    let refuse = |why: &str| Err(OutboundError::Refused(why.to_owned()));
    let Some((scheme, rest)) = url.split_once("://") else {
        return refuse("not an http(s) URL");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return refuse("URLs with credentials are not used");
    }
    let host = host_part(authority);
    if host.is_empty() {
        return refuse("no host");
    }
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    match scheme.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if loopback && loopback_http => {}
        "http" if loopback => return refuse("plain HTTP is not allowed for this request"),
        "http" => return refuse("plain HTTP is only used for a local (loopback) server"),
        _ => return refuse("only https:// is used"),
    }
    Ok(Destination {
        host: host.to_owned(),
        loopback,
    })
}

/// Whether `ip` is a private, link-local, unspecified, broadcast or
/// carrier-grade NAT address.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private(IpAddr::V4(v4)))
        }
    }
}

fn check_resolved(url: &str, destination: &Destination) -> Result<(), OutboundError> {
    if !destination.loopback
        && let Ok(ip) = destination.host.parse::<IpAddr>()
        && is_private(ip)
    {
        return Err(OutboundError::Refused(
            "private network addresses are not used".into(),
        ));
    }
    let rest = url.split_once("://").map_or("", |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let port = port_of(authority, url.starts_with("https"));
    let addresses: Vec<IpAddr> = (destination.host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| OutboundError::Offline(e.to_string()))?
        .map(|a| a.ip())
        .collect();
    if addresses.is_empty() {
        return Err(OutboundError::Offline(format!(
            "{} has no address",
            destination.host
        )));
    }
    for ip in addresses {
        if destination.loopback && !ip.is_loopback() {
            return Err(OutboundError::Refused(
                "a local name resolved to a remote address".into(),
            ));
        }
        if !destination.loopback && (ip.is_loopback() || is_private(ip)) {
            return Err(OutboundError::Refused(
                "the name resolves to a private or local address".into(),
            ));
        }
    }
    Ok(())
}

fn host_part(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    authority.split(':').next().unwrap_or("")
}

fn port_of(authority: &str, https: bool) -> u16 {
    let after = match authority.strip_prefix('[') {
        Some(rest) => rest.split_once("]:").map(|(_, p)| p),
        None => authority.split_once(':').map(|(_, p)| p),
    };
    after
        .and_then(|p| p.parse().ok())
        .unwrap_or(if https { 443 } else { 80 })
}

/// The host of a URL (empty when it has none). User information is not
/// part of it.
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    host_part(authority.rsplit('@').next().unwrap_or(authority))
}

/// Resolve a `Location` header against the request URL.
pub fn join(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let origin_end = base[scheme_end..]
        .find(['/', '?', '#'])
        .map_or(base.len(), |i| scheme_end + i);
    if location.starts_with("//") {
        return format!("{}{location}", &base[..scheme_end.saturating_sub(2)]);
    }
    if location.starts_with('/') {
        return format!("{}{location}", &base[..origin_end]);
    }
    let path_end = base[origin_end..]
        .find(['?', '#'])
        .map_or(base.len(), |i| origin_end + i);
    let dir_end = base[..path_end]
        .rfind('/')
        .filter(|&i| i >= origin_end)
        .unwrap_or(origin_end);
    format!("{}/{location}", &base[..dir_end])
}

/// A request that passed the policy, ready to send.
pub struct Call {
    agent: ureq::Agent,
    request: Request,
    host: String,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call")
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

/// Shuts a call's connection down from another thread (cancellation): a
/// blocked connect, header wait or body read returns at once.
#[derive(Clone)]
pub struct Canceller(ureq::Agent);

impl std::fmt::Debug for Canceller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Canceller")
    }
}

impl Canceller {
    pub fn cancel(&self) {
        self.0.clone().shutdown();
    }
}

/// Check `request` against the policy and build its client.
pub fn prepare(request: Request) -> Result<Call, OutboundError> {
    let destination = match check_destination(&request.url, request.loopback_http) {
        Ok(d) => d,
        Err(err) => {
            record(&request, host_of(&request.url), 0, 0, &err.to_string());
            return Err(err);
        }
    };
    if request.public_only
        && let Err(err) = check_resolved(&request.url, &destination)
    {
        record(&request, &destination.host, 0, 0, &err.to_string());
        return Err(err);
    }
    let t = request.timeouts;
    let mut config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .https_only(!(destination.loopback && request.loopback_http))
        .proxy(ureq::Proxy::try_from_env())
        .timeout_connect(t.connect)
        .timeout_recv_response(t.response)
        .timeout_per_call(None)
        .timeout_global(t.global);
    if let Some(per_read) = t.per_read {
        config = config.timeout_per_read(Some(per_read));
    }
    if let Some(body) = t.body {
        config = config.timeout_recv_body(Some(body));
    }
    if let Some(agent) = &request.user_agent {
        config = config.user_agent(agent);
    }
    Ok(Call {
        agent: config.build().new_agent(),
        host: destination.host,
        request,
    })
}

impl Call {
    pub fn canceller(&self) -> Canceller {
        Canceller(self.agent.clone())
    }

    /// Send the request (with `body` for POST, PUT, PATCH and, when
    /// given, DELETE) and return the response
    /// head; the body is read from [`Response::into_reader`].
    pub fn send(self, body: Option<&[u8]>) -> Result<Response, OutboundError> {
        let sent = body.map_or(0, |b| b.len() as u64);
        fn with<B>(
            mut call: ureq::RequestBuilder<B>,
            headers: &[(String, String)],
        ) -> ureq::RequestBuilder<B> {
            for (k, v) in headers {
                call = call.header(k, v);
            }
            call
        }
        let (agent, url, headers) = (&self.agent, &self.request.url, &self.request.headers);
        let payload = body.unwrap_or_default();
        let result = match self.request.method {
            Method::Get => with(agent.get(url), headers).call(),
            Method::Head => with(agent.head(url), headers).call(),
            Method::Options => with(agent.options(url), headers).call(),
            Method::Delete if body.is_some() => with(agent.delete(url), headers)
                .force_send_body()
                .send(payload),
            Method::Delete => with(agent.delete(url), headers).call(),
            Method::Post => with(agent.post(url), headers).send(payload),
            Method::Put => with(agent.put(url), headers).send(payload),
            Method::Patch => with(agent.patch(url), headers).send(payload),
        };
        let response = match result {
            Ok(response) => response,
            Err(err) => {
                let err = classify(&err);
                record(&self.request, &self.host, sent, 0, &err.to_string());
                return Err(err);
            }
        };
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let location = header("location");
        let content_length = header("content-length").and_then(|v| v.trim().parse().ok());
        let headers = response
            .headers()
            .iter()
            .take(MAX_RESPONSE_HEADERS)
            .map(|(name, value)| {
                let bytes = value.as_bytes();
                let value = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_HEADER_VALUE)]);
                (name.as_str().to_owned(), value.into_owned())
            })
            .collect();
        Ok(Response {
            status,
            location,
            content_length,
            headers,
            reader: BodyReader {
                inner: Box::new(response.into_body().into_reader()),
                received: 0,
                sent,
                entry: Some((self.request, self.host, format!("HTTP {status}"))),
            },
        })
    }
}

fn classify(e: &ureq::Error) -> OutboundError {
    use ureq::Error as E;
    let text = e.to_string();
    match e {
        E::HostNotFound | E::ConnectionFailed => OutboundError::Offline(text),
        E::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => OutboundError::Offline(text),
        E::Timeout(_) => OutboundError::Timeout(text),
        E::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::HostUnreachable
                    | std::io::ErrorKind::NotConnected
            ) =>
        {
            OutboundError::Offline(text)
        }
        E::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => OutboundError::Timeout(text),
        _ => OutboundError::Network(text),
    }
}

/// A response head and its body.
pub struct Response {
    status: u16,
    location: Option<String>,
    content_length: Option<u64>,
    headers: Vec<(String, String)>,
    reader: BodyReader,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_length", &self.content_length)
            .finish_non_exhaustive()
    }
}

impl Response {
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The `Location` header of a redirect.
    pub fn location(&self) -> Option<&str> {
        self.location.as_deref()
    }

    pub fn content_length(&self) -> Option<u64> {
        self.content_length
    }

    /// The response headers as received (names lower case), at most
    /// [`MAX_RESPONSE_HEADERS`], values cut at [`MAX_HEADER_VALUE`].
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn into_reader(self) -> BodyReader {
        self.reader
    }
}

/// The response body. Counts what it reads; the request is logged when
/// it is dropped.
pub struct BodyReader {
    inner: Box<dyn Read + Send>,
    received: u64,
    sent: u64,
    entry: Option<(Request, String, String)>,
}

impl std::fmt::Debug for BodyReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BodyReader")
            .field("received", &self.received)
            .finish_non_exhaustive()
    }
}

impl Read for BodyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.received += n as u64;
        Ok(n)
    }
}

impl Drop for BodyReader {
    fn drop(&mut self) {
        if let Some((request, host, outcome)) = self.entry.take() {
            record(&request, &host, self.sent, self.received, &outcome);
        }
    }
}

/// One request in the outbound log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub at: SystemTime,
    pub purpose: Purpose,
    pub caller: String,
    pub host: String,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    /// `HTTP <status>` or the error.
    pub outcome: String,
}

/// Entries the outbound log keeps (the oldest go first).
pub const MAX_LOG: usize = 256;

/// The kept entries and how many were recorded in all.
static LOG: Mutex<(VecDeque<LogEntry>, u64)> = Mutex::new((VecDeque::new(), 0));

fn record(request: &Request, host: &str, sent: u64, received: u64, outcome: &str) {
    let entry = LogEntry {
        at: SystemTime::now(),
        purpose: request.purpose,
        caller: request.caller.clone(),
        host: host.to_owned(),
        bytes_sent: sent,
        bytes_received: received,
        // Errors can echo a URL with credentials; the redaction module
        // masks user information.
        outcome: crate::redaction::redact_log_line(outcome),
    };
    let mut log = crate::lock(&LOG);
    if log.0.len() >= MAX_LOG {
        log.0.pop_front();
    }
    log.0.push_back(entry);
    log.1 += 1;
}

/// The requests of this process, oldest first.
pub fn log() -> Vec<LogEntry> {
    crate::lock(&LOG).0.iter().cloned().collect()
}

/// Entries after the first `seen` recorded, and the new count. Entries
/// that already left the log are skipped.
pub fn log_since(seen: u64) -> (Vec<LogEntry>, u64) {
    let log = crate::lock(&LOG);
    let first = log.1 - log.0.len() as u64;
    let skip = seen.saturating_sub(first) as usize;
    (log.0.iter().skip(skip).cloned().collect(), log.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_policy() {
        assert!(check_destination("https://example.com/x", false).is_ok());
        assert!(check_destination("http://127.0.0.1:8080/v1", true).is_ok());
        assert!(check_destination("http://localhost/v1", true).is_ok());
        for (url, loopback_http) in [
            ("http://127.0.0.1/", false),
            ("http://example.com/x", true),
            ("ftp://example.com/x", true),
            ("https://user:pw@example.com/x", false),
            ("https:///x", false),
            ("example.com", false),
        ] {
            assert!(
                matches!(
                    check_destination(url, loopback_http),
                    Err(OutboundError::Refused(_))
                ),
                "{url}"
            );
        }
    }

    #[test]
    fn redirects_resolve_and_drop_credentials_across_hosts() {
        let base = Request::get(
            Purpose::SchemaDownload,
            "test",
            "https://a.example/x/y.json?q=1",
        )
        .header("Authorization", "Bearer abc")
        .header("Accept", "application/json");
        let same = base.redirected("/z.json");
        assert_eq!(same.url(), "https://a.example/z.json");
        assert_eq!(same.headers.len(), 2);
        let relative = base.redirected("w.json");
        assert_eq!(relative.url(), "https://a.example/x/w.json");
        let other = base.redirected("https://b.example/z");
        assert_eq!(other.url(), "https://b.example/z");
        assert_eq!(
            other.headers,
            vec![("Accept".into(), "application/json".into())]
        );
        assert_eq!(
            base.redirected("//c.example/p").url(),
            "https://c.example/p"
        );
        assert!(!format!("{base:?}").contains("Bearer"));
    }

    #[test]
    fn hosts_never_include_user_information() {
        assert_eq!(host_of("https://bob:pw@h.example:8443/x"), "h.example");
        assert_eq!(host_of("https://[::1]:80/"), "::1");
    }

    #[test]
    fn private_addresses() {
        for ip in [
            "10.1.2.3",
            "192.168.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "fd00::1",
            "fe80::1",
        ] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        assert!(!is_private("93.184.216.34".parse().unwrap()));
    }
}
