//! Node.js and browser debug launch plans: how a program is started
//! paused with the inspector listening on loopback, how a browser is
//! started with its debugging port on loopback for a development server,
//! and how the address they print is read. A debug adapter speaking the
//! Debug Adapter Protocol (for example `js-debug`) attaches to these
//! endpoints; wiring the adapter into the shared debugger is Phase 3 task
//! 019. Never listens on another interface; never attaches to a remote
//! address.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProviderError};

use crate::providers::is_typescript;

/// Paused at the first line, inspector on an ephemeral loopback port.
pub const INSPECT_FLAG: &str = "--inspect-brk=127.0.0.1:0";

/// A Node program to debug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeLaunch {
    /// The `node` program (the project's selected or resolved one).
    pub node: PathBuf,
    /// The entry file.
    pub entry: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl NodeLaunch {
    /// The command: inspector paused on loopback, source maps on (stack
    /// traces show the source a person wrote), TypeScript entries with
    /// Node's type stripping.
    pub fn invocation(&self) -> Result<Invocation, ProviderError> {
        if !self.entry.is_absolute() || !self.entry.is_file() {
            return Err(ProviderError::Invalid(format!(
                "{} is not a file to run",
                self.entry.display()
            )));
        }
        let mut args = vec![INSPECT_FLAG.to_owned(), "--enable-source-maps".to_owned()];
        if self
            .entry
            .file_name()
            .is_some_and(|n| is_typescript(&n.to_string_lossy()))
        {
            args.push("--experimental-strip-types".into());
        }
        args.push(self.entry.to_string_lossy().into_owned());
        args.extend(self.args.iter().cloned());
        Ok(Invocation {
            program: self.node.clone(),
            args,
            cwd: self.cwd.clone(),
            env: BTreeMap::new(),
        })
    }
}

/// The WebSocket address of `Debugger listening on ws://…` (Node) or
/// `DevTools listening on ws://…` (Chromium), when it is on loopback.
pub fn listening_url(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("Debugger listening on ")
        .or_else(|| line.strip_prefix("DevTools listening on "))?;
    let url = rest.trim();
    loopback_ws(url).then(|| url.to_owned())
}

/// Whether `url` is a `ws://` address on the loopback interface.
pub fn loopback_ws(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("ws://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.parse::<u16>().is_ok() => h,
        _ => return false,
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// The port of a loopback `ws://` address.
pub fn port(url: &str) -> Option<u16> {
    let host = url.strip_prefix("ws://")?.split('/').next()?;
    host.rsplit_once(':')?.1.parse().ok()
}

/// Attaching to a running inspector: only on loopback.
pub fn attach(url: &str) -> Result<String, ProviderError> {
    if loopback_ws(url) {
        Ok(url.to_owned())
    } else {
        Err(ProviderError::Invalid(format!(
            "`{url}` is not an inspector on this computer's loopback interface; attaching elsewhere is not supported"
        )))
    }
}

/// A browser opened on a development server, with its debugging port on
/// loopback and a throw-away profile (never the person's own profile).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserLaunch {
    /// A Chromium-based browser program.
    pub browser: PathBuf,
    /// The development server's page, on loopback.
    pub url: String,
    /// The temporary profile folder.
    pub profile: PathBuf,
}

impl BrowserLaunch {
    pub fn invocation(&self) -> Result<Invocation, ProviderError> {
        if !loopback_http(&self.url) {
            return Err(ProviderError::Invalid(format!(
                "`{}` is not a development server on this computer",
                self.url
            )));
        }
        Ok(Invocation {
            program: self.browser.clone(),
            args: vec![
                "--remote-debugging-address=127.0.0.1".into(),
                "--remote-debugging-port=0".into(),
                format!("--user-data-dir={}", self.profile.display()),
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
                self.url.clone(),
            ],
            cwd: self.profile.clone(),
            env: BTreeMap::new(),
        })
    }
}

/// Whether `url` is an `http(s)://` page on loopback.
pub fn loopback_http(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.parse::<u16>().is_ok() => h,
        _ => host,
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Where a development server says it serves (`Local: http://…` from
/// Vite, `- Local: http://…` from Next.js, `http://localhost:4200/` from
/// Angular), when on loopback. Colour codes are ignored.
pub fn dev_server_url(line: &str) -> Option<String> {
    let plain = strip_ansi(line);
    let start = plain.find("http://").or_else(|| plain.find("https://"))?;
    let url: String = plain[start..]
        .chars()
        .take_while(|c| !c.is_whitespace())
        .collect();
    let url = url.trim_end_matches([',', ')']).to_owned();
    loopback_http(&url).then_some(url)
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// A generated file's original sources, for setting breakpoints where a
/// person wrote them (the adapter maps them while debugging).
pub fn original_sources(generated: &Path) -> Vec<PathBuf> {
    match crate::sourcemap::for_generated(generated) {
        Some(Ok(map)) => map.sources,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_listens_paused_on_loopback_with_source_maps() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("main.ts");
        std::fs::write(&entry, "console.log(1)\n").unwrap();
        let launch = NodeLaunch {
            node: "node".into(),
            entry: entry.clone(),
            args: vec!["--port".into(), "1".into()],
            cwd: dir.path().into(),
        };
        let inv = launch.invocation().unwrap();
        assert_eq!(inv.args[0], INSPECT_FLAG);
        assert!(inv.args.contains(&"--enable-source-maps".to_owned()));
        assert!(inv.args.contains(&"--experimental-strip-types".to_owned()));
        assert_eq!(inv.args[inv.args.len() - 3], entry.to_string_lossy());
        let missing = NodeLaunch {
            entry: dir.path().join("gone.js"),
            ..launch
        };
        assert!(missing.invocation().is_err());
    }

    #[test]
    fn only_loopback_endpoints_are_used() {
        let line =
            "Debugger listening on ws://127.0.0.1:40123/3f1c0e2e-aaaa-bbbb-cccc-000000000000";
        let url = listening_url(line).unwrap();
        assert_eq!(port(&url), Some(40123));
        assert!(
            listening_url("DevTools listening on ws://127.0.0.1:9222/devtools/browser/x").is_some()
        );
        assert!(listening_url("Debugger listening on ws://10.0.0.5:9229/x").is_none());
        assert!(attach("ws://192.168.1.2:9229/x").is_err());
        assert!(attach("ws://localhost:9229/x").is_ok());
        assert!(attach("ws://localhost.evil.com:9229/x").is_err());
    }

    #[test]
    fn browser_opens_a_loopback_dev_server_with_its_own_profile() {
        let dir = tempfile::tempdir().unwrap();
        let launch = BrowserLaunch {
            browser: "chromium".into(),
            url: "http://localhost:5173/".into(),
            profile: dir.path().into(),
        };
        let inv = launch.invocation().unwrap();
        assert!(
            inv.args
                .contains(&"--remote-debugging-address=127.0.0.1".to_owned())
        );
        assert!(inv.args.iter().any(|a| a.starts_with("--user-data-dir=")));
        let remote = BrowserLaunch {
            url: "https://example.com".into(),
            ..launch
        };
        assert!(remote.invocation().is_err());
    }

    #[test]
    fn dev_server_addresses_are_read_from_their_banners() {
        assert_eq!(
            dev_server_url("  \u{1b}[32m➜\u{1b}[39m  \u{1b}[1mLocal\u{1b}[22m:   \u{1b}[36mhttp://localhost:\u{1b}[1m5173\u{1b}[22m/\u{1b}[39m").as_deref(),
            Some("http://localhost:5173/")
        );
        assert_eq!(
            dev_server_url("   - Local:        http://localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            dev_server_url("  ➜  Network: http://192.168.0.4:5173/"),
            None
        );
    }
}
