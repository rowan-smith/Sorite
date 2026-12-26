//! Toolchain discovery in the core (Phase 3 task 013A): one lazy,
//! cancellable background service over `ide-toolchains`.
//!
//! Nothing runs until an ecosystem is needed: when project discovery
//! finds a project of that ecosystem's languages, when a Git repository
//! is found, or when the toolchain listing is asked for. Each run takes
//! the active ecosystems' probes on a worker thread and produces an
//! immutable snapshot; a newer generation cancels the older run, whose
//! result is dropped. Rediscovery happens on request and when the
//! watcher reports a change to a version file the probes name, never on
//! a timer. A binary inside a workspace folder is run (to read its
//! version) only when that folder has execution permission. The login
//! shell's environment is imported only when the user turned it on.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

use ide_toolchains::install::store::Layout;
use ide_toolchains::launch::{self, ImportError, Imported, LaunchEnvironment};
use ide_toolchains::{
    CachingRunner, Diagnostic, Host, Options, Override, OverrideScope, Probes, Problem, Snapshot,
    SupervisedRunner, ToolKind, overrides,
};

use super::Ide;
use crate::trust::Permission;

/// Ecosystem of Git's probes.
pub const GIT_ECOSYSTEM: &str = "git";

/// The contract a toolchain probe set names in its provider header.
pub const PROBES_CONTRACT_ID: &str = "sorite.toolchain.probes";

/// The probe format this build reads, as a contract version.
pub const PROBES_CONTRACT: ide_contracts::wire::ContractVersion =
    ide_contracts::wire::ContractVersion::new(ide_toolchains::probe::FORMAT as u16, 0);

/// The registration header of a compiled-in probe set:
/// `sorite.toolchains/<ecosystem>`, version = its probe format.
pub fn probe_header(
    probes: &Probes,
) -> Result<ide_contracts::wire::ProviderHeader, ide_contracts::wire::ContractError> {
    use ide_contracts::wire::{ContractId, ContractVersion, Origin, ProviderHeader, QualifiedId};
    let version = u16::try_from(probes.set.format).unwrap_or(u16::MAX);
    Ok(ProviderHeader {
        id: QualifiedId::parse(&format!("sorite.toolchains/{}", probes.set.ecosystem))?,
        contract: ContractId::parse(PROBES_CONTRACT_ID)?,
        version: ContractVersion::new(version, 0),
        origin: Origin::BuiltIn,
        target: ide_contracts::wire::ExecutionTarget::Local,
    })
}

/// Admit a probe set: a valid header for the probe contract this build
/// implements.
fn admit_probes(probes: &Probes) -> Result<(), ide_contracts::wire::ContractError> {
    let contract = ide_contracts::wire::ContractId::parse(PROBES_CONTRACT_ID)?;
    probe_header(probes)?.admit(&contract, PROBES_CONTRACT)
}

impl Ide {
    /// Live processes this subsystem started, with their owners (read by
    /// the resource monitor).
    pub(crate) fn probe_supervisor(&self) -> ide_process::Supervisor {
        (*self.tools.probes_supervisor).clone()
    }

    /// The header of every registered provider, across families: language
    /// providers, version control providers and toolchain probe sets
    /// (PF-011). For diagnostics; sorted by contract, then id.
    pub fn provider_headers(&self) -> Vec<ide_contracts::wire::ProviderHeader> {
        let mut all = self.language_provider_headers();
        all.extend(self.vcs_headers().iter().cloned());
        all.extend(all_probes().iter().filter_map(|p| probe_header(p).ok()));
        all.sort_by(|a, b| {
            (a.contract.to_string(), a.id.to_string())
                .cmp(&(b.contract.to_string(), b.id.to_string()))
        });
        all
    }
}

/// Every probe set the core knows: the bundled languages', Git's and those
/// of the services.
pub fn all_probes() -> &'static [Probes] {
    static ALL: OnceLock<Vec<Probes>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<Probes> = ide_languages::provider::toolchain_probes().to_vec();
        match Probes::parse(ide_vcs_git::TOOLCHAIN_PROBES) {
            Ok(git) => all.push(git),
            Err(e) => log::error!("Git toolchain probes: {e}"),
        }
        for text in ide_services::TOOLCHAIN_PROBES {
            match Probes::parse(text) {
                Ok(probes) => all.push(probes),
                Err(e) => log::error!("toolchain probes of a service: {e}"),
            }
        }
        all.retain(|probes| match admit_probes(probes) {
            Ok(()) => true,
            Err(e) => {
                log::error!("toolchain probes `{}` refused: {e}", probes.set.ecosystem);
                false
            }
        });
        all
    })
}

/// A probe that failed (time-out, error exit) is not run again by
/// automatic rediscovery for this long; asking to rediscover runs it.
const PROBE_FAILURE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(300);

/// Folders whose override file is read in one run.
const MAX_OVERRIDE_FOLDERS: usize = 256;

/// User overrides plus those of the folders' override files. A file in a
/// folder that may not run programs is reported, not applied: it is
/// workspace content choosing what Sorite runs.
fn with_folder_overrides(
    mut overrides: Vec<Override>,
    folders: &[(PathBuf, OverrideScope, bool)],
) -> (Vec<Override>, Vec<Diagnostic>) {
    let mut problems = Vec::new();
    let problem = |folder: &Path, detail: String| Diagnostic {
        tool: "overrides".into(),
        ecosystem: String::new(),
        problem: Problem::InvalidOverride,
        detail,
        searched: vec![folder.join(overrides::OVERRIDE_FILE)],
    };
    for (folder, scope, granted) in folders {
        match overrides::read(folder, *scope) {
            Ok(None) => {}
            Ok(Some(_)) if !granted => problems.push(problem(
                folder,
                "ignored: this folder may not run programs (grant execution to use it)".into(),
            )),
            Ok(Some(list)) => overrides.extend(list),
            Err(e) => problems.push(problem(folder, e)),
        }
    }
    (overrides, problems)
}

/// The login-shell import, as diagnostics show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellImport {
    /// Turned off in settings (the default).
    Off,
    Running,
    Done {
        shell: PathBuf,
        path: Vec<PathBuf>,
        variables: usize,
        millis: u64,
    },
    Failed(String),
}

enum Message {
    Done {
        generation: u64,
        snapshot: Snapshot,
        import: Option<Result<Arc<Imported>, ImportError>>,
    },
}

pub(crate) struct ToolDiscovery {
    probes: &'static [Probes],
    active: BTreeSet<String>,
    snapshot: Option<Arc<Snapshot>>,
    generation: u64,
    version: u64,
    running: Option<Arc<AtomicBool>>,
    /// Asked again while running: run once more afterwards.
    again: bool,
    imported: Option<Arc<Imported>>,
    import: ShellImport,
    launch: LaunchEnvironment,
    /// Version and registry reads, remembered between runs.
    runner: Arc<CachingRunner<SupervisedRunner>>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    waker: Arc<dyn Fn() + Send + Sync>,
    /// Tests replace the machine.
    host: Option<Host>,
    /// Sorite-managed installations (`$SORITE_TOOLCHAINS` in probes).
    managed: Layout,
    /// Where the probes run (the runner holds the same one).
    probes_supervisor: Arc<ide_process::Supervisor>,
}

impl ToolDiscovery {
    pub(crate) fn new(
        waker: Arc<dyn Fn() + Send + Sync>,
        host: Option<Host>,
        managed: Layout,
    ) -> Self {
        let (tx, rx) = channel();
        let launch = LaunchEnvironment::of(host.as_ref().unwrap_or(&Host::current()));
        let probes_supervisor = Arc::new(ide_process::Supervisor::new());
        Self {
            probes: all_probes(),
            active: BTreeSet::new(),
            snapshot: None,
            generation: 0,
            version: 0,
            running: None,
            again: false,
            imported: None,
            import: ShellImport::Off,
            launch,
            runner: Arc::new(CachingRunner::new(
                SupervisedRunner::new(Arc::clone(&probes_supervisor)),
                PROBE_FAILURE_COOLDOWN,
            )),
            tx,
            rx,
            waker,
            host,
            managed,
            probes_supervisor,
        }
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(flag) = self.running.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl crate::subsystem::Subsystem for ToolDiscovery {
    fn shutdown(&mut self) {
        self.cancel();
    }
}

impl Drop for ToolDiscovery {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Ide {
    /// Activate the ecosystems of these languages (and rediscover if any
    /// is new).
    pub fn toolchains_activate_languages(&mut self, languages: &[&str]) {
        let names: Vec<String> =
            ide_toolchains::discover::ecosystems_for(self.tools.probes, languages)
                .iter()
                .map(|p| p.ecosystem().to_owned())
                .collect();
        self.toolchains_activate(names);
    }

    /// Activate ecosystems by name (unknown names are ignored).
    pub fn toolchains_activate(&mut self, ecosystems: impl IntoIterator<Item = String>) {
        let mut added = false;
        for e in ecosystems {
            if self.tools.probes.iter().any(|p| p.ecosystem() == e) {
                added |= self.tools.active.insert(e);
            }
        }
        if added {
            self.toolchains_rediscover();
        }
    }

    /// Activate every ecosystem the registered languages use, plus those
    /// no language owns (the toolchain listing was opened). A disabled
    /// language extension's probes do not run (EM-008).
    pub fn toolchains_activate_all(&mut self) {
        let all: Vec<String> = self
            .tools
            .probes
            .iter()
            .filter(|p| self.probes_have_a_language(p))
            .map(|p| p.ecosystem().to_owned())
            .collect();
        self.toolchains_activate(all);
    }

    fn probes_have_a_language(&self, probes: &Probes) -> bool {
        // Git's probes belong to the Git extension (EM-009).
        if probes.ecosystem() == GIT_ECOSYSTEM {
            return self.vcs_admits(GIT_ECOSYSTEM);
        }
        // A service's belong to the extension that declares it.
        let tools = &probes.set.tools;
        if tools.iter().any(|t| t.kind == ToolKind::ServiceClient) {
            return self.service_kinds().iter().any(|k| {
                let program = k.descriptor.program.as_ref();
                k.off.is_none() && program.is_some_and(|p| tools.iter().any(|t| t.id == p.tool))
            });
        }
        probes.set.languages.is_empty()
            || probes.set.languages.iter().any(|l| {
                self.languages
                    .get(&ide_languages::LanguageId::new(l))
                    .is_some()
            })
    }

    /// Stop discovering ecosystems whose every language is gone (its
    /// extension was disabled, EM-008); what they found leaves the
    /// listing at the next discovery. Returns whether any stopped.
    pub(crate) fn toolchains_deactivate_unowned(&mut self) -> bool {
        let gone: Vec<String> = self
            .tools
            .probes
            .iter()
            .filter(|p| {
                self.tools.active.contains(p.ecosystem()) && !self.probes_have_a_language(p)
            })
            .map(|p| p.ecosystem().to_owned())
            .collect();
        for ecosystem in &gone {
            self.tools.active.remove(ecosystem);
        }
        if !gone.is_empty() {
            if self.tools.active.is_empty() {
                // Nothing left to discover: forget what was found, and
                // drop a result still in flight.
                self.tools.generation += 1;
                self.tools.snapshot = None;
            } else {
                self.toolchains_rediscover();
            }
        }
        !gone.is_empty()
    }

    /// Ecosystems discovery covers now.
    pub fn toolchains_active(&self) -> Vec<String> {
        self.tools.active.iter().cloned().collect()
    }

    /// Rediscover because the user asked (or tools were installed): forget
    /// remembered version and registry reads first, so every probe runs.
    pub fn toolchains_refresh(&mut self) {
        self.tools.runner.invalidate();
        self.toolchains_rediscover();
    }

    /// `(probe reads answered from the cache, probes actually run)`.
    pub fn toolchains_probe_counts(&self) -> (u64, u64) {
        self.tools.runner.counts()
    }

    /// Run discovery again for the active ecosystems (cancels a run in
    /// flight). Nothing happens while no ecosystem is active. Programs
    /// whose file is unchanged are not run again (see
    /// [`Ide::toolchains_refresh`]).
    pub fn toolchains_rediscover(&mut self) {
        if self.tools.active.is_empty() {
            return;
        }
        if self.tools.running.is_some() {
            // Let the run in flight finish (its result is current enough
            // to show) and run once more after it.
            self.tools.again = true;
            return;
        }
        // Version probes run in restricted folders too: a named elevation.
        let _ = self.elevate(
            &crate::access::first_party("toolchains"),
            crate::access::Elevation::ToolProbe,
        );
        self.tools.generation += 1;
        let generation = self.tools.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        self.tools.running = Some(Arc::clone(&cancel));
        let probes: Vec<&'static Probes> = self
            .tools
            .probes
            .iter()
            .filter(|p| self.tools.active.contains(p.ecosystem()))
            .collect();
        let overrides: Vec<Override> = super::toolchains::user_overrides(
            &self.settings,
            &self.saved_overrides,
            self.managed_layout(),
        );
        // Execution decisions per folder, taken now: the worker never
        // asks the owner.
        let folders: Vec<(PathBuf, bool)> = self
            .roots
            .iter()
            .map(|r| {
                let granted = self
                    .authorize_in(Permission::WorkspaceExecution, r.root())
                    .is_ok();
                (r.root().to_path_buf(), granted)
            })
            .collect();
        // Override files of workspace folders and of projects below them:
        // read on the worker, applied only where programs may run.
        let mut scoped: Vec<(PathBuf, OverrideScope, bool)> = folders
            .iter()
            .map(|(f, granted)| (f.clone(), OverrideScope::Workspace, *granted))
            .collect();
        if let super::ProjectsState::Ready(report) = &self.projects {
            for p in &report.projects {
                if scoped.len() >= MAX_OVERRIDE_FOLDERS {
                    break;
                }
                if scoped.iter().any(|(f, _, _)| *f == p.root) {
                    continue;
                }
                let granted = may_run_in(&folders, &p.root);
                scoped.push((p.root.clone(), OverrideScope::Project, granted));
            }
        }
        let want_import =
            self.settings.toolchains.import_login_shell && self.tools.imported.is_none();
        if want_import {
            self.tools.import = ShellImport::Running;
        }
        let mut host = self.tools.host.clone();
        let managed = self.tools.managed.clone();
        let imported = self.tools.imported.clone();
        let runner = Arc::clone(&self.tools.runner);
        let tx = self.tools.tx.clone();
        let waker = Arc::clone(&self.tools.waker);
        let spawned = std::thread::Builder::new()
            .name("toolchain-discovery".into())
            .spawn(move || {
                let mut host = host.take().unwrap_or_else(Host::current);
                ide_toolchains::install::set_probe_vars(&mut host, &managed);
                let import = want_import
                    .then(|| launch::import_login_shell(&host, runner.as_ref()).map(Arc::new));
                let login = match (&import, &imported) {
                    (Some(Ok(i)), _) | (None, Some(i)) => i.path.clone(),
                    _ => Vec::new(),
                };
                host.login_path = login;
                let (overrides, override_problems) = with_folder_overrides(overrides, &scoped);
                let may_run = |path: &Path| may_run_in(&folders, path);
                let options = Options {
                    overrides: &overrides,
                    may_run: &may_run,
                    runner: Some(runner.as_ref()),
                    registry: None,
                    cancel: Some(&cancel),
                    ..Options::default()
                };
                #[cfg(windows)]
                let reg = ide_toolchains::host::RegQuery {
                    runner: runner.as_ref(),
                    reg: PathBuf::from(r"C:\Windows\System32\reg.exe"),
                };
                #[cfg(windows)]
                let options = Options {
                    registry: Some(&reg),
                    ..options
                };
                let mut snapshot = ide_toolchains::discover(&probes, &host, &options);
                snapshot.diagnostics.extend(override_problems);
                let _ = tx.send(Message::Done {
                    generation,
                    snapshot,
                    import,
                });
                waker();
            });
        if let Err(e) = spawned {
            log::warn!("could not start toolchain discovery: {e}");
            self.tools.running = None;
        }
        self.tools.version += 1;
        self.mark(crate::invalidations::Invalidation::Toolchains);
    }

    /// Take finished runs (owner thread, bounded bookkeeping).
    pub(crate) fn toolchains_tick(&mut self, events: &mut Vec<super::IdeEvent>) {
        let mut changed = false;
        while let Ok(Message::Done {
            generation,
            snapshot,
            import,
        }) = self.tools.rx.try_recv()
        {
            if let Some(import) = import {
                self.tools.import = match import {
                    Ok(i) => {
                        let done = ShellImport::Done {
                            shell: i.shell.clone(),
                            path: i.path.clone(),
                            variables: i.variables.len(),
                            millis: i.took.as_millis() as u64,
                        };
                        self.tools.imported = Some(i);
                        done
                    }
                    Err(e) => ShellImport::Failed(e.to_string()),
                };
            }
            if generation != self.tools.generation {
                continue;
            }
            self.tools.running = None;
            self.tools.snapshot = Some(Arc::new(snapshot));
            self.tools.version += 1;
            self.mark(crate::invalidations::Invalidation::Toolchains);
            changed = true;
        }
        if changed {
            self.migrate_toolchain_selections();
            self.retry_failed_services();
            events.push(super::IdeEvent::Changed);
            if std::mem::take(&mut self.tools.again) {
                self.toolchains_rediscover();
            }
            self.setup_announce();
        }
    }

    /// From the watcher: rediscover when a version file the active
    /// probes name changed.
    pub(crate) fn toolchains_paths_changed(&mut self, paths: &[PathBuf]) {
        if self.tools.active.is_empty() {
            return;
        }
        let watched = |p: &PathBuf| {
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            self.tools
                .probes
                .iter()
                .filter(|s| self.tools.active.contains(s.ecosystem()))
                .any(|s| s.set.watch.iter().any(|w| w == name))
        };
        let override_file = |p: &PathBuf| p.ends_with(overrides::OVERRIDE_FILE);
        if paths.iter().any(|p| watched(p) || override_file(p)) {
            self.toolchains_rediscover();
        }
    }

    /// Folders whose override file counts: workspace folders, then
    /// project folders (bounded).
    pub(crate) fn toolchain_override_folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.roots.iter().map(|r| r.root().to_path_buf()).collect();
        if let super::ProjectsState::Ready(report) = &self.projects {
            for p in &report.projects {
                if out.len() >= MAX_OVERRIDE_FOLDERS {
                    break;
                }
                if !out.contains(&p.root) {
                    out.push(p.root.clone());
                }
            }
        }
        out
    }

    /// Say that what the toolchain view shows changed (requirements read,
    /// a choice made) without rediscovering.
    pub(crate) fn toolchains_bump(&mut self) {
        self.tools.version += 1;
        self.mark(crate::invalidations::Invalidation::Toolchains);
    }

    /// The latest snapshot (`None` before the first run finishes).
    pub fn toolchains(&self) -> Option<Arc<Snapshot>> {
        self.tools.snapshot.clone()
    }

    /// Bumped when a run starts or a result arrives.
    pub fn toolchains_version(&self) -> u64 {
        self.tools.version
    }

    pub fn toolchains_discovering(&self) -> bool {
        self.tools.running.is_some()
    }

    /// The machine discovery describes (tests replace it).
    pub(crate) fn tools_host(&self) -> Option<Host> {
        self.tools.host.clone()
    }

    /// Where Sorite-managed installations live.
    pub(crate) fn managed_layout(&self) -> &Layout {
        &self.tools.managed
    }

    pub fn launch_environment(&self) -> &LaunchEnvironment {
        &self.tools.launch
    }

    pub fn shell_import(&self) -> &ShellImport {
        if !self.settings.toolchains.import_login_shell {
            return &ShellImport::Off;
        }
        &self.tools.import
    }
}

/// Whether `path` may run: outside every folder, or in a folder with
/// execution permission (the deepest folder decides).
fn may_run_in(folders: &[(PathBuf, bool)], path: &Path) -> bool {
    folders
        .iter()
        .filter(|(root, _)| path.starts_with(root))
        .max_by_key(|(root, _)| root.components().count())
        .is_none_or(|(_, granted)| *granted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deepest_folder_decides_execution() {
        let folders = vec![
            (PathBuf::from("/ws"), true),
            (PathBuf::from("/ws/vendor"), false),
        ];
        assert!(may_run_in(&folders, Path::new("/usr/bin/python3")));
        assert!(may_run_in(&folders, Path::new("/ws/.venv/bin/python")));
        assert!(!may_run_in(&folders, Path::new("/ws/vendor/bin/tool")));
    }

    #[test]
    fn every_probe_set_is_known() {
        let names: Vec<&str> = all_probes().iter().map(Probes::ecosystem).collect();
        for e in [
            "rust",
            "python",
            "dotnet",
            "javascript",
            "java",
            "cpp",
            "native-debug",
            GIT_ECOSYSTEM,
        ] {
            assert!(names.contains(&e), "{e}");
        }
    }
}
