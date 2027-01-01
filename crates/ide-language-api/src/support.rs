//! Small helpers shared by the ecosystem crates: bounded file reads, the
//! private temporary folder and a provider that only names a language
//! server.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::capability::{Capability, CapabilitySet};
use crate::provider::{
    ExperimentalServer, LanguageProvider, ProviderError, ProviderId, ProviderRole, SemanticConfig,
};
use crate::server::ServerConfig;

/// A built-in provider id; panics on an invalid literal (a programming
/// error caught by every test that builds the provider).
pub fn builtin_id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

/// The text of a regular file of at most `max_bytes`; `None` for a link,
/// a folder, a larger file or a read error.
pub fn read_small_file(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    // The file may have grown since: never more than the bound is read.
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(max_bytes + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= max_bytes).then_some(text)
}

/// The first `max_bytes` of a regular file; `None` for a link, a folder or a
/// read error. For what a file of any size says at its beginning.
pub fn read_file_start(path: &Path, max_bytes: u64) -> Option<String> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max_bytes)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Sorite's folder inside the system's temporary folder, for scripts, built
/// programs and reports whose names are known beforehand.
///
/// On Linux every user of a machine shares `/tmp`. A name that can be
/// guessed could be made there first by somebody else, who then owns the
/// file and can change it after Sorite looked: a script a build runs, or a
/// program that is started. So these names are used only below a folder that
/// belongs to this user and that nobody else can enter. If its usual place
/// is taken by something else, one with a new name is used until Sorite
/// ends.
pub fn private_temp_dir() -> PathBuf {
    private_dir_in(&std::env::temp_dir())
}

#[cfg(unix)]
fn private_dir_in(base: &Path) -> PathBuf {
    use std::collections::HashMap;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::sync::{Mutex, PoisonError};

    static OWN: Mutex<Option<HashMap<PathBuf, PathBuf>>> = Mutex::new(None);

    /// Makes a folder that did not exist; never follows a link.
    fn make(path: &Path) -> bool {
        std::fs::DirBuilder::new().mode(0o700).create(path).is_ok()
    }
    /// The owner of a folder only its owner can enter.
    fn owner(path: &Path) -> Option<u32> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        (meta.is_dir() && meta.mode() & 0o077 == 0).then(|| meta.uid())
    }

    let mut own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
    let own = own.get_or_insert_default();
    // Looked at each time: a machine may tidy its temporary folder.
    if let Some(path) = own.get(base)
        && owner(path).is_some()
    {
        return path.clone();
    }
    // A folder that was made just now tells who this user is.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let fresh = base.join(format!("sorite-{}-{stamp:x}", std::process::id()));
    if !make(&fresh) {
        // The temporary folder cannot be written: whatever uses the path
        // says so.
        return fresh;
    }
    let Some(user) = owner(&fresh) else {
        return fresh;
    };
    let usual = base.join(format!("sorite-{user}"));
    let path = if make(&usual) || owner(&usual) == Some(user) {
        let _ = std::fs::remove_dir(&fresh);
        usual
    } else {
        fresh
    };
    own.insert(base.to_path_buf(), path.clone());
    path
}

/// Elsewhere each user has a temporary folder of their own.
#[cfg(not(unix))]
fn private_dir_in(base: &Path) -> PathBuf {
    let path = base.join("sorite");
    let _ = std::fs::create_dir(&path);
    path
}

/// Names the language server for a language, with what the LSP client
/// implements today (diagnostics and definition) as its capabilities.
#[derive(Debug)]
pub struct ServerProvider {
    id: ProviderId,
    server: ServerConfig,
    lens_commands: &'static [&'static str],
    refactorings: &'static [crate::refactoring::RefactorEntry],
    action_groups: Option<&'static crate::refactoring::ActionGroups>,
    relations: Vec<std::sync::Arc<dyn crate::relations::RelationProvider>>,
    inspections: &'static [crate::inspections::InspectionFamily],
    unused_code: Option<&'static crate::inspections::UnusedCode>,
    selection: Option<SelectionFn>,
    less_ahead: Option<fn(&mut ServerConfig)>,
    left_out: Option<fn(&crate::provider::ProjectDescriptor) -> Option<String>>,
    open: Option<OpenProjectFn>,
    experimental: Option<ExperimentalServer>,
}

/// How a server provider names the project to open
/// ([`LanguageProvider::open_project`]).
pub type OpenProjectFn = fn(&crate::provider::ProjectDescriptor, &mut ServerConfig);

/// How a server provider applies a project's selections
/// ([`LanguageProvider::apply_selection`]).
pub type SelectionFn =
    fn(&crate::provider::ProjectDescriptor, &[(String, String)], &mut ServerConfig) -> Vec<String>;

impl ServerProvider {
    pub fn new(id: &str, server: ServerConfig) -> Self {
        Self {
            id: builtin_id(id),
            server,
            lens_commands: &[],
            refactorings: &[],
            action_groups: None,
            relations: Vec::new(),
            inspections: &[],
            unused_code: None,
            selection: None,
            less_ahead: None,
            left_out: None,
            open: None,
            experimental: None,
        }
    }

    /// How the server honours a project's selections
    /// ([`LanguageProvider::apply_selection`]).
    pub fn with_selection(mut self, apply: SelectionFn) -> Self {
        self.selection = Some(apply);
        self
    }

    /// How the server is told to load less before it is asked
    /// ([`LanguageProvider::load_less_ahead`]).
    pub fn with_less_ahead(mut self, change: fn(&mut ServerConfig)) -> Self {
        self.less_ahead = Some(change);
        self
    }

    /// Which uses the server leaves out ([`LanguageProvider::leaves_out`]).
    pub fn with_left_out(
        mut self,
        say: fn(&crate::provider::ProjectDescriptor) -> Option<String>,
    ) -> Self {
        self.left_out = Some(say);
        self
    }

    /// Which project the server is told to open
    /// ([`LanguageProvider::open_project`]).
    pub fn with_open_project(mut self, open: OpenProjectFn) -> Self {
        self.open = Some(open);
        self
    }

    /// An experimental alternative ([`LanguageProvider::experimental`]).
    pub fn experimental(mut self, experimental: ExperimentalServer) -> Self {
        self.experimental = Some(experimental);
        self
    }

    /// Server lens commands the editor may run itself
    /// ([`LanguageProvider::client_lens_commands`]).
    pub fn with_lens_commands(mut self, commands: &'static [&'static str]) -> Self {
        self.lens_commands = commands;
        self
    }
}

impl ServerProvider {
    /// The provider's refactoring table
    /// ([`LanguageProvider::refactorings`]).
    pub fn with_refactorings(
        mut self,
        table: &'static [crate::refactoring::RefactorEntry],
    ) -> Self {
        self.refactorings = table;
        self
    }

    /// Grouped code actions ([`LanguageProvider::action_groups`]).
    pub fn with_action_groups(mut self, groups: &'static crate::refactoring::ActionGroups) -> Self {
        self.action_groups = Some(groups);
        self
    }

    /// Inspection families ([`LanguageProvider::inspections`]).
    pub fn with_inspections(
        mut self,
        families: &'static [crate::inspections::InspectionFamily],
    ) -> Self {
        self.inspections = families;
        self
    }

    /// Unused-code rules ([`LanguageProvider::unused_code`]).
    pub fn with_unused_code(mut self, unused: &'static crate::inspections::UnusedCode) -> Self {
        self.unused_code = Some(unused);
        self
    }

    /// Cross-language relation providers ([`LanguageProvider::relations`]).
    pub fn with_relations(
        mut self,
        relations: Vec<std::sync::Arc<dyn crate::relations::RelationProvider>>,
    ) -> Self {
        self.relations = relations;
        self
    }
}

impl LanguageProvider for ServerProvider {
    fn refactorings(&self) -> &[crate::refactoring::RefactorEntry] {
        self.refactorings
    }
    fn action_groups(&self) -> Option<&'static crate::refactoring::ActionGroups> {
        self.action_groups
    }
    fn inspections(&self) -> &[crate::inspections::InspectionFamily] {
        self.inspections
    }
    fn unused_code(&self) -> Option<&'static crate::inspections::UnusedCode> {
        self.unused_code
    }
    fn relations(&self) -> Vec<std::sync::Arc<dyn crate::relations::RelationProvider>> {
        self.relations.clone()
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn client_lens_commands(&self) -> &[&'static str] {
        self.lens_commands
    }
    fn apply_selection(
        &self,
        project: &crate::provider::ProjectDescriptor,
        selected: &[(String, String)],
        server: &mut ServerConfig,
    ) -> Vec<String> {
        self.selection
            .map(|apply| apply(project, selected, server))
            .unwrap_or_default()
    }
    fn leaves_out(&self, project: &crate::provider::ProjectDescriptor) -> Option<String> {
        self.left_out.and_then(|say| say(project))
    }
    fn load_less_ahead(&self, server: &mut ServerConfig) -> bool {
        self.less_ahead.map(|change| change(server)).is_some()
    }
    fn open_project(
        &self,
        project: &crate::provider::ProjectDescriptor,
        server: &mut ServerConfig,
    ) {
        if let Some(open) = self.open {
            open(project, server);
        }
    }
    fn experimental(&self) -> Option<ExperimentalServer> {
        self.experimental
    }
    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        Ok(SemanticConfig {
            server: self.server.clone(),
            capabilities: CapabilitySet::empty()
                .with(Capability::Diagnostics)
                .with(Capability::Definition),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_over_the_bound_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        std::fs::write(&file, "12345").unwrap();
        assert_eq!(read_small_file(&file, 5).as_deref(), Some("12345"));
        assert_eq!(read_small_file(&file, 4), None);
        assert_eq!(read_small_file(dir.path(), 5), None);
        assert_eq!(read_file_start(&file, 2).as_deref(), Some("12"));
        assert_eq!(read_file_start(dir.path(), 2), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_private_folder_is_never_one_that_others_can_change() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let mode = |p: &Path| std::fs::symlink_metadata(p).unwrap().mode() & 0o777;
        let base = |name: &str| {
            let dir = tempfile::Builder::new().prefix(name).tempdir().unwrap();
            let user = std::fs::metadata(dir.path()).unwrap().uid();
            let usual = dir.path().join(format!("sorite-{user}"));
            (dir, usual)
        };

        // Made for this user only, and the same each time.
        let (dir, usual) = base("plain");
        assert_eq!(private_dir_in(dir.path()), usual);
        assert_eq!(mode(&usual), 0o700);
        assert_eq!(private_dir_in(dir.path()), usual);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        // Made again when it was tidied away.
        std::fs::remove_dir(&usual).unwrap();
        assert_eq!(private_dir_in(dir.path()), usual);
        assert_eq!(mode(&usual), 0o700);

        // Not used once others may enter it.
        std::fs::set_permissions(&usual, std::fs::Permissions::from_mode(0o777)).unwrap();
        let other = private_dir_in(dir.path());
        assert_ne!(other, usual);
        assert_eq!(mode(&other), 0o700);
        assert_eq!(private_dir_in(dir.path()), other);

        // A link to a folder somebody else prepared is not followed.
        let (dir, usual) = base("link");
        let prepared = tempfile::tempdir().unwrap();
        symlink(prepared.path(), &usual).unwrap();
        let other = private_dir_in(dir.path());
        assert_ne!(other, usual);
        assert_eq!(mode(&other), 0o700);
        assert_eq!(std::fs::read_dir(prepared.path()).unwrap().count(), 0);
    }
}
