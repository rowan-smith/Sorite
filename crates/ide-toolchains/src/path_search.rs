//! Program lookup in an explicit `PATH` value. The caller passes the
//! value, so lookups are deterministic and never read the process
//! environment here.

use std::ffi::OsStr;
use std::path::PathBuf;

/// Find `program` in the absolute entries of a `PATH` value. Relative
/// entries are ignored so a workspace folder can never supply the program.
pub fn find_on_path(program: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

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
