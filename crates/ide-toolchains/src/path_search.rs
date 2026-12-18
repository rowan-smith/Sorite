//! Program lookup in an explicit `PATH` value. The caller passes the
//! value, so lookups are deterministic and never read the process
//! environment here.

use std::ffi::OsStr;
use std::path::PathBuf;

/// Find `program` in the absolute entries of a `PATH` value. Relative
/// entries are ignored so a workspace folder can never supply the program.
/// On Windows a folder's `.exe` comes first, then its `.cmd` and `.bat`
/// launchers: npm, pnpm, Yarn and Maven install their commands as these.
pub fn find_on_path(program: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let names: Vec<String> = SUFFIXES
        .iter()
        .map(|suffix| format!("{program}{suffix}"))
        .collect();
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            names
                .iter()
                .map(|name| dir.join(name))
                .find(|candidate| candidate.is_file())
        })
}

#[cfg(windows)]
const SUFFIXES: &[&str] = &[".exe", ".cmd", ".bat"];
#[cfg(not(windows))]
const SUFFIXES: &[&str] = &[""];

/// The newest `<stem>-<major>` program on `PATH` (for example
/// `lldb-dap-18`, as Debian and Ubuntu name versioned LLVM tools), when no
/// unversioned name exists.
pub fn find_versioned_on_path(stem: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let prefix = format!("{stem}-");
    let mut best: Option<(u32, PathBuf)> = None;
    for dir in std::env::split_paths(path_var?).filter(|dir| dir.is_absolute()) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten().take(10_000) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let name = name
                .strip_suffix(std::env::consts::EXE_SUFFIX)
                .unwrap_or(&name)
                .to_owned();
            let Some(major) = name
                .strip_prefix(&prefix)
                .and_then(|v| v.parse::<u32>().ok())
            else {
                continue;
            };
            let path = entry.path();
            if path.is_file() && best.as_ref().is_none_or(|(m, _)| major > *m) {
                best = Some((major, path));
            }
        }
    }
    best.map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Command launchers count on Windows, after an `.exe` in the same
    /// folder; an earlier folder wins.
    #[cfg(windows)]
    #[test]
    fn windows_finds_cmd_and_bat_launchers() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::write(a.join("pnpm.cmd"), "").unwrap();
        std::fs::write(b.join("pnpm.exe"), "").unwrap();
        std::fs::write(b.join("mvn.cmd"), "").unwrap();
        std::fs::write(b.join("mvn.exe"), "").unwrap();
        std::fs::write(b.join("old.bat"), "").unwrap();
        let path_var = std::env::join_paths([a.clone(), b.clone()]).unwrap();
        assert_eq!(
            find_on_path("pnpm", Some(&path_var)),
            Some(a.join("pnpm.cmd"))
        );
        assert_eq!(
            find_on_path("mvn", Some(&path_var)),
            Some(b.join("mvn.exe"))
        );
        assert_eq!(
            find_on_path("old", Some(&path_var)),
            Some(b.join("old.bat"))
        );
        assert_eq!(find_on_path("none", Some(&path_var)), None);
    }

    #[test]
    fn programs_are_found_on_absolute_path_entries_only() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let exe = bin.join(format!("dotnet{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&exe, "").unwrap();
        let path_var = std::env::join_paths([bin.clone()]).unwrap();
        assert_eq!(find_on_path("dotnet", Some(&path_var)), Some(exe.clone()));
        // A relative entry (such as `.` inside a workspace) is never searched,
        // even when it names the same folder.
        #[cfg(unix)]
        {
            let cwd = std::env::current_dir().unwrap();
            let mut relative = PathBuf::new();
            for _ in cwd.components().skip(1) {
                relative.push("..");
            }
            relative.push(bin.strip_prefix("/").unwrap());
            assert!(
                relative.join(exe.file_name().unwrap()).is_file(),
                "same file, relative entry"
            );
            let relative = std::env::join_paths([relative]).unwrap();
            assert_eq!(find_on_path("dotnet", Some(&relative)), None);
        }
    }
}
