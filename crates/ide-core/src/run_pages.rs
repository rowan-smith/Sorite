//! The page a run configuration names (`browser`): opened in the person's
//! browser once the program they started listens (P4-037).
//!
//! Only a start by the person opens a page; an agent's never does. Sorite
//! reads nothing from the page: for an address on this computer it waits
//! until the port accepts a connection, and any other address is opened
//! as soon as the program started.
//!
//! Also what a page needs to be debugged in a browser: only an address of
//! this computer, and a throw-away profile ([`PageProfile`]).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::invalidations::Invalidation;
use crate::run_sessions::RunSessionId;
use crate::session::Ide;

/// Pages waited for at once.
const MAX_WAITS: usize = 8;
/// How long the program may take to listen.
const WAIT: Duration = Duration::from_secs(60);
const BETWEEN: Duration = Duration::from_millis(250);

/// Pages to open and what is waited for.
#[derive(Debug, Default)]
pub(crate) struct RunPages {
    waits: Vec<PageWait>,
    /// For the window to open.
    ready: Vec<String>,
}

#[derive(Debug)]
struct PageWait {
    session: RunSessionId,
    configuration: String,
    url: String,
    stop: Arc<AtomicBool>,
    /// Whether something listened, once known.
    answer: Arc<Mutex<Option<bool>>>,
}

impl Drop for PageWait {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The host and port of an `http` or `https` address, or why it is not
/// one a page can be opened at.
pub(crate) fn page_address(url: &str) -> Result<(String, u16), String> {
    let lower = url.to_ascii_lowercase();
    let (rest, default) = if lower.starts_with("http://") {
        (&url[7..], 80)
    } else if lower.starts_with("https://") {
        (&url[8..], 443)
    } else {
        return Err("the browser page must be an http or https address".into());
    };
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || url.len() > 2048 {
        return Err("the browser page is not a valid address".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains(['@', '\\']) {
        return Err("the browser page must not contain a user name or password".into());
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']').unwrap_or((v6, ""));
            (host, after.strip_prefix(':'))
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    let port = match port {
        None => default,
        Some(p) => p
            .parse()
            .ok()
            .filter(|p| *p != 0)
            .ok_or("the browser page's port is not a number from 1 to 65535")?,
    };
    if host.is_empty() {
        return Err("the browser page has no host".into());
    }
    Ok((host.to_owned(), port))
}

/// Where to look for a listening program: only on this computer.
fn on_this_computer(host: &str, port: u16) -> Vec<SocketAddr> {
    if host.eq_ignore_ascii_case("localhost") {
        return vec![
            (Ipv4Addr::LOCALHOST, port).into(),
            (Ipv6Addr::LOCALHOST, port).into(),
        ];
    }
    match host.parse::<IpAddr>() {
        Ok(ip) if ip.is_loopback() => vec![(ip, port).into()],
        _ => Vec::new(),
    }
}

/// Checks that `url` is a page of this computer: the only kind a browser
/// is debugged on.
pub(crate) fn local_page(url: &str) -> Result<(), String> {
    let (host, port) = page_address(url)?;
    if on_this_computer(&host, port).is_empty() {
        return Err(format!(
            "`{url}` is not on this computer: only pages of localhost, 127.0.0.1 or [::1] can be debugged"
        ));
    }
    Ok(())
}

/// The empty profile of a browser that is debugged: a private temporary
/// folder, deleted with everything the browser wrote once the session ends.
#[derive(Debug)]
pub(crate) struct PageProfile(PathBuf);

impl PageProfile {
    pub(crate) fn new() -> Result<Self, String> {
        crate::tool_runs::owner_only(tempfile::Builder::new().prefix("sorite-page-"))
            .tempdir()
            .map(|dir| Self(dir.keep()))
            .map_err(|e| format!("no folder for the browser's profile could be made: {e}"))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

/// How often and for how long a profile the browser still holds is tried.
const DELETES: u32 = 40;

impl Drop for PageProfile {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.0);
        let deleted = move || std::fs::remove_dir_all(&path).is_ok() || !path.exists();
        // A browser that is just ending still holds or writes files.
        let _ = std::thread::Builder::new()
            .name("page-profile".into())
            .spawn(move || {
                for _ in 0..DELETES {
                    if deleted() {
                        return;
                    }
                    std::thread::sleep(BETWEEN);
                }
                log::warn!("a debugged browser's temporary profile could not be deleted");
            });
    }
}

impl Ide {
    /// Component `configuration` of `session`, started by the person, has
    /// started and names the page `url`.
    pub(crate) fn page_wanted(&mut self, session: &RunSessionId, configuration: &str, url: &str) {
        let addresses = match page_address(url) {
            Ok((host, port)) => on_this_computer(&host, port),
            Err(_) => return,
        };
        if addresses.is_empty() {
            self.run_configs.pages.ready.push(url.to_owned());
            self.mark(Invalidation::RunConfigurations);
            return;
        }
        if self.run_configs.pages.waits.len() >= MAX_WAITS {
            self.page_notice(format!("{url} was not opened: too many pages are waiting."));
            return;
        }
        let wait = PageWait {
            session: session.clone(),
            configuration: configuration.to_owned(),
            url: url.to_owned(),
            stop: Arc::default(),
            answer: Arc::default(),
        };
        let (stop, answer) = (Arc::clone(&wait.stop), Arc::clone(&wait.answer));
        let waker = self.waker_handle();
        let spawned = std::thread::Builder::new()
            .name("run-page".into())
            .spawn(move || {
                let deadline = Instant::now() + WAIT;
                let found = loop {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    if addresses
                        .iter()
                        .any(|a| TcpStream::connect_timeout(a, BETWEEN).is_ok())
                    {
                        break true;
                    }
                    if Instant::now() >= deadline {
                        break false;
                    }
                    std::thread::sleep(BETWEEN);
                };
                *answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
                waker();
            });
        match spawned {
            Ok(_) => self.run_configs.pages.waits.push(wait),
            Err(e) => self.page_notice(format!("{url} was not opened: {e}")),
        }
    }

    /// Take the answers that came, and stop waiting for what ended.
    pub(crate) fn sync_run_pages(&mut self) {
        if self.run_configs.pages.waits.is_empty() {
            return;
        }
        let waits = std::mem::take(&mut self.run_configs.pages.waits);
        for wait in waits {
            let running = self.run_configs.sessions.iter().any(|s| {
                s.id == wait.session
                    && s.components
                        .iter()
                        .any(|c| c.configuration == wait.configuration && !c.state.is_finished())
            });
            let answer = *wait.answer.lock().unwrap_or_else(PoisonError::into_inner);
            match answer {
                _ if !running => {}
                None => self.run_configs.pages.waits.push(wait),
                Some(true) => {
                    self.run_configs.pages.ready.push(wait.url.clone());
                    self.mark(Invalidation::RunConfigurations);
                }
                Some(false) => self.page_notice(format!(
                    "{} was not opened: nothing listened there within {} s.",
                    wait.url,
                    WAIT.as_secs()
                )),
            }
        }
    }

    fn page_notice(&mut self, text: String) {
        use crate::notifications as n;
        self.notify(n::NotificationSpec::new(
            n::NotificationLevel::Warning,
            n::NotificationSource::Subsystem("run"),
            "The page was not opened".to_owned(),
            text,
        ));
    }

    /// Pages of programs the person started, to open in their browser now.
    pub fn take_run_pages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.run_configs.pages.ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_an_http_address_without_credentials() {
        assert_eq!(
            page_address("http://localhost:5000/a?b"),
            Ok(("localhost".into(), 5000))
        );
        assert_eq!(page_address("HTTPS://[::1]/"), Ok(("::1".into(), 443)));
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://",
            "http://me:pw@localhost/",
            "http://localhost:0/",
            "http://localhost:x/",
            "http://local host/",
        ] {
            assert!(page_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_this_computer_is_asked_whether_it_listens() {
        assert_eq!(on_this_computer("localhost", 80).len(), 2);
        assert_eq!(on_this_computer("127.0.0.1", 80).len(), 1);
        assert_eq!(on_this_computer("::1", 80).len(), 1);
        for host in ["example.com", "192.168.0.1", "0.0.0.0", "localhost.example"] {
            assert!(on_this_computer(host, 80).is_empty(), "{host}");
        }
    }
}
