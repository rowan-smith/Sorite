//! Explicit, bounded schema downloads.
//!
//! Called only when the user asks (the host confirms natively first).
//! Policy, shared with AI endpoints: HTTPS, or plain HTTP to a loopback
//! host; no credentials in URLs; private and link-local addresses refused
//! (the host name is resolved and checked before connecting); redirects
//! followed by hand (at most [`FetchLimits::max_redirects`]) and each
//! target re-checked; a GET without cookies or document content; bounded
//! size, time and number of referenced schemas; JSON only. Results go to
//! a cache folder, one file per URL, written atomically.

use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchLimits {
    pub max_bytes: usize,
    /// The schema and the schemas it references, together.
    pub max_documents: usize,
    pub max_redirects: usize,
    pub timeout: Duration,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self {
            max_bytes: 4 * 1024 * 1024,
            max_documents: 16,
            max_redirects: 3,
            timeout: Duration::from_secs(20),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Refused(String),
    Network(String),
    Status(u16),
    TooLarge(usize),
    NotJson(String),
    Cancelled,
}

impl std::error::Error for FetchError {}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Network(why) => write!(f, "could not download: {why}"),
            Self::Status(code) => write!(f, "the server answered HTTP {code}"),
            Self::TooLarge(max) => write!(f, "larger than {} KiB", max / 1024),
            Self::NotJson(why) => write!(f, "not a JSON schema: {why}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

/// A URL that passed the destination policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedUrl {
    pub url: String,
    pub loopback: bool,
}

/// Check a schema URL against the policy (without resolving names).
pub fn check_url(url: &str) -> Result<CheckedUrl, FetchError> {
    let refuse = |why: &str| Err(FetchError::Refused(why.to_owned()));
    let url = url.trim().split('#').next().unwrap_or("").to_owned();
    let Some((scheme, rest)) = url.split_once("://") else {
        return refuse("not an http(s) URL");
    };
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.contains('@') {
        return refuse("URLs with credentials are not used");
    }
    let host = host_of(authority);
    if host.is_empty() {
        return refuse("no host");
    }
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    match scheme.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if loopback => {}
        "http" => return refuse("plain HTTP is only used for a local (loopback) server"),
        _ => return refuse("only https:// is used"),
    }
    if let Ok(ip) = host.parse::<IpAddr>()
        && !loopback
        && is_private(ip)
    {
        return refuse("private network addresses are not used");
    }
    Ok(CheckedUrl { url, loopback })
}

fn host_of(authority: &str) -> &str {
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

fn is_private(ip: IpAddr) -> bool {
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

/// Resolve the host and refuse private destinations (loopback URLs are
/// allowed only when they are loopback all the way).
fn check_resolved(checked: &CheckedUrl) -> Result<(), FetchError> {
    let rest = checked.url.split_once("://").map_or("", |(_, r)| r);
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let host = host_of(authority);
    let port = port_of(authority, checked.url.starts_with("https"));
    let addresses: Vec<IpAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| FetchError::Network(e.to_string()))?
        .map(|a| a.ip())
        .collect();
    if addresses.is_empty() {
        return Err(FetchError::Network(format!("{host} has no address")));
    }
    for ip in addresses {
        if checked.loopback && !ip.is_loopback() {
            return Err(FetchError::Refused(
                "a local name resolved to a remote address".into(),
            ));
        }
        if !checked.loopback && (ip.is_loopback() || is_private(ip)) {
            return Err(FetchError::Refused(
                "the name resolves to a private or local address".into(),
            ));
        }
    }
    Ok(())
}

/// The cache file of a URL (a stable FNV-1a hash of the URL).
pub fn cache_path(cache: &Path, url: &str) -> PathBuf {
    let url = url.split('#').next().unwrap_or(url);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    cache.join(format!("{hash:016x}.json"))
}

/// A cached schema, if it was downloaded before.
pub fn cached(cache: &Path, url: &str, max_bytes: usize) -> Option<Value> {
    let path = cache_path(cache, url);
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() > max_bytes as u64 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Download `url` and the remote schemas it references into `cache`.
/// Returns the URLs stored. Bundled schemas are never downloaded.
pub fn download(
    url: &str,
    cache: &Path,
    limits: FetchLimits,
    cancel: &AtomicBool,
) -> Result<Vec<String>, FetchError> {
    std::fs::create_dir_all(cache)
        .map_err(|e| FetchError::Network(format!("cache folder: {e}")))?;
    let mut queue = vec![check_url(url)?.url];
    let mut done: Vec<String> = Vec::new();
    while let Some(next) = queue.pop() {
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        if done.contains(&next) || crate::bundled::find(&next).is_some() {
            continue;
        }
        if done.len() >= limits.max_documents {
            break;
        }
        let (final_url, value) = get_json(&next, limits, cancel)?;
        let base = value
            .get("$id")
            .and_then(Value::as_str)
            .map_or(final_url.clone(), str::to_owned);
        for r in external_refs(&value) {
            let absolute = ide_languages::structured::schema::join_url(&base, &r);
            if absolute.starts_with("http")
                && !absolute.contains("json-schema.org/")
                && check_url(&absolute).is_ok()
            {
                queue.push(absolute.split('#').next().unwrap_or("").to_owned());
            }
        }
        let bytes = serde_json::to_vec(&value).map_err(|e| FetchError::NotJson(e.to_string()))?;
        let path = cache_path(cache, &next);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, &bytes)
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| FetchError::Network(format!("cache: {e}")))?;
        done.push(next);
    }
    Ok(done)
}

/// One GET with manual, re-checked redirects.
fn get_json(
    url: &str,
    limits: FetchLimits,
    cancel: &AtomicBool,
) -> Result<(String, Value), FetchError> {
    let mut current = check_url(url)?;
    for _ in 0..=limits.max_redirects {
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        check_resolved(&current)?;
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .https_only(!current.loopback)
            .timeout_global(Some(limits.timeout))
            .build()
            .new_agent();
        let response = agent
            .get(&current.url)
            .header("Accept", "application/schema+json, application/json")
            .call()
            .map_err(|e| FetchError::Network(e.to_string()))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            let location = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(FetchError::Status(status))?;
            let target = ide_languages::structured::schema::join_url(&current.url, location);
            current = check_url(&target)?;
            continue;
        }
        if status != 200 {
            return Err(FetchError::Status(status));
        }
        let mut body = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(limits.max_bytes as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| FetchError::Network(e.to_string()))?;
        if body.len() > limits.max_bytes {
            return Err(FetchError::TooLarge(limits.max_bytes));
        }
        let value: Value =
            serde_json::from_slice(&body).map_err(|e| FetchError::NotJson(e.to_string()))?;
        if !value.is_object() && !value.is_boolean() {
            return Err(FetchError::NotJson("not an object".into()));
        }
        return Ok((current.url, value));
    }
    Err(FetchError::Refused("too many redirects".into()))
}

/// `$ref` values that point outside the document (bounded walk).
fn external_refs(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![value];
    let mut steps = 0;
    while let Some(v) = stack.pop() {
        steps += 1;
        if steps > 200_000 || out.len() > 64 {
            break;
        }
        match v {
            Value::Object(map) => {
                if let Some(Value::String(r)) = map.get("$ref")
                    && !r.starts_with('#')
                    && !out.contains(r)
                {
                    out.push(r.clone());
                }
                stack.extend(map.values());
            }
            Value::Array(list) => stack.extend(list),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn destination_policy() {
        assert!(check_url("https://json.schemastore.org/x.json").is_ok());
        assert!(check_url("http://127.0.0.1:8080/s.json").unwrap().loopback);
        assert!(check_url("http://localhost/s.json").is_ok());
        for bad in [
            "http://example.com/s.json",
            "ftp://example.com/s.json",
            "https://user:pw@example.com/s.json",
            "https://10.0.0.1/s.json",
            "https://192.168.1.2/s.json",
            "https://169.254.169.254/latest",
            "https://[fe80::1]/s.json",
            "https://[fd00::1]/s.json",
            "file:///etc/passwd",
            "s.json",
        ] {
            assert!(
                matches!(check_url(bad), Err(FetchError::Refused(_))),
                "{bad}"
            );
        }
        assert_eq!(
            check_url("https://h.test/a.json#/x").unwrap().url,
            "https://h.test/a.json"
        );
        assert_ne!(
            cache_path(Path::new("/c"), "https://a/x"),
            cache_path(Path::new("/c"), "https://a/y")
        );
        assert_eq!(
            cache_path(Path::new("/c"), "https://a/x#f"),
            cache_path(Path::new("/c"), "https://a/x")
        );
    }

    /// A local HTTP fixture serving canned answers by path.
    fn serve(
        routes: Vec<(&'static str, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            listener.set_nonblocking(false).unwrap();
            for _ in 0..routes.len() {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut header = String::new();
                while reader.read_line(&mut header).unwrap() > 2 {
                    seen.push(header.trim().to_owned());
                    header.clear();
                }
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                seen.push(format!("GET {path}"));
                let answer = routes
                    .iter()
                    .find(|(p, _)| *p == path)
                    .map(|(_, a)| a.clone())
                    .unwrap_or_else(|| {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into()
                    });
                stream.write_all(answer.as_bytes()).unwrap();
            }
            seen
        });
        (base, handle)
    }

    fn ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn downloads_follow_references_and_redirects_within_bounds() {
        let main = r#"{"properties": {"a": {"$ref": "b.json"}, "c": {"$ref": "https://json.schemastore.org/package.json"}}}"#;
        let (base, server) = serve(vec![
            (
                "/main.json",
                "HTTP/1.1 301 Moved\r\nLocation: /real/main.json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
            ),
            ("/real/main.json", ok(main)),
            ("/real/b.json", ok(r#"{"type": "integer"}"#)),
        ]);
        let cache = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let stored = download(
            &format!("{base}/main.json"),
            cache.path(),
            FetchLimits::default(),
            &cancel,
        )
        .unwrap();
        assert_eq!(
            stored,
            [format!("{base}/main.json"), format!("{base}/real/b.json")],
            "the bundled package schema is not downloaded"
        );
        let seen = server.join().unwrap();
        assert!(
            seen.iter()
                .all(|h| !h.to_ascii_lowercase().starts_with("cookie")),
            "{seen:?}"
        );
        assert!(cached(cache.path(), &format!("{base}/main.json"), 1 << 20).is_some());
        assert_eq!(
            cached(cache.path(), &format!("{base}/real/b.json"), 1 << 20),
            Some(serde_json::json!({"type": "integer"}))
        );
    }

    #[test]
    fn oversized_non_json_and_redirects_to_refused_places_fail() {
        let big = format!("{{\"a\": \"{}\"}}", "x".repeat(2000));
        let (base, server) = serve(vec![
            ("/big.json", ok(&big)),
            ("/html", ok("<html></html>")),
            ("/away", "HTTP/1.1 302 Found\r\nLocation: http://example.com/s.json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()),
        ]);
        let cache = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let limits = FetchLimits {
            max_bytes: 1000,
            ..FetchLimits::default()
        };
        assert_eq!(
            download(&format!("{base}/big.json"), cache.path(), limits, &cancel),
            Err(FetchError::TooLarge(1000))
        );
        assert!(matches!(
            download(&format!("{base}/html"), cache.path(), limits, &cancel),
            Err(FetchError::NotJson(_))
        ));
        assert!(matches!(
            download(&format!("{base}/away"), cache.path(), limits, &cancel),
            Err(FetchError::Refused(_))
        ));
        server.join().unwrap();
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(
            download(&format!("{base}/big.json"), cache.path(), limits, &cancel),
            Err(FetchError::Cancelled)
        );
        assert_eq!(
            std::fs::read_dir(cache.path()).unwrap().count(),
            0,
            "nothing cached"
        );
    }
}
