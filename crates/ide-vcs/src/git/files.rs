//! Small, bounded file reads and Git configuration lookups. No process
//! is started and no include or command is followed.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Rule and configuration files larger than this are not read.
pub const MAX_RULE_FILE_BYTES: u64 = 1024 * 1024;

/// Read a regular file (not through a link) of at most `limit` bytes.
pub(crate) fn read_bounded(file: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(file).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > limit {
        log::warn!("{} is larger than {limit} bytes; not read", file.display());
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(file)
        .ok()?
        .take(limit)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// The global excludes file Git would use: `core.excludesFile` in the
/// user's configuration, else `$XDG_CONFIG_HOME/git/ignore`.
pub(crate) fn git_global_excludes_file() -> Option<PathBuf> {
    let home = dirs::home_dir();
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let configs = [
        xdg.as_ref().map(|x| x.join("git").join("config")),
        home.as_ref().map(|h| h.join(".gitconfig")),
    ];
    let mut configured = None;
    // Later files win, as in Git (~/.gitconfig after the XDG file).
    for config in configs.into_iter().flatten() {
        if let Some(text) = read_bounded(&config, MAX_RULE_FILE_BYTES)
            && let Some(value) =
                config_value(&String::from_utf8_lossy(&text), "core", "excludesfile")
        {
            configured = Some(value);
        }
    }
    match configured {
        Some(value) => {
            let value = value.trim_matches('"');
            let path = match value.strip_prefix("~/") {
                Some(rest) => home?.join(rest),
                None => PathBuf::from(value),
            };
            path.is_absolute().then_some(path)
        }
        None => xdg.map(|x| x.join("git").join("ignore")),
    }
}

/// `key` in `[section]` of a Git configuration file (last one wins; no
/// includes, no subsections).
pub(crate) fn config_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current = String::new();
    let mut value = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            current = rest
                .split([']', ' ', '"'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            continue;
        }
        if current != section {
            continue;
        }
        let (k, v) = match line.split_once('=') {
            Some((k, v)) => (k.trim(), v.trim()),
            None => (line, "true"),
        };
        if k.eq_ignore_ascii_case(key) {
            let v = v.split(['#', ';']).next().unwrap_or("").trim();
            value = Some(v.to_owned());
        }
    }
    value
}

pub(crate) fn config_bool(text: &str, section: &str, key: &str) -> Option<bool> {
    config_value(text, section, key)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1"))
}

/// `fs::canonicalize`, but on Windows without the `\\?\` prefix for
/// ordinary drive paths, so it matches the spelling workspace roots use.
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    let canonical = fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        if let Some(text) = canonical.to_str()
            && let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
            && rest.len() < 260
        {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(canonical)
}

/// Resolve a path written in a Git file (`gitdir:`, `commondir`): an
/// absolute one as is, a relative one against `base`.
pub(crate) fn resolve(base: &Path, written: &str) -> PathBuf {
    let written = PathBuf::from(written.trim());
    if written.is_absolute() {
        written
    } else {
        base.join(written)
    }
}

/// The storage a `.git` file points to (`gitdir: <path>`).
pub(crate) fn pointer_target(dot_git: &Path) -> Option<PathBuf> {
    let text = read_bounded(dot_git, 64 * 1024)?;
    let target = String::from_utf8_lossy(&text)
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:").map(|p| p.trim().to_owned()))?;
    let base = dot_git.parent()?;
    let target = resolve(base, &target);
    Some(canonicalize(&target).unwrap_or(target))
}

/// The common storage of a git directory (`commondir`, for linked
/// worktrees), else the directory itself.
pub(crate) fn common_dir(git_dir: &Path) -> PathBuf {
    read_bounded(&git_dir.join("commondir"), 64 * 1024)
        .map(|t| {
            let p = resolve(git_dir, &String::from_utf8_lossy(&t));
            canonicalize(&p).unwrap_or(p)
        })
        .unwrap_or_else(|| git_dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_values_are_read_per_section() {
        let text = "[core]\n\tignorecase = true ; note\n[extensions]\n\tobjectFormat = sha256\n[other]\nignorecase = false\n";
        assert_eq!(config_bool(text, "core", "ignorecase"), Some(true));
        assert_eq!(
            config_value(text, "extensions", "objectformat").as_deref(),
            Some("sha256")
        );
        assert_eq!(config_value(text, "core", "excludesfile"), None);
    }
}
