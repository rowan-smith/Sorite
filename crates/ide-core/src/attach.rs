//! Who the debugger may attach to (019, owner amendment 3).
//!
//! An attach joins a process Sorite did not start, so it is allowed only
//! when all of these hold:
//!
//! - **The person asked.** Attaches come only from the person's own
//!   action naming the process (a command, a run configuration they
//!   start). An adapter's child request can never name a process
//!   (`ide_debug::check_child_configuration`), and agents cannot run
//!   debugger commands.
//! - **The process is the person's own and not elevated.** Linux reads
//!   the kernel's process tables: every user and group id must be the
//!   person's, and it may hold no capability Sorite lacks. macOS asks
//!   `ps`: effective, real and saved user ids must be the person's.
//!   Windows asks `tasklist`: the process must run as the person; one
//!   whose owner cannot be read (elevated, or another user's) is refused.
//!   The operating system and the adapter check again when attaching.
//! - **It is still the process that was picked.** A frontend that shows a
//!   process first passes back what it showed ([`AttachTarget`]); the
//!   process is read again and refused when its name or start time
//!   differ (the number was reused). Windows has no start time here, so
//!   only the name is compared.
//! - **Never Sorite itself**, process 0, or (on Windows) the system
//!   processes 4 and below.
//!
//! Detaching never ends the process: the session sends `disconnect` with
//! `terminateDebuggee: false` and no `terminate`.
//!
//! **Endpoints** (P4-026): attaching to a program that listens for a
//! debugger (`python -m debugpy --listen 127.0.0.1:5678`) is allowed on
//! loopback only ([`parse_endpoint`], [`check_endpoint`]): off-machine
//! endpoints wait for the owner's remote-development approval. A program
//! that also listens beyond loopback is refused (other computers could
//! control it), and on Linux every listener on the port must be the
//! person's own (the kernel's tables). Elsewhere whose program listens
//! cannot be read, and the security notice says so. An endpoint from a
//! shared (workspace) file is used only once the person confirmed it.

use std::path::PathBuf;
use std::time::Duration;

use ide_process::Supervisor;

/// A process the person picked to attach to, as it was when shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachTarget {
    pub pid: u32,
    /// Its program name.
    pub name: String,
    /// When it started, in the platform's own form; empty when unknown
    /// (Windows).
    pub started: String,
}

/// The hosts an endpoint may name: this computer only (IPv4 loopback,
/// which the debugger's connection uses).
const LOOPBACK_HOSTS: [&str; 2] = ["127.0.0.1", "localhost"];

/// `host:port` as the host and port the debugger connects to:
/// `localhost` becomes `127.0.0.1` (a name is never looked up), and any
/// host off this computer is refused. IPv6 loopback is not supported
/// yet (the debugger connects over IPv4).
pub fn parse_endpoint(text: &str) -> Result<(String, u16), String> {
    let text = text.trim();
    let (host, port) = text
        .rsplit_once(':')
        .ok_or_else(|| format!("`{text}` is not host:port"))?;
    let port: u16 = port
        .parse()
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| format!("`{port}` is not a port (1 to 65535)"))?;
    if matches!(host, "[::1]" | "::1" | "[::1") {
        return Err(
            "IPv6 loopback endpoints are not supported yet; listen on 127.0.0.1 instead".into(),
        );
    }
    if !LOOPBACK_HOSTS.contains(&host) {
        return Err(format!(
            "`{host}` is not this computer: a debugger attaches to 127.0.0.1 or localhost only (other computers wait for remote development)"
        ));
    }
    Ok(("127.0.0.1".to_owned(), port))
}

/// Whether the debugger may connect to `host`:`port` now: loopback, a
/// program listening there, nothing on the port listening beyond this
/// computer, and on Linux only the person's own listeners.
pub(crate) fn check_endpoint(host: &str, port: u16) -> Result<(), String> {
    if host != "127.0.0.1" || port == 0 {
        return Err(format!(
            "{host}:{port} is not this computer: a debugger attaches to loopback endpoints only"
        ));
    }
    if let Some(address) = ide_debug::connection::exposure(port) {
        return Err(format!(
            "the program at port {port} also listens on {address}, so other computers could control it; restart it listening on 127.0.0.1 only"
        ));
    }
    if let Some(owners) = ide_debug::connection::listener_owners(port) {
        if owners.is_empty() {
            return Err(format!("nothing is listening at {host}:{port}"));
        }
        let ours = own_uid().ok_or("cannot read this process's owner")?;
        if owners.iter().any(|uid| *uid != ours) {
            return Err(format!(
                "another user's program listens at port {port}; a debugger attaches to your own programs only"
            ));
        }
    }
    Ok(())
}

/// This process's real user id (Linux, from `/proc/self/status`).
fn own_uid() -> Option<u32> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Read `pid` and check that it may be attached to.
pub(crate) fn inspect(pid: u32, supervisor: &Supervisor) -> Result<AttachTarget, String> {
    if pid == 0 || pid == std::process::id() || (cfg!(windows) && pid <= 4) {
        return Err("cannot attach to that process".into());
    }
    platform::inspect(pid, supervisor)
}

/// [`inspect`], and the process must still be `expected`.
pub(crate) fn inspect_again(
    expected: &AttachTarget,
    supervisor: &Supervisor,
) -> Result<AttachTarget, String> {
    let now = inspect(expected.pid, supervisor)?;
    if now.name != expected.name || now.started != expected.started {
        return Err(format!(
            "process {} is no longer the {} you picked: it ended and its number was reused",
            expected.pid, expected.name
        ));
    }
    Ok(now)
}

/// Run a small system tool and return what it printed (bounded, with a
/// deadline, through process supervision).
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn tool_output(supervisor: &Supervisor, program: &str, args: &[&str]) -> Result<String, String> {
    let mut spec = ide_process::ProcessSpec::new(
        program,
        ide_process::neutral_folder(),
        ide_process::Owner {
            workspace: PathBuf::new(),
            provider: "debug:attach".into(),
            operation: 0,
        },
    )
    .args(args);
    spec.stdout = ide_process::OutputMode::Capture { limit: 64 * 1024 };
    spec.deadline = Some(Duration::from_secs(5));
    let handle = supervisor
        .spawn(spec, None)
        .map_err(|e| format!("could not read the process list: {e}"))?;
    let report = handle
        .wait_timeout(Duration::from_secs(7))
        .ok_or("reading the process list took too long")?;
    Ok(String::from_utf8_lossy(&report.stdout).into_owned())
}

#[cfg(target_os = "linux")]
mod platform {
    use super::AttachTarget;
    use ide_process::Supervisor;

    pub(super) fn inspect(pid: u32, _: &Supervisor) -> Result<AttachTarget, String> {
        let ours = std::fs::read_to_string("/proc/self/status")
            .map_err(|e| format!("cannot read this process's owner: {e}"))?;
        let theirs = std::fs::read_to_string(format!("/proc/{pid}/status"))
            .map_err(|_| format!("no process {pid} is running"))?;
        check(pid, &ours, &theirs)?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map_err(|_| format!("no process {pid} is running"))?;
        Ok(AttachTarget {
            pid,
            name: field(&theirs, "Name:").unwrap_or_default().to_owned(),
            started: start_time(&stat).unwrap_or_default().to_owned(),
        })
    }

    fn field<'a>(status: &'a str, name: &str) -> Option<&'a str> {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .map(str::trim)
    }

    /// Ownership and privileges from two `/proc/<pid>/status` texts.
    pub(super) fn check(pid: u32, ours: &str, theirs: &str) -> Result<(), String> {
        let ids = |status: &str, name: &str| -> Option<Vec<u32>> {
            field(status, name)?
                .split_whitespace()
                .map(|n| n.parse().ok())
                .collect()
        };
        let own_uid = ids(ours, "Uid:")
            .and_then(|u| u.first().copied())
            .ok_or("cannot read this process's owner")?;
        let own_gid = ids(ours, "Gid:")
            .and_then(|g| g.first().copied())
            .ok_or("cannot read this process's group")?;
        let uids = ids(theirs, "Uid:").ok_or_else(|| format!("no process {pid} is running"))?;
        let gids = ids(theirs, "Gid:").ok_or_else(|| format!("no process {pid} is running"))?;
        if uids.first() != Some(&own_uid) {
            return Err(format!(
                "process {pid} belongs to another user; Sorite attaches only to your own processes"
            ));
        }
        if uids.iter().any(|&u| u != own_uid) || gids.iter().any(|&g| g != own_gid) {
            return Err(format!(
                "process {pid} runs with another user's or group's rights (set-user-id or set-group-id); Sorite does not attach to it"
            ));
        }
        let caps =
            |status: &str| field(status, "CapEff:").and_then(|c| u64::from_str_radix(c, 16).ok());
        let (own_caps, their_caps) = (caps(ours).unwrap_or(0), caps(theirs).unwrap_or(0));
        if their_caps & !own_caps != 0 {
            return Err(format!(
                "process {pid} runs with raised privileges; Sorite does not attach to it"
            ));
        }
        Ok(())
    }

    /// Field 22 of `/proc/<pid>/stat` (start time in clock ticks after
    /// boot), read after the command name, which may hold spaces.
    pub(super) fn start_time(stat: &str) -> Option<&str> {
        stat.rsplit_once(')')?.1.split_whitespace().nth(19)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{AttachTarget, tool_output};
    use ide_process::Supervisor;

    pub(super) fn inspect(pid: u32, supervisor: &Supervisor) -> Result<AttachTarget, String> {
        let row = |pid: u32| {
            tool_output(
                supervisor,
                "/bin/ps",
                &[
                    "-o",
                    "uid=,ruid=,svuid=,lstart=,comm=",
                    "-p",
                    &pid.to_string(),
                ],
            )
        };
        let ours = row(std::process::id())?;
        let own_uid = ours
            .split_whitespace()
            .next()
            .ok_or("cannot read this process's owner")?
            .to_owned();
        let theirs = row(pid)?;
        let words: Vec<&str> = theirs.split_whitespace().collect();
        if words.len() < 9 {
            return Err(format!("no process {pid} is running"));
        }
        if words[0] != own_uid {
            return Err(format!(
                "process {pid} belongs to another user; Sorite attaches only to your own processes"
            ));
        }
        if words[1] != own_uid || words[2] != own_uid {
            return Err(format!(
                "process {pid} runs with another user's rights (set-user-id); Sorite does not attach to it"
            ));
        }
        let name = words[8..].join(" ");
        Ok(AttachTarget {
            pid,
            name: name.rsplit('/').next().unwrap_or(&name).to_owned(),
            started: words[3..8].join(" "),
        })
    }
}

#[cfg(windows)]
mod platform {
    use super::{AttachTarget, tool_output};
    use ide_process::Supervisor;

    pub(super) fn inspect(pid: u32, supervisor: &Supervisor) -> Result<AttachTarget, String> {
        let filter = format!("PID eq {pid}");
        let out = tool_output(
            supervisor,
            "tasklist.exe",
            &["/FI", &filter, "/FO", "CSV", "/NH", "/V"],
        )?;
        let user = std::env::var("USERDOMAIN")
            .ok()
            .zip(std::env::var("USERNAME").ok())
            .map(|(domain, name)| format!("{domain}\\{name}"));
        check(pid, &out, user.as_deref())
    }

    pub(super) fn check(pid: u32, csv: &str, user: Option<&str>) -> Result<AttachTarget, String> {
        let row = csv
            .lines()
            .find(|l| l.starts_with('"'))
            .ok_or_else(|| format!("no process {pid} is running"))?;
        let cells: Vec<&str> = row.trim().trim_matches('"').split("\",\"").collect();
        if cells.len() < 7 || cells[1] != pid.to_string() {
            return Err(format!("no process {pid} is running"));
        }
        let owner = cells[6];
        if owner.eq_ignore_ascii_case("N/A") {
            return Err(format!(
                "process {pid} cannot be inspected (it may run as administrator or as another user); Sorite does not attach to it"
            ));
        }
        if user.is_none_or(|u| !u.eq_ignore_ascii_case(owner)) {
            return Err(format!(
                "process {pid} belongs to another user; Sorite attaches only to your own processes"
            ));
        }
        Ok(AttachTarget {
            pid,
            name: cells[0].to_owned(),
            started: String::new(),
        })
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::AttachTarget;
    use ide_process::Supervisor;

    pub(super) fn inspect(_: u32, _: &Supervisor) -> Result<AttachTarget, String> {
        Err("attaching to a process is not supported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn endpoints_name_this_computer_only() {
        use super::parse_endpoint;
        assert_eq!(
            parse_endpoint("127.0.0.1:5678"),
            Ok(("127.0.0.1".into(), 5678))
        );
        assert_eq!(
            parse_endpoint(" localhost:5678 "),
            Ok(("127.0.0.1".into(), 5678))
        );
        assert!(parse_endpoint("[::1]:9229").unwrap_err().contains("IPv6"));
        for bad in [
            "10.0.0.2:5678",
            "example.com:5678",
            "0.0.0.0:5678",
            "127.0.0.2:5678",
            "localhost.evil.test:5678",
            "127.0.0.1",
            "127.0.0.1:0",
            "127.0.0.1:70000",
            ":5678",
        ] {
            assert!(parse_endpoint(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_endpoint_must_listen_on_loopback_only() {
        use super::check_endpoint;
        let private = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = private.local_addr().unwrap().port();
        assert_eq!(check_endpoint("127.0.0.1", port), Ok(()));
        assert!(check_endpoint("10.0.0.2", port).is_err());
        let open = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let exposed = open.local_addr().unwrap().port();
        // Where the computer has an outward address to find it from.
        if ide_debug::connection::exposure(exposed).is_some() {
            let why = check_endpoint("127.0.0.1", exposed).unwrap_err();
            assert!(why.contains("other computers"), "{why}");
        }
        drop(private);
        // Tests run in parallel: another one may have bound the freed port
        // meanwhile. The refusal is checked only while nothing listens.
        let free = ide_debug::connection::listener_owners(port).is_some_and(|o| o.is_empty());
        if cfg!(target_os = "linux") && free {
            let why = check_endpoint("127.0.0.1", port).unwrap_err();
            assert!(why.contains("nothing is listening"), "{why}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_ownership_privileges_and_start_time() {
        use super::platform::{check, start_time};
        let me = "Name:\tsorite\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\nCapEff:\t0000000000000000\n";
        assert!(check(7, me, me).is_ok());
        let other = me.replace("Uid:\t1000\t1000", "Uid:\t1001\t1001");
        assert!(check(7, me, &other).unwrap_err().contains("another user"));
        let setuid = me.replace("Uid:\t1000\t1000\t1000\t1000", "Uid:\t1000\t0\t0\t0");
        assert!(check(7, me, &setuid).unwrap_err().contains("set-user-id"));
        let setgid = me.replace("Gid:\t1000\t1000\t1000\t1000", "Gid:\t1000\t27\t27\t27");
        assert!(check(7, me, &setgid).unwrap_err().contains("set-group-id"));
        let capable = me.replace("CapEff:\t0000000000000000", "CapEff:\t0000000000003000");
        assert!(
            check(7, me, &capable)
                .unwrap_err()
                .contains("raised privileges")
        );
        // The same capabilities as Sorite are no elevation.
        assert!(check(7, &capable, &capable).is_ok());
        let stat = "4242 (a (weird) name) S 1 4242 4242 0 -1 4194560 100 0 0 0 0 0 0 0 20 0 1 0 987654 1000 10";
        assert_eq!(start_time(stat), Some("987654"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_owner_from_tasklist() {
        use super::platform::check;
        let row = "\"node.exe\",\"4242\",\"Console\",\"1\",\"40,000 K\",\"Running\",\"HOST\\me\",\"0:00:01\",\"N/A\"\r\n";
        let target = check(4242, row, Some("host\\ME")).unwrap();
        assert_eq!(target.name, "node.exe");
        assert!(
            check(4242, row, Some("HOST\\other"))
                .unwrap_err()
                .contains("another user")
        );
        let elevated = row.replace("HOST\\me", "N/A");
        assert!(
            check(4242, &elevated, Some("HOST\\me"))
                .unwrap_err()
                .contains("administrator")
        );
        assert!(
            check(
                4242,
                "INFO: No tasks are running which match the specified criteria.\r\n",
                Some("HOST\\me")
            )
            .is_err()
        );
        assert!(check(4243, row, Some("HOST\\me")).is_err());
    }

    #[test]
    fn this_process_and_process_0_are_never_attached() {
        let supervisor = ide_process::Supervisor::new();
        assert!(super::inspect(0, &supervisor).is_err());
        assert!(super::inspect(std::process::id(), &supervisor).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn an_own_process_is_read_and_a_reused_number_is_noticed() {
        let supervisor = ide_process::Supervisor::new();
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        // Right after spawn the child may not have run `exec` yet and
        // still carries the test binary's name; wait (bounded) for it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let target = loop {
            let target = super::inspect(child.id(), &supervisor).unwrap();
            if target.name == "sleep" || std::time::Instant::now() > deadline {
                break target;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(target.name, "sleep");
        assert!(!target.started.is_empty());
        assert_eq!(super::inspect_again(&target, &supervisor).unwrap(), target);
        let reused = super::AttachTarget {
            started: format!("{}0", target.started),
            ..target.clone()
        };
        assert!(
            super::inspect_again(&reused, &supervisor)
                .unwrap_err()
                .contains("reused")
        );
        let _ = child.kill();
        let _ = child.wait();
        assert!(super::inspect(target.pid, &supervisor).is_err());
    }
}
