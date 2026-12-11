//! Owner-only files on the platform the tests run on.
//!
//! Every platform: a restricted file reports private, stays private when
//! restricted again, keeps its contents, stays readable and writable by its
//! owner, stays private across a rename in the same folder, and a missing
//! path is an error. Unix checks every group/other bit; Windows widens the
//! access list with `icacls` in all the ways a folder or another program
//! can and checks each is seen and repaired, and that `icacls` itself shows
//! one entry for the current user.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ide_private_file::{is_owner_only, restrict_to_owner};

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
        for owner in [0o400, 0o600, 0o700, 0o000] {
            chmod(&path, owner);
            assert!(is_owner_only(&path).unwrap(), "{owner:o}");
        }
        chmod(&path, 0o600);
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
        assert!(
            entries(&path)
                .iter()
                .any(|e| e.contains("Everyone") || e.contains("S-1-1-0"))
        );
        restrict_to_owner(&path).unwrap();
        assert!(is_owner_only(&path).unwrap());
        // Writing and renaming inside the folder keep it private.
        fs::write(&path, b"y").unwrap();
        let renamed = open.join("t.toml");
        fs::rename(&path, &renamed).unwrap();
        assert!(is_owner_only(&renamed).unwrap(), "{:?}", entries(&renamed));
    }

    #[test]
    fn a_folder_cannot_be_reported_private_by_mistake() {
        // The calls are for files, but a folder must not read as private
        // just because the call worked on it.
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_owner_only(dir.path()).unwrap());
    }
}
