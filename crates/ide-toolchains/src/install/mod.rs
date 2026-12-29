//! Sorite-managed tool installations (Phase 3 task 013C).
//!
//! A [`Plan`] says what would be fetched, from where, how large, under
//! which licence and where it goes; the host shows it in a native
//! confirmation. [`install`] then downloads to the content-addressed
//! cache (resuming), verifies the pinned SHA-256 (and the vendor's
//! checksum list where the catalogue asks), unpacks to a staging folder,
//! writes a manifest with provenance and renames the folder into
//! `<root>/<tool>/<version>-<arch>/` in one step. A journal records each
//! stage so [`recover`] can clean up or roll back after a crash; one OS
//! lock per tool-version serialises windows and processes. Nothing is
//! run, nothing outside the layout's folders is written, and no system
//! state (PATH, profiles, registry) changes.

pub mod catalogue;
pub mod fetch;
pub mod relocate;
pub mod store;
pub mod unpack;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use catalogue::{Archive, Artifact, Catalogue, CatalogueTool, Class, Source};
use fetch::{FetchError, Fetcher, Progress, Want};
use store::{InstallLock, Journal, Key, Layout, LockAttempt, Manifest};
use unpack::{UnpackError, UnpackLimits};

use crate::model::{Arch, Os};

/// What an approved install would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub key: Key,
    pub os: Os,
    pub source: Source,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub sha512: Option<String>,
    pub licence: String,
    pub licence_review: String,
    pub destination: PathBuf,
    /// How the download is protected, in words for the confirmation.
    pub verification: String,
    pub archive: Archive,
    pub strip: usize,
    pub bin: String,
    /// The vendor checksum list fetched and compared at install time.
    pub cross_check: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    UnknownTool(String),
    /// Not downloadable: discover-only, or guided to the vendor's page.
    NotDownloadable {
        class: Class,
        guide: Option<String>,
    },
    NoRelease(String),
    NoArtifact {
        version: String,
        platform: String,
    },
    /// The source is not enabled in settings.
    SourceDisabled(String),
    Unsafe(String),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownTool(t) => write!(f, "{t} is not in Sorite's tool catalogue"),
            Self::NotDownloadable {
                class: Class::Guided,
                guide,
            } => write!(
                f,
                "this tool is installed with the vendor's own installer{}",
                guide
                    .as_deref()
                    .map(|g| format!(": {g}"))
                    .unwrap_or_default()
            ),
            Self::NotDownloadable { .. } => {
                f.write_str("Sorite only finds existing installations of this tool")
            }
            Self::NoRelease(v) => write!(f, "version {v} is not in the catalogue"),
            Self::NoArtifact { version, platform } => {
                write!(f, "version {version} has no download for {platform}")
            }
            Self::SourceDisabled(s) => write!(
                f,
                "downloads from {s} are not enabled (settings: [toolchains] sources)"
            ),
            Self::Unsafe(why) => write!(f, "refused: {why}"),
        }
    }
}

/// The machine an installation is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
    /// `gnu` or `musl` on Linux.
    pub libc: Option<String>,
}

impl Platform {
    pub fn current() -> Option<Self> {
        Some(Self {
            os: Os::current(),
            arch: Arch::current()?,
            libc: cfg!(target_os = "linux").then(|| {
                if cfg!(target_env = "musl") {
                    "musl"
                } else {
                    "gnu"
                }
                .to_owned()
            }),
        })
    }

    fn label(&self) -> String {
        format!(
            "{}-{}{}",
            self.os.label(),
            self.arch.label(),
            self.libc
                .as_deref()
                .map(|l| format!("-{l}"))
                .unwrap_or_default()
        )
    }
}

/// The plan for `tool` at `version` (newest catalogued when `None`).
pub fn plan(
    catalogue: &Catalogue,
    layout: &Layout,
    tool: &str,
    version: Option<&str>,
    platform: &Platform,
    enabled_sources: &[String],
) -> Result<Plan, PlanError> {
    let entry: &CatalogueTool = catalogue
        .tool(tool)
        .ok_or_else(|| PlanError::UnknownTool(tool.to_owned()))?;
    if !matches!(entry.class, Class::Download) {
        return Err(PlanError::NotDownloadable {
            class: entry.class,
            guide: entry.guide.clone(),
        });
    }
    let release = match version {
        Some(v) => entry.releases.iter().find(|r| r.version == v),
        None => entry.releases.first(),
    }
    .ok_or_else(|| PlanError::NoRelease(version.unwrap_or("(any)").to_owned()))?;
    let artifact: &Artifact = release
        .artifacts
        .iter()
        .find(|a| {
            a.os == platform.os
                && a.arch == platform.arch
                && (a.libc.is_none() || a.libc == platform.libc)
        })
        .ok_or_else(|| PlanError::NoArtifact {
            version: release.version.clone(),
            platform: platform.label(),
        })?;
    let source = entry
        .source
        .as_deref()
        .and_then(|s| catalogue.source(s))
        .ok_or_else(|| PlanError::Unsafe("no source".into()))?;
    if !source.enabled_by_default && !enabled_sources.iter().any(|s| s == &source.id) {
        return Err(PlanError::SourceDisabled(source.id.clone()));
    }
    let key = Key {
        tool: entry.tool.clone(),
        version: release.version.clone(),
        arch: artifact.arch,
        libc: artifact.libc.clone(),
    };
    if !key.is_safe() {
        return Err(PlanError::Unsafe(format!("{key:?}")));
    }
    let verification = if artifact.sha512.is_some() {
        format!(
            "SHA-256 pinned in Sorite's catalogue and the vendor's SHA-512 from {}; the vendor does not sign the archive in a scheme Sorite verifies",
            artifact.checksums
        )
    } else if artifact.cross_check {
        format!(
            "SHA-256 pinned in Sorite's catalogue and checked against {} at install time; the vendor does not sign the archive in a scheme Sorite verifies",
            artifact.checksums
        )
    } else {
        format!(
            "SHA-256 pinned in Sorite's catalogue (taken from {}); the vendor does not sign the archive in a scheme Sorite verifies",
            artifact.checksums
        )
    };
    Ok(Plan {
        destination: layout.install_dir(&key),
        key,
        os: artifact.os,
        source: source.clone(),
        url: artifact.url.clone(),
        size: artifact.size,
        sha256: artifact.sha256.to_ascii_lowercase(),
        sha512: artifact.sha512.as_ref().map(|h| h.to_ascii_lowercase()),
        licence: entry.licence.clone(),
        licence_review: entry.licence_review.clone(),
        verification,
        archive: artifact.archive,
        strip: artifact.strip,
        bin: artifact.bin.clone(),
        cross_check: artifact.cross_check.then(|| artifact.checksums.clone()),
    })
}

/// A stage of an operation, for progress and crash-injection tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    Waiting,
    Downloading,
    Verifying,
    Unpacking,
    Placing,
    Removing,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Unpacking => "unpacking",
            Self::Placing => "placing",
            Self::Removing => "removing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    Fetch(FetchError),
    Unpack(UnpackError),
    /// The archive has no executables folder where the catalogue says.
    Layout(String),
    /// Other windows or processes use the tool; it was not removed.
    InUse(Vec<String>),
    /// Another window is working on this tool-version.
    Busy,
    NotInstalled,
    Io(String),
    Cancelled,
    /// Crash injection (tests): stopped without cleaning up.
    Crashed(Stage),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fetch(e) => e.fmt(f),
            Self::Unpack(e) => e.fmt(f),
            Self::Layout(why) => write!(f, "unexpected archive layout: {why}"),
            Self::InUse(users) => write!(f, "in use by {}", users.join(", ")),
            Self::Busy => f.write_str("another window is installing or removing this tool"),
            Self::NotInstalled => f.write_str("not installed by Sorite"),
            Self::Io(why) => write!(f, "{why}"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Crashed(stage) => write!(f, "stopped at {}", stage.label()),
        }
    }
}

impl From<FetchError> for InstallError {
    fn from(e: FetchError) -> Self {
        match e {
            FetchError::Cancelled => Self::Cancelled,
            e => Self::Fetch(e),
        }
    }
}

impl From<UnpackError> for InstallError {
    fn from(e: UnpackError) -> Self {
        match e {
            UnpackError::Cancelled => Self::Cancelled,
            e => Self::Unpack(e),
        }
    }
}

fn io(e: std::io::Error) -> InstallError {
    InstallError::Io(e.to_string())
}

/// How an operation is driven.
pub struct Control<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(Stage, Option<Progress>) + Sync),
    /// No data for this long: the download stops (and resumes later).
    pub stall: Duration,
    pub limits: UnpackLimits,
    /// Tests: return `true` to stop dead at a stage, as if the process
    /// died there.
    pub crash: &'a (dyn Fn(Stage) -> bool + Sync),
}

impl std::fmt::Debug for Control<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("stall", &self.stall)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Installed(Manifest),
    /// Another window (or an earlier run) already installed it.
    AlreadyInstalled(Manifest),
    /// Repair replaced an installation; `damaged` lists what verification found.
    Repaired {
        manifest: Manifest,
        damaged: Vec<String>,
    },
}

fn checkpoint(control: &Control<'_>, stage: Stage) -> Result<(), InstallError> {
    if control.cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(InstallError::Cancelled);
    }
    if (control.crash)(stage) {
        return Err(InstallError::Crashed(stage));
    }
    (control.progress)(stage, None);
    Ok(())
}

fn take_lock(
    layout: &Layout,
    key: &Key,
    control: &Control<'_>,
) -> Result<InstallLock, InstallError> {
    (control.progress)(Stage::Waiting, None);
    let stop = || control.cancel.load(std::sync::atomic::Ordering::Relaxed);
    store::lock(layout, &key.file_stem(), &stop)
        .map_err(io)?
        .ok_or(InstallError::Cancelled)
}

/// Install (or, with `repair`, re-verify and replace) a planned tool.
pub fn install(
    plan: &Plan,
    layout: &Layout,
    fetcher: &dyn Fetcher,
    control: &Control<'_>,
    repair: bool,
) -> Result<Outcome, InstallError> {
    let key = &plan.key;
    let _lock = take_lock(layout, key, control)?;
    // One of an earlier folder is moved first, or changed where it is.
    let former = relocate::home(layout, key)?;
    let everything = layout;
    let layout = former.as_ref().map_or(layout, |(l, _)| l);
    recover_key(layout, key);
    let target = layout.install_dir(key);
    let existing = Manifest::read(&target);
    if !repair && let Some(m) = existing.clone() {
        return Ok(Outcome::AlreadyInstalled(m));
    }
    if repair && existing.is_none() {
        return Err(InstallError::NotInstalled);
    }
    let damaged = if repair {
        verify(&target).unwrap_or_else(|e| vec![e])
    } else {
        Vec::new()
    };

    checkpoint(control, Stage::Downloading)?;
    store::record(
        layout,
        key,
        Journal::Fetching {
            sha256: plan.sha256.clone(),
        },
    )
    .map_err(io)?;
    let want = Want {
        url: &plan.url,
        host: &plan.source.host,
        sha256: &plan.sha256,
        sha512: plan.sha512.as_deref(),
        size: plan.size,
    };
    let progress = |p: Progress| (control.progress)(Stage::Downloading, Some(p));
    let archive = match fetch::download(
        fetcher,
        layout,
        &want,
        control.cancel,
        control.stall,
        &progress,
    ) {
        Ok(a) => a,
        Err(e) => {
            store::clear(layout, key);
            return Err(e.into());
        }
    };
    checkpoint(control, Stage::Verifying)?;
    if let Some(list) = &plan.cross_check
        && let Err(e) = cross_check(fetcher, plan, list)
    {
        let _ = std::fs::remove_file(&archive);
        store::clear(layout, key);
        return Err(e.into());
    }

    checkpoint(control, Stage::Unpacking)?;
    std::fs::create_dir_all(layout.staging()).map_err(io)?;
    let staging = store::unique_sibling(&layout.staging().join(key.file_stem()), "staging");
    store::record(
        layout,
        key,
        Journal::Unpacking {
            staging: staging.clone(),
        },
    )
    .map_err(io)?;
    let unpacked = match unpack::unpack(
        &archive,
        plan.archive,
        plan.strip,
        &staging,
        control.limits,
        control.cancel,
    ) {
        Ok(u) => u,
        Err(e) => {
            let _ = store::remove_tree(&staging);
            store::clear(layout, key);
            return Err(e.into());
        }
    };
    if (control.crash)(Stage::Unpacking) {
        return Err(InstallError::Crashed(Stage::Unpacking));
    }
    let manifest = Manifest {
        format: store::MANIFEST_FORMAT,
        tool: key.tool.clone(),
        version: key.version.clone(),
        os: plan.os,
        arch: key.arch,
        libc: key.libc.clone(),
        source: plan.source.id.clone(),
        url: plan.url.clone(),
        sha256: plan.sha256.clone(),
        size: plan.size,
        licence: plan.licence.clone(),
        verification: plan.verification.clone(),
        installed_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        bin: plan.bin.clone(),
        files: unpacked.files.len() as u64,
        bytes: unpacked.bytes,
    };
    let finish = (|| {
        if !staging.join(&plan.bin).is_dir() {
            return Err(InstallError::Layout(format!("no {} folder", plan.bin)));
        }
        store::write_files(&staging, &unpacked.files).map_err(io)?;
        manifest.write(&staging).map_err(io)
    })();
    if let Err(e) = finish {
        let _ = store::remove_tree(&staging);
        store::clear(layout, key);
        return Err(e);
    }

    checkpoint(control, Stage::Placing)?;
    std::fs::create_dir_all(target.parent().unwrap_or(&layout.root)).map_err(io)?;
    let previous = target
        .exists()
        .then(|| store::unique_sibling(&layout.trash().join(key.file_stem()), "old"));
    store::record(
        layout,
        key,
        Journal::Placing {
            staging: staging.clone(),
            target: target.clone(),
            previous: previous.clone(),
        },
    )
    .map_err(io)?;
    if let Some(prev) = &previous {
        std::fs::create_dir_all(layout.trash()).map_err(io)?;
        store::rename_retrying(&target, prev).map_err(io)?;
        if (control.crash)(Stage::Placing) {
            return Err(InstallError::Crashed(Stage::Placing));
        }
    }
    if let Err(e) = store::rename_retrying(&staging, &target) {
        if let Some(prev) = &previous {
            let _ = store::rename_retrying(prev, &target);
        }
        let _ = store::remove_tree(&staging);
        store::clear(layout, key);
        return Err(io(e));
    }
    if let Some(prev) = &previous {
        let _ = store::remove_tree(prev);
    }
    store::clear(layout, key);
    relocate::drop_old_downloads(everything, SystemTime::now());
    Ok(if repair {
        Outcome::Repaired { manifest, damaged }
    } else {
        Outcome::Installed(manifest)
    })
}

fn cross_check(fetcher: &dyn Fetcher, plan: &Plan, list: &str) -> Result<(), FetchError> {
    let text = fetch::fetch_text(fetcher, &plan.source.host, list, 1 << 20)?;
    let name = plan.url.rsplit('/').next().unwrap_or_default();
    let listed = text.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name).then(|| hash.to_ascii_lowercase())
    });
    match listed {
        Some(h) if h == plan.sha256 => Ok(()),
        Some(h) => Err(FetchError::ChecksumList(format!(
            "{list} lists {h} for {name}, the catalogue pins {}",
            plan.sha256
        ))),
        None => Err(FetchError::ChecksumList(format!(
            "{list} does not list {name}"
        ))),
    }
}

/// Re-verify every installed file against the recorded size and hash;
/// returns the damaged or missing files (empty: intact).
pub fn verify(install: &Path) -> Result<Vec<String>, String> {
    if Manifest::read(install).is_none() {
        return Err("no install manifest".into());
    }
    let files = store::read_files(install).map_err(|e| format!("file list: {e}"))?;
    let never = AtomicBool::new(false);
    let mut damaged = Vec::new();
    for f in files {
        let path = install.join(&f.path);
        let ok = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == f.size)
            && fetch::sha256_of(&path, &never).is_ok_and(|h| h == f.sha256);
        if !ok {
            damaged.push(f.path);
        }
    }
    Ok(damaged)
}

/// Remove an installation. `users` are the things that use it now
/// (running services, tasks); removal is refused while there are any.
pub fn remove(
    layout: &Layout,
    key: &Key,
    users: &[String],
    control: &Control<'_>,
) -> Result<(), InstallError> {
    if !users.is_empty() {
        return Err(InstallError::InUse(users.to_vec()));
    }
    let _lock = match store::try_lock(layout, &key.file_stem()).map_err(io)? {
        LockAttempt::Held(l) => l,
        LockAttempt::Busy => return Err(InstallError::Busy),
    };
    let former = relocate::home(layout, key)?;
    let everything = layout;
    let layout = former.as_ref().map_or(layout, |(l, _)| l);
    recover_key(layout, key);
    let target = layout.install_dir(key);
    if Manifest::read(&target).is_none() {
        return Err(InstallError::NotInstalled);
    }
    // Whoever started them: another window, a terminal, a debug session.
    let programs = relocate::programs_in(&target);
    if !programs.is_empty() {
        return Err(InstallError::InUse(programs));
    }
    checkpoint(control, Stage::Removing)?;
    std::fs::create_dir_all(layout.trash()).map_err(io)?;
    let trash = store::unique_sibling(&layout.trash().join(key.file_stem()), "removed");
    store::record(
        layout,
        key,
        Journal::Removing {
            target: target.clone(),
            trash: trash.clone(),
        },
    )
    .map_err(io)?;
    // On Windows a running executable cannot be moved: report it as in use.
    store::rename_retrying(&target, &trash).map_err(|e| {
        store::clear(layout, key);
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            InstallError::InUse(vec![format!("a running program ({e})")])
        } else {
            io(e)
        }
    })?;
    if (control.crash)(Stage::Removing) {
        return Err(InstallError::Crashed(Stage::Removing));
    }
    store::remove_tree(&trash).map_err(io)?;
    store::clear(layout, key);
    relocate::drop_old_downloads(everything, SystemTime::now());
    Ok(())
}

/// What recovery did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovery {
    pub cleaned: Vec<String>,
    /// Entries left because another process holds their lock.
    pub busy: usize,
}

/// Finish or undo what interrupted operations left behind. Partial
/// downloads stay for resume; staging folders and half-removed trees go;
/// an interrupted replacement is rolled back.
pub fn recover(layout: &Layout) -> Recovery {
    let mut report = recover_in(layout);
    if let Some(former) = layout.former() {
        let there = recover_in(&former);
        report.cleaned.extend(there.cleaned);
        report.busy += there.busy;
    }
    report
}

fn recover_in(layout: &Layout) -> Recovery {
    let mut report = Recovery::default();
    for (path, entry) in store::entries(layout) {
        let Some(entry) = entry else {
            let _ = std::fs::remove_file(&path);
            report
                .cleaned
                .push(format!("damaged journal entry {}", path.display()));
            continue;
        };
        match store::try_lock(layout, &entry.key.file_stem()) {
            Ok(LockAttempt::Held(_lock)) => {
                if let Some(what) = undo(layout, &entry.key, &entry.stage) {
                    report.cleaned.push(what);
                }
                store::clear(layout, &entry.key);
            }
            _ => report.busy += 1,
        }
    }
    // Staging and trash folders no journal entry speaks for.
    for dir in [layout.staging(), layout.trash()] {
        let Ok(list) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in list.flatten().take(1024) {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.rsplitn(3, '.').nth(2).unwrap_or_default().to_owned();
            if let Ok(LockAttempt::Held(_lock)) = store::try_lock(layout, &stem)
                && store::remove_tree(&e.path()).is_ok()
            {
                report
                    .cleaned
                    .push(format!("left-over {}", e.path().display()));
            }
        }
    }
    report
}

/// Recovery for one key, under its lock.
fn recover_key(layout: &Layout, key: &Key) {
    let path = store::journal_path(layout, key);
    if let Ok(text) = store::read_bounded(&path, 64 * 1024)
        && let Ok(entry) = toml::from_str::<store::JournalEntry>(&text)
    {
        undo(layout, key, &entry.stage);
    }
    store::clear(layout, key);
}

fn undo(layout: &Layout, key: &Key, stage: &Journal) -> Option<String> {
    let inside = |p: &Path| p.starts_with(&layout.root);
    match stage {
        Journal::Fetching { .. } => None,
        Journal::Unpacking { staging } if inside(staging) => {
            store::remove_tree(staging).ok()?;
            Some(format!("interrupted unpacking of {}", key.file_stem()))
        }
        Journal::Placing {
            staging,
            target,
            previous,
        } if inside(staging) && inside(target) && previous.as_deref().is_none_or(inside) => {
            let placed = Manifest::read(target).is_some();
            match previous {
                Some(prev) if !placed && prev.exists() => {
                    let _ = store::remove_tree(target);
                    store::rename_retrying(prev, target).ok()?;
                }
                Some(prev) => {
                    let _ = store::remove_tree(prev);
                }
                None => {}
            }
            let _ = store::remove_tree(staging);
            Some(format!("interrupted placing of {}", key.file_stem()))
        }
        Journal::Removing { target, trash } if inside(target) && inside(trash) => {
            store::remove_tree(trash).ok()?;
            Some(format!("interrupted removal of {}", key.file_stem()))
        }
        _ => Some(format!(
            "ignored journal entry outside {}",
            layout.root.display()
        )),
    }
}

/// Installations found under the layout (complete ones only).
pub fn installed(layout: &Layout) -> Vec<(PathBuf, Manifest)> {
    let mut out = installed_in(layout);
    if let Some(former) = layout.former() {
        out.extend(installed_in(&former));
    }
    out
}

fn installed_in(layout: &Layout) -> Vec<(PathBuf, Manifest)> {
    let mut out = Vec::new();
    let Ok(tools) = std::fs::read_dir(&layout.root) else {
        return out;
    };
    for tool in tools.flatten().take(256) {
        if tool.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(versions) = std::fs::read_dir(tool.path()) else {
            continue;
        };
        for v in versions.flatten().take(256) {
            if let Some(m) = Manifest::read(&v.path()) {
                out.push((v.path(), m));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Shared handle for the fetcher (core keeps one).
pub type SharedFetcher = Arc<dyn Fetcher>;

/// The variable probes use for the managed installations' folder
/// (`roots = ["$SORITE_TOOLCHAINS/node/*"]`, `origin = "managed"`).
pub const MANAGED_VAR: &str = "SORITE_TOOLCHAINS";
/// The earlier folder, where a tool may still be; discovery looks for
/// every [`MANAGED_VAR`] location there too.
pub const FORMER_VAR: &str = "SORITE_TOOLCHAINS_FORMER";

/// Set the variables probes find managed installations with.
pub fn set_probe_vars(host: &mut crate::Host, layout: &Layout) {
    host.set_var(MANAGED_VAR, &layout.root.to_string_lossy());
    if let Some(former) = layout.former() {
        host.set_var(FORMER_VAR, &former.root.to_string_lossy());
    }
}
