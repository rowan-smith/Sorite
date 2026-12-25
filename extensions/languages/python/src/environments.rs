//! Project environments that live outside the project folder, found from
//! the project's own files without running anything: the Poetry
//! environment of a project (its name is computed the way Poetry computes
//! it), the conda environment an `environment.yml` names, and
//! `UV_PROJECT_ENVIRONMENT`. In-project folders (`.venv`, `venv`, `env`)
//! are found by the toolchain provider; installed interpreters (pyenv, uv,
//! conda bases and envs, system) by the shared toolchain service.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::providers::{Venv, inspect_venv};

/// Environments read per Poetry virtualenvs folder at most.
const MAX_POETRY_ENTRIES: usize = 2000;
/// Largest `environment.yml` read.
const MAX_ENVIRONMENT_FILE: u64 = 256 * 1024;

/// PEP 503 normalised name: lower case, runs of `-`, `_` and `.` become
/// one `-`.
pub(crate) fn canonical_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut separator = false;
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            separator = true;
        } else {
            if separator && !out.is_empty() {
                out.push('-');
            }
            separator = false;
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// The URL-safe base64 of 6 bytes: 8 characters, no padding.
fn base64_url_6(bytes: &[u8; 6]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(8);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        for shift in [18, 12, 6, 0] {
            out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
        }
    }
    out
}

/// The path text Poetry hashes: `os.path.normcase(os.path.realpath(cwd))`.
fn normalised_dir(dir: &Path) -> Option<String> {
    let real = std::fs::canonicalize(dir).ok()?;
    let text = real.to_string_lossy().into_owned();
    if cfg!(windows) {
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        Some(text.replace('/', "\\").to_lowercase())
    } else {
        Some(text)
    }
}

/// The prefix of the Poetry environment folders of the project `name` in
/// `dir`: `<sanitised name>-<8 characters of the folder's hash>`, followed
/// by `-py<major>.<minor>` (Poetry 2; `EnvManager.generate_env_name`).
pub(crate) fn poetry_env_prefix(name: &str, dir: &Path) -> Option<String> {
    let name: String = canonical_name(name)
        .chars()
        .map(|c| {
            if matches!(
                c,
                ' ' | '$' | '`' | '!' | '*' | '@' | '"' | '\\' | '\r' | '\n' | '\t'
            ) {
                '_'
            } else {
                c
            }
        })
        .take(42)
        .collect();
    let digest = Sha256::digest(normalised_dir(dir)?.as_bytes());
    let mut first = [0u8; 6];
    first.copy_from_slice(&digest[..6]);
    Some(format!("{name}-{}", base64_url_6(&first)))
}

/// Where Poetry keeps environments: `POETRY_VIRTUALENVS_PATH`, else
/// `virtualenvs` under `POETRY_CACHE_DIR` or the platform cache folder.
pub(crate) fn poetry_virtualenv_dirs() -> Vec<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(path) = var("POETRY_VIRTUALENVS_PATH") {
        return vec![path];
    }
    let cache = var("POETRY_CACHE_DIR").or_else(|| {
        if cfg!(windows) {
            var("LOCALAPPDATA").map(|d| d.join("pypoetry").join("Cache"))
        } else if cfg!(target_os = "macos") {
            var("HOME").map(|h| h.join("Library/Caches/pypoetry"))
        } else {
            var("XDG_CACHE_HOME")
                .or_else(|| var("HOME").map(|h| h.join(".cache")))
                .map(|c| c.join("pypoetry"))
        }
    });
    cache
        .map(|c| vec![c.join("virtualenvs")])
        .unwrap_or_default()
}

/// The Poetry environments of the project `name` in `dir`, newest Python
/// first, from the folders in `virtualenvs`.
pub(crate) fn poetry_envs(name: &str, dir: &Path, virtualenvs: &[PathBuf]) -> Vec<Venv> {
    let Some(prefix) = poetry_env_prefix(name, dir) else {
        return Vec::new();
    };
    let prefix = format!("{prefix}-py");
    let mut found: Vec<Venv> = Vec::new();
    for folder in virtualenvs {
        let Ok(read) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in read.flatten().take(MAX_POETRY_ENTRIES) {
            if entry.file_name().to_string_lossy().starts_with(&prefix)
                && let Some(venv) = inspect_venv(&entry.path())
            {
                found.push(venv);
            }
        }
    }
    found.sort_by(|a, b| b.dir.cmp(&a.dir));
    found
}

/// The environment name an `environment.yml` (or `.yaml`) in `dir` gives
/// (`name:` at the top level), if any.
pub(crate) fn conda_env_name(dir: &Path) -> Option<String> {
    ["environment.yml", "environment.yaml"]
        .iter()
        .find_map(|file| {
            let text =
                ide_language_api::support::read_small_file(&dir.join(file), MAX_ENVIRONMENT_FILE)?;
            text.lines().find_map(|line| {
                let value = line.strip_prefix("name:")?.trim();
                let value = value.split(" #").next().unwrap_or(value).trim();
                let value = value.trim_matches(|c| c == '"' || c == '\'');
                (!value.is_empty()).then(|| value.to_owned())
            })
        })
}

/// Whether `python` is the interpreter of the conda environment `name`
/// (`…/envs/<name>/bin/python`, or `…\envs\<name>\python.exe`).
pub(crate) fn is_conda_env(python: &Path, name: &str) -> bool {
    let mut parts = python.ancestors().skip(1);
    let first = parts.next();
    let env = if cfg!(windows) { first } else { parts.next() };
    env.is_some_and(|env| {
        env.file_name().is_some_and(|n| n == name)
            && env
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n == "envs")
    })
}

/// The conda environment `python` is the interpreter of: the folder with
/// `conda-meta`, beside it on Windows and above its `bin` elsewhere.
pub(crate) fn conda_env_of(python: &Path) -> Option<PathBuf> {
    python
        .ancestors()
        .skip(1)
        .take(2)
        .find(|dir| dir.join("conda-meta").is_dir())
        .map(Path::to_path_buf)
}

/// The folders activating `python`'s environment puts on `PATH`, first one
/// first. A virtual environment needs only its own folder; a conda one on
/// Windows keeps the libraries its packages load in several (the order of
/// `conda.activate`). Packages' activation scripts are not run.
pub(crate) fn activated_folders(python: &Path) -> Vec<PathBuf> {
    let Some(env) = conda_env_of(python) else {
        return Vec::new();
    };
    [
        "",
        "Library/mingw-w64/bin",
        "Library/usr/bin",
        "Library/bin",
        "Scripts",
        "bin",
    ]
    .iter()
    .map(|part| {
        part.split('/')
            .filter(|p| !p.is_empty())
            .fold(env.clone(), |d, p| d.join(p))
    })
    // The environment's own folder holds programs on Windows only.
    .filter(|dir| *dir != env || python.parent() == Some(env.as_path()))
    .filter(|dir| dir.is_dir())
    .collect()
}

/// The variables activation sets that name the environment.
pub(crate) fn activated_variables(python: &Path) -> Vec<(String, String)> {
    if let Some(env) = conda_env_of(python) {
        let name = env.file_name().map(|n| n.to_string_lossy().into_owned());
        return [
            Some(("CONDA_PREFIX".to_owned(), env.display().to_string())),
            name.map(|n| ("CONDA_DEFAULT_ENV".to_owned(), n)),
        ]
        .into_iter()
        .flatten()
        .collect();
    }
    crate::providers::venv_of(python)
        .map(|env| vec![("VIRTUAL_ENV".to_owned(), env.display().to_string())])
        .unwrap_or_default()
}

/// `UV_PROJECT_ENVIRONMENT` (relative to the project folder) when it is an
/// environment.
pub(crate) fn uv_project_env(project: &Path) -> Option<Venv> {
    let value = std::env::var_os("UV_PROJECT_ENVIRONMENT").filter(|v| !v.is_empty())?;
    inspect_venv(&project.join(PathBuf::from(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_normalised_like_pep_503() {
        assert_eq!(canonical_name("My.App_x"), "my-app-x");
        assert_eq!(canonical_name("a--b__c..d"), "a-b-c-d");
        assert_eq!(canonical_name("Plain"), "plain");
    }

    #[test]
    fn base64_matches_python() {
        // base64.urlsafe_b64encode(bytes([0xfb, 0xff, 0x00, 1, 2, 3]))
        assert_eq!(base64_url_6(&[0xfb, 0xff, 0x00, 1, 2, 3]), "-_8AAQID");
    }

    #[test]
    fn poetry_environments_are_found_by_their_computed_name() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("My_App");
        std::fs::create_dir_all(&project).unwrap();
        let prefix = poetry_env_prefix("My.App_x", &project).unwrap();
        assert!(prefix.starts_with("my-app-x-"), "{prefix}");
        assert_eq!(prefix.len(), "my-app-x-".len() + 8);
        // The hash is of the real path: the same folder through a link
        // gives the same name.
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&project, &link).unwrap();
            assert_eq!(poetry_env_prefix("My.App_x", &link).unwrap(), prefix);
        }
        let envs = dir.path().join("virtualenvs");
        for name in [format!("{prefix}-py3.12"), "other-AAAAAAAA-py3.12".into()] {
            let venv = envs.join(name);
            let bin = venv.join(if cfg!(windows) { "Scripts" } else { "bin" });
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(
                venv.join("pyvenv.cfg"),
                format!("home = {}\nversion_info = 3.12.1\n", bin.display()),
            )
            .unwrap();
            std::fs::write(
                bin.join(if cfg!(windows) {
                    "python.exe"
                } else {
                    "python"
                }),
                "",
            )
            .unwrap();
        }
        let found = poetry_envs("My.App_x", &project, std::slice::from_ref(&envs));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].dir.ends_with(format!("{prefix}-py3.12")));
        assert!(poetry_envs("Else", &project, &[envs]).is_empty());
    }

    #[test]
    fn conda_names_come_from_environment_yml() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(conda_env_name(dir.path()), None);
        std::fs::write(
            dir.path().join("environment.yml"),
            "# comment\nname: \"data-lab\"  # the env\nchannels:\n  - conda-forge\n",
        )
        .unwrap();
        assert_eq!(conda_env_name(dir.path()).as_deref(), Some("data-lab"));
        let python = if cfg!(windows) {
            PathBuf::from(r"C:\miniconda3\envs\data-lab\python.exe")
        } else {
            PathBuf::from("/opt/conda/envs/data-lab/bin/python")
        };
        assert!(is_conda_env(&python, "data-lab"));
        assert!(!is_conda_env(&python, "other"));
        let base = if cfg!(windows) {
            PathBuf::from(r"C:\miniconda3\python.exe")
        } else {
            PathBuf::from("/opt/conda/bin/python")
        };
        assert!(!is_conda_env(&base, "conda"));
    }
}
