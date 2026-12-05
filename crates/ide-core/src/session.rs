//! The IDE session: one workspace, its open documents, and the services
//! around them. This is the API the desktop UI drives. It is synchronous
//! and never blocks on language servers; call [`Ide::poll`] when the waker
//! fires.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_extensions::{CommandAction, ExtensionRegistry, ExtensionSource};
use ide_languages::lsp::{
    LanguageServiceManager, ManagerEvent, ServerConfig, ServiceKey, ServiceState, path_to_uri,
    uri_to_path,
};
use ide_languages::{
    Capability, CapabilitySet, DefinitionSource, DocumentCapabilities, GrammarId, HighlightClass,
    LanguageDefinition, LanguageId, LanguageRegistry, SyntaxTree,
};
use ide_text::{AppliedChange, EditCommand, Movement, Selection, TextPosition, Utf16Position};

use crate::commands::{CommandHandler, CommandRegistry, ids};
use crate::config::{ConfigPaths, Settings};
use crate::decorations::{
    Decoration, DecorationProvider, PatternDecorationProvider, diagnostic_decorations,
};
use crate::documents::{
    DiskState, DocumentDiagnostic, DocumentId, ExternalVersion, OpenDocument, OpenError, SaveError,
    Severity, open_error, read_document,
};
use crate::profile::Profile;
use crate::theme::{self, Theme, ThemeVariant};
use crate::trust::{Permission, Resolved, TrustStore};
use crate::workspace::{Workspace, WorkspaceError};

/// Time a keystroke may spend re-parsing before the work is deferred to
/// [`Ide::finish_pending_syntax`]. Keeps input latency inside a 60 Hz frame.
pub const KEYSTROKE_PARSE_BUDGET: Duration = Duration::from_millis(6);

/// Extensions compiled into the application. They go through the same
/// manifest validation as user extensions.
pub const BUNDLED_EXTENSIONS: &[&str] = &[
    include_str!("../../../extensions/todo-highlights/extension.toml"),
    include_str!("../../../extensions/solarized-themes/extension.toml"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Info(String),
    Warning(String),
    Error(String),
}

impl Notice {
    pub fn text(&self) -> &str {
        match self {
            Notice::Info(t) | Notice::Warning(t) | Notice::Error(t) => t,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdeEvent {
    Notice(Notice),
    /// The UI should show this document (after go-to-definition).
    Navigate(DocumentId),
    /// Something visible changed (diagnostics, service state).
    Changed,
}

/// Semantic (language-server) status of a document, for the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticStatus {
    /// The language has no configured server.
    NoServer,
    DisabledByProfile {
        server: String,
    },
    /// Workspace is restricted; servers may execute workspace code.
    RestrictedWorkspace {
        server: String,
    },
    /// File is outside the open workspace.
    OutsideWorkspace,
    Service {
        server: String,
        state: ServiceState,
        capabilities: CapabilitySet,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageStatus {
    pub language: String,
    /// Grammar in use, if the document is being parsed.
    pub grammar: Option<GrammarId>,
    /// The language has a grammar but the document exceeds
    /// [`ide_languages::syntax::MAX_SYNTAX_BYTES`].
    pub syntax_too_large: bool,
    pub semantic: SemanticStatus,
}

#[derive(Debug, thiserror::Error)]
pub enum CloseError {
    #[error("{0} has unsaved changes")]
    Unsaved(String),
}

#[derive(Debug, thiserror::Error)]
pub enum OpenWorkspaceError {
    #[error("save or discard unsaved changes before opening another folder")]
    UnsavedDocuments,
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOutcome {
    Done,
    /// A UI command (dialogs, panels); the caller handles it.
    NotHandledByCore,
}

/// Proof that work needing a permission was allowed at dispatch. Re-check
/// it with [`Ide::is_authorized`] before applying results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    pub permission: Permission,
    epoch: u64,
    root: PathBuf,
}

/// Options for constructing an [`Ide`].
pub struct IdeOptions {
    pub config: ConfigPaths,
    /// Profile id overriding settings (e.g. `--profile rust`).
    pub profile: Option<String>,
    /// Replace language servers (tests and benchmarks use the fake server).
    pub server_overrides: Vec<(LanguageId, Option<ServerConfig>)>,
    /// Called from background threads when [`Ide::poll`] has work.
    pub waker: Box<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for IdeOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdeOptions")
            .field("config", &self.config)
            .field("profile", &self.profile)
            .finish()
    }
}

impl IdeOptions {
    pub fn new(config: ConfigPaths) -> Self {
        Self {
            config,
            profile: None,
            server_overrides: Vec::new(),
            waker: Box::new(|| {}),
        }
    }
}

pub struct Ide {
    paths: ConfigPaths,
    settings: Settings,
    profiles: Vec<Profile>,
    profile: Profile,
    base_languages: LanguageRegistry,
    languages: LanguageRegistry,
    extensions: ExtensionRegistry,
    themes: Vec<Theme>,
    theme: Theme,
    decorators: Vec<Box<dyn DecorationProvider>>,
    commands: CommandRegistry,
    trust: TrustStore,
    workspace: Option<Workspace>,
    documents: BTreeMap<DocumentId, OpenDocument>,
    next_document: u64,
    services: LanguageServiceManager,
    reported_failures: HashSet<ServiceKey>,
    /// Tag, document and permission epoch of the outstanding request.
    pending_definition: Option<(u64, DocumentId, u64)>,
    /// Bumped whenever the workspace or any of its permissions changes, so
    /// work authorised earlier can be recognised and dropped.
    permission_epoch: u64,
    next_tag: u64,
    notices: Vec<Notice>,
    /// Largest file opened, reloaded or compared, in bytes.
    max_document_bytes: usize,
}

impl std::fmt::Debug for Ide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ide")
            .field("profile", &self.profile.id)
            .field("workspace", &self.workspace.as_ref().map(Workspace::root))
            .field("documents", &self.documents.len())
            .finish()
    }
}

impl Ide {
    /// Build a session. Configuration problems are reported as notices and
    /// replaced by safe defaults; construction itself does not fail and does
    /// no network or process activity.
    pub fn new(options: IdeOptions) -> Self {
        let paths = options.config;
        let mut notices = Vec::new();
        let settings = Settings::load(&paths.settings()).unwrap_or_else(|err| {
            notices.push(Notice::Error(format!("{err}; using default settings")));
            Settings::default()
        });
        let (profiles, profile_errors) = Profile::load_all(&paths.profiles());
        notices.extend(
            profile_errors
                .into_iter()
                .map(|e| Notice::Warning(e.to_string())),
        );
        let wanted = options.profile.unwrap_or_else(|| settings.profile.clone());
        let profile = profiles
            .iter()
            .find(|p| p.id == wanted)
            .cloned()
            .unwrap_or_else(|| {
                notices.push(Notice::Warning(format!(
                    "profile `{wanted}` not found; using `generic`"
                )));
                profiles
                    .iter()
                    .find(|p| p.id == "generic")
                    .cloned()
                    .expect("generic profile is built in")
            });
        let trust = TrustStore::load(&paths.trust()).unwrap_or_else(|err| {
            notices.push(Notice::Error(format!(
                "{err}; all workspaces are restricted and sharing is off"
            )));
            TrustStore::unavailable(&paths.trust(), err.to_string())
        });
        if trust.is_migrated() {
            notices.push(Notice::Info(
                "Trust settings use an older format; they will be upgraded on the next change"
                    .into(),
            ));
        }

        let mut base_languages = LanguageRegistry::with_builtins();
        for (language, server) in options.server_overrides {
            base_languages.set_server(&language, server);
        }

        let mut disabled = settings.disabled_extensions.clone();
        disabled.extend(profile.extensions.disabled.iter().cloned());
        let mut extensions = ExtensionRegistry::new();
        for manifest in BUNDLED_EXTENSIONS {
            extensions.add(ExtensionSource::Bundled, manifest, &disabled);
        }
        if let Err(err) = extensions.discover(&paths.extensions(), &disabled) {
            notices.push(Notice::Warning(format!(
                "could not read extensions from {}: {err}",
                paths.extensions().display()
            )));
        }

        let waker = options.waker;
        let mut ide = Self {
            services: LanguageServiceManager::new(profile.resources.policy(), waker),
            paths,
            settings,
            profiles,
            profile,
            languages: base_languages.clone(),
            base_languages,
            extensions,
            themes: Vec::new(),
            theme: theme::builtin_dark(),
            decorators: Vec::new(),
            commands: CommandRegistry::with_builtins(),
            trust,
            workspace: None,
            max_document_bytes: ide_text::MAX_DOCUMENT_BYTES,
            documents: BTreeMap::new(),
            next_document: 0,
            reported_failures: HashSet::new(),
            pending_definition: None,
            permission_epoch: 0,
            next_tag: 0,
            notices,
        };
        ide.rebuild_contributions();
        ide
    }

    // ---- accessors ----------------------------------------------------------

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn config_paths(&self) -> &ConfigPaths {
        &self.paths
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn themes(&self) -> &[Theme] {
        &self.themes
    }

    pub fn commands(&self) -> &CommandRegistry {
        &self.commands
    }

    pub fn extensions(&self) -> &ExtensionRegistry {
        &self.extensions
    }

    pub fn languages(&self) -> &LanguageRegistry {
        &self.languages
    }

    pub fn workspace(&self) -> Option<&Workspace> {
        self.workspace.as_ref()
    }

    /// Mutable access for expanding the file tree.
    pub fn workspace_mut(&mut self) -> Option<&mut Workspace> {
        self.workspace.as_mut()
    }

    pub fn document(&self, id: DocumentId) -> Option<&OpenDocument> {
        self.documents.get(&id)
    }

    pub fn documents(&self) -> impl Iterator<Item = &OpenDocument> {
        self.documents.values()
    }

    pub fn has_unsaved_documents(&self) -> bool {
        self.documents.values().any(OpenDocument::is_dirty)
    }

    pub fn service_statuses(&self) -> Vec<ide_languages::lsp::ServiceStatus> {
        self.services.statuses()
    }

    pub fn service_pids(&self) -> Vec<u32> {
        self.services.pids()
    }

    pub fn services_spawned(&self) -> u64 {
        self.services.spawn_count()
    }

    /// Notices produced outside `poll` (startup, command errors).
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    // ---- workspace ------------------------------------------------------------

    /// Open a folder. Closes all (clean) documents of the previous workspace;
    /// refuses if any document has unsaved changes.
    pub fn open_workspace(&mut self, path: &Path) -> Result<(), OpenWorkspaceError> {
        if self.has_unsaved_documents() {
            return Err(OpenWorkspaceError::UnsavedDocuments);
        }
        let trust = &self.trust;
        let workspace = Workspace::open(
            path,
            |root| trust.state(root),
            &self.profile.workspace.excluded_dirs,
        )?;
        let ids: Vec<_> = self.documents.keys().copied().collect();
        for id in ids {
            let _ = self.close_document(id, true);
        }
        // Non-blocking: old services finish stopping in the background.
        self.services.stop_all();
        self.reported_failures.clear();
        self.pending_definition = None;
        self.permission_epoch += 1;
        log::info!(
            "opened workspace {} ({:?})",
            workspace.root().display(),
            workspace.trust()
        );
        self.workspace = Some(workspace);
        Ok(())
    }

    /// How `permission` resolves for the open workspace (explicit,
    /// inherited or default), for display.
    pub fn workspace_permission(&self, permission: Permission) -> Option<Resolved> {
        let workspace = self.workspace.as_ref()?;
        Some(self.trust.resolve(workspace.root(), permission))
    }

    /// Why trust settings are unusable, if they are.
    pub fn trust_unavailable_reason(&self) -> Option<&str> {
        self.trust.unavailable_reason()
    }

    /// Authorise work that needs `permission` in the open workspace. Check
    /// the returned token again with [`Ide::is_authorized`] before applying
    /// results; a trust change or workspace switch invalidates it.
    pub fn authorize(&self, permission: Permission) -> Result<Authorization, String> {
        let workspace = self.workspace.as_ref().ok_or("no workspace is open")?;
        let resolved = self.trust.resolve(workspace.root(), permission);
        if !resolved.is_granted() {
            return Err(match permission {
                Permission::WorkspaceExecution => {
                    "this folder is restricted; trust it to run its tools".into()
                }
                Permission::ExternalSharing => {
                    "sharing this folder with external services is turned off".into()
                }
            });
        }
        Ok(Authorization {
            permission,
            epoch: self.permission_epoch,
            root: workspace.root().to_path_buf(),
        })
    }

    /// Whether an earlier authorisation still holds.
    pub fn is_authorized(&self, authorization: &Authorization) -> bool {
        authorization.epoch == self.permission_epoch
            && self.workspace.as_ref().is_some_and(|w| {
                w.root() == authorization.root
                    && self
                        .trust
                        .resolve(w.root(), authorization.permission)
                        .is_granted()
            })
    }

    /// Grant or revoke trust (workspace execution) for the open folder.
    ///
    /// A grant is saved before it takes effect. A revocation takes effect
    /// immediately, cancelling dependent work, even if saving it fails; the
    /// error then says it will not survive a restart.
    pub fn set_workspace_trust(&mut self, trusted: bool) -> Result<(), String> {
        self.set_workspace_permission(Permission::WorkspaceExecution, trusted)
    }

    /// Allow or deny sending this folder's content to external services.
    pub fn set_workspace_sharing(&mut self, allowed: bool) -> Result<(), String> {
        self.set_workspace_permission(Permission::ExternalSharing, allowed)
    }

    fn set_workspace_permission(
        &mut self,
        permission: Permission,
        granted: bool,
    ) -> Result<(), String> {
        let Some(workspace) = &self.workspace else {
            return Err("no workspace is open".into());
        };
        let root = workspace.root().to_path_buf();
        let result = if granted {
            self.trust.grant(&root, permission)
        } else {
            self.trust.deny(&root, permission)
        };
        // Any change (even a failed revoke, which still applies) invalidates
        // earlier authorisations.
        self.permission_epoch += 1;
        let persisted = result.map_err(|err| {
            if granted {
                format!("{err}; {} was not granted", permission.label())
            } else {
                format!(
                    "{err}; {} is off for now but will be back after a restart unless the trust file is fixed",
                    permission.label()
                )
            }
        });
        if permission == Permission::WorkspaceExecution {
            self.apply_execution_trust();
        }
        persisted
    }

    /// Bring running services in line with the current execution trust.
    fn apply_execution_trust(&mut self) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        let state = self.trust.state(workspace.root());
        workspace.set_trust(state);
        let ids: Vec<_> = self.documents.keys().copied().collect();
        if state.is_trusted() {
            self.reported_failures.clear();
            for id in ids {
                self.attach_service(id);
            }
        } else {
            self.pending_definition = None;
            let mut keys = BTreeSet::new();
            for id in ids {
                if let Some(doc) = self.documents.get_mut(&id)
                    && let Some(key) = doc.service.take()
                {
                    doc.diagnostics.clear();
                    keys.insert(key);
                }
            }
            for key in keys {
                self.services.stop(&key);
            }
        }
    }

    // ---- documents ------------------------------------------------------------

    /// Open a file, or return the existing document for it.
    pub fn open_file(&mut self, path: &Path) -> Result<DocumentId, OpenError> {
        let canonical = crate::workspace::canonicalize(path).map_err(|err| OpenError::Io {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        if let Some(doc) = self.documents.values().find(|d| d.path == canonical) {
            return Ok(doc.id);
        }
        let (text, fingerprint) = read_document(&canonical, self.max_document_bytes)?;
        let language = self.languages.detect(&canonical);
        let syntax = language
            .grammar
            .and_then(|grammar| match SyntaxTree::new(grammar) {
                Ok(mut tree) => {
                    tree.parse(text.rope());
                    Some(tree)
                }
                Err(err) => {
                    self.notices.push(Notice::Warning(err.to_string()));
                    None
                }
            });
        self.next_document += 1;
        let id = DocumentId(self.next_document);
        let document = OpenDocument {
            id,
            uri: path_to_uri(&canonical),
            path: canonical,
            language: language.id.clone(),
            text,
            selection: Selection::default(),
            preferred_column: None,
            syntax,
            diagnostics: Vec::new(),
            service: None,
            fingerprint: Some(fingerprint),
            disk_state: DiskState::InSync,
            external: None,
            acknowledged: None,
        };
        if document.text.had_mixed_line_endings() {
            self.notices.push(Notice::Warning(format!(
                "{} has mixed line endings; saving will normalise them to {}",
                document.file_name(),
                document.text.line_ending().label()
            )));
        }
        self.documents.insert(id, document);
        self.attach_service(id);
        Ok(id)
    }

    /// Close a document. Refuses to discard unsaved changes unless `force`.
    pub fn close_document(&mut self, id: DocumentId, force: bool) -> Result<(), CloseError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        if doc.is_dirty() && !force {
            return Err(CloseError::Unsaved(doc.file_name()));
        }
        let doc = self.documents.remove(&id).expect("checked above");
        if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
            self.services.close_document(key, uri);
        }
        if self.pending_definition.is_some_and(|(_, d, _)| d == id) {
            self.pending_definition = None;
        }
        Ok(())
    }

    /// Apply an editing command at the document's selection.
    pub fn edit(&mut self, id: DocumentId, command: EditCommand) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let mut selection = doc.selection;
        match doc.text.execute(&mut selection, command) {
            Ok(changes) => {
                doc.selection = selection;
                doc.preferred_column = None;
                self.after_changes(id, &changes);
            }
            Err(err) => self
                .notices
                .push(Notice::Error(format!("edit rejected: {err}"))),
        }
    }

    pub fn move_caret(&mut self, id: DocumentId, movement: Movement, extend: bool) {
        if let Some(doc) = self.documents.get_mut(&id) {
            let mut preferred = doc.preferred_column;
            doc.selection =
                doc.text
                    .move_selection(doc.selection, movement, extend, &mut preferred);
            doc.preferred_column = preferred;
            doc.text.break_undo_group();
        }
    }

    pub fn set_selection(&mut self, id: DocumentId, selection: Selection) {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.selection = selection.clamped(doc.text.len_chars());
            doc.preferred_column = None;
            doc.text.break_undo_group();
        }
    }

    pub fn select_all(&mut self, id: DocumentId) {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.selection = Selection::new(0, doc.text.len_chars());
        }
    }

    pub fn selected_text(&self, id: DocumentId) -> Option<String> {
        let doc = self.documents.get(&id)?;
        (!doc.selection.is_empty()).then(|| doc.text.slice_to_string(doc.selection.range()))
    }

    pub fn undo(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let Some((changes, selection)) = doc.text.undo() {
            doc.selection = selection;
            self.after_changes(id, &changes);
        }
    }

    pub fn redo(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let Some((changes, selection)) = doc.text.redo() {
            doc.selection = selection;
            self.after_changes(id, &changes);
        }
    }

    fn after_changes(&mut self, id: DocumentId, changes: &[AppliedChange]) {
        if changes.is_empty() {
            return;
        }
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let Some(syntax) = &mut doc.syntax {
            for change in changes {
                syntax.edit(change);
            }
            // Bounded work per keystroke; the rest happens on idle frames.
            syntax.parse_within(doc.text.rope(), KEYSTROKE_PARSE_BUDGET);
        }
        for change in changes {
            doc.shift_diagnostics(change);
        }
        if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
            let version = doc.lsp_version();
            let text = &doc.text;
            if let Err(err) = self
                .services
                .change_document(key, uri, version, changes, || text.text())
            {
                log::warn!("could not send change to language server: {err}");
            }
        }
    }

    /// Limit the size of files opened, reloaded or compared. Clamped to
    /// [`ide_text::MAX_DOCUMENT_BYTES`].
    pub fn set_max_document_bytes(&mut self, limit: usize) {
        self.max_document_bytes = limit.min(ide_text::MAX_DOCUMENT_BYTES);
    }

    /// Save a document. Refuses to overwrite a file whose content changed on
    /// disk unless the user acknowledged that exact version (see
    /// [`Ide::overwrite`] and [`Ide::keep_buffer_over_disk`]).
    pub fn save(&mut self, id: DocumentId) -> Result<(), SaveError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        let mut allowed = vec![
            doc.fingerprint
                .map_or(ExternalVersion::Missing, ExternalVersion::Present),
            // Recreating a deleted file cannot lose anyone's data.
            ExternalVersion::Missing,
        ];
        allowed.extend(doc.acknowledged);
        let path = doc.path.clone();
        let bytes = doc.text.to_bytes();
        let revision = doc.revision();
        let result = crate::fsio::save_checked(
            &path,
            &bytes,
            &allowed,
            self.max_document_bytes.max(bytes.len()),
        );
        let doc = self.documents.get_mut(&id).expect("checked above");
        match result {
            Ok(fingerprint) => {
                doc.fingerprint = Some(fingerprint);
                doc.disk_state = DiskState::InSync;
                doc.external = None;
                doc.acknowledged = None;
                if doc.revision() == revision {
                    doc.text.mark_saved();
                }
                if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
                    self.services.save_document(key, uri);
                }
                Ok(())
            }
            Err(crate::fsio::WriteError::Conflict(external)) => {
                doc.acknowledged = None;
                doc.external = external;
                doc.disk_state = match external {
                    Some(ExternalVersion::Missing) => DiskState::DeletedOnDisk,
                    _ => DiskState::ModifiedOnDisk,
                };
                Err(SaveError::Conflict { path, external })
            }
            Err(crate::fsio::WriteError::Unsafe(reason)) => {
                doc.disk_state = DiskState::ReplacedOnDisk;
                Err(SaveError::Unsafe { path, reason })
            }
            Err(crate::fsio::WriteError::Io(err)) => Err(SaveError::Io {
                path,
                message: crate::fsio::describe(&err),
            }),
        }
    }

    /// Save, replacing exactly the external version the user saw (for
    /// example the one reported by [`SaveError::Conflict`]). If the file
    /// changed again since, this is another conflict.
    pub fn overwrite(
        &mut self,
        id: DocumentId,
        external: ExternalVersion,
    ) -> Result<(), SaveError> {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.acknowledged = Some(external);
        }
        self.save(id)
    }

    /// Save the buffer to a new file and continue editing it there. The
    /// target must not exist yet; the original file is left untouched.
    pub fn save_as(&mut self, id: DocumentId, target: &Path) -> Result<(), SaveError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        let unsafe_err = |reason: String| SaveError::Unsafe {
            path: target.to_path_buf(),
            reason,
        };
        let name = target
            .file_name()
            .ok_or_else(|| unsafe_err("no file name given".into()))?;
        let parent = match target.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let parent = crate::workspace::canonicalize(parent).map_err(|err| SaveError::Io {
            path: target.to_path_buf(),
            message: crate::fsio::describe(&err),
        })?;
        let resolved = parent.join(name);
        let bytes = doc.text.to_bytes();
        let revision = doc.revision();
        let fingerprint = crate::fsio::save_checked(
            &resolved,
            &bytes,
            &[ExternalVersion::Missing],
            self.max_document_bytes.max(bytes.len()),
        )
        .map_err(|err| match err {
            crate::fsio::WriteError::Conflict(_) => {
                unsafe_err("a file with that name already exists".into())
            }
            crate::fsio::WriteError::Unsafe(reason) => unsafe_err(reason),
            crate::fsio::WriteError::Io(err) => SaveError::Io {
                path: resolved.clone(),
                message: crate::fsio::describe(&err),
            },
        })?;

        // Re-register under the new path and language.
        let doc = self.documents.get_mut(&id).expect("checked above");
        if let (Some(key), Some(uri)) = (doc.service.take(), &doc.uri) {
            self.services.close_document(&key, uri);
        }
        let language = self.languages.detect(&resolved);
        let doc = self.documents.get_mut(&id).expect("checked above");
        if doc.language != language.id {
            doc.language = language.id.clone();
            doc.syntax = language
                .grammar
                .and_then(|grammar| SyntaxTree::new(grammar).ok())
                .map(|mut tree| {
                    tree.parse(doc.text.rope());
                    tree
                });
        }
        doc.uri = path_to_uri(&resolved);
        doc.path = resolved;
        doc.fingerprint = Some(fingerprint);
        doc.disk_state = DiskState::InSync;
        doc.external = None;
        doc.acknowledged = None;
        doc.diagnostics.clear();
        if doc.revision() == revision {
            doc.text.mark_saved();
        }
        self.attach_service(id);
        Ok(())
    }

    /// Save every dirty document; returns the failures.
    pub fn save_all(&mut self) -> Vec<SaveError> {
        let dirty: Vec<_> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| d.id)
            .collect();
        dirty
            .into_iter()
            .filter_map(|id| self.save(id).err())
            .collect()
    }

    /// The current file content, for comparing with the buffer. Uses the
    /// same bounded reader as open and reload.
    pub fn disk_text(&self, id: DocumentId) -> Result<String, OpenError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(String::new());
        };
        let (text, _) = read_document(&doc.path, self.max_document_bytes)?;
        Ok(text.text())
    }

    /// Replace the buffer with the file on disk, discarding unsaved edits.
    /// On failure the buffer, history and dirty state are untouched.
    pub fn reload(&mut self, id: DocumentId) -> Result<(), OpenError> {
        let Some(doc) = self.documents.get_mut(&id) else {
            return Ok(());
        };
        let (bytes, fingerprint) = crate::fsio::read_bounded(&doc.path, self.max_document_bytes)
            .map_err(|err| open_error(&doc.path, err))?;
        // Decode first so a failure leaves the buffer as it was.
        ide_text::Document::from_bytes(&bytes).map_err(|source| OpenError::Unsupported {
            path: doc.path.clone(),
            source,
        })?;
        let change =
            doc.text
                .reload_from_bytes(&bytes)
                .map_err(|source| OpenError::Unsupported {
                    path: doc.path.clone(),
                    source,
                })?;
        doc.fingerprint = Some(fingerprint);
        doc.disk_state = DiskState::InSync;
        doc.external = None;
        doc.acknowledged = None;
        doc.selection = doc.selection.clamped(doc.text.len_chars());
        doc.diagnostics.clear();
        self.after_changes(id, &[change]);
        Ok(())
    }

    /// Keep the buffer: the external version that was reported becomes the
    /// one the next save may overwrite. If that version could not be read,
    /// the next save reports a fresh conflict instead.
    pub fn keep_buffer_over_disk(&mut self, id: DocumentId) {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.acknowledged = doc.external.take();
            doc.disk_state = DiskState::InSync;
        }
    }

    /// The differing on-disk version last observed for a document.
    pub fn external_version(&self, id: DocumentId) -> Option<ExternalVersion> {
        self.documents.get(&id).and_then(|d| d.external)
    }

    /// Detect external modifications. Clean documents reload automatically;
    /// dirty ones are flagged and left untouched.
    pub fn check_external_changes(&mut self) -> Vec<IdeEvent> {
        use crate::fsio::Probe;
        let mut events = Vec::new();
        let ids: Vec<_> = self.documents.keys().copied().collect();
        for id in ids {
            let doc = &self.documents[&id];
            let Some(known) = doc.fingerprint else {
                continue;
            };
            // An acknowledged version is not reported again.
            let probe = match doc.acknowledged {
                Some(ExternalVersion::Present(ack)) => {
                    match crate::fsio::probe(&doc.path, &ack, self.max_document_bytes) {
                        Probe::Unchanged | Probe::Refreshed(_) => continue,
                        _ => crate::fsio::probe(&doc.path, &known, self.max_document_bytes),
                    }
                }
                _ => crate::fsio::probe(&doc.path, &known, self.max_document_bytes),
            };
            let name = doc.file_name();
            let dirty = doc.is_dirty();
            let previous = doc.disk_state;
            let doc = self.documents.get_mut(&id).expect("exists");
            let (state, external, message) = match probe {
                Probe::Unchanged => {
                    if previous != DiskState::InSync && doc.acknowledged.is_none() {
                        doc.disk_state = DiskState::InSync;
                        doc.external = None;
                    }
                    continue;
                }
                Probe::Refreshed(current) => {
                    doc.fingerprint = Some(current);
                    continue;
                }
                Probe::Modified(Some(_)) if !dirty => {
                    match self.reload(id) {
                        Ok(()) => events.push(IdeEvent::Notice(Notice::Info(format!(
                            "{name} changed on disk and was reloaded"
                        )))),
                        Err(err) => events.push(IdeEvent::Notice(Notice::Error(err.to_string()))),
                    }
                    continue;
                }
                Probe::Modified(current) => (
                    DiskState::ModifiedOnDisk,
                    current.map(ExternalVersion::Present),
                    format!(
                        "{name} changed on disk and has unsaved changes here; choose Reload, Compare or Keep mine"
                    ),
                ),
                Probe::Deleted => (
                    DiskState::DeletedOnDisk,
                    Some(ExternalVersion::Missing),
                    format!("{name} was deleted on disk; saving will recreate it"),
                ),
                Probe::Replaced => (
                    DiskState::ReplacedOnDisk,
                    None,
                    format!(
                        "{name} was replaced by a link, folder or special file; saving there is refused, use Save As"
                    ),
                ),
                Probe::Inaccessible(reason) => (
                    DiskState::Inaccessible,
                    None,
                    format!("{name} can no longer be read ({reason})"),
                ),
            };
            if previous == state && doc.external == external {
                continue; // already reported
            }
            doc.disk_state = state;
            doc.external = external;
            events.push(IdeEvent::Notice(Notice::Warning(message)));
        }
        events
    }

    // ---- language features --------------------------------------------------

    /// Syntax classes for `lines`, as char ranges.
    pub fn syntax_spans(
        &self,
        id: DocumentId,
        lines: Range<usize>,
    ) -> Vec<(Range<usize>, HighlightClass)> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let Some(syntax) = &doc.syntax else {
            return Vec::new();
        };
        let text = &doc.text;
        let start_byte = text.rope().line_to_byte(lines.start.min(text.len_lines()));
        let end_byte = text.rope().line_to_byte(lines.end.min(text.len_lines()));
        syntax
            .highlights(text.rope(), start_byte..end_byte)
            .into_iter()
            .map(|span| {
                (
                    text.byte_to_char(span.bytes.start)..text.byte_to_char(span.bytes.end),
                    span.class,
                )
            })
            .collect()
    }

    /// Decorations for `lines`, ordered by layer.
    pub fn decorations(&self, id: DocumentId, lines: Range<usize>) -> Vec<Decoration> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for provider in self
            .decorators
            .iter()
            .filter(|p| p.applies_to(&doc.language))
        {
            provider.decorate(&doc.text, lines.clone(), &mut out);
        }
        diagnostic_decorations(&doc.text, &doc.diagnostics, lines, &mut out);
        out.sort_by_key(|d| d.layer);
        out
    }

    pub fn capabilities(&self, id: DocumentId) -> DocumentCapabilities {
        let mut caps = DocumentCapabilities::default();
        let Some(doc) = self.documents.get(&id) else {
            return caps;
        };
        if doc.syntax.is_some() {
            caps.syntax.insert(Capability::SyntaxHighlighting);
        }
        if let SemanticStatus::Service {
            state: ServiceState::Running,
            capabilities,
            ..
        } = self.language_status(id).semantic
        {
            caps.semantic = capabilities;
        }
        caps
    }

    pub fn language_status(&self, id: DocumentId) -> LanguageStatus {
        let Some(doc) = self.documents.get(&id) else {
            return LanguageStatus {
                language: String::new(),
                grammar: None,
                syntax_too_large: false,
                semantic: SemanticStatus::NoServer,
            };
        };
        let definition = self.languages.get(&doc.language);
        let language = definition.map_or_else(|| doc.language.to_string(), |d| d.name.clone());
        let grammar = doc
            .syntax
            .as_ref()
            .filter(|s| s.has_tree())
            .map(SyntaxTree::grammar);
        let syntax_too_large = definition.is_some_and(|d| d.grammar.is_some())
            && doc.text.len_bytes() > ide_languages::syntax::MAX_SYNTAX_BYTES;
        let semantic = match definition.and_then(|d| d.server.as_ref()) {
            None => SemanticStatus::NoServer,
            Some(server) if !self.profile.languages.allows(&server.id) => {
                SemanticStatus::DisabledByProfile {
                    server: server.id.clone(),
                }
            }
            Some(server) => match &self.workspace {
                None => SemanticStatus::OutsideWorkspace,
                Some(ws) if !doc.path.starts_with(ws.root()) => SemanticStatus::OutsideWorkspace,
                Some(ws) if !ws.trust().is_trusted() => SemanticStatus::RestrictedWorkspace {
                    server: server.id.clone(),
                },
                Some(ws) => {
                    let key = ServiceKey {
                        root: ws.root().to_path_buf(),
                        server_id: server.id.clone(),
                    };
                    match self.services.status(&key) {
                        Some(status) => SemanticStatus::Service {
                            server: server.id.clone(),
                            state: status.state,
                            capabilities: status.capabilities,
                        },
                        None => SemanticStatus::Service {
                            server: server.id.clone(),
                            state: ServiceState::Stopped,
                            capabilities: CapabilitySet::empty(),
                        },
                    }
                }
            },
        };
        LanguageStatus {
            language,
            grammar,
            syntax_too_large,
            semantic,
        }
    }

    /// Request the definition of the symbol at the caret. The result arrives
    /// through [`Ide::poll`] as [`IdeEvent::Navigate`] or a notice.
    pub fn goto_definition(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let (Some(key), Some(uri)) = (doc.service.clone(), doc.uri.clone()) else {
            return Err(match self.language_status(id).semantic {
                SemanticStatus::RestrictedWorkspace { server } => {
                    format!(
                        "Go to definition needs {server}, which is disabled in restricted workspaces"
                    )
                }
                SemanticStatus::NoServer => {
                    "No language server provides definitions for this file".into()
                }
                SemanticStatus::DisabledByProfile { server } => {
                    format!("{server} is disabled by the current profile")
                }
                SemanticStatus::OutsideWorkspace => "File is outside the workspace".into(),
                SemanticStatus::Service { .. } => "Language server is not available".into(),
            });
        };
        let position = doc.text.char_to_utf16(doc.selection.head);
        self.next_tag += 1;
        let tag = self.next_tag;
        self.services
            .request_definition(&key, &uri, position, tag)
            .map_err(|err| err.to_string())?;
        self.pending_definition = Some((tag, id, self.permission_epoch));
        Ok(())
    }

    /// Restart every language service used by open documents.
    pub fn restart_language_services(&mut self) {
        let keys: BTreeSet<_> = self
            .documents
            .values()
            .filter_map(|d| d.service.clone())
            .collect();
        self.reported_failures.clear();
        for key in keys {
            if let Err(err) = self.services.restart(&key) {
                self.notices.push(Notice::Error(err.to_string()));
            }
        }
        let unattached: Vec<_> = self
            .documents
            .values()
            .filter(|d| d.service.is_none())
            .map(|d| d.id)
            .collect();
        for id in unattached {
            self.attach_service(id);
        }
    }

    /// Register a document with its language service if policy allows.
    fn attach_service(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if doc.service.is_some() {
            return;
        }
        let Some(workspace) = &self.workspace else {
            return;
        };
        if !doc.path.starts_with(workspace.root())
            || self.authorize(Permission::WorkspaceExecution).is_err()
        {
            return;
        }
        let Some(server) = self
            .languages
            .get(&doc.language)
            .and_then(|d| d.server.clone())
        else {
            return;
        };
        if !self.profile.languages.allows(&server.id) {
            return;
        }
        let Some(uri) = doc.uri.clone() else { return };
        let key = ServiceKey {
            root: workspace.root().to_path_buf(),
            server_id: server.id.clone(),
        };
        let version = doc.lsp_version();
        let language_id = doc.language.to_string();
        let text = &doc.text;
        match self
            .services
            .open_document(&key, &server, uri, &language_id, version, || text.text())
        {
            Ok(()) => {
                self.documents.get_mut(&id).expect("exists").service = Some(key);
            }
            Err(err) => {
                if self.reported_failures.insert(key) {
                    self.notices.push(Notice::Warning(format!(
                        "{err}. Syntax highlighting still works; semantic features are unavailable."
                    )));
                }
            }
        }
    }

    /// Process language-service events and timers.
    pub fn poll(&mut self, now: Instant) -> Vec<IdeEvent> {
        let mut events: Vec<IdeEvent> = self
            .take_notices()
            .into_iter()
            .map(IdeEvent::Notice)
            .collect();
        for event in self.services.poll(now) {
            match event {
                ManagerEvent::Ready { key } => {
                    for uri in self.services.documents_awaiting_open(&key) {
                        if let Some(doc) = self
                            .documents
                            .values()
                            .find(|d| d.uri.as_ref() == Some(&uri))
                        {
                            let (version, text) = (doc.lsp_version(), doc.text.text());
                            if let Err(err) = self.services.send_open(&key, &uri, version, text) {
                                log::warn!("didOpen failed: {err}");
                            }
                        }
                    }
                    events.push(IdeEvent::Changed);
                }
                ManagerEvent::StateChanged { key, state } => {
                    match &state {
                        ServiceState::Crashed { message } => events.push(IdeEvent::Notice(Notice::Warning(format!(
                            "{} crashed and will restart: {message}",
                            key.server_id
                        )))),
                        ServiceState::Failed { message } => events.push(IdeEvent::Notice(Notice::Error(format!(
                            "{} stopped: {message}. Use \"Restart Language Servers\" to try again.",
                            key.server_id
                        )))),
                        _ => {}
                    }
                    if !matches!(state, ServiceState::Running | ServiceState::Starting) {
                        for doc in self
                            .documents
                            .values_mut()
                            .filter(|d| d.service.as_ref() == Some(&key))
                        {
                            doc.diagnostics.clear();
                        }
                    }
                    events.push(IdeEvent::Changed);
                }
                ManagerEvent::Diagnostics {
                    key,
                    uri,
                    version,
                    diagnostics,
                } => {
                    // Late results from a service the document no longer
                    // uses (for example after revoking trust) are dropped.
                    if let Some(doc) = self
                        .documents
                        .values_mut()
                        .find(|d| d.uri.as_ref() == Some(&uri) && d.service.as_ref() == Some(&key))
                    {
                        if version.is_some_and(|v| v != doc.lsp_version()) {
                            continue; // stale: a newer publication will follow
                        }
                        let text = &doc.text;
                        doc.diagnostics = diagnostics
                            .into_iter()
                            .map(|d| {
                                let start = text.utf16_to_char(to_utf16(d.range.start));
                                let end = text.utf16_to_char(to_utf16(d.range.end)).max(start);
                                DocumentDiagnostic {
                                    range: start..end,
                                    severity: Severity::from_lsp(d.severity),
                                    message: d.message,
                                    source: d.source,
                                }
                            })
                            .collect();
                        events.push(IdeEvent::Changed);
                    }
                }
                ManagerEvent::Definition { tag, result } => {
                    // Drop results requested before a trust change.
                    if self.pending_definition.map(|(t, _, e)| (t, e))
                        != Some((tag, self.permission_epoch))
                    {
                        continue;
                    }
                    self.pending_definition = None;
                    match result {
                        Ok(locations) => match locations.first() {
                            None => events
                                .push(IdeEvent::Notice(Notice::Info("No definition found".into()))),
                            Some(location) => match uri_to_path(&location.uri) {
                                Some(path) => match self.open_file(&path) {
                                    Ok(target) => {
                                        let doc =
                                            self.documents.get_mut(&target).expect("just opened");
                                        let offset =
                                            doc.text.utf16_to_char(to_utf16(location.range.start));
                                        doc.selection = Selection::caret(offset);
                                        events.push(IdeEvent::Navigate(target));
                                    }
                                    Err(err) => events
                                        .push(IdeEvent::Notice(Notice::Error(err.to_string()))),
                                },
                                None => events.push(IdeEvent::Notice(Notice::Info(format!(
                                    "Definition is in a non-file location: {}",
                                    location.uri.as_str()
                                )))),
                            },
                        },
                        Err(message) => events.push(IdeEvent::Notice(Notice::Error(format!(
                            "Go to definition failed: {message}"
                        )))),
                    }
                }
                ManagerEvent::Message { key, message } => {
                    events.push(IdeEvent::Notice(Notice::Info(format!(
                        "{}: {message}",
                        key.server_id
                    ))));
                }
            }
        }
        events
    }

    /// True if a document's syntax tree is behind its text (a keystroke
    /// reparse ran out of budget).
    pub fn has_pending_syntax(&self) -> bool {
        self.documents
            .values()
            .any(|d| d.syntax.as_ref().is_some_and(SyntaxTree::is_stale))
    }

    /// Finish deferred reparses. Call when the UI has no pending input.
    pub fn finish_pending_syntax(&mut self) {
        for doc in self.documents.values_mut() {
            if let Some(syntax) = &mut doc.syntax
                && syntax.is_stale()
            {
                syntax.parse(doc.text.rope());
            }
        }
    }

    /// When `poll` next needs to run for timers (idle eviction, restarts).
    pub fn next_wakeup(&self) -> Option<Instant> {
        self.services.next_deadline()
    }

    // ---- commands, themes, extensions -----------------------------------------

    /// Execute a command by id against the active document.
    pub fn execute_command(
        &mut self,
        id: &str,
        active: Option<DocumentId>,
    ) -> Result<CommandOutcome, String> {
        let descriptor = self
            .commands
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown command `{id}`"))?;
        if let CommandHandler::Action(action) = descriptor.handler {
            return match action {
                CommandAction::InsertText(text) => {
                    let doc = active.ok_or("open a document first")?;
                    self.edit(doc, EditCommand::Insert(text));
                    Ok(CommandOutcome::Done)
                }
                CommandAction::SetEditorTheme(theme) => {
                    let qualified = if theme.contains('/') || theme.starts_with("builtin.") {
                        theme
                    } else {
                        let extension = match &descriptor.source {
                            crate::commands::CommandSource::Extension(ext) => ext.clone(),
                            crate::commands::CommandSource::BuiltIn => String::new(),
                        };
                        format!("{extension}/{theme}")
                    };
                    self.set_theme(&qualified)?;
                    Ok(CommandOutcome::Done)
                }
            };
        }
        let need = || active.ok_or_else(|| "open a document first".to_owned());
        match id {
            ids::SAVE => {
                let doc = need()?;
                self.save(doc).map_err(|e| e.to_string())?;
            }
            ids::SAVE_ALL => {
                let errors = self.save_all();
                if !errors.is_empty() {
                    return Err(errors
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("\n"));
                }
            }
            ids::UNDO => self.undo(need()?),
            ids::REDO => self.redo(need()?),
            ids::SELECT_ALL => self.select_all(need()?),
            ids::TOGGLE_THEME => self.toggle_theme(),
            ids::TRUST_WORKSPACE => self.set_workspace_trust(true)?,
            ids::RESTRICT_WORKSPACE => self.set_workspace_trust(false)?,
            ids::ALLOW_SHARING => self.set_workspace_sharing(true)?,
            ids::DENY_SHARING => self.set_workspace_sharing(false)?,
            ids::GOTO_DEFINITION => self.goto_definition(need()?)?,
            ids::RESTART_SERVERS => self.restart_language_services(),
            _ => return Ok(CommandOutcome::NotHandledByCore),
        }
        Ok(CommandOutcome::Done)
    }

    pub fn set_theme(&mut self, id: &str) -> Result<(), String> {
        let theme = self
            .themes
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| format!("theme `{id}` is not available"))?;
        self.theme = theme;
        self.settings.theme = Some(id.to_owned());
        self.persist_settings();
        Ok(())
    }

    /// Switch between the built-in light and dark themes.
    pub fn toggle_theme(&mut self) {
        let next = match self.theme.variant() {
            ThemeVariant::Dark => theme::BUILTIN_LIGHT,
            ThemeVariant::Light => theme::BUILTIN_DARK,
        };
        let _ = self.set_theme(next);
    }

    pub fn set_extension_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        if self.extensions.set_enabled(id, enabled)? {
            if enabled {
                self.settings.disabled_extensions.remove(id);
            } else {
                self.settings.disabled_extensions.insert(id.to_owned());
            }
            self.persist_settings();
            self.rebuild_contributions();
        }
        Ok(())
    }

    fn persist_settings(&mut self) {
        if let Err(err) = self.settings.save(&self.paths.settings()) {
            self.notices.push(Notice::Error(err.to_string()));
        }
    }

    /// Recompute languages, themes, decorations and commands from the active
    /// extensions. Open documents keep their current language.
    fn rebuild_contributions(&mut self) {
        let contributions = self.extensions.active_contributions();

        let mut languages = self.base_languages.clone();
        for contributed in &contributions.languages {
            let item = &contributed.item;
            let grammar = match item
                .grammar
                .as_deref()
                .map(|g| (g, GrammarId::from_name(g)))
            {
                Some((name, None)) => {
                    self.notices.push(Notice::Warning(format!(
                        "{}: unknown grammar `{name}` for language `{}`",
                        contributed.extension_id, item.id
                    )));
                    None
                }
                Some((_, grammar)) => grammar,
                None => None,
            };
            let definition = LanguageDefinition {
                id: LanguageId::new(&item.id),
                name: item.name.clone(),
                extensions: item.extensions.clone(),
                file_names: item.file_names.clone(),
                grammar,
                server: None,
                source: DefinitionSource::Extension(contributed.extension_id.clone()),
            };
            if let Err(err) = languages.register(definition) {
                self.notices.push(Notice::Warning(format!(
                    "{}: {err}",
                    contributed.extension_id
                )));
            }
        }
        self.languages = languages;

        let mut themes = vec![theme::builtin_dark(), theme::builtin_light()];
        for contributed in &contributions.themes {
            let (theme, unknown) = theme::from_contribution(contributed);
            if !unknown.is_empty() {
                self.notices.push(Notice::Warning(format!(
                    "{}: ignored unknown theme keys {}",
                    contributed.extension_id,
                    unknown.join(", ")
                )));
            }
            themes.push(theme);
        }
        self.themes = themes;
        let wanted = self
            .settings
            .theme
            .clone()
            .unwrap_or_else(|| self.profile.theme.clone());
        self.theme = self
            .themes
            .iter()
            .find(|t| t.id == wanted)
            .or_else(|| self.themes.iter().find(|t| t.id == self.profile.theme))
            .cloned()
            .unwrap_or_else(theme::builtin_dark);

        self.decorators.clear();
        for contributed in &contributions.decorations {
            match PatternDecorationProvider::from_contribution(contributed) {
                Ok(provider) => self.decorators.push(Box::new(provider)),
                Err(err) => self.notices.push(Notice::Warning(format!(
                    "{}: {err}",
                    contributed.extension_id
                ))),
            }
        }
        self.commands.set_extension_commands(&contributions);
    }

    /// Stop language services, waiting briefly for orderly shutdown.
    pub fn shutdown(&mut self) {
        self.services.shutdown_all(Duration::from_secs(2));
    }

    /// Caret position for display (one-based line and column).
    pub fn caret_display(&self, id: DocumentId) -> Option<(usize, usize)> {
        let doc = self.documents.get(&id)?;
        let TextPosition { line, column } = doc.text.char_to_position(doc.selection.head);
        Some((line + 1, column + 1))
    }

    /// Paths of open documents that are dirty, for exit confirmation.
    pub fn unsaved_paths(&self) -> Vec<PathBuf> {
        self.documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| d.path.clone())
            .collect()
    }
}

impl Drop for Ide {
    fn drop(&mut self) {
        self.services.shutdown_all(Duration::from_millis(500));
    }
}

fn to_utf16(position: ide_languages::lsp::lsp_types::Position) -> Utf16Position {
    Utf16Position {
        line: position.line,
        character: position.character,
    }
}
