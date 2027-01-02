//! User configuration: where it lives and what it contains.
//!
//! Configuration is read from the user's config directory only. A workspace
//! cannot change IDE settings, enable extensions, or point the AI provider
//! elsewhere: those are user decisions.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Environment variable overriding the configuration directory (tests,
/// portable installs, benchmarks).
pub const CONFIG_DIR_ENV: &str = "SORITE_CONFIG_DIR";
/// The configuration folder's name under the platform config directory.
pub const CONFIG_DIR_NAME: &str = "sorite";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not write {path}: {source}")]
    Write { path: PathBuf, source: io::Error },
    #[error("{path} is invalid: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("{0}")]
    Locked(String),
}

/// The settings as this window last read or wrote them, shared by all
/// copies of its [`Settings`]: what a change is measured against when
/// another window wrote the file meanwhile. Never compared or stored.
#[derive(Debug, Clone, Default)]
pub struct Base(std::sync::Arc<std::sync::Mutex<Option<toml::Table>>>);

impl PartialEq for Base {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Base {
    fn get(&self) -> Option<toml::Table> {
        let base = self.0.lock();
        base.unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set(&self, table: toml::Table) {
        let base = self.0.lock();
        *base.unwrap_or_else(std::sync::PoisonError::into_inner) = Some(table);
    }
}

/// Locations of user configuration files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigPaths {
    pub dir: PathBuf,
}

impl ConfigPaths {
    /// `$SORITE_CONFIG_DIR`, else the platform config dir + `sorite`,
    /// else a folder in Sorite's private temporary folder: never one in the
    /// current folder, where a cloned repository could bring its own
    /// settings and trust decisions. Folders of the
    /// earlier working name are neither read nor changed: see the naming
    /// page's transition notes.
    pub fn discover() -> Self {
        if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV).filter(|d| !d.is_empty()) {
            return Self { dir: dir.into() };
        }
        Self::in_base(dirs::config_dir())
    }

    /// `base` is `None` for a user without a home folder, as in some
    /// containers. Settings then last until the machine tidies up.
    fn in_base(base: Option<PathBuf>) -> Self {
        let dir = match base {
            Some(base) => base.join(CONFIG_DIR_NAME),
            None => ide_languages::support::private_temp_dir().join("config"),
        };
        Self { dir }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Where caches that can be rebuilt (the index store, P4-003) go: the
    /// platform cache folder + `sorite` for the default configuration
    /// folder, else `cache` inside the configuration folder (a chosen
    /// `SORITE_CONFIG_DIR` or a test's folder keeps everything together).
    pub fn cache_base(&self) -> PathBuf {
        let default = dirs::config_dir().map(|base| base.join(CONFIG_DIR_NAME));
        match dirs::cache_dir() {
            Some(cache) if default.as_ref() == Some(&self.dir) => cache.join(CONFIG_DIR_NAME),
            _ => self.dir.join("cache"),
        }
    }

    /// Where data that belongs to this machine goes (tools Sorite
    /// installed): the platform's local data folder + `sorite` for the
    /// default configuration folder, else the configuration folder itself,
    /// as for [`Self::cache_base`].
    pub fn data_base(&self) -> PathBuf {
        let default = dirs::config_dir().map(|base| base.join(CONFIG_DIR_NAME));
        match dirs::data_local_dir() {
            Some(data) if default.as_ref() == Some(&self.dir) => data.join(CONFIG_DIR_NAME),
            _ => self.dir.clone(),
        }
    }

    /// Template sets (`templates/<set>.toml`), see [`crate::templates`].
    pub fn template_sets(&self) -> PathBuf {
        self.dir.join("templates")
    }

    pub fn settings(&self) -> PathBuf {
        self.dir.join("settings.toml")
    }

    pub fn trust(&self) -> PathBuf {
        self.dir.join("trust.toml")
    }

    pub fn extensions(&self) -> PathBuf {
        self.dir.join("extensions")
    }

    /// Extension installations the host identified (PF-013).
    pub fn extension_installs(&self) -> PathBuf {
        self.dir.join("extension-installs.toml")
    }

    /// The person's own extension profiles (P4-035, ADR 0114).
    pub fn extension_profiles(&self) -> PathBuf {
        self.dir.join("extension-profiles")
    }

    /// Which suggestions the person put away, per workspace.
    pub fn extension_suggestions(&self) -> PathBuf {
        self.dir.join("extension-suggestions.toml")
    }

    /// Extension files being written or moved (P4-035).
    pub fn extension_work(&self) -> PathBuf {
        self.dir.join("extension-work")
    }

    /// Extension folders taken out that no package can bring back.
    pub fn removed_extensions(&self) -> PathBuf {
        self.dir.join("removed-extensions")
    }

    /// Permissions the user granted extensions, per workspace (PF-013).
    pub fn extension_grants(&self) -> PathBuf {
        self.dir.join("extension-grants.toml")
    }

    pub fn profiles(&self) -> PathBuf {
        self.dir.join("profiles")
    }

    /// Toolchain choices per project (such as a Python interpreter).
    pub fn toolchain_selections(&self) -> PathBuf {
        self.dir.join("toolchains.toml")
    }

    /// Conversation history of earlier versions, only when `[ai]
    /// keep_history` is on (moved into the conversation store once).
    pub fn ai_history(&self) -> PathBuf {
        self.dir.join("ai-history.json")
    }

    /// The conversation store (AW-005): private, outside every workspace.
    pub fn conversations(&self) -> PathBuf {
        self.dir.join("conversations")
    }

    /// Inline suggestion opt-ins, by folder and destination (036).
    pub fn ai_inline(&self) -> PathBuf {
        self.dir.join("ai-inline.toml")
    }

    /// Snapshots of unsaved changes (private to the user).
    pub fn recovery(&self) -> PathBuf {
        self.dir.join("recovery")
    }

    /// Recent projects, shared by every window (Phase 3 035).
    pub fn recent_projects(&self) -> PathBuf {
        self.dir.join("recent-projects.toml")
    }

    /// Workbench state between sessions: layout and recent folders.
    /// Downloaded schemas (one file per URL).
    pub fn schema_cache(&self) -> PathBuf {
        self.dir.join("schemas")
    }

    /// Sorite's own extensions for language servers, for a person who
    /// builds one ([`ide_languages::lsp::ServerExtension`]).
    pub fn server_extensions(&self) -> PathBuf {
        self.dir.join("server-extensions")
    }

    /// Language servers' private state (JDT LS's workspace index), one
    /// folder per server and workspace folder.
    pub fn server_data(&self) -> PathBuf {
        self.dir.join("server-data")
    }

    /// The person's run and debug configurations per workspace (018).
    pub fn run_configurations(&self) -> PathBuf {
        self.dir.join("run-configurations.toml")
    }

    /// The person's own file and project templates, a file each (see
    /// [`crate::file_templates`]).
    pub fn file_templates(&self) -> PathBuf {
        self.dir.join("file-templates")
    }

    /// The person's scratches, a file each (see [`crate::scratchpads`]).
    pub fn scratchpads(&self) -> PathBuf {
        self.dir.join("scratchpads")
    }

    /// Bookmarks per workspace (P4E-036).
    pub fn bookmarks(&self) -> PathBuf {
        self.dir.join("bookmarks.toml")
    }

    /// Breakpoints per workspace (019).
    pub fn breakpoints(&self) -> PathBuf {
        self.dir.join("breakpoints.toml")
    }

    /// Connections to services and what each may be used for (DS-004). No
    /// secrets.
    pub fn service_connections(&self) -> PathBuf {
        self.dir.join("service-connections.toml")
    }

    /// What the person chose for files of services in workspaces (DS-011).
    pub fn service_files(&self) -> PathBuf {
        self.dir.join("service-files.toml")
    }

    /// One small file for each run in a service that is not cleaned up
    /// yet (P4H-014).
    pub fn service_runs(&self) -> PathBuf {
        self.dir.join("service-runs")
    }

    /// The credential profile id and the names of the secrets kept in the
    /// operating system's store (no values).
    pub fn credentials_index(&self) -> PathBuf {
        self.dir.join("credentials.toml")
    }

    /// Unix without a credential store: the private file (mode `0600`)
    /// secrets are kept in instead, which the person is told about.
    pub fn credentials_fallback(&self) -> PathBuf {
        self.dir.join("credentials-private.toml")
    }

    /// The run secrets file of earlier versions, moved into the credential
    /// store and deleted on first start.
    pub fn run_secrets(&self) -> PathBuf {
        self.dir.join("run-secrets.toml")
    }

    /// Workspace sessions (open editors, project choices), one file per
    /// set of roots (P4-010).
    pub fn sessions(&self) -> PathBuf {
        self.dir.join("sessions")
    }

    pub fn workbench_state(&self) -> PathBuf {
        self.dir.join("workbench.toml")
    }

    /// The first-launch record: written when the person finishes or skips
    /// first-launch setup (038).
    pub fn first_launch_record(&self) -> PathBuf {
        self.dir.join("first-launch.toml")
    }
}

/// Folders remembered for the launcher.
pub const MAX_RECENT_FOLDERS: usize = 10;
/// `workbench.toml` is never read past this.
const MAX_WORKBENCH_STATE_BYTES: usize = 64 * 1024;

/// Workbench state kept between sessions (`workbench.toml`): the layout of
/// the panels and the folders opened recently. It is state, not settings:
/// the app rewrites it, and a damaged or missing file means defaults.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchState {
    /// The global layout: used for a folder without its own.
    pub layout: WorkbenchLayout,
    /// Layouts of recently opened workspaces (by root path), most recent
    /// first, at most [`MAX_RECENT_FOLDERS`].
    pub workspace_layouts: Vec<WorkspaceLayout>,
    /// Most recent first, at most [`MAX_RECENT_FOLDERS`].
    pub recent: Vec<PathBuf>,
}

/// Sizes are in CSS pixels; [`WorkbenchLayout::clamped`] keeps them usable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchLayout {
    pub sidebar_visible: bool,
    pub sidebar_width: u32,
    pub panel_visible: bool,
    pub panel_height: u32,
    /// The left sidebar view shown (`explorer`, ...).
    pub activity: String,
    /// The right sidebar.
    pub right_visible: bool,
    pub right_width: u32,
    pub right_activity: String,
    /// The bottom panel view shown.
    pub panel_activity: String,
    /// Views moved from their default place: view id → `left`, `right` or
    /// `bottom`. Unknown views are kept (an extension may come back).
    pub docks: BTreeMap<String, String>,
    /// View ids in the order the user arranged them (others follow in
    /// their default order).
    pub order: Vec<String>,
    /// Per-view activity-bar visibility the person chose: view id ->
    /// true (on its bar) or false (hidden from the bars, still reachable
    /// from View and the palette). A view not listed uses its default.
    pub bar: BTreeMap<String, bool>,
    /// Small per-view option values, keyed by view-qualified names such
    /// as `explorer.view` = `project` or `explorer.follow` = `true`.
    /// Unknown keys are kept; see [`MAX_LAYOUT_OPTIONS`].
    pub options: BTreeMap<String, String>,
    /// Distraction-free: only the editors are shown.
    pub zen: bool,
    /// Commands the person added to the toolbar, in their order, after
    /// its own items (P4-023); at most [`MAX_TOOLBAR_ITEMS`]. Reset Layout
    /// clears them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub toolbar: Vec<String>,
}

/// Commands the toolbar keeps for the person.
pub const MAX_TOOLBAR_ITEMS: usize = 12;

/// A workspace's own layout in [`WorkbenchState::workspace_layouts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceLayout {
    pub root: PathBuf,
    pub layout: WorkbenchLayout,
}

/// Views a layout may place or order (bounded state).
pub const MAX_LAYOUT_VIEWS: usize = 64;
/// Per-view options a layout keeps.
pub const MAX_LAYOUT_OPTIONS: usize = 32;
/// Longest option key or value, in bytes.
pub const MAX_LAYOUT_OPTION_BYTES: usize = 64;

impl Default for WorkbenchLayout {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            sidebar_width: 240,
            panel_visible: false,
            panel_height: 200,
            activity: "explorer".into(),
            right_visible: false,
            right_width: 320,
            right_activity: "ai".into(),
            panel_activity: "output".into(),
            docks: BTreeMap::new(),
            order: Vec::new(),
            bar: BTreeMap::new(),
            options: BTreeMap::new(),
            zen: false,
            toolbar: Vec::new(),
        }
    }
}

impl WorkbenchLayout {
    /// Sizes within bounds; an unusable activity name becomes the default.
    pub fn clamped(mut self) -> Self {
        let defaults = Self::default();
        self.sidebar_width = self.sidebar_width.clamp(120, 800);
        self.right_width = self.right_width.clamp(120, 800);
        self.panel_height = self.panel_height.clamp(60, 1200);
        if !view_id(&self.activity) {
            self.activity = defaults.activity;
        }
        if !view_id(&self.right_activity) {
            self.right_activity = defaults.right_activity;
        }
        if !view_id(&self.panel_activity) {
            self.panel_activity = defaults.panel_activity;
        }
        self.docks
            .retain(|id, dock| view_id(id) && matches!(dock.as_str(), "left" | "right" | "bottom"));
        while self.docks.len() > MAX_LAYOUT_VIEWS {
            let last = self.docks.keys().next_back().cloned().unwrap_or_default();
            self.docks.remove(&last);
        }
        let mut seen = std::collections::BTreeSet::new();
        self.order
            .retain(|id| view_id(id) && seen.insert(id.clone()));
        self.order.truncate(MAX_LAYOUT_VIEWS);
        let mut seen_items = std::collections::BTreeSet::new();
        self.toolbar
            .retain(|id| !id.is_empty() && id.len() <= 128 && seen_items.insert(id.clone()));
        self.toolbar.truncate(MAX_TOOLBAR_ITEMS);
        self.bar.retain(|id, _| view_id(id));
        while self.bar.len() > MAX_LAYOUT_VIEWS {
            let last = self.bar.keys().next_back().cloned().unwrap_or_default();
            self.bar.remove(&last);
        }
        let fits = |s: &str| {
            !s.is_empty() && s.len() <= MAX_LAYOUT_OPTION_BYTES && !s.chars().any(char::is_control)
        };
        self.options
            .retain(|key, value| fits(key) && (value.is_empty() || fits(value)));
        while self.options.len() > MAX_LAYOUT_OPTIONS {
            let last = self.options.keys().next_back().cloned().unwrap_or_default();
            self.options.remove(&last);
        }
        self
    }
}

/// A view or activity id: short, ASCII letters, digits and `-` or `.`.
/// A view id a layout may name: the built-in ids and every id the
/// presentation registry accepts from extensions (`acme.views/items`).
fn view_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b))
        // Never path-like: no empty, `.` or `..` segment.
        && id.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

impl WorkbenchState {
    /// The layout for a workspace: its own, or the global one.
    pub fn layout_for(&self, root: Option<&Path>) -> WorkbenchLayout {
        root.and_then(|r| self.workspace_layouts.iter().find(|w| w.root == r))
            .map_or_else(|| self.layout.clone(), |w| w.layout.clone())
    }

    /// Store a layout as the global one and, with a root, as that
    /// workspace's own (most recent first, bounded).
    pub fn set_layout(&mut self, root: Option<&Path>, layout: WorkbenchLayout) {
        let layout = layout.clamped();
        if let Some(root) = root {
            self.workspace_layouts.retain(|w| w.root != root);
            self.workspace_layouts.insert(
                0,
                WorkspaceLayout {
                    root: root.to_path_buf(),
                    layout: layout.clone(),
                },
            );
            self.workspace_layouts.truncate(MAX_RECENT_FOLDERS);
        }
        self.layout = layout;
    }

    /// Load the state; anything missing, unreadable or damaged gives
    /// defaults (it is only convenience state).
    pub fn load(path: &Path) -> Self {
        Self::load_checked(path).0
    }

    /// The same state as [`WorkbenchState::load`], with a short reason
    /// when the file exists but could not be read or parsed (a missing
    /// file is not a problem), so a frontend can say the layout was reset.
    pub fn load_checked(path: &Path) -> (Self, Option<String>) {
        let bytes = match crate::fsio::read_bounded(path, MAX_WORKBENCH_STATE_BYTES) {
            Ok((bytes, _)) => bytes,
            Err(crate::fsio::ReadError::NotFound) => {
                return (Self::default(), None);
            }
            Err(err) => {
                return (
                    Self::default(),
                    Some(format!("the saved layout could not be read ({err})")),
                );
            }
        };
        let parsed = std::str::from_utf8(&bytes)
            .map_err(|_| "it is not UTF-8 text".to_owned())
            .and_then(|text| toml::from_str::<Self>(text).map_err(|e| e.message().to_owned()));
        let (mut state, problem) = match parsed {
            Ok(state) => (state, None),
            Err(why) => (
                Self::default(),
                Some(format!("the saved layout is damaged and was reset ({why})")),
            ),
        };
        state.layout = state.layout.clamped();
        state.workspace_layouts.truncate(MAX_RECENT_FOLDERS);
        for w in &mut state.workspace_layouts {
            w.layout = std::mem::take(&mut w.layout).clamped();
        }
        state.recent.truncate(MAX_RECENT_FOLDERS);
        (state, problem)
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(self).map_err(|err| ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        write_config_file(path, &text)
    }

    /// Make one change to the file as it is now, so that what other
    /// windows stored meanwhile stays (P4-040). Without a file that can be
    /// read, the change is made to what this window knows.
    pub fn change(
        &mut self,
        path: &Path,
        change: impl FnOnce(&mut Self),
    ) -> Result<(), ConfigError> {
        let _lock =
            crate::file_lock::lock(path, "the window layout").map_err(ConfigError::Locked)?;
        if path.exists()
            && let (there, None) = Self::load_checked(path)
        {
            *self = there;
        }
        change(self);
        self.save(path)
    }

    /// Put `folder` first in the recent list.
    pub fn remember_folder(&mut self, folder: &Path) {
        self.recent.retain(|p| p != folder);
        self.recent.insert(0, folder.to_path_buf());
        self.recent.truncate(MAX_RECENT_FOLDERS);
    }
}

/// `[ai]` section of the global settings. Workspaces cannot set it. API
/// keys are never stored: only the names of environment variables.
///
/// The short form (`base_url`, `model`, `api_key_env`) configures one
/// OpenAI-compatible provider used for chat. The long form lists
/// `[[ai.providers]]` (each with a `kind`) and routes each purpose
/// (`chat`, `inline`, `edit`, `agent`) to `"provider/model"` under
/// `[ai.routes]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSettings {
    /// Deprecated alias of the Sorite AI extension's enablement (EM-011,
    /// ADR 0082): read from older files to initialise that enablement once
    /// ([`Settings::migrate_legacy`]), then kept equal to it by the
    /// session for readers; never written.
    #[serde(default = "enabled_by_default", skip_serializing)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    /// The key is in the credential store (`Ide::set_ai_key`), not the
    /// environment.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub api_key_store: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<AiProviderSettings>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub routes: BTreeMap<String, String>,
    /// Keep conversations in private files in the configuration folder
    /// (the conversation store, AW-005, and the assistant's history). On
    /// by default (owner decision D5, 2026-12-12); off keeps them in
    /// memory only.
    #[serde(default = "enabled_by_default", skip_serializing_if = "is_true")]
    pub keep_history: bool,
    /// Inline (ghost text) suggestions.
    #[serde(default, skip_serializing_if = "AiInlineSettings::is_default")]
    pub inline: AiInlineSettings,
    /// Workspace paths never shared with a model, in addition to the
    /// built-in version-control, build, dependency and secret-file rules
    /// (see `ide_ai::context::excluded_by` for the pattern syntax).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Files ignored by version control are not shared unless one of these
    /// patterns (same syntax as `exclude`) names them: the explicit grant
    /// for ignored files. It never overrides the built-in never-shared
    /// rules, `exclude` or a folder's sharing decision.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include_ignored: Vec<String>,
    /// `[ai.budgets]`: limits the host enforces on every request.
    #[serde(default, skip_serializing_if = "AiBudgetSettings::is_default")]
    pub budgets: AiBudgetSettings,
    /// `[ai.agent]`: agent sessions' processes.
    #[serde(default, skip_serializing_if = "AiAgentSettings::is_default")]
    pub agent: AiAgentSettings,
    /// `[ai.guidance]`: agent definitions, skills and instructions.
    #[serde(default, skip_serializing_if = "AiGuidanceSettings::is_default")]
    pub guidance: AiGuidanceSettings,
}

/// `[ai.guidance]` (P4-035A).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AiGuidanceSettings {
    /// Personal folders whose `AGENTS.md`, `CLAUDE.md`, `skills` and
    /// `agents` are listed beside the open folders'. Empty by default:
    /// nothing outside the open folders is looked at.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub user_folders: Vec<PathBuf>,
    /// By workspace: the reviewed files each request of its conversations
    /// includes.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub chosen: BTreeMap<String, Vec<GuidanceChoice>>,
}

impl AiGuidanceSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A file the person chose, tied to the text they reviewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuidanceChoice {
    pub path: PathBuf,
    /// SHA-256 of the reviewed text; another text is not used.
    pub digest: String,
}

/// `[ai.agent]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AiAgentSettings {
    /// `[ai.agent.limits]`: the agent process budget (ADR 0102 section 5).
    #[serde(skip_serializing_if = "AiAgentLimits::is_default")]
    pub limits: AiAgentLimits,
}

impl AiAgentSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `[ai.agent.limits]`: one budget for every process tree all agent
/// sessions hold together. Unset values keep the provisional defaults
/// (4 GiB, 64 processes, 2 cores, 30 minutes of CPU time, each also
/// capped by a share of the machine); a value tightens or loosens a
/// limit within hard maxima and never removes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AiAgentLimits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processes: Option<u64>,
    /// Cores of CPU rate (kernel-enforced where available; affinity is
    /// not a quota). Fractions allowed, down to 0.1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_cores: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_minutes: Option<u64>,
    /// How often usage is sampled for the monitored limits, in
    /// milliseconds (100 to 60000; default 1000). Detection is best effort
    /// at this interval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_ms: Option<u64>,
}

impl AiAgentLimits {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// As the process budget's configured values.
    pub fn configured(&self) -> ide_process::budget::Configured {
        ide_process::budget::Configured {
            memory_bytes: self.memory_mib.map(|m| m.saturating_mul(1 << 20)),
            processes: self.processes,
            cpu_millicores: self
                .cpu_cores
                .filter(|c| c.is_finite() && *c > 0.0)
                .map(|c| (c * 1000.0).min(u64::MAX as f64) as u64),
            cpu_seconds: self.cpu_minutes.map(|m| m.saturating_mul(60)),
            sample_ms: self.sample_ms,
        }
    }
}

/// `[ai.budgets]`: what AI may use. The host enforces each limit before
/// anything is sent (a frontend only shows them); values outside the
/// allowed range are clamped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AiBudgetSettings {
    /// Estimated tokens of context in one request.
    pub context_tokens: u64,
    /// Pieces of context in one request.
    pub context_items: u64,
    /// Tokens (input and output) over one agent run.
    pub agent_tokens: u64,
    /// Tool calls in one agent run.
    pub agent_tool_calls: u64,
    /// Minutes one agent run may take.
    pub agent_minutes: u64,
    /// Cost of one agent run in the pricing currency, when prices are
    /// configured; 0 refuses runs whose cost is known to be above zero.
    pub agent_cost: f64,
    /// Tokens over the whole session (every request, actual where the
    /// provider reports usage, otherwise estimated); 0 means no limit.
    pub session_tokens: u64,
}

impl Default for AiBudgetSettings {
    fn default() -> Self {
        Self {
            context_tokens: 24_000,
            context_items: 16,
            agent_tokens: 200_000,
            agent_tool_calls: 24,
            agent_minutes: 10,
            agent_cost: 1.0,
            session_tokens: 0,
        }
    }
}

impl AiBudgetSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The context budget for one request, within the allowed ranges.
    pub fn context(&self) -> ide_ai::context::ContextBudget {
        ide_ai::context::ContextBudget {
            max_tokens: self.context_tokens.clamp(1_000, 200_000),
            max_items: self.context_items.clamp(1, 64) as usize,
            ..ide_ai::context::ContextBudget::default()
        }
    }

    /// `limits` lowered to these budgets (never raised).
    pub fn cap_agent(&self, limits: ide_ai::agent::AgentLimits) -> ide_ai::agent::AgentLimits {
        let cost = if self.agent_cost.is_finite() {
            (self.agent_cost.clamp(0.0, 1_000.0) * 1_000_000.0) as u64
        } else {
            0
        };
        ide_ai::agents::cap(
            limits,
            ide_ai::agent::AgentLimits {
                max_iterations: u32::MAX,
                max_tool_calls: self.agent_tool_calls.clamp(1, 200) as u32,
                max_tokens: self.agent_tokens.clamp(1_000, 2_000_000),
                max_context_bytes: usize::MAX,
                max_tool_output_bytes: usize::MAX,
                max_wall: std::time::Duration::from_secs(self.agent_minutes.clamp(1, 120) * 60),
                max_files: usize::MAX,
                max_cost_micros: Some(cost),
            },
        )
    }

    /// The session token limit, `None` for no limit.
    pub fn session_limit(&self) -> Option<u64> {
        (self.session_tokens > 0).then_some(self.session_tokens)
    }
}

/// `[ai.inline]`: ghost text. Suggestions always need a per-folder opt-in
/// in the editor; these settings only choose when they are asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AiInlineSettings {
    /// Ask automatically after typing pauses (manual trigger otherwise).
    pub auto: bool,
    /// Also ask automatically when the inline route is a remote provider.
    /// Separate from `auto`, because each pause sends code off the machine.
    pub auto_remote: bool,
    /// Pause after the last keystroke before an automatic request.
    pub debounce_ms: u64,
    /// Key that accepts a suggestion (a key chord such as `Tab`).
    pub accept_key: String,
    /// Key that dismisses a suggestion.
    pub dismiss_key: String,
    /// Longest suggestion shown, in lines.
    pub max_lines: usize,
}

impl Default for AiInlineSettings {
    fn default() -> Self {
        Self {
            auto: false,
            auto_remote: false,
            debounce_ms: 400,
            accept_key: "Tab".into(),
            dismiss_key: "Escape".into(),
            max_lines: 12,
        }
    }
}

impl AiInlineSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The debounce, kept between 100 ms and 5 s.
    pub fn debounce(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.debounce_ms.clamp(100, 5_000))
    }
}

fn is_true(value: &bool) -> bool {
    *value
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiProviderSettings {
    pub id: String,
    /// `openai`, `anthropic`, `openai-compatible` (the default) or
    /// `local` (a loopback server such as Ollama or LM Studio).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    /// The key is in the operating system's credential store under this
    /// provider's id (`Ide::set_ai_key`), never in a file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub api_key_store: bool,
    /// Anthropic only: the `anthropic-version` header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_version: Option<String>,
    pub models: Vec<String>,
    /// Per-model capabilities, limits and prices, keyed by model name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_options: BTreeMap<String, AiModelSettings>,
}

/// What a model supports. Nothing is inferred from a model's name; an
/// option left out is treated as unsupported or unknown.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AiModelSettings {
    /// Output limit sent with each request (required for Anthropic).
    pub max_output_tokens: Option<u32>,
    /// Context window, used to size the context budget.
    pub context_tokens: Option<u64>,
    pub tools: bool,
    pub structured_output: bool,
    /// Ask an OpenAI-shaped server to report usage in the stream.
    pub usage: bool,
    /// Prices per million tokens; cost is shown only when both are set.
    pub input_price_per_mtok: Option<f64>,
    pub output_price_per_mtok: Option<f64>,
    pub currency: Option<String>,
}

/// The credential store account of an AI provider's key.
pub fn ai_key_account(provider: &str) -> String {
    format!("ai/{provider}")
}

impl AiSettings {
    /// Providers whose key is in an environment variable, with its name.
    pub fn key_variables(&self) -> Vec<(String, String)> {
        let short = self
            .api_key_env
            .as_ref()
            .filter(|_| self.base_url.is_some());
        let short = short.map(|name| ("default".to_owned(), name.clone()));
        let named = self.providers.iter();
        let named = named.filter_map(|p| Some((p.id.clone(), p.api_key_env.clone()?)));
        short.into_iter().chain(named).collect()
    }

    /// `provider`'s key is in the credential store from now on.
    pub(crate) fn key_in_store(&mut self, provider: &str) {
        for p in self.providers.iter_mut().filter(|p| p.id == provider) {
            (p.api_key_env, p.api_key_store) = (None, true);
        }
        if provider == "default" && self.base_url.is_some() {
            (self.api_key_env, self.api_key_store) = (None, true);
        }
    }

    /// Providers whose key is in the credential store.
    pub fn stored_key_providers(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .providers
            .iter()
            .filter(|p| p.api_key_store)
            .map(|p| p.id.clone())
            .collect();
        if self.api_key_store && self.base_url.is_some() {
            ids.insert(0, "default".into());
        }
        ids
    }

    /// The short form: one provider for chat.
    pub fn single(base_url: &str, model: &str, api_key_env: Option<&str>) -> Self {
        Self {
            enabled: true,
            base_url: Some(base_url.to_owned()),
            model: Some(model.to_owned()),
            api_key_env: api_key_env.map(str::to_owned),
            api_key_store: false,
            providers: Vec::new(),
            routes: BTreeMap::new(),
            keep_history: true,
            inline: AiInlineSettings::default(),
            exclude: Vec::new(),
            include_ignored: Vec::new(),
            budgets: AiBudgetSettings::default(),
            agent: AiAgentSettings::default(),
            guidance: AiGuidanceSettings::default(),
        }
    }

    /// Validate into the AI registry configuration. Nothing is contacted.
    pub fn to_config(&self) -> Result<ide_ai::registry::AiConfig, ide_ai::AiError> {
        use ide_ai::registry::{
            AiConfig, AiProviderId, ModelConfig, ModelId, ModelLimits, ProviderConfig,
            ProviderKind, Purpose, Route,
        };
        use ide_ai::{AiError, Endpoint, ModelCapabilities, Pricing, SecretSource};
        let mut providers = Vec::new();
        let mut routes = BTreeMap::new();
        let provider = |settings: &AiProviderSettings| {
            // The kind names a registered model-provider entry; the
            // registry refuses kinds nothing registered.
            let kind: ide_ai::providers::ProviderKindId = match settings.kind.as_deref() {
                None => ProviderKind::OpenAiCompatible.into(),
                Some(label) => ide_ai::providers::ProviderKindId::new(label).map_err(|_| {
                    AiError::NotConfigured(format!(
                        "provider `{}`: unknown kind `{label}` (use openai, anthropic, openai-compatible or local)",
                        settings.id
                    ))
                })?,
            };
            if let Some(name) = settings
                .model_options
                .keys()
                .find(|m| !settings.models.contains(m))
            {
                return Err(AiError::NotConfigured(format!(
                    "provider `{}`: model_options names `{name}`, which models does not list",
                    settings.id
                )));
            }
            Ok::<_, AiError>(ProviderConfig {
                id: AiProviderId::new(&settings.id)?,
                kind,
                endpoint: Endpoint::parse(&settings.base_url)?,
                secret: match (&settings.api_key_env, settings.api_key_store) {
                    (Some(_), true) => {
                        return Err(AiError::NotConfigured(format!(
                            "provider `{}`: set api_key_env or api_key_store, not both",
                            settings.id
                        )));
                    }
                    (Some(name), false) => Some(SecretSource::Env(name.clone())),
                    (None, true) => Some(SecretSource::Store(ai_key_account(&settings.id))),
                    (None, false) => None,
                },
                api_version: settings.api_version.clone(),
                models: settings
                    .models
                    .iter()
                    .map(|m| {
                        let options = settings.model_options.get(m).cloned().unwrap_or_default();
                        let pricing =
                            match (options.input_price_per_mtok, options.output_price_per_mtok) {
                                (Some(input), Some(output)) => Some(Pricing::per_million(
                                    input,
                                    output,
                                    options.currency.as_deref().unwrap_or("USD"),
                                )?),
                                (None, None) => None,
                                _ => {
                                    return Err(AiError::NotConfigured(format!(
                                        "model `{m}`: set both input and output prices, or neither"
                                    )));
                                }
                            };
                        Ok(ModelConfig {
                            id: ModelId::new(m)?,
                            limits: ModelLimits::default(),
                            capabilities: ModelCapabilities {
                                tools: options.tools,
                                structured_output: options.structured_output,
                                usage: options.usage,
                                context_tokens: options.context_tokens,
                                output_tokens: options.max_output_tokens,
                            },
                            pricing,
                        })
                    })
                    .collect::<Result<_, AiError>>()?,
            })
        };
        match (&self.base_url, &self.model) {
            (Some(url), Some(model)) => {
                providers.push(provider(&AiProviderSettings {
                    id: "default".into(),
                    kind: None,
                    base_url: url.clone(),
                    api_key_env: self.api_key_env.clone(),
                    api_key_store: self.api_key_store,
                    api_version: None,
                    models: vec![model.clone()],
                    model_options: BTreeMap::new(),
                })?);
                routes.insert(
                    Purpose::Chat,
                    Route {
                        provider: AiProviderId::new("default")?,
                        model: ModelId::new(model)?,
                    },
                );
            }
            (None, None) => {}
            _ => {
                return Err(AiError::NotConfigured(
                    "set both base_url and model, or neither".into(),
                ));
            }
        }
        for p in &self.providers {
            providers.push(provider(p)?);
        }
        for (purpose, target) in &self.routes {
            let purpose = Purpose::from_label(purpose)
                .ok_or_else(|| AiError::NotConfigured(format!("unknown purpose `{purpose}`")))?;
            let (provider, model) = target.split_once('/').ok_or_else(|| {
                AiError::NotConfigured(format!("route `{target}` must be `provider/model`"))
            })?;
            routes.insert(
                purpose,
                Route {
                    provider: AiProviderId::new(provider)?,
                    model: ModelId::new(model)?,
                },
            );
        }
        Ok(AiConfig {
            enabled: self.enabled,
            providers,
            routes,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    #[serde(skip)]
    pub base: Base,
    /// Active profile id.
    pub profile: String,
    /// Theme id chosen before `[appearance]` existed: read, and moved to
    /// `appearance.color_theme` on the next save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    pub font_size: f32,
    pub disabled_extensions: BTreeSet<String>,
    /// Extensions the user turned on that are off by default
    /// ([`DEFAULT_DISABLED_EXTENSIONS`]). Being listed here or in
    /// `disabled_extensions` is an explicit preference.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub enabled_extensions: BTreeSet<String>,
    /// Per-workspace enablement preferences (EM-012, ADR 0072), keyed by
    /// the workspace key grants use. User-owned: never read from
    /// workspace files. At most [`MAX_WORKSPACE_PREFERENCES`] workspaces.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_extensions: BTreeMap<String, WorkspaceExtensions>,
    pub ai: Option<AiSettings>,
    pub editor: EditorSettings,
    /// Shortcut overrides: command id → key chord such as `"Ctrl+Shift+F"`.
    /// An empty string removes the default shortcut.
    pub keybindings: BTreeMap<String, String>,
    /// Base keymap, `publisher.extension/id` of a contributed keymap
    /// (`sorite.keymap-intellij/intellij`); unset is Sorite's default. A
    /// keymap whose extension is disabled or missing falls back to the
    /// default and stays selected for when it comes back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keymap: Option<String>,
    /// Predictive debugging (`[prediction]`).
    pub prediction: crate::prediction::PredictionSettings,
    /// Local history bounds and exclusions (`[history]`); turning it on
    /// is per workspace folder.
    pub history: crate::history::HistorySettings,
    /// Per-language editor overrides, by language id (at most 64).
    pub language: BTreeMap<String, LanguageSettings>,
    /// Live and surround templates (`[[template]]`), see
    /// [`crate::templates`].
    pub template: Vec<crate::templates::Template>,
    /// Severity overrides, profiles and suppressions (`[inspections]`).
    pub inspections: crate::inspections::InspectionSettings,
    /// File handling (`[files]`), such as explicit language associations.
    pub files: FilesSettings,
    /// Schema associations (`[schemas]`).
    pub schemas: SchemasSettings,
    /// Toolchain discovery (`[toolchains]`).
    pub toolchains: ToolchainsSettings,
    /// The native app (`[native]`); the WebView app ignores it.
    pub native: NativeSettings,
    /// Tests (`[tests]`): opt-in continuous testing.
    pub tests: crate::test_explorer::TestSettings,
    /// How much language servers do before they are asked and how long they
    /// stay (`[language_servers]`).
    #[serde(skip_serializing_if = "LanguageServerSettings::is_default")]
    pub language_servers: LanguageServerSettings,
    /// Experiments (`[experiments]`), off by default.
    #[serde(skip_serializing_if = "ExperimentSettings::is_default")]
    pub experiments: ExperimentSettings,
    /// The resource monitor (`[resources]`).
    pub resources: crate::resource_monitor::ResourceSettings,
    /// Profiles (`[profiling]`): how long kept profiles stay.
    pub profiling: crate::profiling::ProfilingSettings,
    /// The indexes behind the searches (`[search]`).
    pub search: crate::search::SearchSettings,
    /// What opens when Sorite starts without a folder named (`[startup]`).
    pub startup: crate::recent_projects::StartupSettings,
    /// Hosted Git services (`[hosting]`): GitHub, GitLab and configured
    /// instances (Phase 3 037).
    pub hosting: crate::hosting::HostingSettings,
    /// Icon packs, colour theme, icon size, high contrast and overrides
    /// (`[appearance]`, ADR 0065).
    pub appearance: crate::appearance::AppearanceSettings,
    /// Extension setting values (`[extensions."<id>"]`, EM-004A), by
    /// extension id; see [`crate::extension_settings`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, ide_extensions::ExtensionSettingValues>,
}

/// `[language_servers]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LanguageServerSettings {
    pub mode: IntelligenceMode,
}

impl LanguageServerSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// When language servers work and what they keep (P4E-072). Never what
/// counts as right: every explicit question gets the whole answer in each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IntelligenceMode {
    /// Servers load less before they are asked, and one stops when none of
    /// its files was on screen for a while.
    Economy,
    /// Servers start with the first file, load their project, and stay as
    /// long as a file is open and memory is not short.
    #[default]
    Adaptive,
    /// Servers check the whole project where they can, and stay longer after
    /// the last file was closed.
    Full,
}

/// Experiments the user turned on (`[experiments]`), changed on the
/// Experiments page of the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExperimentSettings {
    /// Experimental language servers used instead of a language's own, by
    /// provider id (`sorite.csharp/roslyn`). Unknown ids do nothing.
    pub language_servers: BTreeSet<String>,
    /// Change impact analysis (P4-030): what a change may affect, from the
    /// commit and refactoring previews. Off until its measured quality is
    /// accepted.
    pub change_impact: bool,
    /// Start language servers so that they load less before they are asked,
    /// where a server has such a mode (P4H-010): less memory, a slower first
    /// answer about the whole project.
    pub servers_load_less: bool,
}

impl ExperimentSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// `[native]` settings, read by the native app before its first window.
/// The core gives them no behaviour; the host validates the values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct NativeSettings {
    /// `auto`, `glow` or `wgpu`; the host treats anything else as `auto`
    /// and says so.
    pub renderer: String,
    /// `auto` (blink for 10 s after input on a GPU, steady on software
    /// rendering), `blink`, or `steady`.
    pub caret: String,
    /// Notification levels that may appear transiently over the workbench
    /// (`info`, `success`, `warning`, `error`); the rest only go to the
    /// notification centre. The frontend still shows transiently only
    /// errors and results the person is waiting on.
    pub transient_notifications: Vec<String>,
}

impl Default for NativeSettings {
    fn default() -> Self {
        Self {
            renderer: "auto".into(),
            caret: "auto".into(),
            transient_notifications: ["error", "warning", "success", "info"]
                .map(String::from)
                .to_vec(),
        }
    }
}

/// `[toolchains]` settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ToolchainsSettings {
    /// Read `PATH` from the user's login shell once per session (off by
    /// default): finds tools that only shell profiles put on `PATH`.
    pub import_login_shell: bool,
    /// Explicit executables or installation folders (`[[toolchains.override]]`).
    #[serde(rename = "override")]
    pub overrides: Vec<ToolOverride>,
    /// Catalogue sources Sorite may download tools from (`["nodejs",
    /// "dotnet"]`). Empty by default: every download source is off until
    /// enabled here, and each download still needs a confirmation.
    pub sources: Vec<String>,
}

/// One `[[toolchains.override]]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolOverride {
    /// Tool id (`node`, `python`, `rustc`…).
    pub tool: String,
    /// An executable, or a folder holding it (directly or in `bin`).
    pub path: PathBuf,
}

/// `[schemas]` settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SchemasSettings {
    /// Glob → schema: a bundled schema id (`cargo`), an `https://` URL,
    /// or a path relative to the file's folder. Wins over the built-in
    /// patterns; a reference inside the file wins over this.
    pub associations: BTreeMap<String, String>,
    /// Validate, complete and describe files with their schemas.
    pub enabled: bool,
}

impl Default for SchemasSettings {
    fn default() -> Self {
        Self {
            associations: BTreeMap::new(),
            enabled: true,
        }
    }
}

/// `[files]` settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FilesSettings {
    /// Explicit language associations: glob → language id, such as
    /// `"*.conf" = "toml"` or `"deploy/**/*.txt" = "yaml"`. A pattern
    /// without `/` matches the file name; others match the path from any
    /// folder. They win over every other kind of detection. At most
    /// [`MAX_ASSOCIATIONS`]; invalid globs are ignored.
    pub associations: BTreeMap<String, String>,
}

/// Explicit language associations kept from `settings.toml`.
pub const MAX_ASSOCIATIONS: usize = 256;

/// Compiled `[files] associations`.
#[derive(Debug, Clone, Default)]
pub struct Associations {
    patterns: Vec<(globset::GlobMatcher, bool, String)>,
}

impl Associations {
    pub fn new(settings: &FilesSettings) -> Self {
        let patterns = settings
            .associations
            .iter()
            .take(MAX_ASSOCIATIONS)
            .filter_map(|(glob, language)| {
                let by_name = !glob.contains('/');
                let pattern = if by_name || glob.starts_with('/') || glob.starts_with("**/") {
                    glob.trim_start_matches('/').to_owned()
                } else {
                    format!("**/{glob}")
                };
                let matcher = globset::GlobBuilder::new(&pattern)
                    .literal_separator(true)
                    .build()
                    .ok()?
                    .compile_matcher();
                Some((matcher, by_name, language.clone()))
            })
            .collect();
        Self { patterns }
    }

    /// The associated language id of `path`, the most specific (longest)
    /// matching pattern winning.
    pub fn language_for(&self, path: &std::path::Path) -> Option<&str> {
        let name = path.file_name()?;
        self.patterns
            .iter()
            .filter(|(m, by_name, _)| {
                if *by_name {
                    m.is_match(name)
                } else {
                    m.is_match(path)
                }
            })
            .max_by_key(|(m, _, _)| m.glob().glob().len())
            .map(|(_, _, l)| l.as_str())
    }
}

/// The Rainbow Brackets extension, the successor of
/// `editor.rainbow_brackets`.
pub const RAINBOW_BRACKETS: &str = "sorite.rainbow-brackets";
/// The Sorite AI extension, whose enablement is the AI switch (EM-011).
pub const SORITE_AI: &str = "sorite.ai";

/// Bundled extensions that are off until the user enables them
/// (ADR 0073: both rainbow extensions).
/// Workspaces with extension preferences kept in settings (EM-012); a
/// preference for one more is refused until one is cleared.
pub const MAX_WORKSPACE_PREFERENCES: usize = 256;
/// Extension ids with a preference in one workspace (EM-012).
pub const MAX_WORKSPACE_EXTENSION_IDS: usize = 512;

/// One workspace's extension preferences (EM-012): ids turned on or off
/// there, overriding the global choice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WorkspaceExtensions {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub enabled: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub disabled: BTreeSet<String>,
}

impl WorkspaceExtensions {
    /// The preference for `id`, if any.
    pub fn preference(&self, id: &str) -> Option<bool> {
        if self.enabled.contains(id) {
            Some(true)
        } else if self.disabled.contains(id) {
            Some(false)
        } else {
            None
        }
    }

    pub fn is_empty(&self) -> bool {
        self.enabled.is_empty() && self.disabled.is_empty()
    }
}

pub const DEFAULT_DISABLED_EXTENSIONS: &[&str] = &[
    RAINBOW_BRACKETS,
    "sorite.bookmarks-plus",
    "sorite.rainbow-csv",
    "sorite.rainbow-indents",
    "sorite.error-lens",
    "sorite.git-lens",
    "sorite.icon-preview",
    "sorite.cron",
    "sorite.scratchpad",
    "sorite.scaffolding",
    "sorite.smart-paste",
    "sorite.openapi",
    "sorite.injection",
    "sorite.binary-explorer",
    "sorite.hex-editor",
    "sorite.json-schema",
    "sorite.snapshot-testing",
    "sorite.build-detective",
    "sorite.generated-code",
    "sorite.memory-layout",
    "sorite.crash-lab",
    "sorite.code-health",
    "sorite.documentation",
    "sorite.dotnet.efcore",
    "sorite.react",
    "sorite.css-explorer",
    "sorite.accessibility-lens",
    "sorite.gherkin",
    "sorite.localization",
    "sorite.test-lab",
    "sorite.coverage-lens",
    "sorite.data-tools",
    "sorite.dependency-version-lens",
    "sorite.clipboard-history",
    "sorite.gitignore",
    "sorite.image-inspector",
    "sorite.font-inspector",
    "sorite.colour-preview",
    "sorite.literal-hints",
    "sorite.unicode-inspector",
];

/// Typing conveniences; both default to on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EditorSettings {
    pub auto_indent: bool,
    pub auto_close_brackets: bool,
    /// Ask the language server for completions while typing an identifier
    /// (after `completion_delay_ms`) or a trigger character. Manual
    /// completion (Ctrl+Space) works either way.
    pub auto_completion: bool,
    /// Typing pause before automatic completion, 0–2000 ms.
    pub completion_delay_ms: u64,
    /// Vertical guides at each indentation level (drawn by the WebView
    /// editor; the egui editor does not draw them yet).
    pub indent_guides: bool,
    /// Deprecated alias of the Rainbow Brackets extension's enablement
    /// (ADR 0073). Read from older files to initialise that enablement
    /// once ([`Settings::migrate_legacy`]), then kept equal to it by the
    /// session for readers; never written.
    #[serde(skip_serializing)]
    pub rainbow_brackets: bool,
    /// Format with the language server before saving (when it can).
    pub format_on_save: bool,
    /// Indentation for formatting, 1–16 columns; per language in
    /// `[language.<id>]`.
    pub tab_size: u32,
    pub insert_spaces: bool,
    /// Indent as the file already does (spaces and their width, or tabs)
    /// unless EditorConfig or a `[language.<id>]` setting says otherwise.
    pub detect_indentation: bool,
    /// The minimap beside the editor (P4-023); off by default.
    pub minimap: bool,
}

/// Per-language overrides (`[language.rust]` and so on); unset values use
/// `[editor]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LanguageSettings {
    pub tab_size: Option<u32>,
    pub insert_spaces: Option<bool>,
    pub format_on_save: Option<bool>,
    /// Who serves this language when both an in-process analyser and a
    /// language server could (ADR 0095).
    pub analysis: Option<AnalysisPreference>,
    /// The same, for one feature at a time (P4-035).
    #[serde(skip_serializing_if = "crate::feature_owners::LanguageFeatures::is_empty")]
    pub features: crate::feature_owners::LanguageFeatures,
}

/// Precedence between an in-process analyser and a language server, per
/// language (`[language.sql] analysis = "merge"`, ADR 0095 amendment 7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisPreference {
    /// Per capability, a running server that offers it wins; the analyser
    /// serves the rest.
    #[default]
    Auto,
    /// As `auto`, but diagnostics come from both, each naming its source.
    Merge,
    /// Only the server; the analyser is not used for this language.
    Server,
    /// The analyser serves every capability it has, even with a server.
    Analyser,
}

/// Indentation and formatting for one language, after overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageFormatting {
    pub tab_size: u32,
    pub insert_spaces: bool,
    pub format_on_save: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            auto_indent: true,
            auto_close_brackets: true,
            auto_completion: true,
            completion_delay_ms: 150,
            indent_guides: true,
            rainbow_brackets: false,
            format_on_save: false,
            tab_size: 4,
            insert_spaces: true,
            detect_indentation: true,
            minimap: false,
        }
    }
}

impl EditorSettings {
    pub fn edit_options(self) -> ide_text::EditOptions {
        ide_text::EditOptions {
            auto_indent: self.auto_indent,
            auto_close: self.auto_close_brackets,
            indent_unit: if self.insert_spaces {
                ide_text::IndentUnit::Spaces(u8::try_from(self.tab_size.clamp(1, 16)).unwrap_or(4))
            } else {
                ide_text::IndentUnit::Tab
            },
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            base: Base::default(),
            profile: "generic".into(),
            theme: None,
            font_size: 14.0,
            disabled_extensions: BTreeSet::new(),
            search: crate::search::SearchSettings::default(),
            enabled_extensions: BTreeSet::new(),
            workspace_extensions: BTreeMap::new(),
            ai: None,
            editor: EditorSettings::default(),
            keybindings: BTreeMap::new(),
            keymap: None,
            prediction: crate::prediction::PredictionSettings::default(),
            history: crate::history::HistorySettings::default(),
            language: BTreeMap::new(),
            template: Vec::new(),
            inspections: Default::default(),
            files: FilesSettings::default(),
            schemas: SchemasSettings::default(),
            toolchains: ToolchainsSettings::default(),
            native: NativeSettings::default(),
            tests: crate::test_explorer::TestSettings::default(),
            language_servers: LanguageServerSettings::default(),
            experiments: ExperimentSettings::default(),
            resources: crate::resource_monitor::ResourceSettings::default(),
            profiling: crate::profiling::ProfilingSettings::default(),
            startup: crate::recent_projects::StartupSettings::default(),
            hosting: crate::hosting::HostingSettings::default(),
            appearance: Default::default(),
            extensions: BTreeMap::new(),
        }
    }
}

/// Languages with overrides kept from `settings.toml`.
pub const MAX_LANGUAGE_SETTINGS: usize = 64;

impl Settings {
    /// Indentation and formatting for `language` (a language id such as
    /// `rust`), with its overrides applied and bounds enforced.
    pub fn formatting_for(&self, language: &str) -> LanguageFormatting {
        let over = self
            .language
            .get(language)
            .filter(|_| self.language.len() <= MAX_LANGUAGE_SETTINGS)
            .copied()
            .unwrap_or_default();
        LanguageFormatting {
            tab_size: over.tab_size.unwrap_or(self.editor.tab_size).clamp(1, 16),
            insert_spaces: over.insert_spaces.unwrap_or(self.editor.insert_spaces),
            format_on_save: over.format_on_save.unwrap_or(self.editor.format_on_save),
        }
    }

    /// The colour theme the person chose (`[appearance] color_theme`, or
    /// the older top-level `theme`); `None` uses the profile's default.
    pub fn color_theme(&self) -> Option<&str> {
        self.appearance
            .color_theme
            .as_deref()
            .or(self.theme.as_deref())
    }

    /// Whether the user chose to enable or disable `id`.
    pub fn has_extension_preference(&self, id: &str) -> bool {
        self.enabled_extensions.contains(id) || self.disabled_extensions.contains(id)
    }

    /// The global preference for `id` (EM-012): `Some(true)` enabled,
    /// `Some(false)` disabled, `None` none.
    pub fn global_extension_preference(&self, id: &str) -> Option<bool> {
        if self.enabled_extensions.contains(id) {
            Some(true)
        } else if self.disabled_extensions.contains(id) {
            Some(false)
        } else {
            None
        }
    }

    /// The preference for `id` in `workspace` (EM-012); none with no
    /// workspace (an empty key).
    pub fn workspace_extension_preference(&self, workspace: &str, id: &str) -> Option<bool> {
        if workspace.is_empty() {
            return None;
        }
        self.workspace_extensions
            .get(workspace)
            .and_then(|w| w.preference(id))
    }

    /// The extensions that start disabled: the user's choices, and the
    /// bundled extensions that are off by default unless enabled.
    pub fn initially_disabled(&self) -> BTreeSet<String> {
        let mut disabled = self.disabled_extensions.clone();
        disabled.extend(
            DEFAULT_DISABLED_EXTENSIONS
                .iter()
                .filter(|id| !self.enabled_extensions.contains(**id))
                .map(|id| (*id).to_owned()),
        );
        disabled
    }

    /// Initialise enablement from deprecated settings (a legacy
    /// `[ai] enabled = false`, see below, and) a legacy
    /// `editor.rainbow_brackets = true` enables Rainbow Brackets only when
    /// there is no explicit preference for it. Idempotent, and never
    /// overrides a choice; whether it changed anything.
    pub fn migrate_legacy(&mut self) -> bool {
        let mut changed = false;
        if self.editor.rainbow_brackets && !self.has_extension_preference(RAINBOW_BRACKETS) {
            self.enabled_extensions.insert(RAINBOW_BRACKETS.to_owned());
            changed = true;
        }
        // A legacy `[ai] enabled = false` disables Sorite AI unless there
        // is a preference for it already (EM-011).
        if self.ai.as_ref().is_some_and(|a| !a.enabled) && !self.has_extension_preference(SORITE_AI)
        {
            self.disabled_extensions.insert(SORITE_AI.to_owned());
            changed = true;
        }
        changed
    }

    /// Load settings; a missing file yields defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let settings = Self::read(path)?;
        settings.base.set(settings.table(path)?);
        Ok(settings)
    }

    /// Whether Sorite wrote the whole `[search]` table when the text index
    /// was off by default: its `false` is then no choice. A person who
    /// writes the one line by hand does choose.
    fn has_old_search_defaults(text: &str) -> bool {
        text.parse::<toml::Table>()
            .ok()
            .and_then(|t| t.get("search").and_then(toml::Value::as_table).cloned())
            .is_some_and(|s| !s.contains_key("defaults") && s.contains_key("symbol_index"))
    }

    /// As they are written.
    fn table(&self, path: &Path) -> Result<toml::Table, ConfigError> {
        toml::Table::try_from(self).map_err(|err| ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        })
    }

    fn read(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => {
                let mut read: Self = toml::from_str(&text).map_err(|err| ConfigError::Parse {
                    path: path.to_path_buf(),
                    message: err.to_string(),
                })?;
                if Self::has_old_search_defaults(&text) {
                    read.search.text_index = true;
                }
                read.search.defaults = crate::search_job::DEFAULTS;
                // No task, tool or debugger gets the key of a model provider.
                let keys = read.ai.iter().flat_map(AiSettings::key_variables);
                ide_process::withhold_variables(keys.map(|(_, name)| name));
                Ok(read)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Write what this window changed since it last read or wrote the
    /// file. What another window, or the person in an editor, changed
    /// there meanwhile stays, and counts here from the next start.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let mine = self.table(path)?;
        let _lock = crate::file_lock::lock(path, "the settings").map_err(ConfigError::Locked)?;
        Self::keep_unreadable(path)?;
        if Self::is_older(path) {
            keep_before_upgrade(path)?;
        }
        let written = match (self.base.get(), Self::read(path)) {
            (Some(base), Ok(there)) if path.exists() => {
                let theirs = there.table(path)?;
                let merged = crate::settings_merge::merge(&base, &mine, &theirs);
                // Both halves were valid; if together they are not, the
                // change the person makes now counts.
                if merged.clone().try_into::<Self>().is_ok() {
                    merged
                } else {
                    mine.clone()
                }
            }
            _ => mine.clone(),
        };
        let text = toml::to_string_pretty(&written).map_err(|err| ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        write_config_file(path, &text)?;
        self.base.set(mine);
        Ok(())
    }

    /// Whether the file has keys that Sorite reads and no longer writes:
    /// the next write turns it into the form of this version.
    fn is_older(path: &Path) -> bool {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok())
            .is_some_and(|t| {
                [("ai", "enabled"), ("editor", "rainbow_brackets")]
                    .iter()
                    .any(|(part, key)| t.get(*part).and_then(|p| p.get(*key)).is_some())
                    || t.get("search").is_some_and(|s| s.get("defaults").is_none())
            })
    }

    /// Copy a settings file that could not be read, for example because of
    /// one mistyped line, before the settings in use replace it. Without
    /// the copy nothing is replaced.
    fn keep_unreadable(path: &Path) -> Result<(), ConfigError> {
        if Self::read(path).is_ok() {
            return Ok(());
        }
        keep_damaged(path).map(|_| ())
    }
}

/// Copy a file that could not be read to `<name>.damaged`, or a further
/// name where another copy has it, and tell where. The caller writes the
/// file only once this worked.
pub(crate) fn keep_damaged(path: &Path) -> Result<PathBuf, ConfigError> {
    let failed = |source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    };
    let bytes = fs::read(path).map_err(failed)?;
    for n in 1..=MAX_DAMAGED_COPIES {
        let aside = path.with_extension(match n {
            1 => "toml.damaged".to_owned(),
            n => format!("toml.damaged-{n}"),
        });
        match fs::read(&aside) {
            Ok(there) if there == bytes => return Ok(aside),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return crate::fsio::replace_owned_file(&aside, &bytes)
                    .map(|()| aside)
                    .map_err(failed);
            }
            _ => {}
        }
    }
    Err(failed(io::Error::other(format!(
        "it cannot be read, and there are already {MAX_DAMAGED_COPIES} copies of earlier \
         ones beside it; repair or remove it"
    ))))
}

/// Copy a file of an older format to `<name>.before-upgrade` before this
/// version writes it in its own. An older Sorite reads the copy once it
/// has the file's name again. Without the copy nothing is written.
pub(crate) fn keep_before_upgrade(path: &Path) -> Result<(), ConfigError> {
    let mut name = path.as_os_str().to_owned();
    name.push(".before-upgrade");
    fs::read(path)
        .and_then(|bytes| crate::fsio::replace_owned_file(Path::new(&name), &bytes))
        .map_err(|source| ConfigError::Write {
            path: PathBuf::from(&name),
            source,
        })
}

/// Most copies of settings files that could not be read.
const MAX_DAMAGED_COPIES: usize = 20;

/// Bounds on stored conversation history.
pub const AI_HISTORY_TURNS: usize = 50;
pub const AI_HISTORY_BYTES: usize = 256 * 1024;

/// Load stored conversation history; a missing or unreadable file gives an
/// empty history.
pub fn load_ai_history(paths: &ConfigPaths) -> ide_ai::conversation::Conversation {
    let text = crate::fsio::read_bounded(&paths.ai_history(), AI_HISTORY_BYTES * 2)
        .ok()
        .map(|(bytes, _)| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    ide_ai::conversation::Conversation::from_json(&text, AI_HISTORY_TURNS, AI_HISTORY_BYTES)
}

/// Write history to a file only the user can read.
pub fn save_ai_history(
    paths: &ConfigPaths,
    conversation: &ide_ai::conversation::Conversation,
) -> Result<(), ConfigError> {
    write_config_file(&paths.ai_history(), &conversation.to_json())
}

/// One folder's inline opt-in: the folder and the exact destination the
/// person allowed. Any other destination asks again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineOptIn {
    pub folder: PathBuf,
    /// `provider/model`.
    pub route: String,
    pub endpoint: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct InlineOptIns {
    #[serde(default, rename = "opt_in")]
    opt_ins: Vec<InlineOptIn>,
}

/// At most this many folders keep an inline opt-in; the oldest goes.
pub const MAX_INLINE_OPT_INS: usize = 64;
const INLINE_OPT_INS_BYTES: usize = 64 * 1024;

/// The saved inline opt-ins (empty when the file is missing or damaged).
pub fn load_inline_opt_ins(paths: &ConfigPaths) -> Vec<InlineOptIn> {
    crate::fsio::read_bounded(&paths.ai_inline(), INLINE_OPT_INS_BYTES)
        .ok()
        .and_then(|(bytes, _)| String::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<InlineOptIns>(&text).ok())
        .map(|f| f.opt_ins)
        .unwrap_or_default()
        .into_iter()
        .take(MAX_INLINE_OPT_INS)
        .collect()
}

/// Save the inline opt-ins to a file only the user can read; an empty list
/// deletes the file.
pub fn save_inline_opt_ins(
    paths: &ConfigPaths,
    opt_ins: &[InlineOptIn],
) -> Result<(), ConfigError> {
    let path = paths.ai_inline();
    if opt_ins.is_empty() {
        return match fs::remove_file(&path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                Err(ConfigError::Write { path, source: err })
            }
            _ => Ok(()),
        };
    }
    let keep = opt_ins.len().saturating_sub(MAX_INLINE_OPT_INS);
    let file = InlineOptIns {
        opt_ins: opt_ins[keep..].to_vec(),
    };
    let text = toml::to_string(&file).map_err(|e| ConfigError::Write {
        path: path.clone(),
        source: io::Error::other(e),
    })?;
    write_config_file(&path, &text)
}

/// Delete stored history.
pub fn clear_ai_history(paths: &ConfigPaths) -> Result<(), ConfigError> {
    match fs::remove_file(paths.ai_history()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(ConfigError::Write {
            path: paths.ai_history(),
            source,
        }),
    }
}

pub(crate) fn write_config_file(path: &Path, text: &str) -> Result<(), ConfigError> {
    crate::fsio::replace_owned_file(path, text.as_bytes()).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_home_folder_no_settings_come_from_the_current_folder() {
        assert_eq!(
            ConfigPaths::in_base(Some("/home/ann/.config".into())).dir,
            Path::new("/home/ann/.config").join(CONFIG_DIR_NAME)
        );
        let paths = ConfigPaths::in_base(None);
        assert!(paths.dir.is_absolute(), "{:?}", paths.dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let above = std::fs::symlink_metadata(paths.dir.parent().unwrap()).unwrap();
            assert_eq!(above.mode() & 0o077, 0);
        }
    }

    #[test]
    fn agent_limits_load_and_map_to_the_process_budget() {
        let text = "[ai]\nenabled = true\n[ai.agent.limits]\nmemory_mib = 512\nprocesses = 8\ncpu_cores = 0.5\ncpu_minutes = 2\nsample_ms = 250\n";
        let ai: AiSettings = toml::from_str::<toml::Table>(text)
            .unwrap()
            .get("ai")
            .cloned()
            .unwrap()
            .try_into()
            .unwrap();
        let c = ai.agent.limits.configured();
        assert_eq!(c.memory_bytes, Some(512 << 20));
        assert_eq!(c.processes, Some(8));
        assert_eq!(c.cpu_millicores, Some(500));
        assert_eq!(c.cpu_seconds, Some(120));
        assert_eq!(c.sample_ms, Some(250));
        // Unset keeps the defaults; nonsense rates are ignored, not zero.
        let none = AiAgentLimits {
            cpu_cores: Some(f64::NAN),
            ..AiAgentLimits::default()
        };
        assert_eq!(
            none.configured(),
            ide_process::budget::Configured::default()
        );
        assert!(toml::from_str::<AiAgentLimits>("unknown = 1").is_err());
    }

    #[test]
    fn layouts_keep_contributed_view_ids() {
        // NF-R19: extension views are namespaced (`acme.views/items`); a
        // layout that shows or moves one keeps it.
        let id = "acme.views/items_list";
        let mut layout = WorkbenchLayout {
            activity: id.into(),
            right_activity: id.into(),
            panel_activity: id.into(),
            ..WorkbenchLayout::default()
        };
        layout.docks.insert(id.into(), "right".into());
        layout.order.push(id.into());
        layout.bar.insert(id.into(), true);
        let kept = layout.clone().clamped();
        assert_eq!(kept.activity, id);
        assert_eq!(kept.right_activity, id);
        assert_eq!(kept.panel_activity, id);
        assert_eq!(kept.docks.get(id).map(String::as_str), Some("right"));
        assert_eq!(kept.order, [id]);
        assert_eq!(kept.bar.get(id), Some(&true));

        // Still refused: other characters and overlong ids.
        let defaults = WorkbenchLayout::default();
        for bad in [
            "a b",
            "x\ny",
            "café",
            &"v".repeat(97),
            "",
            "../x",
            "a//b",
            "/a",
            "a/./b",
        ] {
            let mut layout = WorkbenchLayout {
                activity: bad.to_owned(),
                ..WorkbenchLayout::default()
            };
            layout.docks.insert(bad.to_owned(), "left".into());
            let clamped = layout.clamped();
            assert_eq!(clamped.activity, defaults.activity, "{bad:?}");
            assert!(clamped.docks.is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn native_settings_default_parse_and_refuse_unknown_keys() {
        let settings: Settings = toml::from_str("").unwrap();
        assert_eq!(settings.native, NativeSettings::default());
        assert_eq!(settings.native.renderer, "auto");
        let settings: Settings =
            toml::from_str("[native]\nrenderer = \"wgpu\"\ncaret = \"steady\"\n").unwrap();
        assert_eq!(settings.native.renderer, "wgpu");
        assert_eq!(settings.native.caret, "steady");
        assert!(toml::from_str::<Settings>("[native]\nfps = 60\n").is_err());
    }

    #[test]
    fn workbench_state_round_trips_is_bounded_and_survives_damage() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ConfigPaths::at(dir.path().join("cfg"));
        let path = paths.workbench_state();
        assert_eq!(WorkbenchState::load(&path), WorkbenchState::default());
        let mut state = WorkbenchState::default();
        for i in 0..12 {
            state.remember_folder(Path::new(&format!("/p{i}")));
        }
        state.remember_folder(Path::new("/p5"));
        assert_eq!(state.recent.len(), MAX_RECENT_FOLDERS);
        assert_eq!(state.recent[0], Path::new("/p5"));
        assert_eq!(
            state
                .recent
                .iter()
                .filter(|p| *p == Path::new("/p5"))
                .count(),
            1
        );
        state.layout.sidebar_width = 5;
        state.layout.activity = "../x".into();
        state.save(&path).unwrap();
        let loaded = WorkbenchState::load(&path);
        assert_eq!(loaded.layout.sidebar_width, 120, "clamped on load");
        assert_eq!(loaded.layout.activity, "explorer");
        assert_eq!(loaded.recent, state.recent);
        fs::write(&path, "not [toml").unwrap();
        assert_eq!(WorkbenchState::load(&path), WorkbenchState::default());
    }

    #[test]
    fn checked_load_reports_damage_but_not_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = ConfigPaths::at(dir.path().join("cfg")).workbench_state();
        assert_eq!(
            WorkbenchState::load_checked(&path),
            (WorkbenchState::default(), None)
        );
        let mut state = WorkbenchState::default();
        state.layout.sidebar_width = 333;
        state.save(&path).unwrap();
        let (loaded, problem) = WorkbenchState::load_checked(&path);
        assert_eq!((loaded.layout.sidebar_width, problem), (333, None));
        assert_eq!(WorkbenchState::load(&path), loaded);
        fs::write(&path, "not [toml").unwrap();
        let (loaded, problem) = WorkbenchState::load_checked(&path);
        assert_eq!(loaded, WorkbenchState::default());
        assert!(problem.unwrap().contains("damaged"));
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(WorkbenchState::load_checked(&path).1.is_some());
        assert_eq!(WorkbenchState::load(&path), WorkbenchState::default());
    }

    #[test]
    fn activity_bar_visibility_round_trips_per_workspace_and_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = ConfigPaths::at(dir.path().join("cfg")).workbench_state();
        let mut layout = WorkbenchLayout::default();
        layout.bar.insert("history".into(), false);
        layout.bar.insert("outline".into(), true);
        layout.bar.insert("../bad".into(), true);
        for i in 0..(MAX_LAYOUT_VIEWS + 10) {
            layout.bar.insert(format!("v{i:03}"), false);
        }
        let mut state = WorkbenchState::default();
        state.set_layout(Some(Path::new("/w")), layout);
        state.save(&path).unwrap();
        let loaded = WorkbenchState::load(&path).layout_for(Some(Path::new("/w")));
        assert_eq!(loaded.bar.get("history"), Some(&false));
        assert_eq!(loaded.bar.get("outline"), Some(&true));
        assert!(!loaded.bar.contains_key("../bad"));
        assert_eq!(loaded.bar.len(), MAX_LAYOUT_VIEWS);
        // A file written before the key existed loads with no choices.
        let old: WorkbenchLayout =
            toml::from_str("sidebar_visible = true\nactivity = \"explorer\"\n").unwrap();
        assert!(old.bar.is_empty());
    }

    #[test]
    fn view_options_round_trip_per_workspace_and_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = ConfigPaths::at(dir.path().join("cfg")).workbench_state();
        let mut layout = WorkbenchLayout::default();
        layout
            .options
            .insert("explorer.view".into(), "project".into());
        layout
            .options
            .insert("explorer.follow".into(), "true".into());
        layout.options.insert("someone.else".into(), "kept".into());
        layout.options.insert("bad\nkey".into(), "x".into());
        layout
            .options
            .insert("long".into(), "v".repeat(MAX_LAYOUT_OPTION_BYTES + 1));
        layout
            .options
            .insert("k".repeat(MAX_LAYOUT_OPTION_BYTES + 1), "x".into());
        for i in 0..(MAX_LAYOUT_OPTIONS + 10) {
            layout.options.insert(format!("z.{i:03}"), "1".into());
        }
        let mut state = WorkbenchState::default();
        state.set_layout(Some(Path::new("/w")), layout);
        state.save(&path).unwrap();
        let loaded = WorkbenchState::load(&path).layout_for(Some(Path::new("/w")));
        assert_eq!(
            loaded.options.get("explorer.view").map(String::as_str),
            Some("project")
        );
        assert_eq!(
            loaded.options.get("explorer.follow").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            loaded.options.get("someone.else").map(String::as_str),
            Some("kept")
        );
        assert!(!loaded.options.contains_key("bad\nkey"));
        assert!(!loaded.options.contains_key("long"));
        assert!(
            loaded
                .options
                .keys()
                .all(|k| k.len() <= MAX_LAYOUT_OPTION_BYTES)
        );
        assert_eq!(loaded.options.len(), MAX_LAYOUT_OPTIONS);
        // A file written before the key existed loads with no options.
        let old: WorkbenchLayout =
            toml::from_str("sidebar_visible = true\nactivity = \"explorer\"\n").unwrap();
        assert!(old.options.is_empty());
    }

    /// Sorite writes every value. The `false` it wrote while the text index
    /// was off for everyone is no choice; one written by hand, or since,
    /// is.
    #[test]
    fn an_old_default_of_the_text_index_is_no_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let on = |text: &str| {
            fs::write(&path, text).unwrap();
            Settings::load(&path).unwrap().search.text_index
        };
        assert!(Settings::default().search.text_index);
        assert!(on("[search]\ntext_index = false\nsymbol_index = true\n"));
        assert!(on("font_size = 12.0\n"));
        assert!(!on("[search]\ntext_index = false\n"));
        assert!(!on(
            "[search]\ntext_index = false\nsymbol_index = true\ndefaults = 2\n"
        ));
        let mut chosen = Settings::load(&path).unwrap();
        chosen.font_size = 11.0;
        chosen.save(&path).unwrap();
        assert!(!Settings::load(&path).unwrap().search.text_index);
    }

    #[test]
    fn missing_file_gives_defaults_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ConfigPaths::at(dir.path().join("cfg"));
        let mut settings = Settings::load(&paths.settings()).unwrap();
        assert_eq!(settings, Settings::default());
        settings.theme = Some("builtin.light".into());
        settings.disabled_extensions.insert("a.b".into());
        settings.ai = Some(AiSettings::single(
            "http://localhost:11434/v1",
            "llama",
            None,
        ));
        settings.save(&paths.settings()).unwrap();
        assert_eq!(Settings::load(&paths.settings()).unwrap(), settings);
    }

    #[test]
    fn ai_history_is_private_bounded_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ConfigPaths::at(dir.path().join("cfg"));
        assert!(load_ai_history(&paths).is_empty());
        let mut history =
            ide_ai::conversation::Conversation::new(AI_HISTORY_TURNS, AI_HISTORY_BYTES);
        history.push("what is token=abcdefghijklmnop", "an answer");
        save_ai_history(&paths, &history).unwrap();
        let stored = fs::read_to_string(paths.ai_history()).unwrap();
        assert!(
            !stored.contains("abcdefghijklmnop"),
            "redacted before storing"
        );
        assert_eq!(load_ai_history(&paths), history);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(paths.ai_history())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "only the user can read it");
        }
        clear_ai_history(&paths).unwrap();
        assert!(!paths.ai_history().exists());
        clear_ai_history(&paths).unwrap();
    }

    #[test]
    fn ai_provider_kinds_capabilities_and_prices_are_configured() {
        let settings: Settings = toml::from_str(
            r#"
[[ai.providers]]
id = "claude"
kind = "anthropic"
base_url = "https://api.anthropic.com/v1"
api_key_env = "ANTHROPIC_API_KEY"
models = ["model-a"]

[ai.providers.model_options."model-a"]
max_output_tokens = 4096
context_tokens = 200000
tools = true
input_price_per_mtok = 3.0
output_price_per_mtok = 15.0

[[ai.providers]]
id = "ollama"
kind = "local"
base_url = "http://localhost:11434/v1"
models = ["llama"]

[ai.routes]
chat = "claude/model-a"
inline = "ollama/llama"
"#,
        )
        .unwrap();
        let config = settings.ai.unwrap().to_config().unwrap();
        let claude = &config.providers[0];
        assert_eq!(claude.kind, ide_ai::registry::ProviderKind::Anthropic);
        let model = &claude.models[0];
        assert_eq!(model.capabilities.output_tokens, Some(4096));
        assert!(model.capabilities.tools && !model.capabilities.usage);
        assert_eq!(
            model.pricing.as_ref().unwrap().input_micros_per_mtok,
            3_000_000
        );
        assert_eq!(
            config.providers[1].kind,
            ide_ai::registry::ProviderKind::Local
        );
        // Validation happens when the registry is built.
        let registry = ide_ai::registry::AiRegistry::new(
            config,
            ide_ai::registry::default_factory(),
            std::sync::Arc::new(|_| None),
        );
        assert!(registry.is_ok());

        let bad = |text: &str| {
            toml::from_str::<Settings>(text)
                .map_err(|e| e.to_string())
                .and_then(|s| s.ai.unwrap().to_config().map_err(|e| e.to_string()))
                .and_then(|c| {
                    ide_ai::registry::AiRegistry::new(
                        c,
                        ide_ai::registry::default_factory(),
                        std::sync::Arc::new(|_| None),
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                })
                .unwrap_err()
        };
        assert!(bad("[[ai.providers]]\nid = \"x\"\nkind = \"gemini\"\nbase_url = \"https://a.example/v1\"\nmodels = [\"m\"]\n").contains("unknown kind"));
        assert!(bad("[[ai.providers]]\nid = \"x\"\nkind = \"local\"\nbase_url = \"https://a.example/v1\"\nmodels = [\"m\"]\n").contains("loopback"));
        assert!(bad("[[ai.providers]]\nid = \"x\"\nkind = \"anthropic\"\nbase_url = \"https://a.example/v1\"\napi_key_env = \"K\"\nmodels = [\"m\"]\n").contains("max_output_tokens"));
        assert!(bad("[[ai.providers]]\nid = \"x\"\nkind = \"openai\"\nbase_url = \"https://a.example/v1\"\nmodels = [\"m\"]\n").contains("api_key_env"));
    }

    #[test]
    fn ai_settings_route_purposes_to_configured_providers() {
        use ide_ai::registry::Purpose;
        let settings: Settings = toml::from_str(
            r#"
[ai]
enabled = false

[[ai.providers]]
id = "local"
base_url = "http://127.0.0.1:11434/v1"
models = ["small", "large"]

[[ai.providers]]
id = "hosted"
base_url = "https://api.example.com/v1"
api_key_env = "EXAMPLE_KEY"
models = ["pro"]

[ai.routes]
chat = "hosted/pro"
inline = "local/small"
"#,
        )
        .unwrap();
        let config = settings.ai.unwrap().to_config().unwrap();
        assert!(!config.enabled);
        assert_eq!(config.providers.len(), 2);
        assert_eq!(config.routes[&Purpose::Chat].to_string(), "hosted/pro");
        assert_eq!(config.routes[&Purpose::Inline].to_string(), "local/small");
        assert!(
            !config.routes.contains_key(&Purpose::Agent),
            "no implicit fallback"
        );
    }

    #[test]
    fn ai_settings_reject_unsafe_endpoints_and_bad_routes() {
        let unsafe_urls = [
            "http://api.example.com/v1",
            "https://user:secret@api.example.com/v1",
            "https://api.example.com/v1?key=secret",
        ];
        for url in unsafe_urls {
            let err = AiSettings::single(url, "m", None).to_config().unwrap_err();
            assert!(!err.to_string().contains("secret"), "{err}");
        }
        let mut settings = AiSettings::single("http://localhost:11434/v1", "m", None);
        settings.routes.insert("chat".into(), "no-slash".into());
        assert!(settings.to_config().is_err());
        let mut settings = AiSettings::single("http://localhost:11434/v1", "m", None);
        settings.routes.insert("dream".into(), "default/m".into());
        assert!(settings.to_config().is_err());
    }

    #[test]
    fn invalid_settings_report_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "font_size = \"big\"").unwrap();
        let err = Settings::load(&path).unwrap_err();
        assert!(err.to_string().contains("settings.toml"), "{err}");
        fs::write(&path, "api_key = \"x\"").unwrap();
        assert!(
            Settings::load(&path).is_err(),
            "unknown keys such as raw API keys are rejected"
        );
    }
}
