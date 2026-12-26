//! Sorite-managed tool installations (task 013C) in the session: plans,
//! remembered consent per source, install/repair/remove jobs on worker
//! threads with progress and cancellation, recovery after a crash, and
//! rediscovery when a job finishes. The host confirms natively before a
//! download (naming the host) unless the user remembered consent for that
//! source; the WebView never decides.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ide_toolchains::install::catalogue::Catalogue;
use ide_toolchains::install::fetch::{Fetcher, HttpFetcher, Progress};
use ide_toolchains::install::relocate::Relocation;
use ide_toolchains::install::store::{Key, Layout, Manifest};
use ide_toolchains::install::unpack::UnpackLimits;
use ide_toolchains::install::{self, Control, InstallError, Outcome, Plan, Platform, Stage};
use serde::{Deserialize, Serialize};

use super::Ide;

/// Jobs kept (finished ones are dropped oldest first).
pub const MAX_JOBS: usize = 16;
/// Jobs running at once; more are refused (downloads inside them are
/// limited to two at a time anyway).
pub const MAX_RUNNING: usize = 4;
const CONSENT_FORMAT: u32 = 1;
const MAX_CONSENT_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobAction {
    Install,
    Repair,
    Remove,
}

/// One install, repair or removal, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobView {
    pub id: u64,
    pub action: JobAction,
    pub key: Key,
    pub stage: Option<Stage>,
    pub bytes: u64,
    pub total: u64,
    /// `None` while running; `Ok(summary)` or `Err(reason)` when done.
    pub result: Option<Result<String, String>>,
}

struct Job {
    view: JobView,
    cancel: Arc<AtomicBool>,
}

enum Message {
    Progress {
        id: u64,
        stage: Stage,
        progress: Option<Progress>,
    },
    Done {
        id: u64,
        result: Result<String, String>,
    },
    /// Kept downloads were deleted.
    Cleared,
}

/// Settings-independent state of managed installations.
pub(crate) struct ManagedState {
    pub(crate) layout: Layout,
    relocation: Relocation,
    catalogue: Arc<Catalogue>,
    fetcher: Arc<dyn Fetcher>,
    platform: Option<Platform>,
    jobs: Vec<Job>,
    next_id: u64,
    version: u64,
    recovered: bool,
    /// Sources the user said not to ask about again.
    consent: Vec<String>,
    consent_path: PathBuf,
    stall: Duration,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl crate::subsystem::Subsystem for ManagedState {
    /// A download or an installation stops at its next step; what it left
    /// is settled at the next start (`install::recover`).
    fn shutdown(&mut self) {
        for job in &self.jobs {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// Where managed tools and downloads live: the machine's local data and
/// cache folders. Until P4-037 both were in the configuration folder; a
/// chosen configuration folder still keeps everything together.
pub fn layout_for(paths: &crate::config::ConfigPaths) -> Layout {
    let data = paths.data_base();
    let former_cache = paths.dir.join("cache").join("toolchains");
    let cache = match data == paths.dir && paths.cache_base() == paths.dir.join("cache") {
        true => former_cache.clone(),
        // On Windows the cache and data folders are one: not "toolchains".
        false => paths.cache_base().join("downloads"),
    };
    Layout::new(data.join("toolchains"), cache)
        .with_former(paths.dir.join("toolchains"), former_cache)
}

/// What the person is told when installed tools moved: something outside
/// Sorite may name the old folder.
pub(crate) fn relocation_notice(layout: &Layout, done: &Relocation) -> Option<crate::Notice> {
    let (from, _) = done.moved.first()?;
    let former = from.parent()?.parent()?;
    Some(crate::Notice::Info(format!(
        "The tools Sorite installed are now in {}. Your choices follow them. A program of your \
         own that uses them from {} needs the new folder.",
        layout.root.display(),
        former.display()
    )))
}

/// Test and embedding hooks for [`ManagedState`].
#[derive(Clone)]
pub struct ManagedOptions {
    pub catalogue: Option<Arc<Catalogue>>,
    pub fetcher: Option<Arc<dyn Fetcher>>,
    pub platform: Option<Platform>,
    /// No data for this long stops a download (it resumes next time).
    pub stall: Duration,
    /// Other folders than [`layout_for`]'s.
    pub layout: Option<Layout>,
}

impl Default for ManagedOptions {
    fn default() -> Self {
        Self {
            catalogue: None,
            fetcher: None,
            platform: None,
            stall: Duration::from_secs(60),
            layout: None,
        }
    }
}

impl std::fmt::Debug for ManagedOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManagedOptions")
            .field("platform", &self.platform)
            .field("stall", &self.stall)
            .finish_non_exhaustive()
    }
}

impl ManagedState {
    /// `relocation`: what [`relocate`](install::relocate::relocate) did
    /// with `layout` at this start.
    pub(crate) fn new(
        config_dir: &Path,
        layout: Layout,
        relocation: Relocation,
        options: ManagedOptions,
    ) -> Self {
        let (tx, rx) = channel();
        let consent_path = config_dir.join("toolchain-consent.toml");
        Self {
            layout,
            relocation,
            catalogue: options
                .catalogue
                .unwrap_or_else(|| Arc::new(Catalogue::bundled())),
            fetcher: options
                .fetcher
                .unwrap_or_else(|| Arc::new(HttpFetcher::new())),
            platform: options.platform.or_else(Platform::current),
            jobs: Vec::new(),
            next_id: 1,
            version: 0,
            recovered: false,
            consent: load_consent(&consent_path),
            consent_path,
            stall: options.stall,
            tx,
            rx,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ConsentFile {
    format: u32,
    #[serde(default)]
    sources: Vec<String>,
}

fn load_consent(path: &Path) -> Vec<String> {
    let Ok(text) = ide_toolchains::install::store::read_text(path, MAX_CONSENT_BYTES) else {
        return Vec::new();
    };
    match toml::from_str::<ConsentFile>(&text) {
        Ok(f) if f.format == CONSENT_FORMAT => f.sources.into_iter().take(64).collect(),
        _ => Vec::new(),
    }
}

/// A plan as the UI and the native confirmation show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanView {
    pub plan: Plan,
    /// The user remembered consent for this source: no confirmation.
    pub remembered: bool,
}

/// Everything the managed-installations view shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedView {
    pub root: PathBuf,
    pub installed: Vec<(PathBuf, Manifest)>,
    pub jobs: Vec<JobView>,
    /// Remembered sources.
    pub consent: Vec<String>,
    /// Sources enabled in settings.
    pub enabled: Vec<String>,
    /// Tools in the catalogue: (tool, class, newest version, guide).
    pub catalogue: Vec<CatalogueEntry>,
    /// Bytes of downloads kept to repair tools without the network.
    pub downloads: u64,
    /// Installations still in the folder an earlier Sorite used, and why.
    pub kept: Vec<(PathBuf, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub tool: String,
    pub ecosystem: String,
    pub class: ide_toolchains::install::catalogue::Class,
    pub versions: Vec<String>,
    pub licence: String,
    pub source: Option<String>,
    pub guide: Option<String>,
}

impl Ide {
    /// Downloads and installs still running (read by the resource
    /// monitor).
    pub(crate) fn managed_jobs_running(&self) -> usize {
        self.managed
            .jobs
            .iter()
            .filter(|j| j.view.result.is_none())
            .count()
    }

    fn managed_recover(&mut self) {
        if !self.managed.recovered {
            self.managed.recovered = true;
            let report = install::recover(&self.managed.layout);
            for what in report.cleaned {
                log::info!("toolchains: recovered {what}");
            }
        }
    }

    /// The managed installations, jobs and catalogue (reads the
    /// installation folder; bounded).
    pub fn managed_toolchains(&mut self) -> ManagedView {
        self.managed_recover();
        let catalogue = self
            .managed
            .catalogue
            .tools
            .iter()
            .map(|t| CatalogueEntry {
                tool: t.tool.clone(),
                ecosystem: t.ecosystem.clone(),
                class: t.class,
                versions: t.releases.iter().map(|r| r.version.clone()).collect(),
                licence: t.licence.clone(),
                source: t.source.clone(),
                guide: t.guide.clone(),
            })
            .collect();
        ManagedView {
            root: self.managed.layout.root.clone(),
            installed: install::installed(&self.managed.layout),
            jobs: self.managed.jobs.iter().map(|j| j.view.clone()).collect(),
            consent: self.managed.consent.clone(),
            enabled: self.settings.toolchains.sources.clone(),
            catalogue,
            downloads: install::relocate::downloads_size(&self.managed.layout),
            kept: self
                .managed
                .relocation
                .kept
                .iter()
                .filter(|(dir, _)| dir.is_dir())
                .cloned()
                .collect(),
        }
    }

    pub fn managed_version(&self) -> u64 {
        self.managed.version
    }

    /// What installing `tool` (at `version`, newest when `None`) would do.
    pub fn toolchain_plan(&self, tool: &str, version: Option<&str>) -> Result<PlanView, String> {
        let platform = self
            .managed
            .platform
            .as_ref()
            .ok_or("this machine's architecture is not supported")?;
        let plan = install::plan(
            &self.managed.catalogue,
            &self.managed.layout,
            tool,
            version,
            platform,
            &self.settings.toolchains.sources,
        )
        .map_err(|e| e.to_string())?;
        let remembered = self.managed.consent.contains(&plan.source.id);
        Ok(PlanView { plan, remembered })
    }

    /// Start installing (or repairing) `tool`. `confirmed`: the host showed
    /// the plan in a native confirmation and the user accepted; without
    /// it, the source's consent must have been remembered. `remember`
    /// stores consent for the source.
    pub fn toolchain_install(
        &mut self,
        tool: &str,
        version: Option<&str>,
        repair: bool,
        confirmed: bool,
        remember: bool,
    ) -> Result<u64, String> {
        let view = self.toolchain_plan(tool, version)?;
        if !confirmed && !view.remembered {
            return Err("downloads need your confirmation".into());
        }
        if remember && !view.remembered {
            self.remember_source(&view.plan.source.id)?;
        }
        let action = if repair {
            JobAction::Repair
        } else {
            JobAction::Install
        };
        self.start_job(action, view.plan.key.clone(), Some(view.plan))
    }

    /// Remove a managed installation; refused while a language service
    /// runs from it.
    pub fn toolchain_remove(&mut self, key: &Key) -> Result<u64, String> {
        let installed = install::installed(&self.managed.layout);
        let Some((dir, _)) = installed.into_iter().find(|(_, m)| m.key() == *key) else {
            return Err("not installed by Sorite".into());
        };
        let users: Vec<String> = self
            .services
            .live_commands()
            .into_iter()
            .filter(|(_, command)| command.starts_with(&dir))
            .map(|(k, _)| format!("language server {}", k.server_id))
            .collect();
        if !users.is_empty() {
            return Err(InstallError::InUse(users).to_string());
        }
        self.start_job(JobAction::Remove, key.clone(), None)
    }

    pub fn toolchain_cancel(&mut self, id: u64) {
        if let Some(j) = self.managed.jobs.iter().find(|j| j.view.id == id) {
            j.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Delete the downloads kept for repairs, on a worker; the view's
    /// version moves when it is done.
    pub fn toolchain_clear_downloads(&mut self) -> Result<(), String> {
        let layout = self.managed.layout.clone();
        let tx = self.managed.tx.clone();
        let waker = Arc::clone(&self.waker);
        std::thread::Builder::new()
            .name("toolchain-downloads".into())
            .spawn(move || {
                let freed = install::relocate::clear_downloads(&layout);
                log::info!("toolchains: deleted {freed} bytes of kept downloads");
                let _ = tx.send(Message::Cleared);
                waker();
            })
            .map(drop)
            .map_err(|e| format!("could not start: {e}"))
    }

    /// Forget remembered consent for a source.
    pub fn toolchain_forget_source(&mut self, source: &str) -> Result<(), String> {
        self.managed.consent.retain(|s| s != source);
        self.save_consent()
    }

    fn remember_source(&mut self, source: &str) -> Result<(), String> {
        if !self.managed.consent.iter().any(|s| s == source) {
            self.managed.consent.push(source.to_owned());
        }
        self.save_consent()
    }

    fn save_consent(&mut self) -> Result<(), String> {
        let file = ConsentFile {
            format: CONSENT_FORMAT,
            sources: self.managed.consent.clone(),
        };
        let text = toml::to_string(&file).map_err(|e| e.to_string())?;
        if let Some(parent) = self.managed.consent_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        ide_toolchains::install::store::write_text(&self.managed.consent_path, &text)
            .map_err(|e| format!("{}: {e}", self.managed.consent_path.display()))?;
        self.managed.version += 1;
        self.mark(crate::invalidations::Invalidation::Toolchains);
        Ok(())
    }

    fn start_job(
        &mut self,
        action: JobAction,
        key: Key,
        plan: Option<Plan>,
    ) -> Result<u64, String> {
        self.managed_recover();
        let running = self
            .managed
            .jobs
            .iter()
            .filter(|j| j.view.result.is_none())
            .count();
        if running >= MAX_RUNNING {
            return Err(format!("{MAX_RUNNING} installations are already running"));
        }
        if self
            .managed
            .jobs
            .iter()
            .any(|j| j.view.result.is_none() && j.view.key == key)
        {
            return Err("this tool is already being changed".into());
        }
        while self.managed.jobs.len() >= MAX_JOBS {
            let Some(i) = self
                .managed
                .jobs
                .iter()
                .position(|j| j.view.result.is_some())
            else {
                break;
            };
            self.managed.jobs.remove(i);
        }
        let id = self.managed.next_id;
        self.managed.next_id += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let layout = self.managed.layout.clone();
        let fetcher = Arc::clone(&self.managed.fetcher);
        let tx = self.managed.tx.clone();
        let waker = Arc::clone(&self.waker);
        let stall = self.managed.stall;
        let flag = Arc::clone(&cancel);
        let job_key = key.clone();
        let job_key_label = (key.tool.clone(), key.version.clone());
        std::thread::Builder::new()
            .name("toolchain-install".into())
            .spawn(move || {
                let last = Mutex::new(std::time::Instant::now());
                let progress_tx = Mutex::new(tx.clone());
                let progress = |stage: Stage, progress: Option<Progress>| {
                    // At most ten updates a second reach the session.
                    let mut at = last.lock().unwrap_or_else(|p| p.into_inner());
                    if progress.is_some() && at.elapsed() < Duration::from_millis(100) {
                        return;
                    }
                    *at = std::time::Instant::now();
                    let tx = progress_tx.lock().unwrap_or_else(|p| p.into_inner());
                    let _ = tx.send(Message::Progress {
                        id,
                        stage,
                        progress,
                    });
                    waker();
                };
                let never = |_: Stage| false;
                let control = Control {
                    cancel: &flag,
                    progress: &progress,
                    stall,
                    limits: UnpackLimits::default(),
                    crash: &never,
                };
                let result = match (action, plan) {
                    (JobAction::Remove, _) => install::remove(&layout, &job_key, &[], &control)
                        .map(|()| "removed".to_owned()),
                    (_, Some(plan)) => install::install(
                        &plan,
                        &layout,
                        fetcher.as_ref(),
                        &control,
                        action == JobAction::Repair,
                    )
                    .map(|o| match o {
                        Outcome::Installed(m) => format!("installed in {} files", m.files),
                        Outcome::AlreadyInstalled(_) => "already installed".to_owned(),
                        Outcome::Repaired { damaged, .. } if damaged.is_empty() => {
                            "verified and replaced".to_owned()
                        }
                        Outcome::Repaired { damaged, .. } => {
                            format!("repaired {} damaged files", damaged.len())
                        }
                    }),
                    (_, None) => Err(InstallError::NotInstalled),
                };
                let _ = tx.send(Message::Done {
                    id,
                    result: result.map_err(|e| e.to_string()),
                });
                waker();
            })
            .map_err(|e| format!("could not start: {e}"))?;
        self.managed.jobs.push(Job {
            view: JobView {
                id,
                action,
                key,
                stage: None,
                bytes: 0,
                total: 0,
                result: None,
            },
            cancel,
        });
        self.managed.version += 1;
        self.mark(crate::invalidations::Invalidation::Toolchains);
        let verb = match action {
            JobAction::Install => "Installing",
            JobAction::Repair => "Repairing",
            JobAction::Remove => "Removing",
        };
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("toolchains"),
            format!("{verb} {} {}", job_key_label.0, job_key_label.1),
            "Starting",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        spec.awaited = true;
        self.notify_operation(spec, Some(crate::notifications::Operation::Install(id)));
        Ok(id)
    }

    /// One installation job, while it is kept.
    pub fn managed_job(&self, id: u64) -> Option<JobView> {
        self.managed
            .jobs
            .iter()
            .find(|j| j.view.id == id)
            .map(|j| j.view.clone())
    }

    /// Take job updates (owner thread, bounded bookkeeping); a finished
    /// job triggers rediscovery so 013A sees the change.
    pub(crate) fn managed_tick(&mut self) {
        let mut finished = false;
        let mut changed = false;
        while let Ok(m) = self.managed.rx.try_recv() {
            changed = true;
            match m {
                Message::Cleared => {}
                Message::Progress {
                    id,
                    stage,
                    progress,
                } => {
                    if let Some(j) = self.managed.jobs.iter_mut().find(|j| j.view.id == id) {
                        j.view.stage = Some(stage);
                        if let Some(p) = progress {
                            j.view.bytes = p.bytes;
                            j.view.total = p.total;
                        }
                    }
                }
                Message::Done { id, result } => {
                    if let Some(j) = self.managed.jobs.iter_mut().find(|j| j.view.id == id) {
                        j.view.result = Some(result);
                        finished = true;
                    }
                }
            }
        }
        if changed {
            self.managed.version += 1;
            self.mark(crate::invalidations::Invalidation::Toolchains);
        }
        if finished {
            self.toolchains_refresh();
        }
    }

    /// Whether jobs are running (the session keeps polling).
    pub fn managed_busy(&self) -> bool {
        self.managed.jobs.iter().any(|j| j.view.result.is_none())
    }
}
