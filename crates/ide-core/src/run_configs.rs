//! The run and debug configuration subsystem (Phase 3 018): loads the
//! shared and private files ([`crate::runconfig`]), keeps the combined
//! list and the selection, checks secret references against the
//! credential service ([`crate::credentials`]), and saves the person's
//! edits.
//!
//! Only the person's own actions write here (configuration editor,
//! toolbar): nothing an agent or extension can call reaches these
//! methods. The shared file is a workspace file the person chose to edit;
//! it is refused while open with unsaved changes, and never written
//! through a link or outside its folder.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::runconfig::{
    self, Entry, Issue, ParsedFile, PrivateFile, PrivateWorkspace, RunConfiguration, RunKind,
    Scope, Severity,
};
use crate::subsystem::{Cx, Subsystem};

/// The credential namespace of run configuration secrets.
pub(crate) const RUN_SECRETS: &str = "run";

/// The state: files as read and the combined list. Secret values live in
/// the credential service ([`crate::credentials`]); this keeps only the
/// names set there, to check references.
#[derive(Debug)]
pub(crate) struct RunConfigState {
    private_path: PathBuf,
    /// Shared file per open folder (folder order).
    shared: Vec<(PathBuf, ParsedFile)>,
    private: PrivateFile,
    /// Names of the secrets set in the credential service; `None` until
    /// it has loaded (references are not judged before then).
    secret_names: Option<BTreeSet<String>>,
    /// The primary folder, keying the private entry.
    primary: Option<PathBuf>,
    pub(crate) entries: Vec<Entry>,
    /// What the enabled extensions offer to start from.
    pub(crate) templates: Vec<crate::extension_data::RunTemplate>,
    /// Problems with whole files.
    file_issues: Vec<(PathBuf, Issue)>,
    /// Problems with the private files (kept across reloads).
    private_issues: Vec<(PathBuf, Issue)>,
    loaded: bool,
    pub(crate) sessions: Vec<crate::run_sessions::RunSession>,
    pub(crate) next_session: u64,
    pub(crate) pages: crate::run_pages::RunPages,
    /// The most recent start, for Rerun.
    pub(crate) last: Option<(String, crate::run_sessions::RunMode)>,
    /// Endpoints from shared files the person confirmed this session
    /// (configuration id, endpoint as written); P4-026.
    pub(crate) confirmed_endpoints: BTreeSet<(String, String)>,
    /// Bumped whenever the combined list is rebuilt (agent charters
    /// compare their configuration fingerprints then).
    pub(crate) revision: u64,
}

impl RunConfigState {
    pub(crate) fn new(paths: &crate::config::ConfigPaths) -> Self {
        Self {
            pages: Default::default(),
            private_path: paths.run_configurations(),
            shared: Vec::new(),
            private: PrivateFile::default(),
            secret_names: None,
            primary: None,
            entries: Vec::new(),
            templates: Vec::new(),
            file_issues: Vec::new(),
            private_issues: Vec::new(),
            loaded: false,
            sessions: Vec::new(),
            next_session: 1,
            last: None,
            confirmed_endpoints: BTreeSet::new(),
            revision: 0,
        }
    }

    /// The credential service's run secret names changed.
    pub(crate) fn set_secret_names(&mut self, names: Vec<String>) -> bool {
        let names: BTreeSet<String> = names.into_iter().collect();
        if self.secret_names.as_ref() == Some(&names) {
            return false;
        }
        self.secret_names = Some(names);
        self.combine();
        true
    }

    /// The variables kept for the project `id` of `folder`.
    pub(crate) fn project_env(&self, folder: &Path, id: &str) -> &[runconfig::EnvEntry] {
        self.primary
            .as_deref()
            .and_then(|root| self.private.workspace(root))
            .map_or(&[], |w| crate::project_env::of(&w.projects, folder, id))
    }

    /// A configuration or a project refers to a secret (the credential
    /// service is needed).
    pub(crate) fn uses_secrets(&self) -> bool {
        self.workspace()
            .projects
            .iter()
            .any(|p| (p.env.iter()).any(|e| matches!(e.value, runconfig::EnvEntryValue::Secret(_))))
            || self.entries.iter().any(|entry| {
                entry
                    .config
                    .env
                    .iter()
                    .chain(entry.config.platform.values().flat_map(|p| p.env.iter()))
                    .any(|e| matches!(e.value, runconfig::EnvEntryValue::Secret(_)))
            })
    }

    fn workspace(&self) -> PrivateWorkspace {
        self.primary
            .as_deref()
            .and_then(|root| self.private.workspace(root).cloned())
            .unwrap_or_else(|| PrivateWorkspace {
                root: self.primary.clone().unwrap_or_default(),
                ..PrivateWorkspace::default()
            })
    }

    /// Read every file again for `roots` (the first is the primary).
    fn load(&mut self, roots: &[PathBuf]) {
        self.primary = roots.first().cloned();
        self.file_issues.clear();
        self.shared = roots
            .iter()
            .filter_map(|root| {
                let path = root.join(runconfig::SHARED_FILE);
                match read_small(&path) {
                    Ok(None) => None,
                    Ok(Some(text)) => {
                        let file = runconfig::parse_shared(&text);
                        for issue in file.issues.iter().filter(|i| i.id.is_none()) {
                            self.file_issues.push((path.clone(), issue.clone()));
                        }
                        Some((root.clone(), file))
                    }
                    Err(e) => {
                        self.file_issues.push((path.clone(), Issue::file_error(e)));
                        None
                    }
                }
            })
            .collect();
        if !self.loaded {
            self.private = match read_small(&self.private_path) {
                Ok(Some(text)) => PrivateFile::parse(&text),
                Ok(None) => PrivateFile::default(),
                Err(e) => {
                    self.private_issues
                        .push((self.private_path.clone(), Issue::file_error(e)));
                    PrivateFile {
                        read_only: true,
                        ..PrivateFile::default()
                    }
                }
            };
            for issue in self.private.issues.iter().filter(|i| i.id.is_none()) {
                self.private_issues
                    .push((self.private_path.clone(), issue.clone()));
            }
            self.loaded = true;
        }
        self.file_issues.extend(self.private_issues.iter().cloned());
        self.combine();
    }

    fn combine(&mut self) {
        self.revision += 1;
        self.entries = match &self.primary {
            Some(primary) => runconfig::combine(&self.shared, &self.workspace(), primary),
            None => Vec::new(),
        };
        // Secret references must name a secret the person has.
        for entry in &mut self.entries {
            let missing: Vec<String> = entry
                .config
                .env
                .iter()
                .chain(entry.config.platform.values().flat_map(|p| p.env.iter()))
                .filter_map(|e| match &e.value {
                    runconfig::EnvEntryValue::Secret(name)
                        if self
                            .secret_names
                            .as_ref()
                            .is_some_and(|known| !known.contains(name)) =>
                    {
                        Some(name.clone())
                    }
                    _ => None,
                })
                .collect();
            for name in missing {
                entry.issues.push(Issue {
                    id: Some(entry.config.id.clone()),
                    severity: Severity::Error,
                    message: format!("the secret `{name}` is not set on this computer"),
                });
            }
        }
    }
}

impl Issue {
    fn file_error(message: String) -> Self {
        Issue {
            id: None,
            severity: Severity::Error,
            message,
        }
    }
}

/// A file's text, `None` when it does not exist; bounded and never
/// through a link.
fn read_small(path: &Path) -> Result<Option<String>, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("{} is a link; it is not read", path.display()));
        }
        Ok(meta) if meta.len() > runconfig::MAX_FILE_BYTES => {
            return Err(format!(
                "{} is larger than {} KiB; it is not read",
                path.display(),
                runconfig::MAX_FILE_BYTES / 1024
            ));
        }
        Ok(_) => {}
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl Subsystem for RunConfigState {
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        self.load(&roots);
        cx.mark(Invalidation::RunConfigurations);
    }
}

/// The configuration the toolbar runs, and why a button is off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSelection {
    pub id: String,
    pub name: String,
    pub kind: RunKind,
    /// Why Run is off, if it is.
    pub run_disabled: Option<String>,
    /// Why Debug is off, if it is.
    pub debug_disabled: Option<String>,
}

impl Ide {
    /// Every configuration of the open workspace, in the person's order.
    pub fn run_configurations(&self) -> &[Entry] {
        &self.run_configs.entries
    }

    pub fn run_configuration(&self, id: &str) -> Option<&Entry> {
        self.run_configs.entries.iter().find(|e| e.config.id == id)
    }

    /// Problems with whole files (unreadable, not TOML, newer format).
    pub fn run_configuration_file_issues(&self) -> &[(PathBuf, Issue)] {
        &self.run_configs.file_issues
    }

    /// The selected configuration: the person's choice, else the default,
    /// else the first that can run.
    pub fn selected_run_configuration(&self) -> Option<&Entry> {
        let workspace = self.run_configs.workspace();
        let find = |id: &Option<String>| id.as_ref().and_then(|id| self.run_configuration(id));
        find(&workspace.selected)
            .or_else(|| find(&workspace.default))
            .or_else(|| self.run_configs.entries.iter().find(|e| e.runnable()))
    }

    pub fn select_run_configuration(&mut self, id: &str) -> Result<(), String> {
        if self.run_configuration(id).is_none() {
            return Err(format!("no configuration `{id}`"));
        }
        self.update_private(|w| w.selected = Some(id.to_owned()))
    }

    pub fn set_default_run_configuration(&mut self, id: Option<&str>) -> Result<(), String> {
        if let Some(id) = id
            && self.run_configuration(id).is_none()
        {
            return Err(format!("no configuration `{id}`"));
        }
        self.update_private(|w| w.default = id.map(str::to_owned))
    }

    pub fn set_run_favourite(&mut self, id: &str, favourite: bool) -> Result<(), String> {
        if self.run_configuration(id).is_none() {
            return Err(format!("no configuration `{id}`"));
        }
        self.update_private(|w| {
            w.favourites.retain(|f| f != id);
            if favourite {
                w.favourites.push(id.to_owned());
            }
        })
    }

    /// Move a configuration to `index` in the person's order.
    pub fn move_run_configuration(&mut self, id: &str, index: usize) -> Result<(), String> {
        if self.run_configuration(id).is_none() {
            return Err(format!("no configuration `{id}`"));
        }
        let mut order: Vec<String> = self
            .run_configs
            .entries
            .iter()
            .map(|e| e.config.id.clone())
            .filter(|e| e != id)
            .collect();
        order.insert(index.min(order.len()), id.to_owned());
        self.update_private(|w| w.order = order)
    }

    /// Create or change a configuration in `scope`. With `replacing`, the
    /// configuration of that id in the same file is replaced (a rename
    /// when the ids differ: selection, favourites, order and compound
    /// components follow). Returns the problems that stop it from running
    /// (warnings do not refuse the save).
    pub fn save_run_configuration(
        &mut self,
        config: RunConfiguration,
        scope: Scope,
        replacing: Option<&str>,
    ) -> Result<Vec<Issue>, Vec<Issue>> {
        let issues = runconfig::check(&config, scope);
        if issues.iter().any(|i| i.severity == Severity::Error) {
            return Err(issues);
        }
        let id = config.id.clone();
        let old = replacing.unwrap_or(&id).to_owned();
        let taken = self.run_configs.entries.iter().any(|e| {
            e.config.id == id && !(e.config.id == old && (e.scope == scope || e.overrides_shared))
        });
        // A private configuration may override a shared one of the same id.
        let overriding = scope == Scope::Private
            && self
                .run_configs
                .shared
                .iter()
                .any(|(_, f)| f.configurations.iter().any(|c| c.id == id));
        if taken && !overriding {
            return Err(vec![issue_for(
                &id,
                format!("the id `{id}` is already used"),
            )]);
        }
        let renamed = old != id;
        let rename = |list: &mut Vec<RunConfiguration>| {
            if renamed {
                for c in list.iter_mut() {
                    for component in &mut c.components {
                        if component.configuration == old {
                            component.configuration = id.clone();
                        }
                        for after in &mut component.after {
                            if *after == old {
                                *after = id.clone();
                            }
                        }
                    }
                    for before in &mut c.before {
                        if *before == old {
                            *before = id.clone();
                        }
                    }
                }
            }
        };
        match scope {
            Scope::Private => {
                let config = config.clone();
                self.update_private(|w| {
                    match w.configurations.iter_mut().find(|c| c.id == old) {
                        Some(slot) => *slot = config,
                        None => w.configurations.push(config),
                    }
                    rename(&mut w.configurations);
                    if renamed {
                        for list in [&mut w.favourites, &mut w.order] {
                            for item in list.iter_mut() {
                                if *item == old {
                                    *item = id.clone();
                                }
                            }
                        }
                        for slot in [&mut w.selected, &mut w.default] {
                            if slot.as_deref() == Some(old.as_str()) {
                                *slot = Some(id.clone());
                            }
                        }
                    }
                })
                .map_err(|e| vec![issue_for(&id, e)])?;
            }
            Scope::Shared => {
                let folder = self
                    .shared_folder_of(&old)
                    .or_else(|| self.run_configs.primary.clone())
                    .ok_or_else(|| vec![issue_for(&id, "no workspace is open".to_owned())])?;
                let mut list = self.shared_list(&folder);
                if list.len() >= runconfig::MAX_CONFIGURATIONS && !list.iter().any(|c| c.id == old)
                {
                    return Err(vec![issue_for(
                        &id,
                        format!("at most {} configurations", runconfig::MAX_CONFIGURATIONS),
                    )]);
                }
                match list.iter_mut().find(|c| c.id == old) {
                    Some(slot) => *slot = config,
                    None => list.push(config),
                }
                rename(&mut list);
                self.write_shared(&folder, &list)
                    .map_err(|e| vec![issue_for(&id, e)])?;
                if renamed {
                    let old = old.clone();
                    let id = id.clone();
                    self.update_private(|w| {
                        for list in [&mut w.favourites, &mut w.order] {
                            for item in list.iter_mut() {
                                if *item == old {
                                    *item = id.clone();
                                }
                            }
                        }
                        for slot in [&mut w.selected, &mut w.default] {
                            if slot.as_deref() == Some(old.as_str()) {
                                *slot = Some(id.clone());
                            }
                        }
                    })
                    .map_err(|e| vec![issue_for(&id, e)])?;
                }
            }
        }
        Ok(issues)
    }

    /// A copy named "<name> (copy)" with a free id, in the same file
    /// (a shared one copies as shared).
    pub fn duplicate_run_configuration(&mut self, id: &str) -> Result<String, Vec<Issue>> {
        let entry = self
            .run_configuration(id)
            .cloned()
            .ok_or_else(|| vec![issue_for(id, format!("no configuration `{id}`"))])?;
        let mut copy = entry.config.clone();
        copy.id = self.free_run_id(id);
        copy.name = format!("{} (copy)", entry.config.name);
        let new = copy.id.clone();
        self.save_run_configuration(copy, entry.scope, None)?;
        Ok(new)
    }

    /// Delete from `scope`. Deleting a private override shows the shared
    /// one again.
    pub fn delete_run_configuration(&mut self, id: &str, scope: Scope) -> Result<(), String> {
        match scope {
            Scope::Private => {
                if !self
                    .run_configs
                    .workspace()
                    .configurations
                    .iter()
                    .any(|c| c.id == id)
                {
                    return Err(format!("no private configuration `{id}`"));
                }
                let still_shared = self.shared_folder_of(id).is_some();
                self.update_private(|w| {
                    w.configurations.retain(|c| c.id != id);
                    if !still_shared {
                        w.favourites.retain(|f| f != id);
                        w.order.retain(|f| f != id);
                        for slot in [&mut w.selected, &mut w.default] {
                            if slot.as_deref() == Some(id) {
                                *slot = None;
                            }
                        }
                    }
                })
            }
            Scope::Shared => {
                let folder = self
                    .shared_folder_of(id)
                    .ok_or_else(|| format!("no shared configuration `{id}`"))?;
                let mut list = self.shared_list(&folder);
                list.retain(|c| c.id != id);
                self.write_shared(&folder, &list)
            }
        }
    }

    /// Add the configurations of a run file's text (the shared format) to
    /// `scope`, renaming ids already used. Returns the new ids and the
    /// problems found; nothing is imported if the text does not parse.
    pub fn import_run_configurations(
        &mut self,
        text: &str,
        scope: Scope,
    ) -> Result<(Vec<String>, Vec<Issue>), Vec<Issue>> {
        let file = runconfig::parse_shared(text);
        if file.configurations.is_empty() {
            return Err(file.issues);
        }
        let mut imported = Vec::new();
        let mut issues = file.issues.clone();
        for mut config in file.configurations {
            if self.run_configuration(&config.id).is_some() {
                config.id = self.free_run_id(&config.id);
            }
            let id = config.id.clone();
            match self.save_run_configuration(config, scope, None) {
                Ok(found) => {
                    imported.push(id);
                    issues.extend(found);
                }
                Err(found) => issues.extend(found),
            }
        }
        Ok((imported, issues))
    }

    /// Set (or with `None` remove) a secret value on this computer. It is
    /// kept in the credential service (the operating system's store); the
    /// value is used at once, and a store that refuses it later undoes the
    /// change and says why ([`Ide::credential_status`]).
    pub fn set_run_secret(&mut self, name: &str, value: Option<String>) -> Result<(), String> {
        runconfig::check_secret(name, value.as_deref())?;
        self.credentials.set(
            &crate::credentials::account(RUN_SECRETS, name),
            value.map(crate::credentials::Secret::new),
        )?;
        self.run_configs
            .set_secret_names(self.credentials.names(RUN_SECRETS));
        self.mark(Invalidation::RunConfigurations);
        Ok(())
    }

    /// Names of the secrets set on this computer (never the values).
    pub fn run_secret_names(&self) -> Vec<String> {
        self.credentials.names(RUN_SECRETS)
    }

    /// A run secret's value, for a process about to start.
    pub(crate) fn run_secret(&self, name: &str) -> Result<&str, String> {
        match self
            .credentials
            .value(&crate::credentials::account(RUN_SECRETS, name))
        {
            Some(value) => Ok(value.expose()),
            None if !self.credentials.status().loaded => Err(
                "secrets are still loading from the credential store; try again in a moment".into(),
            ),
            None => Err(format!("the secret `{name}` is not set on this computer")),
        }
    }

    /// Configurations the discovered projects offer and the workspace does
    /// not have yet: one per provider run, test and build task with a
    /// target. Read from discovery only; nothing is evaluated or run.
    pub fn run_configuration_suggestions(&self) -> Vec<RunConfiguration> {
        use ide_languages::provider::TaskAction;
        let Some(report) = self.current_or_stale_projects() else {
            return Vec::new();
        };
        let mut out: Vec<RunConfiguration> = Vec::new();
        for task in &report.tasks {
            let kind = match task.action {
                TaskAction::Run => RunKind::Launch,
                TaskAction::Test => RunKind::Test,
                _ => continue,
            };
            // A target several tasks share (each script of a package, each
            // framework of a project) does not say which one: the task's
            // id does.
            let shared = report
                .tasks
                .iter()
                .filter(|t| {
                    t.project == task.project && t.action == task.action && t.target == task.target
                })
                .count()
                > 1;
            let target = match &task.target {
                Some(target) if !shared => target.clone(),
                _ => task.id.clone(),
            };
            let name = task.label.clone();
            let base = slug(&format!(
                "{}-{}",
                task.project
                    .rsplit(['/', '\\', ':'])
                    .next()
                    .unwrap_or(&task.project),
                target
            ));
            let exists = self.run_configs.entries.iter().any(|e| {
                e.config.project.as_deref() == Some(task.project.as_str())
                    && e.config.target.as_deref() == Some(target.as_str())
                    && e.config.kind == kind
            });
            if exists || out.len() >= 64 {
                continue;
            }
            let mut config = RunConfiguration::new(self.free_run_id(&base), name, kind);
            if out.iter().any(|c| c.id == config.id) {
                config.id = format!("{}-{}", config.id, out.len() + 1);
            }
            config.project = Some(task.project.clone());
            config.provider = Some(task.provider.to_string());
            config.target = Some(target);
            out.push(config);
        }
        out
    }

    // ---- helpers ------------------------------------------------------------

    pub(crate) fn free_run_id(&self, base: &str) -> String {
        let base = if runconfig::is_id(base) {
            base.to_owned()
        } else {
            slug(base)
        };
        if self.run_configuration(&base).is_none() {
            return base;
        }
        (2..)
            .map(|n| format!("{}-{n}", &base[..base.len().min(56)]))
            .find(|id| self.run_configuration(id).is_none())
            .unwrap_or(base)
    }

    fn shared_folder_of(&self, id: &str) -> Option<PathBuf> {
        self.run_configs
            .shared
            .iter()
            .find(|(_, f)| f.configurations.iter().any(|c| c.id == id))
            .map(|(folder, _)| folder.clone())
    }

    fn shared_list(&self, folder: &Path) -> Vec<RunConfiguration> {
        self.run_configs
            .shared
            .iter()
            .find(|(f, _)| f == folder)
            .map(|(_, file)| file.configurations.clone())
            .unwrap_or_default()
    }

    /// Write a folder's shared file: refused when the file is newer than
    /// this build, open with unsaved changes, or reached through a link.
    fn write_shared(&mut self, folder: &Path, list: &[RunConfiguration]) -> Result<(), String> {
        if self
            .run_configs
            .shared
            .iter()
            .any(|(f, file)| f == folder && file.read_only)
        {
            return Err(
                "the run file was written by a newer Sorite or does not parse; edit it as text"
                    .into(),
            );
        }
        let path = folder.join(runconfig::SHARED_FILE);
        if self.documents().any(|d| d.path == path && d.is_dirty()) {
            return Err(format!(
                "{} is open with unsaved changes; save or close it first",
                path.display()
            ));
        }
        let dir = folder.join(".sorite");
        for p in [&dir, &path] {
            if std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!("{} is a link; it is not written", p.display()));
            }
        }
        let text = runconfig::write_shared(list)?;
        crate::fsio::replace_owned_file(&path, text.as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        self.run_configs.load(&roots);
        self.mark(Invalidation::RunConfigurations);
        Ok(())
    }

    fn update_private(&mut self, change: impl FnOnce(&mut PrivateWorkspace)) -> Result<(), String> {
        if self.run_configs.primary.is_none() {
            return Err("no workspace is open".into());
        }
        if self.run_configs.private.read_only {
            return Err(format!(
                "{} could not be read or is from a newer Sorite; it is not overwritten",
                self.run_configs.private_path.display()
            ));
        }
        let mut workspace = self.run_configs.workspace();
        change(&mut workspace);
        let mut file = self.run_configs.private.clone();
        file.set_workspace(workspace);
        let text = file.to_text()?;
        crate::config::write_config_file(&self.run_configs.private_path, &text)
            .map_err(|e| e.to_string())?;
        self.run_configs.private = file;
        self.run_configs.combine();
        self.mark(Invalidation::RunConfigurations);
        Ok(())
    }

    /// Keep `project`'s variables, or forget the project without any.
    pub(crate) fn store_project_env(
        &mut self,
        project: crate::project_env::ProjectEnv,
    ) -> Result<(), String> {
        let kept = self.run_configs.workspace().projects;
        let same =
            |p: &crate::project_env::ProjectEnv| p.folder == project.folder && p.id == project.id;
        if !kept.iter().any(same) && kept.len() >= crate::project_env::MAX_PROJECTS {
            return Err(format!(
                "at most {} projects of a workspace can have variables",
                crate::project_env::MAX_PROJECTS
            ));
        }
        self.update_private(|w| {
            w.projects.retain(|p| !same(p));
            if !project.env.is_empty() {
                w.projects.push(project.clone());
            }
        })
    }

    /// The watcher saw these paths change: re-read if a run file did.
    pub(crate) fn run_configs_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        let suffix = Path::new(runconfig::SHARED_FILE);
        // A polled folder reports itself, not the file.
        let folder = Path::new(".sorite");
        if rescan
            || paths
                .iter()
                .any(|p| p.ends_with(suffix) || p.ends_with(folder))
        {
            let roots: Vec<PathBuf> = self
                .roots()
                .iter()
                .map(|r| r.root().to_path_buf())
                .collect();
            self.run_configs.load(&roots);
            self.mark(Invalidation::RunConfigurations);
        }
    }
}

fn issue_for(id: &str, message: String) -> Issue {
    Issue {
        id: Some(id.to_owned()),
        severity: Severity::Error,
        message,
    }
}

/// An id from free text: lower case letters and digits, `-` elsewhere.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    let out = &out[..out.len().min(runconfig::MAX_ID_BYTES)];
    if out.is_empty() {
        "configuration".into()
    } else {
        out.to_owned()
    }
}
