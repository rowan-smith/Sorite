//! Matching a remote's address to a service instance. Only the text of
//! the address is read: nothing is resolved or contacted, and user
//! information in an address is dropped, never kept or shown.

use crate::model::{HostedRepo, Instance};

/// A remote address taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAddress {
    /// Lower case; with `:port` for an `http(s)` address on a port that
    /// is not the scheme's default.
    pub host: String,
    /// Path segments, without a trailing `.git`.
    pub path: Vec<String>,
    /// An SSH address (its port says nothing about the web address).
    pub ssh: bool,
}

/// Longest address read.
const MAX_ADDRESS: usize = 2048;
/// Most path segments (GitLab allows deep group nesting).
const MAX_SEGMENTS: usize = 24;

/// Read `https://host/owner/name.git`, `ssh://git@host:22/owner/name`,
/// `git@host:owner/name.git` and `git://host/owner/name`. Anything else
/// (a local path, a `file://` address, an unusual segment) is `None`.
pub fn parse(address: &str) -> Option<RemoteAddress> {
    let address = address.trim();
    if address.is_empty() || address.len() > MAX_ADDRESS || address.contains(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
        None => (None, address),
    };
    let (authority, path, ssh) = match scheme.as_deref() {
        Some("https" | "http" | "git") => {
            let (authority, path) = rest.split_once('/')?;
            (authority, path, false)
        }
        Some("ssh" | "git+ssh" | "ssh+git") => {
            let (authority, path) = rest.split_once('/')?;
            (authority, path, true)
        }
        Some(_) => return None,
        None => {
            // scp-like: [user@]host:path, where the host has no slash.
            let (authority, path) = rest.split_once(':')?;
            if authority.contains('/') || authority.is_empty() || path.starts_with('/') {
                return None;
            }
            (authority, path, true)
        }
    };
    let host_port = authority.rsplit('@').next()?.to_ascii_lowercase();
    if host_port.is_empty() || host_port.contains(['[', ']']) {
        return None;
    }
    let host = match (scheme.as_deref(), host_port.rsplit_once(':')) {
        (_, Some((host, port))) if ssh || port == default_port(scheme.as_deref()) => {
            host.to_owned()
        }
        _ => host_port,
    };
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b))
    {
        return None;
    }
    let path = path.split(['?', '#']).next()?.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let segments: Vec<String> = path.split('/').map(str::to_owned).collect();
    if segments.len() < 2 || segments.len() > MAX_SEGMENTS || !segments.iter().all(|s| segment(s)) {
        return None;
    }
    Some(RemoteAddress {
        host,
        path: segments,
        ssh,
    })
}

fn default_port(scheme: Option<&str>) -> &'static str {
    match scheme {
        Some("http") => "80",
        Some("git") => "9418",
        _ => "443",
    }
}

/// A path segment both services accept: letters, digits, `-`, `_`, `.`,
/// not starting with `.` (no `.` or `..`).
pub fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// The repository `address` names on one of `instances`, if any: the
/// instance whose web host is the address's host. An SSH address matches
/// by host name alone.
pub fn match_instance(address: &str, instances: &[Instance]) -> Option<HostedRepo> {
    let remote = parse(address)?;
    let instance = instances.iter().find(|i| {
        let host = i.host();
        if remote.ssh {
            host.split(':').next() == Some(remote.host.as_str())
        } else {
            host == remote.host
        }
    })?;
    Some(HostedRepo {
        instance: instance.clone(),
        path: remote.path.join("/"),
    })
}

/// `address` with any user information removed, for showing.
pub fn shown(address: &str) -> String {
    match address.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            if path.is_empty() {
                format!("{scheme}://{host}")
            } else {
                format!("{scheme}://{host}/{path}")
            }
        }
        None => address.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instances() -> Vec<Instance> {
        vec![
            Instance::new("github", "https://github.com", "https://api.github.com"),
            Instance::new("gitlab", "https://gitlab.com", "https://gitlab.com/api/v4"),
            Instance::new(
                "gitlab",
                "https://git.example.org:8443",
                "https://git.example.org:8443/api/v4",
            ),
        ]
    }

    #[test]
    fn the_usual_address_forms_match_their_instance() {
        for address in [
            "https://github.com/octo/hello.git",
            "https://user:secret@github.com/octo/hello",
            "git@github.com:octo/hello.git",
            "ssh://git@github.com:22/octo/hello.git",
            "https://GitHub.com/octo/hello/",
        ] {
            let repo = match_instance(address, &instances()).unwrap_or_else(|| panic!("{address}"));
            assert_eq!(repo.instance.provider, "github", "{address}");
            assert_eq!(repo.path, "octo/hello", "{address}");
        }
        let repo = match_instance("git@gitlab.com:group/sub/proj.git", &instances()).unwrap();
        assert_eq!(
            (repo.instance.provider.as_str(), repo.path.as_str()),
            ("gitlab", "group/sub/proj")
        );
        // A configured instance on its own port.
        let repo = match_instance("https://git.example.org:8443/a/b.git", &instances()).unwrap();
        assert_eq!(repo.instance.web, "https://git.example.org:8443");
        let repo = match_instance("git@git.example.org:a/b.git", &instances()).unwrap();
        assert_eq!(repo.instance.web, "https://git.example.org:8443");
    }

    #[test]
    fn other_addresses_match_nothing() {
        for address in [
            "/home/me/repo",
            "file:///home/me/repo",
            "../repo",
            "https://example.com/a/b",
            "https://github.com/onlyone",
            "https://github.com/../etc/passwd",
            "https://github.com/a/.hidden",
            "https://github.com/a/b c",
            "C:\\repos\\x",
            "https://[::1]/a/b",
            "https://github.com:444/a/b",
        ] {
            assert_eq!(match_instance(address, &instances()), None, "{address}");
        }
    }

    #[test]
    fn user_information_is_never_shown() {
        assert_eq!(
            shown("https://user:token@github.com/a/b.git"),
            "https://github.com/a/b.git"
        );
        assert_eq!(shown("git@github.com:a/b.git"), "git@github.com:a/b.git");
    }
}
