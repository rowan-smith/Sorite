//! Inherited descriptors in the agent supervisor (Linux, ADR 0102,
//! register entry E-07).
//!
//! Descriptors Sorite inherited without close-on-exec, from a launcher, a
//! terminal or a CI runner, pass to the supervisor and from there to every
//! program it starts. The supervisor marks every descriptor from 3 up
//! close-on-exec as its first step ([`sanitise`], E-07), then verifies the
//! result from `/proc/self` before every workload start ([`inspect`]).
//!
//! The verification has three outcomes and never takes "unknown" for
//! clean: [`Descriptors::Clean`] (every open descriptor from 3 up was read
//! and is close-on-exec), [`Descriptors::Present`] (some are not) and
//! [`Descriptors::Unverified`] (the table could not be listed, or a
//! descriptor that is still open could not be read or parsed). A
//! descriptor that closed between listing and inspection (the listing's
//! own directory handle, for one) is not a failure: it is gone and cannot
//! be inherited.

use std::path::Path;

/// `O_CLOEXEC` as `fdinfo` prints it (octal `flags:`), the same value on
/// every Linux architecture.
const O_CLOEXEC: u32 = 0o2_000_000;

/// The result of checking a process's descriptor table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Descriptors {
    /// Every open descriptor from 3 up is close-on-exec.
    Clean,
    /// These descriptors (sorted) are open without close-on-exec.
    Present(Vec<i32>),
    /// The table could not be verified: why.
    Unverified(String),
}

/// What reading one descriptor's `fdinfo` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Info {
    /// Its open flags.
    Flags(u32),
    /// It closed after it was listed (`fdinfo` and the descriptor are both
    /// gone).
    Gone,
    /// It is open but could not be read or parsed: why.
    Failed(String),
}

/// Check the descriptor table of the process at `proc` (`/proc/self`).
pub(crate) fn inspect(proc: &Path) -> Descriptors {
    let dir = proc.join("fd");
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) => return Descriptors::Unverified(format!("cannot list {}: {e}", dir.display())),
    };
    let mut listed = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                return Descriptors::Unverified(format!("cannot list {}: {e}", dir.display()));
            }
        };
        let name = entry.file_name();
        match name.to_str().and_then(|n| n.parse::<i32>().ok()) {
            Some(fd) if fd >= 0 => listed.push(fd),
            _ => {
                return Descriptors::Unverified(format!(
                    "unexpected entry {name:?} in {}",
                    dir.display()
                ));
            }
        }
    }
    // The listing's directory handle is closed here; it is reported gone.
    classify(&listed, |fd| read_info(proc, fd))
}

/// Read descriptor `fd`'s flags from `proc/fdinfo/<fd>`.
pub(crate) fn read_info(proc: &Path, fd: i32) -> Info {
    match std::fs::read_to_string(proc.join(format!("fdinfo/{fd}"))) {
        Ok(text) => match parse_flags(&text) {
            Some(flags) => Info::Flags(flags),
            None => Info::Failed(format!("descriptor {fd}: malformed fdinfo")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Gone only if the descriptor is gone too; an open descriptor
            // without fdinfo is not something to guess about.
            match std::fs::symlink_metadata(proc.join(format!("fd/{fd}"))) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Info::Gone,
                // The number may have been reused by a new descriptor in
                // between (another thread): read once more.
                Ok(_) => match std::fs::read_to_string(proc.join(format!("fdinfo/{fd}"))) {
                    Ok(text) => parse_flags(&text).map_or_else(
                        || Info::Failed(format!("descriptor {fd}: malformed fdinfo")),
                        Info::Flags,
                    ),
                    Err(_) => {
                        Info::Failed(format!("descriptor {fd}: open but its fdinfo is missing"))
                    }
                },
                Err(e) => Info::Failed(format!("descriptor {fd}: {e}")),
            }
        }
        Err(e) => Info::Failed(format!("descriptor {fd}: fdinfo: {e}")),
    }
}

/// The `flags:` value of an `fdinfo` text (octal).
fn parse_flags(text: &str) -> Option<u32> {
    let mut found = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("flags:") {
            if found.is_some() {
                return None;
            }
            found = Some(u32::from_str_radix(value.trim(), 8).ok()?);
        }
    }
    found
}

/// Classify `listed` descriptors with `info`; descriptors 0 to 2 are the
/// standard ones and always pass to a child.
pub(crate) fn classify(listed: &[i32], info: impl Fn(i32) -> Info) -> Descriptors {
    let mut present = Vec::new();
    for &fd in listed.iter().filter(|fd| **fd >= 3) {
        match info(fd) {
            Info::Flags(flags) if flags & O_CLOEXEC == 0 => present.push(fd),
            Info::Flags(_) | Info::Gone => {}
            Info::Failed(why) => return Descriptors::Unverified(why),
        }
    }
    if present.is_empty() {
        Descriptors::Clean
    } else {
        present.sort_unstable();
        present.dedup();
        Descriptors::Present(present)
    }
}

/// Mark every descriptor from 3 up close-on-exec (E-07). Called once, as
/// the supervisor's first step, before any thread exists. Its result is
/// only recorded: [`inspect`] decides before every workload start.
pub(crate) fn sanitise() -> std::io::Result<()> {
    ide_sys_fd::mark_inherited_close_on_exec()
}

/// Why a workload may not start, or `None` when the table is clean.
/// `sanitised` is the result of [`sanitise`], named in the reason.
pub(crate) fn refusal(found: &Descriptors, sanitised: &std::io::Result<()>) -> Option<String> {
    let after = match sanitised {
        Ok(()) => String::new(),
        Err(e) => format!(" (setting close-on-exec failed: {e})"),
    };
    match found {
        Descriptors::Clean => None,
        Descriptors::Present(fds) => Some(format!(
            "{} open descriptor(s) without close-on-exec ({}) that Sorite inherited from \
             whatever started it would reach the agent's processes{after}; start Sorite \
             without them",
            fds.len(),
            fds.iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Descriptors::Unverified(why) => Some(format!(
            "the supervisor could not verify that no inherited descriptor would reach the \
             agent's processes ({why}){after}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(entries: &[(&str, Option<&str>)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("fd")).unwrap();
        std::fs::create_dir(dir.path().join("fdinfo")).unwrap();
        for (name, info) in entries {
            std::fs::write(dir.path().join(format!("fd/{name}")), "").unwrap();
            if let Some(flags) = info {
                std::fs::write(
                    dir.path().join(format!("fdinfo/{name}")),
                    format!("pos:\t0\nflags:\t{flags}\nmnt_id:\t15\n"),
                )
                .unwrap();
            }
        }
        dir
    }

    #[test]
    fn descriptors_without_close_on_exec_from_3_up_are_present() {
        let dir = fake(&[
            ("0", Some("02")),
            ("2", Some("02")),
            ("3", Some("02000002")),
            ("7", Some("02")),
            ("142", Some("0")),
            ("9", Some("02004000")),
        ]);
        assert_eq!(inspect(dir.path()), Descriptors::Present(vec![7, 142]));
    }

    #[test]
    fn a_table_of_close_on_exec_descriptors_is_clean() {
        let dir = fake(&[
            ("0", Some("0")),
            ("3", Some("02000002")),
            ("4", Some("02100000")),
        ]);
        assert_eq!(inspect(dir.path()), Descriptors::Clean);
    }

    #[test]
    fn no_procfs_is_unverified_never_clean() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            inspect(&dir.path().join("missing")),
            Descriptors::Unverified(why) if why.contains("cannot list")
        ));
        // A proc directory without an fd folder (procfs not mounted there).
        assert!(matches!(inspect(dir.path()), Descriptors::Unverified(_)));
    }

    #[test]
    fn malformed_or_missing_metadata_of_an_open_descriptor_is_unverified() {
        for flags in ["", "zz", "9", "02 extra"] {
            let dir = fake(&[("5", Some(flags))]);
            assert!(
                matches!(inspect(dir.path()), Descriptors::Unverified(ref w) if w.contains("malformed")),
                "{flags:?}"
            );
        }
        // Two flags lines.
        let dir = fake(&[("5", None)]);
        std::fs::write(dir.path().join("fdinfo/5"), "flags:\t02000000\nflags:\t0\n").unwrap();
        assert!(matches!(inspect(dir.path()), Descriptors::Unverified(_)));
        // No flags line at all.
        std::fs::write(dir.path().join("fdinfo/5"), "pos:\t0\n").unwrap();
        assert!(matches!(inspect(dir.path()), Descriptors::Unverified(_)));
        // Listed and still there, but without fdinfo.
        let dir = fake(&[("5", None)]);
        assert!(matches!(
            inspect(dir.path()),
            Descriptors::Unverified(ref w) if w.contains("fdinfo is missing")
        ));
        // An entry that is not a descriptor number.
        let dir = fake(&[("self", Some("0"))]);
        assert!(
            matches!(inspect(dir.path()), Descriptors::Unverified(ref w) if w.contains("unexpected"))
        );
    }

    #[test]
    fn permission_errors_are_unverified() {
        // Root reads anything, so the permission case is classified
        // directly; the real file case runs where the tests are not root.
        assert!(matches!(
            classify(&[4], |_| Info::Failed(
                "descriptor 4: fdinfo: Permission denied".into()
            )),
            Descriptors::Unverified(_)
        ));
        if rustix::process::geteuid().is_root() {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = fake(&[("4", Some("0"))]);
        let info = dir.path().join("fdinfo/4");
        std::fs::set_permissions(&info, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(
            matches!(inspect(dir.path()), Descriptors::Unverified(ref w) if w.contains("fdinfo"))
        );
        let fd = dir.path().join("fd");
        std::fs::set_permissions(&fd, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(
            matches!(inspect(dir.path()), Descriptors::Unverified(ref w) if w.contains("cannot list"))
        );
        std::fs::set_permissions(&fd, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_descriptor_that_closed_after_listing_is_gone_not_a_failure() {
        assert_eq!(
            classify(&[3, 8], |fd| if fd == 3 {
                Info::Gone
            } else {
                Info::Flags(0o2_000_000)
            }),
            Descriptors::Clean
        );
        // The real case: listed, then both its fd entry and fdinfo vanish.
        let dir = fake(&[("8", Some("0"))]);
        std::fs::remove_file(dir.path().join("fd/8")).unwrap();
        std::fs::remove_file(dir.path().join("fdinfo/8")).unwrap();
        assert_eq!(read_info(dir.path(), 8), Info::Gone);
    }

    #[test]
    fn this_process_reports_a_pipe_opened_without_close_on_exec() {
        let me = Path::new("/proc/self");
        let before = inspect(me);
        assert!(!matches!(before, Descriptors::Unverified(_)), "{before:?}");
        let (r, _w) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty()).unwrap();
        let raw = std::os::fd::AsRawFd::as_raw_fd(&r);
        match inspect(me) {
            Descriptors::Present(fds) => assert!(fds.contains(&raw), "{fds:?}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn refusals_name_the_descriptors_or_the_failure_and_the_syscall_error() {
        let failed: std::io::Result<()> = Err(std::io::Error::from_raw_os_error(38));
        assert_eq!(refusal(&Descriptors::Clean, &failed), None);
        let why = refusal(&Descriptors::Present(vec![9, 142]), &failed).unwrap();
        assert!(
            why.contains("(9, 142)") && why.contains("setting close-on-exec failed"),
            "{why}"
        );
        let why = refusal(&Descriptors::Unverified("no procfs".into()), &Ok(())).unwrap();
        assert!(
            why.contains("could not verify") && why.contains("no procfs"),
            "{why}"
        );
    }
}
