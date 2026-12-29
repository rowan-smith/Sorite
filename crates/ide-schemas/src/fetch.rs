//! Explicit, bounded schema downloads.
//!
//! Called only when the user asks (the host confirms natively first).
//! Requests go through the one outbound client (`ide_process::outbound`).
//! Policy, shared with AI endpoints: HTTPS, or plain HTTP to a loopback
//! host; no credentials in URLs; private and link-local addresses refused
//! (the host name is resolved and checked before connecting); redirects
//! followed by hand (at most [`FetchLimits::max_redirects`]) and each
//! target re-checked; a GET without cookies or document content; bounded
//! size, time and number of referenced schemas; JSON only. Results go to
//! a cache folder, one file per URL, written atomically.

use std::io::{Read, Write as _};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ide_process::outbound;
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

/// Check a schema URL against the policy (without resolving names): the
/// outbound client's scheme and credential rules, loopback HTTP allowed,
/// private addresses refused.
pub fn check_url(url: &str) -> Result<CheckedUrl, FetchError> {
    let url = url.trim().split('#').next().unwrap_or("").to_owned();
    let destination =
        outbound::check_destination(&url, true).map_err(|e| FetchError::Refused(refusal(e)))?;
    if let Ok(ip) = destination.host.parse::<IpAddr>()
        && !destination.loopback
        && outbound::is_private(ip)
    {
        return Err(FetchError::Refused(
            "private network addresses are not used".into(),
        ));
    }
    Ok(CheckedUrl {
        url,
        loopback: destination.loopback,
    })
}

fn refusal(e: outbound::OutboundError) -> String {
    match e {
        outbound::OutboundError::Refused(why) => why,
        other => other.to_string(),
    }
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
        // On the disk before it has the name: a power cut never leaves an
        // empty schema.
        std::fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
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
    let current = check_url(url)?;
    let mut request =
        outbound::Request::get(outbound::Purpose::SchemaDownload, "schemas", &current.url)
            .loopback_http(true)
            .public_only(true)
            .header("Accept", "application/schema+json, application/json")
            .timeouts(outbound::Timeouts {
                global: Some(limits.timeout),
                ..outbound::Timeouts::default()
            });
    for _ in 0..=limits.max_redirects {
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        let response = outbound::prepare(request.clone())
            .and_then(|call| call.send(None))
            .map_err(|e| match e {
                outbound::OutboundError::Refused(why) => FetchError::Refused(why),
                other => FetchError::Network(other.to_string()),
            })?;
        let status = response.status();
        if (300..400).contains(&status) {
            let location = response
                .location()
                .ok_or(FetchError::Status(status))?
                .to_owned();
            let target = ide_languages::structured::schema::join_url(request.url(), &location);
            check_url(&target)?;
            request = request.redirected(&target);
            continue;
        }
        if status != 200 {
            return Err(FetchError::Status(status));
        }
        let mut body = Vec::new();
        response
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
        return Ok((request.url().to_owned(), value));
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
