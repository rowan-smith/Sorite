//! Owner-only files on the platform the tests run on.
//!
//! Every platform: a new file is private before anything is written, a
//! restricted file reports private, stays private when restricted again,
//! keeps its contents, stays readable and writable by its owner, stays
//! private across a rename in the same folder, a missing path is an error
//! and links and folders are refused. Unix checks every group/other bit; Windows widens the
//! access list with `icacls` in all the ways a folder or another program
//! can and checks each is seen and repaired, and that `icacls` itself shows
//! one entry for the current user.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ide_private_file::{create_new, open_existing, restrict};

/// The path forms the tests read best with: open, then act on the handle.
fn restrict_to_owner(path: &Path) -> io::Result<()> {
    restrict(&open_existing(path)?)
}

fn is_owner_only(path: &Path) -> io::Result<bool> {
    ide_private_file::is_owner_only(&open_existing(path)?)
}

fn file_with(dir: &Path, name: &str, contents: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    path
}

#[test]
fn a_restricted_file_is_owner_only_and_keeps_its_contents() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), "secrets.toml", b"token = \"s3cret\"\n");
    restrict_to_owner(&path).unwrap();
    assert!(is_owner_only(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"token = \"s3cret\"\n");
}

#[test]
fn restricting_twice_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), "secrets.toml", b"a");
    restrict_to_owner(&path).unwrap();
    restrict_to_owner(&path).unwrap();
    assert!(is_owner_only(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"a");
}

#[test]
fn the_owner_can_still_read_write_append_and_replace_a_restricted_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), "secrets.toml", b"one\n");
    restrict_to_owner(&path).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"two\n")
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one\ntwo\n");
    fs::write(&path, b"three\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"three\n");
    assert!(
        is_owner_only(&path).unwrap(),
        "writing must not widen access"
    );
    // The owner can also delete it (the secrets store replaces files).
    fs::remove_file(&path).unwrap();
}

#[test]
fn a_restricted_temporary_file_renamed_over_the_real_one_stays_private() {
    // The way the core writes the secrets file: restrict a temporary file
    // before writing the secret into it, then rename it into place.
    let dir = tempfile::tempdir().unwrap();
    let target = file_with(dir.path(), "run-secrets.toml", b"old");
    let temp = file_with(dir.path(), ".run-secrets.toml.tmp", b"");
    restrict_to_owner(&temp).unwrap();
    fs::write(&temp, b"new = \"value\"").unwrap();
    fs::rename(&temp, &target).unwrap();
    assert!(is_owner_only(&target).unwrap());
    assert_eq!(fs::read(&target).unwrap(), b"new = \"value\"");
}

#[test]
fn a_restricted_file_moved_into_another_folder_stays_private() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    let path = file_with(dir.path(), "secrets.toml", b"x");
    restrict_to_owner(&path).unwrap();
    let moved = sub.join("secrets.toml");
    fs::rename(&path, &moved).unwrap();
    assert!(is_owner_only(&moved).unwrap());
}

#[test]
fn a_missing_path_is_an_error_for_both_calls() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.toml");
    assert_eq!(
        restrict_to_owner(&missing).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        is_owner_only(&missing).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(!missing.exists(), "restricting must not create the file");
}

#[test]
fn a_new_file_is_private_before_anything_is_written_and_never_replaces_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run-secrets.toml");
    let mut file = create_new(&path).unwrap();
    assert!(ide_private_file::is_owner_only(&file).unwrap());
    assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    file.write_all(b"token = \"s3cret\"\n").unwrap();
    drop(file);
    assert!(is_owner_only(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"token = \"s3cret\"\n");
    assert_eq!(
        create_new(&path).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path).unwrap(), b"token = \"s3cret\"\n");
}

#[test]
fn a_new_file_renamed_into_place_stays_private() {
    // The way the core writes the secrets file.
    let dir = tempfile::tempdir().unwrap();
    let target = file_with(dir.path(), "run-secrets.toml", b"old");
    let temp = dir.path().join(".run-secrets.tmp");
    let mut file = create_new(&temp).unwrap();
    file.write_all(b"new").unwrap();
    file.sync_all().unwrap();
    fs::rename(&temp, &target).unwrap();
    drop(file);
    assert!(is_owner_only(&target).unwrap());
    assert_eq!(fs::read(&target).unwrap(), b"new");
}

#[test]
fn folders_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        open_existing(dir.path()).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(create_new(dir.path()).is_err());
}

#[test]
fn many_files_are_each_restricted_independently() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..20)
        .map(|i| file_with(dir.path(), &format!("f{i}"), format!("{i}").as_bytes()))
        .collect();
    for path in paths.iter().step_by(2) {
        restrict_to_owner(path).unwrap();
    }
    for (i, path) in paths.iter().enumerate() {
        if i % 2 == 0 {
            assert!(is_owner_only(path).unwrap(), "{i}");
        }
        assert_eq!(fs::read(path).unwrap(), format!("{i}").as_bytes());
    }
}

#[test]
fn paths_with_spaces_and_non_ascii_names_work() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("my secrets ü 秘密");
    fs::create_dir(&sub).unwrap();
    let path = file_with(&sub, "run secrets é.toml", b"x");
    restrict_to_owner(&path).unwrap();
    assert!(is_owner_only(&path).unwrap());
}

#[test]
fn restricting_from_several_threads_at_once_is_safe() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), "secrets.toml", b"x");
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..25 {
                    restrict_to_owner(&path).unwrap();
                    assert!(is_owner_only(&path).unwrap());
                }
            });
        }
    });
    assert_eq!(fs::read(&path).unwrap(), b"x");
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn restricting_sets_mode_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s", b"x");
        chmod(&path, 0o777);
        restrict_to_owner(&path).unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn every_group_or_other_bit_makes_a_file_not_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s", b"x");
        for bit in [0o040, 0o020, 0o010, 0o004, 0o002, 0o001] {
            chmod(&path, 0o600 | bit);
            assert!(!is_owner_only(&path).unwrap(), "{bit:o}");
            restrict_to_owner(&path).unwrap();
            assert!(is_owner_only(&path).unwrap(), "{bit:o}");
            assert_eq!(mode(&path), 0o600);
        }
    }

    #[test]
    fn owner_only_modes_are_private_even_without_owner_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s", b"x");
        for owner in [0o400, 0o200, 0o600, 0o700] {
            chmod(&path, owner);
            assert!(is_owner_only(&path).unwrap(), "{owner:o}");
        }
        // A file its owner can neither read nor write opens only for the
        // superuser; anyone else gets `PermissionDenied`. It is never
        // reported as shared.
        chmod(&path, 0o000);
        match is_owner_only(&path) {
            Ok(private) => assert!(private),
            Err(err) => assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}"),
        }
        // `0200` can also be restricted (made `0600`).
        chmod(&path, 0o220);
        restrict_to_owner(&path).unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn links_and_special_files_are_refused_and_their_targets_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let target = file_with(dir.path(), "target", b"x");
        chmod(&target, 0o644);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            open_existing(&link).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(mode(&target), 0o644, "the link's target is not changed");
        // A new file is never created through a link.
        assert_eq!(
            create_new(&link).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let fifo = dir.path().join("fifo");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        // Refused without waiting for a writer.
        assert_eq!(
            open_existing(&fifo).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn the_open_file_is_changed_even_after_its_path_moves() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s", b"x");
        chmod(&path, 0o644);
        let file = open_existing(&path).unwrap();
        let moved = dir.path().join("moved");
        fs::rename(&path, &moved).unwrap();
        let other = file_with(dir.path(), "s", b"y");
        chmod(&other, 0o644);
        restrict(&file).unwrap();
        assert_eq!(mode(&moved), 0o600);
        assert_eq!(
            mode(&other),
            0o644,
            "the new file at the old path is untouched"
        );
    }

    #[test]
    fn a_default_new_file_under_a_permissive_umask_is_not_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s", b"x");
        chmod(&path, 0o644);
        assert!(!is_owner_only(&path).unwrap());
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::process::Command;

    /// Run icacls with `args` after the path; panic with its output on failure.
    fn icacls(path: &Path, args: &[&str]) -> String {
        let output = Command::new("icacls")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.status.success(),
            "icacls {args:?} failed: {text}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        text
    }

    /// The access entries icacls lists for `path` (one per line, the path
    /// itself removed from the first).
    fn entries(path: &Path) -> Vec<String> {
        let shown = path.display().to_string();
        icacls(path, &[])
            .lines()
            .map(|line| line.replacen(&shown, "", 1).trim().to_owned())
            .take_while(|line| !line.is_empty())
            .collect()
    }

    fn current_user() -> String {
        let output = Command::new("whoami").output().unwrap();
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .to_lowercase()
    }

    #[test]
    fn icacls_shows_one_full_access_entry_for_the_current_user() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        assert!(
            entries(&path).len() > 1,
            "a new file inherits several entries: {:?}",
            entries(&path)
        );
        restrict_to_owner(&path).unwrap();
        let entries = entries(&path);
        assert_eq!(entries.len(), 1, "{entries:?}");
        let entry = entries[0].to_lowercase();
        assert!(
            entry.starts_with(&current_user()),
            "{entry} vs {}",
            current_user()
        );
        assert!(
            entry.ends_with(":(f)"),
            "full access, nothing inherited: {entry}"
        );
    }

    #[test]
    fn a_handle_without_the_right_to_change_access_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        let plain = fs::File::open(&path).unwrap();
        let err = restrict(&plain).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        drop(plain);
        assert!(!is_owner_only(&path).unwrap(), "nothing was changed");
    }

    #[test]
    fn a_change_through_a_handle_without_read_control_never_claims_success_falsely() {
        use std::os::windows::fs::OpenOptionsExt;
        // WRITE_DAC without READ_CONTROL. Windows runners differ: owner
        // rights may let the list be set and read back (then `restrict`
        // succeeds), or `SetSecurityInfo` may need to read the descriptor
        // and fail. The invariant is that `restrict` never reports success
        // unless the file is owner-only afterwards.
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        let file = fs::OpenOptions::new()
            .access_mode(0x0004_0000)
            .open(&path)
            .unwrap();
        let result = restrict(&file);
        drop(file);
        let private = is_owner_only(&path).unwrap();
        match result {
            Ok(()) => assert!(private, "success without an owner-only list"),
            Err(err) => {
                eprintln!("refused through a WRITE_DAC-only handle: {err} (owner-only: {private})")
            }
        }
    }

    #[test]
    fn no_other_handle_can_read_a_new_file_while_it_is_being_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run-secrets.toml");
        let mut file = create_new(&path).unwrap();
        file.write_all(b"secret").unwrap();
        let err = fs::read(&path).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(32), "a sharing violation: {err}");
        drop(file);
        assert_eq!(fs::read(&path).unwrap(), b"secret");
    }

    #[test]
    fn reparse_points_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let target = file_with(dir.path(), "target", b"x");
        let link = dir.path().join("link");
        // Symbolic links need a privilege CI runners may lack; a junction
        // to a folder needs none and is a reparse point too.
        if std::os::windows::fs::symlink_file(&target, &link).is_ok() {
            assert_eq!(
                open_existing(&link).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        let junction = dir.path().join("junction");
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(dir.path())
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
        assert_eq!(
            open_existing(&junction).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn a_thousand_calls_leave_no_handles_behind() {
        fn handle_count() -> u64 {
            let output = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!("(Get-Process -Id {}).HandleCount", std::process::id()),
                ])
                .output()
                .unwrap();
            String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse()
                .unwrap()
        }
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        let file = open_existing(&path).unwrap();
        // Warm up (the first calls load security libraries).
        for _ in 0..10 {
            restrict(&file).unwrap();
        }
        let before = handle_count();
        for _ in 0..1000 {
            restrict(&file).unwrap();
            assert!(ide_private_file::is_owner_only(&file).unwrap());
        }
        let after = handle_count();
        // PowerShell's own query can move the count by a few; a leak of
        // one handle per call would add a thousand or more.
        assert!(after < before + 50, "{before} -> {after} handles");
    }

    #[test]
    fn a_new_file_that_inherits_its_folder_access_is_not_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        assert!(!is_owner_only(&path).unwrap());
    }

    #[test]
    fn every_way_of_widening_access_is_seen_and_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        // Everyone, Users, Authenticated Users, a deny entry for Everyone
        // (an extra entry even if it takes access away), and turning
        // inheritance back on.
        let widenings: &[&[&str]] = &[
            &["/grant", "*S-1-1-0:R"],
            &["/grant", "*S-1-5-32-545:(R)"],
            &["/grant", "*S-1-5-11:F"],
            &["/deny", "*S-1-1-0:W"],
            &["/inheritance:e"],
        ];
        for args in widenings {
            restrict_to_owner(&path).unwrap();
            assert!(is_owner_only(&path).unwrap());
            icacls(&path, args);
            assert!(
                !is_owner_only(&path).unwrap(),
                "{args:?} not seen: {:?}",
                entries(&path)
            );
            restrict_to_owner(&path).unwrap();
            assert!(
                is_owner_only(&path).unwrap(),
                "{args:?} not repaired: {:?}",
                entries(&path)
            );
            assert_eq!(entries(&path).len(), 1, "{args:?}");
        }
    }

    #[test]
    fn reduced_access_for_the_owner_is_not_owner_only() {
        // One entry for the user, protected, but read-only: the core could
        // not write it, so it is not the state restrict_to_owner makes.
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), "s.toml", b"x");
        restrict_to_owner(&path).unwrap();
        let user = current_user();
        icacls(&path, &["/grant:r", &format!("{user}:R")]);
        assert!(!is_owner_only(&path).unwrap(), "{:?}", entries(&path));
        restrict_to_owner(&path).unwrap();
        assert!(is_owner_only(&path).unwrap());
    }

    #[test]
    fn a_folder_that_grants_everyone_access_to_new_files_does_not_leak_into_a_restricted_file() {
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        fs::create_dir(&open).unwrap();
        // Everything created in `open` inherits read access for Everyone.
        icacls(&open, &["/grant", "*S-1-1-0:(OI)(CI)R"]);
        let path = file_with(&open, "s.toml", b"x");
        // (Names in icacls output are localised; check the effect instead.)
        assert!(!is_owner_only(&path).unwrap(), "{:?}", entries(&path));
        restrict_to_owner(&path).unwrap();
        assert!(is_owner_only(&path).unwrap());
        // Writing and renaming inside the folder keep it private.
        fs::write(&path, b"y").unwrap();
        let renamed = open.join("t.toml");
        fs::rename(&path, &renamed).unwrap();
        assert!(is_owner_only(&renamed).unwrap(), "{:?}", entries(&renamed));
    }
}
