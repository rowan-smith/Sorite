//! Sorite-managed tool installations over the bridge (task 013C). The
//! page lists the catalogue, installed tools and jobs; installing,
//! repairing and removing go through the native host, which shows the
//! plan in a native confirmation first (unless consent for the source
//! was remembered). The page can never start a download on its own.

use serde::Serialize;

use ide_core::toolchain_install::{JobAction, ManagedView, PlanView};
use ide_core::toolchains::install::catalogue::Class;
use ide_core::toolchains::install::store::Key;

use crate::contract::WireManagedAction;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireManagedInstall {
    pub tool: String,
    pub version: String,
    pub arch: String,
    pub folder: String,
    pub source: String,
    pub url: String,
    pub sha256: String,
    pub licence: String,
    pub verification: String,
    /// Seconds since the Unix epoch.
    pub installed_at: u64,
    pub files: u64,
    pub bytes: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireManagedJob {
    pub id: u64,
    /// `install`, `repair` or `remove`.
    pub action: String,
    pub tool: String,
    pub version: String,
    /// `waiting`, `downloading`, `verifying`, `unpacking`, `placing`,
    /// `removing`; absent before the job starts.
    pub stage: Option<String>,
    pub bytes: u64,
    pub total: u64,
    pub done: bool,
    /// The outcome, or why it failed.
    pub message: Option<String>,
    pub failed: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireCatalogueTool {
    pub tool: String,
    pub ecosystem: String,
    /// `download`, `guided`, `discover-only` or `bundle`.
    pub class: String,
    pub versions: Vec<String>,
    pub licence: String,
    pub source: Option<String>,
    /// The vendor's page for guided tools.
    pub guide: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireManaged {
    pub root: String,
    pub installed: Vec<WireManagedInstall>,
    pub jobs: Vec<WireManagedJob>,
    /// Sources downloads may come from (settings).
    pub enabled_sources: Vec<String>,
    /// Sources the user said not to ask about again.
    pub remembered_sources: Vec<String>,
    pub catalogue: Vec<WireCatalogueTool>,
}

/// What an install would do, shown before the native confirmation.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireInstallPlan {
    pub tool: String,
    pub version: String,
    pub arch: String,
    pub source: String,
    pub host: String,
    pub url: String,
    pub size: u64,
    pub licence: String,
    pub destination: String,
    pub verification: String,
    /// No native confirmation will be shown (consent remembered).
    pub remembered: bool,
}

fn class_label(c: Class) -> &'static str {
    match c {
        Class::Bundle => "bundle",
        Class::Download => "download",
        Class::Guided => "guided",
        Class::DiscoverOnly => "discover-only",
    }
}

pub fn wire_plan(view: &PlanView) -> WireInstallPlan {
    let p = &view.plan;
    WireInstallPlan {
        tool: p.key.tool.clone(),
        version: p.key.version.clone(),
        arch: p.key.folder(),
        source: p.source.name.clone(),
        host: p.source.host.clone(),
        url: p.url.clone(),
        size: p.size,
        licence: p.licence.clone(),
        destination: p.destination.display().to_string(),
        verification: p.verification.clone(),
        remembered: view.remembered,
    }
}

/// The text of the native confirmation for a plan.
pub fn confirmation_text(plan: &WireInstallPlan, repair: bool) -> String {
    let what = if repair {
        "re-download and replace"
    } else {
        "download and install"
    };
    format!(
        "Sorite will {what} {} {} ({}) from {}:\n{}\n\nSize: {:.1} MB\nLicence: {}\nInstalled in: {}\nVerification: {}\n\nNothing is run while installing, and nothing outside Sorite's folders changes.",
        plan.tool,
        plan.version,
        plan.arch,
        plan.host,
        plan.url,
        plan.size as f64 / 1_000_000.0,
        plan.licence,
        plan.destination,
        plan.verification,
    )
}

fn wire_managed(view: ManagedView) -> WireManaged {
    WireManaged {
        root: view.root.display().to_string(),
        installed: view
            .installed
            .into_iter()
            .map(|(dir, m)| WireManagedInstall {
                tool: m.tool.clone(),
                version: m.version.clone(),
                arch: m.key().folder(),
                folder: dir.display().to_string(),
                source: m.source,
                url: m.url,
                sha256: m.sha256,
                licence: m.licence,
                verification: m.verification,
                installed_at: m.installed_at,
                files: m.files,
                bytes: m.bytes,
            })
            .collect(),
        jobs: view
            .jobs
            .into_iter()
            .map(|j| WireManagedJob {
                id: j.id,
                action: match j.action {
                    JobAction::Install => "install",
                    JobAction::Repair => "repair",
                    JobAction::Remove => "remove",
                }
                .into(),
                tool: j.key.tool,
                version: j.key.version,
                stage: j.stage.map(|s| s.label().to_owned()),
                bytes: j.bytes,
                total: j.total,
                done: j.result.is_some(),
                failed: matches!(j.result, Some(Err(_))),
                message: j.result.map(|r| r.unwrap_or_else(|e| e)),
            })
            .collect(),
        enabled_sources: view.enabled,
        remembered_sources: view.consent,
        catalogue: view
            .catalogue
            .into_iter()
            .map(|t| WireCatalogueTool {
                tool: t.tool,
                ecosystem: t.ecosystem,
                class: class_label(t.class).into(),
                versions: t.versions,
                licence: t.licence,
                source: t.source,
                guide: t.guide,
            })
            .collect(),
    }
}

impl Owner {
    pub fn toolchain_managed(&mut self) -> Result<WireManaged, BridgeError> {
        self.managed_seen = self.ide.managed_version();
        Ok(wire_managed(self.ide.managed_toolchains()))
    }

    pub fn toolchain_plan(
        &mut self,
        tool: &str,
        version: Option<&str>,
    ) -> Result<WireInstallPlan, BridgeError> {
        self.ide
            .toolchain_plan(tool, version)
            .map(|v| wire_plan(&v))
            .map_err(BridgeError::Refused)
    }

    /// Start an install or repair. `confirmed` is set by the native host
    /// only, after its own confirmation dialog.
    pub fn toolchain_install(
        &mut self,
        tool: &str,
        version: Option<&str>,
        repair: bool,
        remember: bool,
        confirmed: bool,
    ) -> Result<u64, BridgeError> {
        let id = self
            .ide
            .toolchain_install(tool, version, repair, confirmed, remember)
            .map_err(BridgeError::Refused)?;
        self.report_managed_changes();
        Ok(id)
    }

    /// The installation in `folder`, as listed.
    pub fn toolchain_installed_key(&mut self, folder: &str) -> Result<Key, BridgeError> {
        self.ide
            .managed_toolchains()
            .installed
            .into_iter()
            .find(|(dir, _)| dir.display().to_string() == folder)
            .map(|(_, m)| m.key())
            .ok_or_else(|| BridgeError::Refused("not a managed installation".into()))
    }

    /// Remove an installation. `confirmed`: native host only.
    pub fn toolchain_remove(&mut self, folder: &str, confirmed: bool) -> Result<u64, BridgeError> {
        if !confirmed {
            return Err(BridgeError::Refused(
                "removal needs your confirmation".into(),
            ));
        }
        let key = self.toolchain_installed_key(folder)?;
        let id = self
            .ide
            .toolchain_remove(&key)
            .map_err(BridgeError::Refused)?;
        self.report_managed_changes();
        Ok(id)
    }

    pub fn toolchain_manage(&mut self, action: WireManagedAction) -> Result<(), BridgeError> {
        match action {
            WireManagedAction::Cancel { job } => self.ide.toolchain_cancel(job),
            WireManagedAction::ForgetSource { source } => self
                .ide
                .toolchain_forget_source(&source)
                .map_err(BridgeError::Refused)?,
        }
        self.report_managed_changes();
        Ok(())
    }

    pub(crate) fn report_managed_changes(&mut self) {
        let seen = self.ide.managed_version();
        if seen != self.managed_seen {
            self.managed_seen = seen;
            self.emit(Event::ManagedToolchainsChanged);
        }
    }
}
