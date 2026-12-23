//! Kept profiles (P4-025): profiles the person chose to keep, by name,
//! between sessions.
//!
//! A profile is kept only when the person asks. Its readable capture (the
//! converted one when the profiler needed a conversion) is copied into
//! its own owner-only folder under the cache (`profiles/<id>/`), beside a
//! small `profile.json` with the name and where it came from. Nothing in
//! it grants anything: a kept profile is read like an imported capture,
//! with no provider and nothing run. Kept profiles older than
//! `profiling.kept_days` and those past [`MAX_KEPT`] (oldest first) are
//! deleted when the list is read; deleting a kept profile deletes its
//! folder. Every file operation runs on a worker thread.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Kept profiles; the oldest past this are deleted.
pub const MAX_KEPT: usize = 32;
/// Longest name, in bytes.
pub const MAX_NAME: usize = 200;
/// The format version of `profile.json`.
const VERSION: u32 = 1;
const META: &str = "profile.json";
/// Largest `profile.json` read (located frames make it grow).
const MAX_META: u64 = 4 * 1024 * 1024;

/// What `profile.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Meta {
    pub version: u32,
    pub name: String,
    /// The profiler or format, as listed.
    pub profiler: String,
    /// `cpu` or `allocations` for a profiled run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Where it came from, in words (`run busy`, `imported x.cpuprofile`).
    pub from: String,
    /// The capture's file name inside the folder (its extension tells the
    /// format apart).
    pub capture: String,
    /// Seconds since 1970.
    pub kept_at: u64,
    /// The folder the profiled program ran in (relative frame paths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    /// Frame locations the language's provider found when the profile was
    /// read (at most `MAX_LOCATED_FRAMES`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub located: Vec<Located>,
}

/// A frame location found by a provider, by frame index; applied only
/// when the frame there still has this name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Located {
    pub frame: u32,
    pub name: String,
    pub file: String,
    pub line: Option<u32>,
}

impl Meta {
    pub fn kept_time(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.kept_at)
    }
}

/// A valid name, trimmed.
pub(crate) fn name(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() || t.len() > MAX_NAME || t.chars().any(char::is_control) {
        return Err(format!(
            "a profile's name is 1 to {MAX_NAME} bytes without control characters"
        ));
    }
    Ok(t.to_owned())
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Copy `capture` into a new owner-only folder under `base`, with `meta`.
pub(crate) fn keep(base: &Path, capture: &Path, mut meta: Meta) -> Result<PathBuf, String> {
    let file = capture
        .file_name()
        .ok_or("the capture has no file name")?
        .to_string_lossy()
        .into_owned();
    meta.capture = file.clone();
    std::fs::create_dir_all(base).map_err(|e| format!("{}: {e}", base.display()))?;
    let dir = base.join(format!("{:x}-{:x}", meta.kept_at, unique()));
    create_private_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let result = (|| {
        let target = dir.join(&file);
        std::fs::copy(capture, &target).map_err(|e| format!("could not copy the capture: {e}"))?;
        private(&target).map_err(|e| e.to_string())?;
        write_meta(&dir, &meta)
    })();
    if let Err(why) = result {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(why);
    }
    Ok(dir)
}

/// Give a kept profile a new name.
pub(crate) fn rename(dir: &Path, name: &str) -> Result<(), String> {
    let mut meta = read_meta(dir)?;
    meta.name = name.to_owned();
    write_meta(dir, &meta)
}

/// Delete a kept profile's folder.
pub(crate) fn remove(dir: &Path) -> Result<(), String> {
    std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// The kept profiles under `base`, newest first, after deleting those
/// older than `days` and those past [`MAX_KEPT`]; also how many were
/// deleted. Unreadable folders are skipped, never deleted.
pub(crate) fn list(base: &Path, days: u32, now: u64) -> (Vec<(PathBuf, Meta)>, usize) {
    let Ok(read) = std::fs::read_dir(base) else {
        return (Vec::new(), 0);
    };
    let mut found: Vec<(PathBuf, Meta)> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| read_meta(&p).ok().map(|m| (p, m)))
        .filter(|(p, m)| p.join(&m.capture).is_file())
        .collect();
    found.sort_by_key(|(_, m)| std::cmp::Reverse(m.kept_at));
    let horizon = now.saturating_sub(u64::from(days) * 86_400);
    let mut removed = 0;
    let mut kept = Vec::new();
    for (dir, meta) in found {
        if meta.kept_at < horizon || kept.len() >= MAX_KEPT {
            if remove(&dir).is_ok() {
                removed += 1;
            }
            continue;
        }
        kept.push((dir, meta));
    }
    (kept, removed)
}

fn read_meta(dir: &Path) -> Result<Meta, String> {
    let path = dir.join(META);
    let len = std::fs::metadata(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if len > MAX_META {
        return Err(format!("{} is too large", path.display()));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let meta: Meta = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.version != VERSION
        || name(&meta.name).is_err()
        || meta.located.len() > ide_languages::profiling::MAX_LOCATED_FRAMES
        || meta.capture.contains(['/', '\\'])
        || meta.capture.starts_with('.')
    {
        return Err(format!("{} is not a kept profile", path.display()));
    }
    Ok(meta)
}

fn write_meta(dir: &Path, meta: &Meta) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    let written = crate::fsio::replace_private_file(&dir.join(META), &text);
    #[cfg(not(unix))]
    let written = crate::fsio::replace_owned_file(&dir.join(META), &text);
    written.map_err(|e| e.to_string())
}

pub(crate) fn new_meta(name: String, profiler: String, kind: Option<&str>, from: String) -> Meta {
    Meta {
        version: VERSION,
        name,
        profiler,
        kind: kind.map(str::to_owned),
        from,
        capture: String::new(),
        kept_at: now_secs(),
        home: None,
        located: Vec::new(),
    }
}

fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as u64);
    (nanos << 16) ^ NEXT.fetch_add(1, Ordering::Relaxed) ^ u64::from(std::process::id())
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    // The cache folder is in the person's own profile.
    std::fs::create_dir(dir)
}

#[cfg(unix)]
fn private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn private(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_profiles_are_listed_renamed_expired_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("profiles");
        let capture = dir.path().join("p.cpuprofile");
        std::fs::write(&capture, "{}").unwrap();
        let meta = new_meta("First".into(), "Node".into(), Some("cpu"), "run a".into());
        let kept = keep(&base, &capture, meta.clone()).unwrap();
        assert!(kept.join("p.cpuprofile").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&kept), 0o700);
            assert_eq!(mode(&kept.join("p.cpuprofile")), 0o600);
            assert_eq!(mode(&kept.join(META)), 0o600);
        }
        rename(&kept, "Renamed").unwrap();
        let now = now_secs();
        let (list_now, removed) = list(&base, 30, now);
        assert_eq!(removed, 0);
        assert_eq!(list_now[0].1.name, "Renamed");
        // Past the retention: deleted when listed.
        let (later, removed) = list(&base, 30, now + 31 * 86_400);
        assert!(later.is_empty());
        assert_eq!(removed, 1);
        assert!(!kept.exists());
        // Past the count: the oldest go.
        for i in 0..MAX_KEPT + 2 {
            let mut m = meta.clone();
            m.kept_at = now - (MAX_KEPT + 2 - i) as u64;
            keep(&base, &capture, m).unwrap();
        }
        let (bounded, removed) = list(&base, 30, now);
        assert_eq!(bounded.len(), MAX_KEPT);
        assert_eq!(removed, 2);
        // A folder with a foreign or broken file is skipped, not deleted.
        let foreign = base.join("foreign");
        std::fs::create_dir_all(&foreign).unwrap();
        std::fs::write(foreign.join(META), "{\"version\": 9}").unwrap();
        assert_eq!(list(&base, 30, now).0.len(), MAX_KEPT);
        assert!(foreign.exists());
        assert!(name("  ").is_err());
        assert!(name("a\u{7}b").is_err());
        assert_eq!(name(" Baseline ").unwrap(), "Baseline");
    }
}
