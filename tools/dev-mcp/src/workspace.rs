//! Which folder a development session works on (P4-034B).
//!
//! By default Sorite gets its own copy of a fixture. A trial runner that
//! compares agents needs the agent and Sorite to see the same files, so
//! it may hand over the folder of one trial instead. That folder stays
//! the runner's: the adapter checks it, opens it and leaves it.

use std::path::{Path, PathBuf};

/// The file that marks a disposable workspace. Sorite looks for it before
/// honouring the operator's `--bridge` options.
pub const MARKER: &str = ".sorite-dogfood-fixture";
/// First word of the marker in a trial folder; the trial's name follows.
const TRIAL: &str = "sorite-trial/1";
/// Most entries looked at for links that leave the trial folder.
const MAX_ENTRIES: usize = 100_000;

/// What the operator asked for on the command line (never the agent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Copy this folder into a new temporary workspace.
    Copy(PathBuf),
    /// Work in the folder of this trial, which its runner owns.
    Trial { folder: PathBuf, name: String },
}

/// Check a trial folder; the path to open. Refused unless the runner
/// marked it for exactly this trial, it is named by its real path, it is
/// not (in) a repository checkout, nothing in it links outside, and the
/// programs that check it are not in it.
pub fn trial_folder(folder: &Path, name: &str, programs: &[&Path]) -> Result<PathBuf, String> {
    let shown = folder.display();
    let real = std::fs::canonicalize(folder).map_err(|e| format!("{shown}: {e}"))?;
    if !folder.is_absolute() || plain(&real) != folder {
        return Err(format!(
            "{shown} is not the folder's real path (links and relative paths are refused)"
        ));
    }
    let marker = real.join(MARKER);
    let marked = std::fs::symlink_metadata(&marker)
        .ok()
        .filter(|meta| meta.is_file() && meta.len() <= 256)
        .and_then(|_| std::fs::read_to_string(&marker).ok())
        .ok_or_else(|| format!("{shown} is not a trial folder (no {MARKER} file)"))?;
    if name.is_empty() || marked.trim_end() != format!("{TRIAL} {name}") {
        return Err(format!("{shown} is not the folder of trial `{name}`"));
    }
    if let Some(checkout) = real.ancestors().find(|a| a.join(".git").exists()) {
        return Err(format!(
            "{shown} is in the repository checkout {}",
            checkout.display()
        ));
    }
    for program in programs {
        let program =
            std::fs::canonicalize(program).map_err(|e| format!("{}: {e}", program.display()))?;
        if program.starts_with(&real) {
            return Err(format!(
                "{} is inside the trial folder, where the agent could replace it",
                program.display()
            ));
        }
    }
    links_stay_inside(&real)?;
    Ok(folder.to_owned())
}

/// `path` without the `\\?\` prefix Windows gives a canonical path.
fn plain(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|p| p.strip_prefix(r"\\?\"))
        .filter(|p| !p.starts_with("UNC"))
        .map_or_else(|| path.to_owned(), PathBuf::from)
}

fn links_stay_inside(root: &Path) -> Result<(), String> {
    let mut folders = vec![root.to_owned()];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        let entries =
            std::fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(format!(
                    "the trial folder has more than {MAX_ENTRIES} entries"
                ));
            }
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_symlink()
                && !std::fs::canonicalize(&path).is_ok_and(|to| to.starts_with(root))
            {
                return Err(format!("{} links outside the trial folder", path.display()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("dev-mcp-trial-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(path.join("work/src")).unwrap();
            std::fs::write(path.join("program"), "").unwrap();
            let real = plain(&std::fs::canonicalize(&path).unwrap());
            std::fs::write(real.join("work").join(MARKER), "sorite-trial/1 t-1\n").unwrap();
            Self(real)
        }

        fn check(&self, folder: &Path, name: &str) -> Result<PathBuf, String> {
            trial_folder(folder, name, &[&self.0.join("program")])
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_the_marked_folder_of_the_named_trial_is_opened() {
        let f = Folder::new("marked");
        let work = f.0.join("work");
        assert_eq!(f.check(&work, "t-1").unwrap(), work);
        assert!(f.check(&work, "t-2").unwrap_err().contains("trial `t-2`"));
        assert!(f.check(&work, "").is_err());
        assert!(f.check(&f.0, "t-1").unwrap_err().contains("no .sorite"));
        assert!(f.check(&work.join("src"), "t-1").is_err());
        assert!(f.check(&work.join("../work"), "t-1").is_err(), "not real");
        assert!(f.check(Path::new("work"), "t-1").is_err());
        // A copy's marker names no trial.
        std::fs::write(work.join(MARKER), "disposable copy (sorite-dev-mcp)\n").unwrap();
        assert!(f.check(&work, "t-1").is_err());
    }

    #[test]
    fn a_checkout_and_replaceable_programs_are_refused() {
        let f = Folder::new("checkout");
        let work = f.0.join("work");
        std::fs::write(work.join("sorite"), "").unwrap();
        let inside = trial_folder(&work, "t-1", &[&work.join("sorite")]).unwrap_err();
        assert!(inside.contains("could replace it"), "{inside}");
        // In a worktree `.git` is a file.
        std::fs::write(f.0.join(".git"), "gitdir: elsewhere\n").unwrap();
        let refused = f.check(&work, "t-1").unwrap_err();
        assert!(refused.contains("repository checkout"), "{refused}");
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused_where_they_leave_the_folder() {
        use std::os::unix::fs::symlink;
        let f = Folder::new("links");
        let work = f.0.join("work");
        symlink(&work, f.0.join("alias")).unwrap();
        assert!(f.check(&f.0.join("alias"), "t-1").is_err());
        symlink("src", work.join("inside")).unwrap();
        assert!(f.check(&work, "t-1").is_ok());
        symlink(f.0.join("program"), work.join("src/out")).unwrap();
        let refused = f.check(&work, "t-1").unwrap_err();
        assert!(refused.contains("links outside"), "{refused}");
        std::fs::remove_file(work.join("src/out")).unwrap();
        // The marker itself is a file, never a link to one.
        std::fs::rename(work.join(MARKER), work.join("marker")).unwrap();
        symlink("marker", work.join(MARKER)).unwrap();
        assert!(f.check(&work, "t-1").is_err());
    }
}
