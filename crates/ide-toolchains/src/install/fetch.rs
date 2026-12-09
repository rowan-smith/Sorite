//! Downloads: streamed to a content-addressed cache with resume, at most
//! [`MAX_TRANSFERS`] at once, HTTPS on the catalogue source's host only
//! (redirects followed by hand and re-checked; no other host, no
//! credentials, no cookies), cancellable, with stall detection, and
//! verified against the pinned SHA-256 before use.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::catalogue::host_of;
use super::store::{Layout, sync_dir};

/// Transfers running at once, across all installs of this process.
pub const MAX_TRANSFERS: usize = 2;
const MAX_REDIRECTS: usize = 4;
const CHUNK: usize = 64 * 1024;
/// Chunks buffered between the network reader and the file (bounded
/// memory: 8 × 64 KiB).
const QUEUE: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The host could not be reached (no network, name not found).
    Offline(String),
    Network(String),
    Refused(String),
    Status(u16),
    /// The download's SHA-256 is not the catalogue's; it was deleted.
    Mismatch {
        expected: String,
        actual: String,
    },
    /// The vendor's published checksums disagree with the catalogue.
    ChecksumList(String),
    /// No data arrived for the stall timeout; the partial download is
    /// kept and resumes next time.
    Stalled,
    Cancelled,
    Io(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline(why) => write!(f, "offline: {why}"),
            Self::Network(why) => write!(f, "download failed: {why}"),
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Status(code) => write!(f, "the server answered HTTP {code}"),
            Self::Mismatch { expected, actual } => write!(
                f,
                "verification failed: SHA-256 {actual} is not the expected {expected}; the download was deleted"
            ),
            Self::ChecksumList(why) => write!(f, "verification failed: {why}"),
            Self::Stalled => f.write_str("the download stalled; it resumes next time"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Io(why) => write!(f, "could not write the download: {why}"),
        }
    }
}

fn io_err(e: io::Error) -> FetchError {
    FetchError::Io(e.to_string())
}

/// One GET, redirects not followed.
pub enum Response {
    Redirect(String),
    Body {
        status: u16,
        /// Remaining bytes, when the server said.
        length: Option<u64>,
        body: Box<dyn Read + Send>,
    },
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Redirect(to) => f.debug_tuple("Redirect").field(to).finish(),
            Self::Body { status, length, .. } => f
                .debug_struct("Body")
                .field("status", status)
                .field("length", length)
                .finish_non_exhaustive(),
        }
    }
}

/// The network, behind a trait so tests use a local fixture.
pub trait Fetcher: Send + Sync {
    /// GET `url` (always `https://`) from byte `from`.
    fn get(&self, url: &str, from: u64) -> Result<Response, FetchError>;
}

/// The real fetcher: `ureq`, HTTPS only, the system proxy settings, no
/// cookies, no credentials, no automatic redirects.
#[derive(Debug, Default)]
pub struct UreqFetcher {
    /// Tests only: serve a host from a plain-HTTP loopback address.
    test_origins: Vec<(String, String)>,
}

impl UreqFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tests: requests for `https://<host>/…` go to `http://127.0.0.1:<port>/…`.
    #[doc(hidden)]
    pub fn with_loopback_origin(mut self, host: &str, port: u16) -> Self {
        self.test_origins
            .push((host.to_owned(), format!("http://127.0.0.1:{port}")));
        self
    }
}

impl Fetcher for UreqFetcher {
    fn get(&self, url: &str, from: u64) -> Result<Response, FetchError> {
        let host = host_of(url).ok_or_else(|| FetchError::Refused(format!("{url}: not https")))?;
        let (real, loopback) = match self.test_origins.iter().find(|(h, _)| h == host) {
            Some((_, base)) => (
                format!("{base}{}", &url["https://".len() + host.len()..]),
                true,
            ),
            None => (url.to_owned(), false),
        };
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .https_only(!loopback)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_recv_body(Some(Duration::from_secs(4 * 3600)))
            .user_agent("Sorite toolchain installer")
            .build()
            .new_agent();
        let mut request = agent.get(&real);
        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }
        let response = request.call().map_err(classify)?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) && status != 304 {
            let location = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(FetchError::Status(status))?;
            let mut target = join(url, location);
            // A test origin's absolute redirect back to itself.
            if let Some((h, base)) = self
                .test_origins
                .iter()
                .find(|(_, b)| target.starts_with(b.as_str()))
            {
                target = format!("https://{h}{}", &target[base.len()..]);
            }
            return Ok(Response::Redirect(target));
        }
        let length = response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok());
        Ok(Response::Body {
            status,
            length,
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

fn classify(e: ureq::Error) -> FetchError {
    use ureq::Error as E;
    match &e {
        E::HostNotFound | E::ConnectionFailed => FetchError::Offline(e.to_string()),
        E::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => {
            FetchError::Offline(e.to_string())
        }
        E::Io(io)
            if matches!(
                io.kind(),
                io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::NetworkUnreachable
                    | io::ErrorKind::HostUnreachable
                    | io::ErrorKind::NotConnected
            ) =>
        {
            FetchError::Offline(e.to_string())
        }
        _ => FetchError::Network(e.to_string()),
    }
}

/// Resolve a `Location` against the request URL.
fn join(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let origin_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |i| scheme_end + i);
    if location.starts_with("//") {
        return format!("{}{location}", &base[..scheme_end - 2]);
    }
    if location.starts_with('/') {
        return format!("{}{location}", &base[..origin_end]);
    }
    let dir_end = base
        .rfind('/')
        .filter(|&i| i >= origin_end)
        .unwrap_or(origin_end);
    format!("{}/{location}", &base[..dir_end])
}

/// The transfer slots.
static SLOTS: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

struct Slot;

impl Slot {
    fn take(cancel: &AtomicBool) -> Result<Slot, FetchError> {
        let mut used = SLOTS.lock().unwrap_or_else(|p| p.into_inner());
        while *used >= MAX_TRANSFERS {
            if cancel.load(Ordering::Relaxed) {
                return Err(FetchError::Cancelled);
            }
            used = FREED
                .wait_timeout(used, Duration::from_millis(100))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        *used += 1;
        Ok(Slot)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut used = SLOTS.lock().unwrap_or_else(|p| p.into_inner());
        *used -= 1;
        FREED.notify_one();
    }
}

/// Transfers running now (tests check the bound).
pub fn transfers_running() -> usize {
    *SLOTS.lock().unwrap_or_else(|p| p.into_inner())
}

/// What one download asks for.
#[derive(Debug, Clone)]
pub struct Want<'a> {
    pub url: &'a str,
    /// The only host the download (and its redirects) may come from.
    pub host: &'a str,
    pub sha256: &'a str,
    /// The vendor's SHA-512, checked as well when given.
    pub sha512: Option<&'a str>,
    pub size: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub bytes: u64,
    pub total: u64,
}

/// Status, remaining length and body of an opened download.
type Opened = (u16, Option<u64>, Box<dyn Read + Send>);

/// Open `url`, following redirects on `host` only.
fn open(fetcher: &dyn Fetcher, host: &str, url: &str, from: u64) -> Result<Opened, FetchError> {
    let mut current = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        match host_of(&current) {
            Some(h) if h.eq_ignore_ascii_case(host) => {}
            _ => {
                return Err(FetchError::Refused(format!(
                    "{current} is not https on {host}"
                )));
            }
        }
        match fetcher.get(&current, from)? {
            Response::Redirect(to) => current = to,
            Response::Body {
                status,
                length,
                body,
            } => return Ok((status, length, body)),
        }
    }
    Err(FetchError::Refused("too many redirects".into()))
}

/// Download into the cache (resuming a partial download), verify, and
/// return the cached file.
pub fn download(
    fetcher: &dyn Fetcher,
    layout: &Layout,
    want: &Want<'_>,
    cancel: &AtomicBool,
    stall: Duration,
    progress: &dyn Fn(Progress),
) -> Result<PathBuf, FetchError> {
    fs::create_dir_all(&layout.cache).map_err(io_err)?;
    let done = layout.cached(want.sha256);
    if done.is_file() {
        if verify_file(&done, want, cancel).is_ok() {
            return Ok(done);
        }
        let _ = fs::remove_file(&done);
    }
    let part = layout.partial(want.sha256);
    let mut offset = fs::metadata(&part).map_or(0, |m| m.len());
    if offset > want.size {
        let _ = fs::remove_file(&part);
        offset = 0;
    }
    if offset < want.size {
        let _slot = Slot::take(cancel)?;
        let (status, length, body) = open(fetcher, want.host, want.url, offset)?;
        let mut file = match (status, offset) {
            (206, o) if o > 0 => OpenOptions::new()
                .append(true)
                .open(&part)
                .map_err(io_err)?,
            (200, _) => {
                offset = 0;
                File::create(&part).map_err(io_err)?
            }
            (s, _) if s == 416 => {
                let _ = fs::remove_file(&part);
                return Err(FetchError::Status(s));
            }
            (s, _) => return Err(FetchError::Status(s)),
        };
        if let Some(len) = length
            && offset + len != want.size
        {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err(FetchError::Refused(format!(
                "the server offers {} bytes, the catalogue says {}",
                offset + len,
                want.size
            )));
        }
        let got = stream(body, &mut file, offset, want.size, cancel, stall, progress);
        file.sync_all().map_err(io_err)?;
        drop(file);
        match got {
            Ok(total) if total < want.size => {
                return Err(FetchError::Network(format!(
                    "the transfer ended at {total} of {} bytes; it resumes next time",
                    want.size
                )));
            }
            Ok(_) => {}
            Err(e @ FetchError::Refused(_)) => {
                let _ = fs::remove_file(&part);
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    }
    progress(Progress {
        bytes: want.size,
        total: want.size,
    });
    if let Err(e) = verify_file(&part, want, cancel) {
        if !matches!(e, FetchError::Cancelled) {
            let _ = fs::remove_file(&part);
        }
        return Err(e);
    }
    fs::rename(&part, &done).map_err(io_err)?;
    sync_dir(&layout.cache);
    Ok(done)
}

/// Copy the body to `file` through a bounded queue, so cancellation and
/// stalls are noticed while the network read blocks.
fn stream(
    mut body: Box<dyn Read + Send>,
    file: &mut File,
    offset: u64,
    size: u64,
    cancel: &AtomicBool,
    stall: Duration,
    progress: &dyn Fn(Progress),
) -> Result<u64, FetchError> {
    let (tx, rx) = mpsc::sync_channel::<io::Result<Vec<u8>>>(QUEUE);
    let reader = std::thread::Builder::new()
        .name("toolchain-download".into())
        .spawn(move || {
            loop {
                let mut buf = vec![0u8; CHUNK];
                match body.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.truncate(n);
                        if tx.send(Ok(buf)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                }
            }
        })
        .map_err(io_err)?;
    let mut total = offset;
    let mut last = Instant::now();
    let mut reported = Instant::now();
    let result = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err(FetchError::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(chunk)) => {
                total += chunk.len() as u64;
                if total > size {
                    break Err(FetchError::Refused(
                        "the server sent more than the catalogue's size".into(),
                    ));
                }
                if let Err(e) = file.write_all(&chunk) {
                    break Err(io_err(e));
                }
                last = Instant::now();
                if reported.elapsed() >= Duration::from_millis(100) {
                    reported = Instant::now();
                    progress(Progress {
                        bytes: total,
                        total: size,
                    });
                }
            }
            Ok(Err(e)) => break Err(FetchError::Network(e.to_string())),
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(total),
            Err(mpsc::RecvTimeoutError::Timeout) if last.elapsed() >= stall => {
                break Err(FetchError::Stalled);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    // The reader ends on its next chunk (the receiver is gone) or at the
    // body deadline; it is not joined so cancellation is immediate.
    drop(rx);
    if result.is_ok() {
        let _ = reader.join();
    }
    result
}

/// Fetch a small text (the vendor's checksum list), at most `max` bytes.
pub fn fetch_text(
    fetcher: &dyn Fetcher,
    host: &str,
    url: &str,
    max: u64,
) -> Result<String, FetchError> {
    let (status, _, body) = open(fetcher, host, url, 0)?;
    if status != 200 {
        return Err(FetchError::Status(status));
    }
    let mut text = String::new();
    body.take(max + 1)
        .read_to_string(&mut text)
        .map_err(|e| FetchError::Network(e.to_string()))?;
    if text.len() as u64 > max {
        return Err(FetchError::Refused("the checksum list is too large".into()));
    }
    Ok(text)
}

fn verify_file(path: &Path, want: &Want<'_>, cancel: &AtomicBool) -> Result<(), FetchError> {
    let (sha256, sha512) = digests(path, want.sha512.is_some(), cancel)?;
    if sha256 != want.sha256 {
        return Err(FetchError::Mismatch {
            expected: want.sha256.to_owned(),
            actual: sha256,
        });
    }
    if let (Some(expected), Some(actual)) = (want.sha512, sha512)
        && !expected.eq_ignore_ascii_case(&actual)
    {
        return Err(FetchError::Mismatch {
            expected: expected.to_owned(),
            actual,
        });
    }
    Ok(())
}

pub fn sha256_of(path: &Path, cancel: &AtomicBool) -> Result<String, FetchError> {
    Ok(digests(path, false, cancel)?.0)
}

/// SHA-256 and, when asked, SHA-512 in one pass.
fn digests(
    path: &Path,
    with_512: bool,
    cancel: &AtomicBool,
) -> Result<(String, Option<String>), FetchError> {
    let mut file = File::open(path).map_err(io_err)?;
    let mut hash = Sha256::new();
    let mut hash512 = with_512.then(sha2::Sha512::new);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(FetchError::Cancelled);
        }
        let n = file.read(&mut buf).map_err(io_err)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        if let Some(h) = &mut hash512 {
            h.update(&buf[..n]);
        }
    }
    Ok((
        format!("{:x}", hash.finalize()),
        hash512.map(|h| format!("{:x}", h.finalize())),
    ))
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn locations_join() {
        assert_eq!(join("https://a.b/x/y.tgz", "/z"), "https://a.b/z");
        assert_eq!(join("https://a.b/x/y.tgz", "z.tgz"), "https://a.b/x/z.tgz");
        assert_eq!(join("https://a.b/x", "//c.d/e"), "https://c.d/e");
        assert_eq!(join("https://a.b/x", "https://c.d/e"), "https://c.d/e");
    }
}
