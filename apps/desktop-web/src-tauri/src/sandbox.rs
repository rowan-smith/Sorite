//! WebKitGTK web-process sandbox: preflight and diagnostics (ADR 0028).
//!
//! The sandbox is on by default on Linux. WebKit runs each web process under
//! bubblewrap (user, PID, network, mount and UTS namespaces, a seccomp
//! filter) and reaches D-Bus through xdg-dbus-proxy. If either tool is
//! missing, or the kernel refuses unprivileged user namespaces, WebKit cannot
//! start a web process and the window stays blank. The preflight finds that
//! first and the app stops with instructions instead. It never falls back to
//! running unsandboxed: only WebKit's own, explicitly dangerous switch turns
//! the sandbox off, and the app then says so in the window.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

/// WebKit's own switch; the only way to run without the sandbox.
pub const DISABLE_ENV: &str = "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS";

/// Where WebKitGTK looks for bubblewrap (compiled in).
pub const BWRAP: &str = "/usr/bin/bwrap";

#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SandboxState {
    /// bubblewrap sandbox for every web process.
    On,
    /// Inside Flatpak: WebKit asks the portal for a sub-sandbox.
    Flatpak,
    /// Turned off with WebKit's dangerous switch.
    OffByUser,
    /// Not WebKitGTK (macOS and Windows WebViews sandbox on their own).
    NotApplicable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxProblem {
    MissingBubblewrap,
    MissingDbusProxy,
    NamespacesRefused {
        detail: String,
        /// Set when AppArmor restricts unprivileged user namespaces (Ubuntu
        /// 23.10 and later): the executable that needs a profile.
        apparmor_profile_for: Option<PathBuf>,
    },
}

impl SandboxProblem {
    /// What to tell the user: the cause and how to fix it.
    pub fn diagnostics(&self) -> String {
        let cause = match self {
            Self::MissingBubblewrap => format!(
                "bubblewrap is not installed ({BWRAP} is missing).\n\
                 Install it, for example: sudo apt install bubblewrap (Debian, Ubuntu), \
                 sudo dnf install bubblewrap (Fedora), sudo pacman -S bubblewrap (Arch)."
            ),
            Self::MissingDbusProxy => "xdg-dbus-proxy is not installed.\n\
                 Install it, for example: sudo apt install xdg-dbus-proxy (Debian, Ubuntu), \
                 sudo dnf install xdg-dbus-proxy (Fedora), sudo pacman -S xdg-dbus-proxy (Arch)."
                .to_owned(),
            Self::NamespacesRefused {
                detail,
                apparmor_profile_for: Some(exe),
            } => format!(
                "bubblewrap could not create the sandbox's namespaces: {detail}\n\
                 AppArmor restricts unprivileged user namespaces on this system \
                 (kernel.apparmor_restrict_unprivileged_userns = 1), and Sorite has no AppArmor \
                 profile that allows them. Installed packages ship one; for this build, create \
                 /etc/apparmor.d/sorite-web containing:\n\n{}\n\
                 then run: sudo apparmor_parser -r /etc/apparmor.d/sorite-web",
                apparmor_profile(exe)
            ),
            Self::NamespacesRefused {
                detail,
                apparmor_profile_for: None,
            } => format!(
                "bubblewrap could not create the sandbox's namespaces: {detail}\n\
                 The kernel or a security module refuses unprivileged user namespaces. \
                 Check: sysctl kernel.unprivileged_userns_clone (must be 1 where it exists) \
                 and user.max_user_namespaces (must be above 0)."
            ),
        };
        format!(
            "Sorite cannot start its editor view: WebKit's security sandbox is unavailable.\n\n\
             {cause}\n\n\
             Sorite does not run web content without the sandbox on its own. If you accept \
             the risk, you can start it with {DISABLE_ENV}=1; the window will then show that \
             the sandbox is off."
        )
    }
}

/// Check the platform sandbox prerequisites before either WebKit host
/// starts. This is a system security preflight, not workspace tool
/// discovery; both hosts must use the same check and inherited PATH.
#[cfg(target_os = "linux")]
pub fn preflight_current(disabled: bool) -> Result<SandboxState, SandboxProblem> {
    preflight(
        Path::new(BWRAP),
        std::env::var_os("PATH").as_deref(),
        Path::new("/.flatpak-info"),
        disabled,
    )
}

/// Decide the sandbox state for this process. `bwrap` and `path` are
/// parameters for tests; production hosts use `preflight_current`.
pub fn preflight(
    bwrap: &Path,
    path: Option<&std::ffi::OsStr>,
    flatpak_info: &Path,
    disabled: bool,
) -> Result<SandboxState, SandboxProblem> {
    if disabled {
        return Ok(SandboxState::OffByUser);
    }
    if flatpak_info.exists() {
        return Ok(SandboxState::Flatpak);
    }
    if !is_executable(bwrap) {
        return Err(SandboxProblem::MissingBubblewrap);
    }
    if find_in_path(path, "xdg-dbus-proxy").is_none() {
        return Err(SandboxProblem::MissingDbusProxy);
    }
    probe_namespaces(bwrap).map_err(|detail| SandboxProblem::NamespacesRefused {
        detail,
        apparmor_profile_for: apparmor_restricts_userns(Path::new(APPARMOR_USERNS_SYSCTL))
            .then(|| std::env::current_exe().ok())
            .flatten(),
    })?;
    Ok(SandboxState::On)
}

const APPARMOR_USERNS_SYSCTL: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";

/// Whether AppArmor confines unprivileged user namespaces (the sysctl reads 1).
pub fn apparmor_restricts_userns(sysctl: &Path) -> bool {
    std::fs::read_to_string(sysctl).is_ok_and(|v| v.trim() == "1")
}

/// An AppArmor profile that lets `exe` (and the bubblewrap it starts for
/// WebKit) create user namespaces, as Ubuntu's own browser profiles do. It
/// confines nothing else: WebKit's sandbox is what isolates web content.
pub fn apparmor_profile(exe: &Path) -> String {
    format!(
        "abi <abi/4.0>,\ninclude <tunables/global>\n\nprofile sorite-web {} flags=(unconfined) {{\n  userns,\n}}",
        exe.display()
    )
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

fn find_in_path(path: Option<&std::ffi::OsStr>, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

/// Ask bubblewrap for the namespaces WebKit uses, around `true`. Takes a few
/// milliseconds; bounded to 5 s.
fn probe_namespaces(bwrap: &Path) -> Result<(), String> {
    let mut child = Command::new(bwrap)
        .args([
            "--unshare-user",
            "--unshare-pid",
            "--unshare-net",
            "--unshare-uts",
            "--die-with-parent",
            "--ro-bind",
            "/",
            "/",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", bwrap.display()))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let mut err = String::new();
                if let Some(mut s) = child.stderr.take() {
                    use std::io::Read;
                    let _ = s.read_to_string(&mut err);
                }
                let err = err.trim();
                return Err(if err.is_empty() {
                    format!("bwrap exited with {status}")
                } else {
                    err.chars().take(300).collect()
                });
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("bwrap did not finish within 5 s".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn states_and_problems() {
        let dir = tempfile::tempdir().unwrap();
        let none = dir.path().join("none");
        let flatpak = dir.path().join("flatpak-info");
        let path = dir.path().as_os_str();
        assert_eq!(
            preflight(&none, Some(path), &none, true),
            Ok(SandboxState::OffByUser)
        );
        assert_eq!(
            preflight(&none, Some(path), &none, false),
            Err(SandboxProblem::MissingBubblewrap)
        );
        let ok = script(dir.path(), "bwrap-ok", "exit 0");
        assert_eq!(
            preflight(&ok, Some(path), &none, false),
            Err(SandboxProblem::MissingDbusProxy)
        );
        script(dir.path(), "xdg-dbus-proxy", "exit 0");
        assert_eq!(
            preflight(&ok, Some(path), &none, false),
            Ok(SandboxState::On)
        );
        let refused = script(
            dir.path(),
            "bwrap-refused",
            "echo 'bwrap: setting up uid map: Permission denied' >&2; exit 1",
        );
        match preflight(&refused, Some(path), &none, false) {
            Err(SandboxProblem::NamespacesRefused { detail, .. }) => {
                assert!(detail.contains("uid map"), "{detail}")
            }
            other => panic!("{other:?}"),
        }
        std::fs::write(&flatpak, b"").unwrap();
        assert_eq!(
            preflight(&none, Some(path), &flatpak, false),
            Ok(SandboxState::Flatpak)
        );
    }

    #[test]
    fn apparmor_restriction_is_read_from_the_sysctl() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("sysctl");
        assert!(
            !apparmor_restricts_userns(&f),
            "missing sysctl means no restriction"
        );
        std::fs::write(&f, "1\n").unwrap();
        assert!(apparmor_restricts_userns(&f));
        std::fs::write(&f, "0\n").unwrap();
        assert!(!apparmor_restricts_userns(&f));
        let profile = apparmor_profile(Path::new("/opt/sorite/sorite-web"));
        assert!(
            profile.contains("profile sorite-web /opt/sorite/sorite-web flags=(unconfined)"),
            "{profile}"
        );
        assert!(profile.contains("userns,"), "{profile}");
        let d = SandboxProblem::NamespacesRefused {
            detail: "x".into(),
            apparmor_profile_for: Some("/opt/sorite/sorite-web".into()),
        }
        .diagnostics();
        assert!(d.contains("apparmor_parser") && d.contains(&profile), "{d}");
    }

    #[test]
    fn diagnostics_are_actionable_and_never_suggest_silent_fallback() {
        for p in [
            SandboxProblem::MissingBubblewrap,
            SandboxProblem::MissingDbusProxy,
            SandboxProblem::NamespacesRefused {
                detail: "x".into(),
                apparmor_profile_for: None,
            },
            SandboxProblem::NamespacesRefused {
                detail: "x".into(),
                apparmor_profile_for: Some("/opt/sorite/sorite-web".into()),
            },
        ] {
            let d = p.diagnostics();
            assert!(d.contains(DISABLE_ENV), "{d}");
            assert!(d.contains("sandbox"), "{d}");
        }
    }
}
