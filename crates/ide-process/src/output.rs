//! Bounded output handling and environment filtering.

use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::sync::{Mutex, PoisonError, RwLock};

use crate::EnvPolicy;

/// Variables passed on under [`EnvPolicy::Minimal`] (compared without case
/// on Windows).
const ALLOWED: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TMPDIR",
    "TMP",
    "TEMP",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    // Windows system variables many tools need to start at all.
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "USERPROFILE",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];

/// Prefixes passed on under the minimal policy for every process (locale).
/// Ecosystem variables (`CARGO_`, `DOTNET_`, `JAVA_HOME`, `VIRTUAL_ENV`...)
/// are not known here: the launching provider declares them in
/// [`crate::ProcessSpec::inherit_prefixes`] (PF-011, audit R-19).
const ALLOWED_PREFIXES: &[&str] = &["LC_"];

/// Name fragments that mark a variable as a likely secret; never passed on
/// unless set explicitly in the spec.
const SECRET_MARKERS: &[&str] = &[
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
    "CREDENTIAL",
    "AUTH",
    "SESSION",
    "COOKIE",
];

/// Named like secrets, but they only say where the person's desktop is: the
/// X server's cookie file, the message bus and the kind of session. A
/// program with a window cannot open one without them. They pass under
/// [`EnvPolicy::InheritWithoutSecrets`] only.
const DESKTOP: &[&str] = &[
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "DESKTOP_SESSION",
    "GDMSESSION",
    "XDG_SESSION_CLASS",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_ID",
    "XDG_SESSION_TYPE",
];

/// Variables the person's settings say hold a secret, whatever they are
/// called ([`crate::withhold_variables`]).
static WITHHELD: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

/// More names than settings could sensibly have.
const MAX_WITHHELD: usize = 256;

pub(crate) fn withhold(names: impl IntoIterator<Item = String>) {
    let mut held = WITHHELD.write().unwrap_or_else(PoisonError::into_inner);
    for name in names {
        if held.len() < MAX_WITHHELD {
            held.insert(name.to_ascii_uppercase());
        }
    }
}

fn looks_secret(name: &str) -> bool {
    let held = WITHHELD.read().unwrap_or_else(PoisonError::into_inner);
    if held.contains(&name.to_ascii_uppercase()) {
        return true;
    }
    if DESKTOP.contains(&name) {
        return false;
    }
    let upper = name.to_ascii_uppercase();
    SECRET_MARKERS.iter().any(|m| upper.contains(m))
}

fn allowed(name: &str, extra_prefixes: &[String]) -> bool {
    let matches = |a: &str| {
        if cfg!(windows) {
            a.eq_ignore_ascii_case(name)
        } else {
            a == name
        }
    };
    ALLOWED.iter().any(|a| matches(a))
        || ALLOWED_PREFIXES
            .iter()
            .copied()
            .chain(extra_prefixes.iter().map(String::as_str))
            .any(|p| !p.is_empty() && name.to_ascii_uppercase().starts_with(p))
}

/// Inherited variables that may reach a child under `policy`.
pub(crate) fn filtered_env(
    policy: EnvPolicy,
    extra_prefixes: &[String],
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    vars.filter(|(name, _)| {
        let Some(name) = name.to_str() else {
            return false;
        };
        if looks_secret(name) {
            return false;
        }
        match policy {
            EnvPolicy::Minimal => allowed(name, extra_prefixes),
            EnvPolicy::InheritWithoutSecrets => true,
            EnvPolicy::Nothing => cfg!(windows) && name.eq_ignore_ascii_case("SystemRoot"),
        }
    })
    .collect()
}

/// The last lines of a stream and how many lines it has produced in all,
/// so a reader can ask for the lines after the ones it has seen.
#[derive(Debug, Default)]
pub(crate) struct Tail {
    pub(crate) lines: VecDeque<String>,
    pub(crate) total: u64,
}

impl Tail {
    /// Lines after the first `seen`, and the new count. Lines that already
    /// left the tail are skipped (the caller sees the gap in the count).
    pub(crate) fn since(&self, seen: u64) -> (Vec<String>, u64) {
        let first = self.total - self.lines.len() as u64;
        let skip = seen.saturating_sub(first) as usize;
        (self.lines.iter().skip(skip).cloned().collect(), self.total)
    }
}

/// Read lines until EOF, keeping the last `keep` lines, each truncated to
/// `max_bytes`. Memory stays bounded even without newlines.
pub(crate) fn drain_lines(source: impl Read, tail: &Mutex<Tail>, keep: usize, max_bytes: usize) {
    let mut reader = BufReader::with_capacity(8192, source);
    let mut line: Vec<u8> = Vec::new();
    let mut truncated = false;
    let mut after_cr = false;
    let mut redactor = crate::redaction::LineRedactor::new(crate::redaction::Profile::Log);
    let mut push = |line: &mut Vec<u8>, truncated: &mut bool| {
        let mut text = String::from_utf8_lossy(line)
            .trim_end_matches('\r')
            .to_owned();
        if *truncated {
            text.push('…');
        }
        line.clear();
        *truncated = false;
        let Some(text) = redactor.line(&text) else {
            return;
        };
        log::debug!(target: "process-stderr", "{text}");
        if keep > 0 {
            let mut tail = crate::lock(tail);
            if tail.lines.len() >= keep {
                tail.lines.pop_front();
            }
            tail.lines.push_back(text);
            tail.total += 1;
        }
    };
    loop {
        let buf = match reader.fill_buf() {
            Ok([]) => break,
            Ok(buf) => buf,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        // A carriage return also ends a line: progress meters (`git
        // --progress`) redraw one line with `\r`, and each state is kept.
        let (chunk, consumed, end) = match buf.iter().position(|b| *b == b'\n' || *b == b'\r') {
            Some(i) => (&buf[..i], i + 1, Some(buf[i])),
            None => (buf, buf.len(), None),
        };
        let room = max_bytes.saturating_sub(line.len());
        if chunk.len() > room {
            truncated = true;
        }
        line.extend_from_slice(&chunk[..chunk.len().min(room)]);
        let had_text = !chunk.is_empty();
        reader.consume(consumed);
        match end {
            // `\r\n` is one line end.
            Some(b'\n') if after_cr && line.is_empty() && !truncated => {}
            Some(b'\r') if line.is_empty() && !truncated => {}
            Some(_) => push(&mut line, &mut truncated),
            None => {}
        }
        if end.is_some() {
            after_cr = end == Some(b'\r');
        } else if had_text {
            after_cr = false;
        }
    }
    if !line.is_empty() || truncated {
        push(&mut line, &mut truncated);
    }
}

/// Read everything, keeping at most `limit` bytes.
pub(crate) fn capture(mut source: impl Read, limit: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 8192];
    loop {
        match source.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let room = limit.saturating_sub(kept.len());
                if n > room {
                    truncated = true;
                }
                kept.extend_from_slice(&buf[..n.min(room)]);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    (kept, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_the_person_named_as_a_secret_stays_here() {
        let pass = |policy| {
            let vars = ["PLAIN_WORD_FOR_A_KEY", "Another_word", "OTHER_WORD"];
            let vars = vars.map(|n| (OsString::from(n), OsString::from("v")));
            let prefixes = ["PLAIN".to_owned(), "OTHER".to_owned()];
            let passed = filtered_env(policy, &prefixes, vars.into_iter());
            let names = passed.into_iter().map(|(n, _)| n.into_string().unwrap());
            names.collect::<Vec<_>>()
        };
        assert_eq!(pass(EnvPolicy::InheritWithoutSecrets).len(), 3);
        crate::withhold_variables(["PLAIN_WORD_FOR_A_KEY".into(), "ANOTHER_WORD".into()]);
        for policy in [EnvPolicy::InheritWithoutSecrets, EnvPolicy::Minimal] {
            assert_eq!(pass(policy), ["OTHER_WORD"]);
        }
    }

    #[test]
    fn minimal_env_keeps_toolchain_and_drops_secrets() {
        let vars = [
            ("PATH", "/bin"),
            ("CARGO_HOME", "/c"),
            ("CARGO_REGISTRIES_X_TOKEN", "t"),
            ("RUSTUP_TOOLCHAIN", "stable"),
            ("LC_ALL", "C"),
            ("OPENAI_API_KEY", "sk"),
            ("AWS_SECRET_ACCESS_KEY", "x"),
            ("GITHUB_TOKEN", "x"),
            ("EDITOR", "vim"),
            ("XAUTHORITY", "/run/user/1/gdm/Xauthority"),
            ("SSH_AUTH_SOCK", "/run/user/1/keyring/ssh"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let names = |policy, prefixes: &[&str]| {
            let prefixes: Vec<String> = prefixes.iter().map(|p| (*p).to_owned()).collect();
            let mut names: Vec<_> = filtered_env(policy, &prefixes, vars.clone().into_iter())
                .into_iter()
                .map(|(k, _)| k.into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert!(names(EnvPolicy::Nothing, &["CARGO_"]).is_empty());
        // Toolchain variables only when the caller names their prefixes.
        assert_eq!(names(EnvPolicy::Minimal, &[]), ["LC_ALL", "PATH"]);
        assert_eq!(
            names(EnvPolicy::Minimal, &["CARGO_", "RUSTUP_"]),
            ["CARGO_HOME", "LC_ALL", "PATH", "RUSTUP_TOOLCHAIN"]
        );
        assert_eq!(
            names(EnvPolicy::InheritWithoutSecrets, &[]),
            [
                "CARGO_HOME",
                "EDITOR",
                "LC_ALL",
                "PATH",
                "RUSTUP_TOOLCHAIN",
                // A program with a window needs it; an agent's socket stays.
                "XAUTHORITY"
            ]
        );
    }

    #[test]
    fn carriage_returns_end_lines_once() {
        let tail = Mutex::new(Tail::default());
        drain_lines(&b"a\r\nb\n\nc 1%\rc 50%\rc 100%\r\nd"[..], &tail, 10, 100);
        let lines: Vec<String> = tail.lock().unwrap().lines.iter().cloned().collect();
        assert_eq!(lines, ["a", "b", "", "c 1%", "c 50%", "c 100%", "d"]);
    }

    #[test]
    fn line_tail_is_bounded_without_newlines() {
        let tail = Mutex::new(Tail::default());
        let mut input = vec![b'x'; 100_000];
        input.extend_from_slice(b"\nshort\r\nlast");
        drain_lines(&input[..], &tail, 2, 10);
        let tail = tail.into_inner().unwrap();
        let (since, total) = tail.since(0);
        assert_eq!(since, ["short", "last"]);
        assert_eq!(tail.since(total - 1).0, ["last"]);
        assert!(tail.since(total).0.is_empty());
        let tail = Mutex::new(Tail::default());
        drain_lines(&[b'y'; 50][..], &tail, 5, 10);
        assert_eq!(tail.into_inner().unwrap().lines[0], "yyyyyyyyyy…");
    }

    #[test]
    fn capture_is_bounded() {
        let (kept, truncated) = capture(&[1u8; 20_000][..], 100);
        assert_eq!(kept.len(), 100);
        assert!(truncated);
        let (kept, truncated) = capture(&b"abc"[..], 100);
        assert_eq!(kept, b"abc");
        assert!(!truncated);
    }
}
