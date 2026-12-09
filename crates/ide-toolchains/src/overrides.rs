//! Workspace and project overrides: `.sorite/toolchains.toml` in a
//! workspace folder (workspace scope) or in a project folder below one
//! (project scope). User overrides come from the user's settings.
//!
//! ```toml
//! [[override]]
//! tool = "python"
//! path = ".venv/bin/python3"   # relative to the folder holding .sorite
//! ```
//!
//! The file is workspace content: the caller applies it only to folders
//! the user trusts to run programs, and reports it otherwise.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::discover::Override;
use crate::model::OverrideScope;

/// The override file, relative to its folder.
pub const OVERRIDE_FILE: &str = ".sorite/toolchains.toml";
/// Larger files are refused.
pub const MAX_OVERRIDE_FILE_BYTES: u64 = 64 * 1024;
/// Overrides read from one file.
pub const MAX_OVERRIDES_PER_FILE: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, rename = "override")]
    overrides: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    tool: String,
    path: PathBuf,
}

/// Overrides in `folder`'s override file: `Ok(None)` when it has none.
pub fn read(folder: &Path, scope: OverrideScope) -> Result<Option<Vec<Override>>, String> {
    let file = folder.join(OVERRIDE_FILE);
    let meta = match std::fs::metadata(&file) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    if !meta.is_file() {
        return Err(format!("{} is not a file", file.display()));
    }
    if meta.len() > MAX_OVERRIDE_FILE_BYTES {
        return Err(format!(
            "{} is larger than {} KiB",
            file.display(),
            MAX_OVERRIDE_FILE_BYTES / 1024
        ));
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    parse(&text, folder, scope)
        .map(Some)
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// Parse an override file whose relative paths are under `folder`.
pub fn parse(text: &str, folder: &Path, scope: OverrideScope) -> Result<Vec<Override>, String> {
    let file: File = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    if file.overrides.len() > MAX_OVERRIDES_PER_FILE {
        return Err(format!("more than {MAX_OVERRIDES_PER_FILE} overrides"));
    }
    file.overrides
        .into_iter()
        .map(|e| {
            if e.tool.is_empty() || e.tool.len() > 64 {
                return Err(format!("tool id {:?} is not valid", e.tool));
            }
            let path = if e.path.is_absolute() {
                e.path
            } else {
                crate::discover::normalize(&folder.join(e.path))
            };
            Ok(Override {
                tool: e.tool,
                scope,
                path,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_resolve_against_their_folder_and_refuse_unknown_keys() {
        let folder = Path::new("/ws/app");
        let got = parse(
            "[[override]]\ntool = \"python\"\npath = \".venv/bin/python3\"\n\n[[override]]\ntool = \"node\"\npath = \"/opt/node/bin/node\"\n",
            folder,
            OverrideScope::Project,
        )
        .unwrap();
        assert_eq!(got[0].path, Path::new("/ws/app/.venv/bin/python3"));
        assert_eq!(got[0].scope, OverrideScope::Project);
        assert_eq!(got[1].path, Path::new("/opt/node/bin/node"));
        assert!(
            parse(
                "[[override]]\ntool = \"x\"\npath = \"a\"\nrun = \"rm\"\n",
                folder,
                OverrideScope::Workspace
            )
            .is_err()
        );
        assert!(
            parse(
                "[[override]]\ntool = \"\"\npath = \"a\"\n",
                folder,
                OverrideScope::Workspace
            )
            .is_err()
        );
        let many = "[[override]]\ntool = \"x\"\npath = \"a\"\n".repeat(MAX_OVERRIDES_PER_FILE + 1);
        assert!(parse(&many, folder, OverrideScope::Workspace).is_err());
    }

    #[test]
    fn a_missing_file_is_no_overrides() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path(), OverrideScope::Workspace).unwrap(), None);
        std::fs::create_dir_all(dir.path().join(".sorite")).unwrap();
        std::fs::write(
            dir.path().join(OVERRIDE_FILE),
            "x".repeat(MAX_OVERRIDE_FILE_BYTES as usize + 1),
        )
        .unwrap();
        assert!(read(dir.path(), OverrideScope::Workspace).is_err());
    }
}
