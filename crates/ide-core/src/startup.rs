//! Phase 3 038: build identity, the splash decision, startup stages and
//! first launch.
//!
//! Nothing here starts a service. The splash decision reads one setting
//! from `settings.toml` before the session exists; the stage tracker only
//! records what the frontend reports, so a splash shows the stages that
//! are actually running; first launch reads two small records and, only
//! when the person asks, runs toolchain discovery through the shared
//! toolchain service (which never downloads or installs anything).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::Ide;
use crate::config::{ConfigMigration, ConfigPaths};

/// The product name and line shown on the splash and in About.
pub const PRODUCT: &str = "Sorite";
pub const TAGLINE: &str = "Intelligence by design";

/// The channel a build says it is from. Set at build time with
/// `SORITE_CHANNEL`; anything else is `dev`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    /// A local or CI development build (the default).
    Dev,
    /// A CI preview archive (`SORITE_CHANNEL=preview`).
    Preview,
}

impl Channel {
    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("preview") => Channel::Preview,
            _ => Channel::Dev,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Channel::Dev => "Development build",
            Channel::Preview => "Preview",
        }
    }
}

/// What this binary is. Every field is fixed at build time; nothing is
/// fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildInfo {
    pub product: &'static str,
    pub tagline: &'static str,
    /// The workspace version (`Cargo.toml`).
    pub version: &'static str,
    pub channel: Channel,
    /// The commit it was built from (`SORITE_COMMIT`), or `None` for a
    /// local build that did not set it.
    pub commit: Option<&'static str>,
    pub os: &'static str,
    pub arch: &'static str,
    /// Builds are never signed until the owner approves signing (ADR 0029).
    pub signed: bool,
}

impl BuildInfo {
    /// `0.1.0 · Development build · 1a2b3c4d5`, for the splash and About.
    pub fn summary(&self) -> String {
        let mut out = format!("{} · {}", self.version, self.channel.label());
        if let Some(commit) = self.commit {
            out.push_str(" · ");
            out.push_str(&commit[..commit.len().min(9)]);
        }
        out
    }
}

pub fn build_info() -> BuildInfo {
    BuildInfo {
        product: PRODUCT,
        tagline: TAGLINE,
        version: env!("CARGO_PKG_VERSION"),
        channel: Channel::parse(option_env!("SORITE_CHANNEL")),
        commit: option_env!("SORITE_COMMIT")
            .filter(|c| !c.is_empty() && c.len() <= 64 && c.bytes().all(|b| b.is_ascii_hexdigit())),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        signed: false,
    }
}

/// Why the splash is shown or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplashReason {
    /// `--splash` or `--no-splash`.
    CommandLine,
    /// `startup.splash` in `settings.toml`.
    Setting,
    /// Neither says: on by default.
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplashDecision {
    pub show: bool,
    pub reason: SplashReason,
}

/// Bytes of `settings.toml` read for the splash decision.
const MAX_SETTINGS_BYTES: usize = 1024 * 1024;

/// Whether to show the splash, before the session exists. The command line
/// (`cli`: `Some(true)` for `--splash`, `Some(false)` for `--no-splash`)
/// wins over `startup.splash`; an unreadable or invalid settings file
/// counts as unset (the session reports it once it starts).
pub fn splash_decision(cli: Option<bool>, paths: &ConfigPaths) -> SplashDecision {
    if let Some(show) = cli {
        return SplashDecision {
            show,
            reason: SplashReason::CommandLine,
        };
    }
    let setting = crate::fsio::read_bounded(&paths.settings(), MAX_SETTINGS_BYTES)
        .ok()
        .and_then(|(bytes, _)| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|t| t.get("startup")?.get("splash")?.as_bool());
    match setting {
        Some(show) => SplashDecision {
            show,
            reason: SplashReason::Setting,
        },
        None => SplashDecision {
            show: true,
            reason: SplashReason::Default,
        },
    }
}

/// A stage of startup, in the order they usually run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StartupStage {
    /// Reading settings and creating the session.
    Session,
    /// Opening the folder or workspace the startup plan names.
    Project,
    /// Reopening the editor tabs of the last session.
    Tabs,
    /// The workbench's first frame is on screen.
    FirstFrame,
    /// The workbench accepts input (typing, commands).
    Interactive,
}

impl StartupStage {
    /// What the splash says while the stage runs.
    pub fn label(self) -> &'static str {
        match self {
            StartupStage::Session => "Reading settings",
            StartupStage::Project => "Opening the project",
            StartupStage::Tabs => "Reopening editor tabs",
            StartupStage::FirstFrame => "Drawing the workbench",
            StartupStage::Interactive => "Ready",
        }
    }
}

/// How long startup has been running before a splash is worth showing: a
/// start that is ready sooner never shows one. Not a delay: nothing waits
/// for it.
pub const SPLASH_SHOW_AFTER: Duration = Duration::from_millis(250);

/// What startup took, measured by the frontend's own reports: the first
/// visible frame and usable interaction are separate figures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupReport {
    /// From process start (or the tracker's creation) to each stage's end.
    pub stages: Vec<(StartupStage, Duration)>,
    pub first_visible_frame: Option<Duration>,
    pub usable: Option<Duration>,
    /// The splash was drawn at least once.
    pub splash_shown: bool,
}

/// Records the stages a frontend actually runs, for its splash and for
/// measurement. It starts nothing and has no clock of its own.
#[derive(Debug, Clone)]
pub struct StartupTracker {
    start: Instant,
    splash: bool,
    splash_shown: bool,
    current: Option<(StartupStage, Option<String>)>,
    done: BTreeMap<StartupStage, Duration>,
}

impl StartupTracker {
    /// `start` is when the process started (or as close as the frontend
    /// can tell); `splash` is the [`splash_decision`].
    pub fn new(start: Instant, splash: SplashDecision) -> Self {
        Self {
            start,
            splash: splash.show,
            splash_shown: false,
            current: None,
            done: BTreeMap::new(),
        }
    }

    /// A stage starts; `detail` (a project name) is shown with its label.
    pub fn begin(&mut self, stage: StartupStage, detail: Option<String>) {
        self.current = Some((stage, detail));
    }

    /// A stage ended at `now`. Only the first report of a stage counts.
    pub fn finish(&mut self, stage: StartupStage, now: Instant) {
        self.done
            .entry(stage)
            .or_insert_with(|| now.saturating_duration_since(self.start));
        if self.current.as_ref().is_some_and(|(s, _)| *s == stage) {
            self.current = None;
        }
    }

    pub fn is_interactive(&self) -> bool {
        self.done.contains_key(&StartupStage::Interactive)
    }

    /// What the splash shows now: the running stage's label and detail.
    pub fn current(&self) -> Option<(&'static str, Option<&str>)> {
        self.current
            .as_ref()
            .map(|(stage, detail)| (stage.label(), detail.as_deref()))
    }

    /// Whether a splash should be on screen at `now`: it is enabled, the
    /// workbench is not interactive yet, and startup has run longer than
    /// [`SPLASH_SHOW_AFTER`]. Frontends call it each time they could draw.
    pub fn splash_due(&mut self, now: Instant) -> bool {
        let due = self.splash
            && !self.is_interactive()
            && now.saturating_duration_since(self.start) >= SPLASH_SHOW_AFTER;
        self.splash_shown |= due;
        due
    }

    pub fn report(&self) -> StartupReport {
        StartupReport {
            stages: self.done.iter().map(|(s, d)| (*s, *d)).collect(),
            first_visible_frame: self.done.get(&StartupStage::FirstFrame).copied(),
            usable: self.done.get(&StartupStage::Interactive).copied(),
            splash_shown: self.splash_shown,
        }
    }
}

/// Settings first launch offers. They are ordinary settings: the settings
/// dialog shows and changes them later.
pub const FIRST_LAUNCH_SETTINGS: &[&str] =
    &["appearance.color_theme", "startup.mode", "startup.splash"];

/// Written when first launch is finished or skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstLaunchRecord {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub version: String,
    pub skipped: bool,
}

/// What first launch shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstLaunch {
    /// Settings were copied from the working name's folder.
    pub migrated: Option<ConfigMigration>,
    /// Setting keys to offer (catalogued; see [`Ide::setting_descriptors`]).
    pub settings: Vec<&'static str>,
}

/// Toolchains found, for first-launch guidance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolchainSummary {
    /// Discovery has not finished (or was never asked for).
    pub discovering: bool,
    /// Ecosystem → tools found in it, by tool id.
    pub found: BTreeMap<String, Vec<String>>,
    /// Ecosystems searched where nothing was found.
    pub missing: Vec<String>,
}

impl Ide {
    /// First-launch setup, or `None` once it was finished or skipped
    /// (`first-launch.toml`). A folder that already had settings before
    /// this record existed (an earlier build) still gets it once: the
    /// migration note and the new choices are worth one look.
    pub fn first_launch(&self) -> Option<FirstLaunch> {
        let paths = self.config_paths();
        if paths.first_launch_record().exists() {
            return None;
        }
        Some(FirstLaunch {
            migrated: ConfigMigration::read(paths),
            settings: FIRST_LAUNCH_SETTINGS
                .iter()
                .copied()
                .filter(|k| self.settings_catalogue().iter().any(|d| d.key == *k))
                .collect(),
        })
    }

    /// The person finished (or skipped) first launch: it is not shown
    /// again. The choices themselves were saved as settings.
    pub fn finish_first_launch(&mut self, skipped: bool) -> Result<(), String> {
        let record = FirstLaunchRecord {
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            version: build_info().version.to_owned(),
            skipped,
        };
        let text = toml::to_string(&record).map_err(|e| e.to_string())?;
        let path = self.config_paths().first_launch_record();
        write_record(&path, &text)
    }

    /// Start toolchain discovery for first-launch guidance, because the
    /// person asked: every ecosystem, through the shared toolchain service
    /// (probes only; nothing is downloaded or installed).
    pub fn first_launch_detect_toolchains(&mut self) {
        self.toolchains_activate_all();
    }

    /// What discovery found so far, by ecosystem.
    pub fn first_launch_toolchains(&self) -> ToolchainSummary {
        let mut summary = ToolchainSummary {
            discovering: self.toolchains_discovering(),
            ..ToolchainSummary::default()
        };
        let Some(snapshot) = self.toolchains() else {
            summary.discovering = true;
            return summary;
        };
        for i in &snapshot.installations {
            let tools = summary.found.entry(i.ecosystem.clone()).or_default();
            if !tools.contains(&i.tool) {
                tools.push(i.tool.clone());
            }
        }
        summary.missing = snapshot
            .ecosystems
            .iter()
            .filter(|e| !summary.found.contains_key(*e))
            .cloned()
            .collect();
        summary
    }
}

fn write_record(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}
