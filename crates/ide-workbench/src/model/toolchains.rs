//! The development environment pages of the settings dialog (NF-023,
//! Phase 3 013A to 013E): discovered installations, overrides, Sorite's
//! managed installations and each project's requirements. A port of the
//! WebView's `toolchainsModel.ts`; the core decides everything and these
//! only shape what it reported.
//!
//! What the core reports is read again only when its version moves
//! (`toolchains_version` for discovery and requirements,
//! `managed_version` for installations and jobs): reading the managed
//! installations touches their folder, which is not for every frame.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_core::Ide;
use ide_core::project_env::{EnvSource, PreviewVariable};
use ide_core::project_requirements::RequirementsView;
pub use ide_core::project_setup::DevContainer;
pub use ide_core::project_setup::{NeedState as State, requirement_state};
use ide_core::project_setup::{SetupLanguage, SetupNeed, WorkspaceSetup};
use ide_core::toolchain_install::{CatalogueEntry, JobAction, JobView, ManagedView, PlanView};
use ide_core::toolchains::install::catalogue::Class;
use ide_core::toolchains::model::{Health, Installation};
use ide_core::toolchains::requirements::Resolution;

use super::run_configs::EnvRow;

/// Bound on the installations listed per page.
pub const MAX_ROWS: usize = 200;
/// Bound on the choices offered for one requirement.
pub const MAX_CHOICES: usize = 32;
/// Projects named beside a need.
const MAX_PLACES: usize = 3;

/// What a catalogued tool offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// Downloadable now (its source is enabled in settings).
    Install { version: String },
    /// Downloadable, but its source is off (`[toolchains] sources`).
    SourceOff { source: String },
    /// The vendor's installer is needed: open its page, then rediscover.
    Guided { url: String },
    /// Sorite only finds existing installations.
    DiscoverOnly,
}

pub fn offer_for(tool: &CatalogueEntry, enabled: &[String]) -> Offer {
    if tool.class == Class::Guided
        && let Some(url) = &tool.guide
    {
        return Offer::Guided { url: url.clone() };
    }
    let Some(newest) = tool.versions.first() else {
        return Offer::DiscoverOnly;
    };
    if tool.class != Class::Download {
        return Offer::DiscoverOnly;
    }
    let source = tool.source.clone().unwrap_or_default();
    if !enabled.contains(&source) {
        return Offer::SourceOff { source };
    }
    Offer::Install {
        version: newest.clone(),
    }
}

pub fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0) // not a size: bytes to megabytes
}

fn action_word(action: JobAction) -> &'static str {
    match action {
        JobAction::Install => "install",
        JobAction::Repair => "repair",
        JobAction::Remove => "remove",
    }
}

/// A job in words: "install node 22.1.0: downloading 12.0 MB of 63.9 MB".
pub fn job_text(job: &JobView) -> String {
    let what = format!(
        "{} {} {}",
        action_word(job.action),
        job.key.tool,
        job.key.version
    );
    match &job.result {
        Some(Ok(summary)) => format!("{what}: {summary}"),
        Some(Err(reason)) => format!("{what} failed: {reason}"),
        None => match job.stage {
            Some(stage)
                if stage == ide_core::toolchains::install::Stage::Downloading && job.total > 0 =>
            {
                format!("{what}: downloading {} of {}", mb(job.bytes), mb(job.total))
            }
            Some(stage) => format!("{what}: {}…", stage.label()),
            None => format!("{what}: starting…"),
        },
    }
}

/// One tool of the summary of what the folder needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedLine {
    pub state: State,
    /// "node ≥ 18.0.0 · toolchain".
    pub title: String,
    /// How it stands, and where it is needed when not everywhere.
    pub text: String,
    /// What Sorite can do about a missing tool, with the tool's id.
    pub offer: Option<(String, Offer)>,
}

/// The lines of `language` in the summary of the folder.
pub fn need_lines(
    language: &SetupLanguage,
    roots: &[PathBuf],
    managed: Option<&ManagedView>,
) -> Vec<NeedLine> {
    let line = |n: &SetupNeed| {
        let mut title = n.tool.clone();
        if !n.wanted.is_empty() {
            title = format!("{title} {}", n.wanted);
        }
        // The line starts with the tool: the sentence need not repeat it.
        let mut text = match n.text.strip_prefix(&format!("{title} was not found.")) {
            Some(rest) => format!("Not found.{rest}"),
            None => n.text.clone(),
        };
        for root in roots {
            let inside = root.join("").display().to_string();
            text = text.replace(&inside, "");
        }
        if n.count < language.projects {
            let named: Vec<String> = (n.projects.iter().take(MAX_PLACES))
                .map(|p| place(p, roots))
                .collect();
            let more = match n.count - named.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            text = format!("{text} Needed in {}{more}.", named.join(", "));
        }
        let offer = managed.filter(|_| n.state == State::Missing).and_then(|m| {
            let entry = m.catalogue.iter().find(|e| e.tool == n.tool)?;
            let offer = offer_for(entry, &m.enabled);
            (offer != Offer::DiscoverOnly).then(|| (n.tool.clone(), offer))
        });
        NeedLine {
            state: n.state,
            title: format!("{title} · {}", n.purpose.label()),
            text: text.trim().to_owned(),
            offer,
        }
    };
    language.needs.iter().map(line).collect()
}

/// A project folder as the person knows it: inside the open folder, or
/// that folder's name.
pub fn place(project: &Path, roots: &[PathBuf]) -> String {
    let inside = roots.iter().find_map(|r| project.strip_prefix(r).ok());
    match inside {
        Some(p) if p.as_os_str().is_empty() => "the top folder".to_owned(),
        Some(p) => p.display().to_string(),
        None => project.display().to_string(),
    }
}

/// "rustc 1.97.0 · rustup".
pub fn installation_text(i: &Installation) -> String {
    format!(
        "{} {} · {}",
        i.tool,
        i.version.as_deref().unwrap_or("unknown version"),
        i.origin.describe()
    )
}

/// Why an installation cannot be used as it is, if it cannot.
pub fn health_note(h: &Health) -> Option<String> {
    match h {
        Health::Ok => None,
        Health::Confined(why) => Some(format!("confined: {why}")),
        Health::Broken(why) => Some(format!("cannot run: {why}")),
        Health::WrongArchitecture { found, host } => Some(format!(
            "built for {} (this machine is {})",
            found
                .iter()
                .map(|a| a.label())
                .collect::<Vec<_>>()
                .join(", "),
            host.label()
        )),
        Health::Inaccessible(why) => Some(format!("cannot be read: {why}")),
    }
}

/// What an installation lacks that its tool can have, and the advice for
/// each: one line, and the longer text behind it.
pub fn components_note(i: &Installation) -> Option<(String, String)> {
    let missing: Vec<_> = i.components.iter().filter(|c| !c.present).collect();
    if missing.is_empty() {
        return None;
    }
    let names: Vec<&str> = missing.iter().map(|c| c.name.as_str()).collect();
    let advice: Vec<String> = missing
        .iter()
        .map(|c| ide_core::toolchains::components::missing_text(c))
        .collect();
    Some((
        format!("not installed with it: {}", names.join(", ")),
        advice.join("\n"),
    ))
}

/// Installations grouped by ecosystem (sorted), bounded by [`MAX_ROWS`].
pub fn by_ecosystem(installations: &[Installation]) -> Vec<(String, Vec<&Installation>)> {
    let mut groups: std::collections::BTreeMap<&str, Vec<&Installation>> = Default::default();
    for i in installations.iter().take(MAX_ROWS) {
        groups.entry(i.ecosystem.as_str()).or_default().push(i);
    }
    groups
        .into_iter()
        .map(|(e, list)| (e.to_owned(), list))
        .collect()
}

/// One requirement's choice: "Automatic" (empty value) and every usable
/// installation of its tool, bounded.
pub fn choices(r: &Resolution, installations: &[Installation]) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), "Automatic".to_owned())];
    out.extend(
        installations
            .iter()
            .filter(|i| i.tool == r.requirement.tool && i.health.usable())
            .take(MAX_CHOICES)
            .map(|i| {
                let path = i.executable.display().to_string();
                let label = format!("{} · {path}", installation_text(i));
                (path, label)
            }),
    );
    out
}

/// A download waiting for the person's confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    pub tool: String,
    pub version: String,
    pub plan: PlanView,
    pub remember: bool,
    /// Replace the installation that is there.
    pub repair: bool,
}

impl Confirm {
    /// The plan in words, for the confirmation.
    pub fn lines(&self) -> Vec<String> {
        let p = &self.plan.plan;
        let first = match self.repair {
            true => format!(
                "Check {} {} and install it again. Its download ({}) is used again if it was kept.",
                p.key.tool,
                p.key.version,
                mb(p.size)
            ),
            false => format!("Download {} {} ({})", p.key.tool, p.key.version, mb(p.size)),
        };
        vec![
            first,
            format!("From {} ({})", p.source.name, p.source.host),
            format!("Licence: {}", p.licence),
            format!("Checked with: {}", p.verification),
            format!("Into {}", p.destination.display()),
        ]
    }
}

/// The variables of one project while the person edits them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvEdit {
    pub project: String,
    pub rows: Vec<EnvRow>,
    /// The names of its secrets that have a value on this computer.
    pub stored: Vec<String>,
    pub error: Option<String>,
}

/// A variable of a project's environment, in one line.
pub fn variable_text(v: &PreviewVariable) -> String {
    let source = match v.source {
        EnvSource::Tools => "from its tools",
        EnvSource::Project => "set for this project",
    };
    let missing = if v.missing {
        "; its secret is not stored on this computer, so nothing of the project starts"
    } else {
        ""
    };
    format!("{} = {} ({source}{missing})", v.name, v.shown)
}

/// What the pages show, read again when the core's versions move.
#[derive(Debug, Clone, Default)]
pub struct Toolchains {
    version: Option<u64>,
    managed_version: Option<u64>,
    pub managed: Option<ManagedView>,
    pub requirements: RequirementsView,
    /// What the open folder needs, and its folders.
    pub setup: WorkspaceSetup,
    pub roots: Vec<PathBuf>,
    /// What each listed project's tasks get, by project id.
    pub environments: BTreeMap<String, Vec<PreviewVariable>>,
    /// The project whose variables are being edited.
    pub env_edit: Option<EnvEdit>,
    pub confirm: Option<Confirm>,
    /// A managed installation waiting for the person to confirm its
    /// removal (the WebView host's "Remove Tool" confirmation).
    pub removing: Option<PathBuf>,
    /// The tool chosen for a new override.
    pub override_tool: String,
    pub error: Option<String>,
    /// How many times each part was read (a hidden page reads nothing).
    pub reads: u64,
}

impl Toolchains {
    /// Read what changed since the last call (call while a page shows).
    pub fn refresh(&mut self, ide: &mut Ide) {
        let v = ide.toolchains_version();
        if self.version != Some(v) {
            self.version = Some(v);
            self.requirements = ide.project_toolchains();
            let roots: Vec<PathBuf> = ide.roots().iter().map(|r| r.root().to_path_buf()).collect();
            let setup = ide.workspace_setup();
            // While files are read or tools looked for, what was listed
            // stays: lines that come and go would move the controls below
            // them away from the pointer.
            if !setup.reading || self.roots != roots {
                self.setup = setup;
                self.roots = roots;
            }
            self.environments = (self.requirements.projects.iter())
                .map(|p| {
                    let shown = ide.project_environment_preview(&p.project);
                    (p.project.clone(), shown)
                })
                .collect();
            self.reads += 1;
        }
        let m = ide.managed_version();
        if self.managed_version != Some(m) {
            self.managed_version = Some(m);
            self.managed = Some(ide.managed_toolchains());
            self.reads += 1;
        }
    }

    /// Ask for a download: shows the plan for confirmation, unless the
    /// source was remembered (then it starts).
    pub fn install(&mut self, ide: &mut Ide, tool: &str, version: &str) {
        self.ask(ide, tool, version, false);
    }

    /// Ask to check an installation and install it again, as
    /// [`Self::install`] asks.
    pub fn repair(&mut self, ide: &mut Ide, dir: &Path) {
        let managed = self.managed.as_ref();
        let found = managed.and_then(|m| m.installed.iter().find(|(d, _)| d == dir));
        if let Some((tool, version)) = found.map(|(_, m)| (m.tool.clone(), m.version.clone())) {
            self.ask(ide, &tool, &version, true);
        }
    }

    /// Delete the downloads kept for repairs.
    pub fn clear_downloads(&mut self, ide: &mut Ide) {
        self.error = ide.toolchain_clear_downloads().err();
    }

    fn ask(&mut self, ide: &mut Ide, tool: &str, version: &str, repair: bool) {
        self.error = None;
        match ide.toolchain_plan(tool, Some(version)) {
            Ok(plan) if plan.remembered => self.start(ide, tool, version, repair, false, false),
            Ok(plan) => {
                self.confirm = Some(Confirm {
                    tool: tool.to_owned(),
                    version: version.to_owned(),
                    plan,
                    remember: false,
                    repair,
                })
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The person accepted the plan.
    pub fn confirmed(&mut self, ide: &mut Ide) {
        if let Some(c) = self.confirm.take() {
            self.start(ide, &c.tool, &c.version, c.repair, true, c.remember);
        }
    }

    fn start(
        &mut self,
        ide: &mut Ide,
        tool: &str,
        version: &str,
        repair: bool,
        confirmed: bool,
        remember: bool,
    ) {
        if let Err(e) = ide.toolchain_install(tool, Some(version), repair, confirmed, remember) {
            self.error = Some(e);
        }
        self.managed_version = None;
    }

    /// Ask before deleting a managed installation; nothing is removed
    /// until [`Toolchains::confirm_remove`].
    pub fn ask_remove(&mut self, dir: &Path) {
        self.error = None;
        self.removing = Some(dir.to_owned());
    }

    /// The person confirmed: remove what was asked about.
    pub fn confirm_remove(&mut self, ide: &mut Ide) {
        if let Some(dir) = self.removing.take() {
            self.remove(ide, &dir);
        }
    }

    /// Set an override to an executable the person chose.
    pub fn set_override(&mut self, ide: &mut Ide, tool: &str, path: &Path) {
        self.error = ide.set_tool_override(tool, Some(path)).err();
        self.version = None;
    }

    fn remove(&mut self, ide: &mut Ide, dir: &Path) {
        self.error = None;
        let key = self.managed.as_ref().and_then(|m| {
            m.installed.iter().find(|(d, _)| d == dir).map(|(_, man)| {
                ide_core::toolchains::install::store::Key {
                    tool: man.tool.clone(),
                    version: man.version.clone(),
                    arch: man.arch,
                    libc: man.libc.clone(),
                }
            })
        });
        match key {
            Some(key) => {
                if let Err(e) = ide.toolchain_remove(&key) {
                    self.error = Some(e);
                }
            }
            None => self.error = Some("not installed by Sorite".into()),
        }
        self.managed_version = None;
    }

    /// Choose `executable` (or automatic) for a project's tool.
    pub fn select(&mut self, ide: &mut Ide, project: &str, tool: &str, executable: &str) {
        self.error = None;
        let path = (!executable.is_empty()).then(|| PathBuf::from(executable));
        if let Err(e) = ide.select_project_tool(project, tool, path.as_deref()) {
            self.error = Some(e);
        }
        self.version = None;
    }

    /// Start editing the variables of `project`.
    pub fn edit_env(&mut self, ide: &Ide, project: &str) {
        let rows: Vec<EnvRow> = (ide.project_environment(project).iter())
            .map(EnvRow::of)
            .collect();
        let known = ide.run_secret_names();
        self.env_edit = Some(EnvEdit {
            project: project.to_owned(),
            stored: (rows.iter())
                .filter(|r| r.secret && known.contains(&r.secret_name))
                .map(|r| r.secret_name.clone())
                .collect(),
            rows,
            error: None,
        });
    }

    /// Keep the edited variables: new secret values first, then the list.
    /// Secrets of variables that are gone are forgotten.
    pub fn save_env(&mut self, ide: &mut Ide) {
        let Some(mut edit) = self.env_edit.take() else {
            return;
        };
        match Self::store_env(ide, &mut edit) {
            Ok(()) => self.version = None,
            Err(why) => {
                edit.error = Some(why);
                self.env_edit = Some(edit);
            }
        }
    }

    fn store_env(ide: &mut Ide, edit: &mut EnvEdit) -> Result<(), String> {
        let project = edit.project.clone();
        let stored = ide.run_secret_names();
        for row in edit.rows.iter_mut().filter(|r| r.secret) {
            let name = row.name.trim().to_owned();
            if row.secret_name.is_empty() && !name.is_empty() {
                row.secret_name = ide.project_secret_name(&project, &name);
            }
            if row.value.is_empty() && !name.is_empty() && !stored.contains(&row.secret_name) {
                return Err(format!("{name} needs a value"));
            }
        }
        let env: Vec<_> = edit.rows.iter().filter_map(EnvRow::entry).collect();
        let before: Vec<EnvRow> = (ide.project_environment(&project).iter())
            .map(EnvRow::of)
            .collect();
        ide.check_project_environment(&env)?;
        for row in edit.rows.iter().filter(|r| r.secret && !r.value.is_empty()) {
            ide.set_run_secret(&row.secret_name, Some(row.value.clone()))?;
        }
        ide.set_project_environment(&project, env)?;
        for old in before.iter().filter(|r| r.secret) {
            // Only what was stored for this project; a secret the person
            // shares with a run configuration stays.
            if old.secret_name == ide.project_secret_name(&project, &old.name)
                && !edit
                    .rows
                    .iter()
                    .any(|r| r.secret && r.secret_name == old.secret_name)
            {
                ide.set_run_secret(&old.secret_name, None)?;
            }
        }
        Ok(())
    }

    pub fn clear_override(&mut self, ide: &mut Ide, tool: &str) {
        self.error = None;
        if let Err(e) = ide.set_tool_override(tool, None) {
            self.error = Some(e);
        }
        self.version = None;
    }

    /// Discover again.
    pub fn rediscover(&mut self, ide: &mut Ide) {
        ide.toolchains_rediscover();
        self.version = None;
    }
}

/// "212.4 MB of downloads are kept"; nothing when none are.
pub fn downloads_text(m: &ManagedView) -> Option<String> {
    (m.downloads > 0).then(|| {
        format!(
            "{} of downloads are kept, to repair tools without the network.",
            mb(m.downloads)
        )
    })
}

/// What the removal confirmation says (the WebView host's wording).
pub fn remove_text(dir: &Path) -> String {
    format!(
        "Sorite will delete the tool installed in {}.",
        dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::toolchains::requirements::{
        Constraint, Outcome, Requirement, RequirementSource, Role,
    };

    fn entry(class: Class, source: Option<&str>, guide: Option<&str>) -> CatalogueEntry {
        CatalogueEntry {
            tool: "node".into(),
            ecosystem: "node".into(),
            class,
            versions: vec!["22.1.0".into(), "20.0.0".into()],
            licence: "MIT".into(),
            source: source.map(str::to_owned),
            guide: guide.map(str::to_owned),
        }
    }

    #[test]
    fn offers_installs_only_from_enabled_sources() {
        let e = entry(Class::Download, Some("nodejs"), None);
        assert_eq!(
            offer_for(&e, &["nodejs".into()]),
            Offer::Install {
                version: "22.1.0".into()
            }
        );
        assert_eq!(
            offer_for(&e, &[]),
            Offer::SourceOff {
                source: "nodejs".into()
            }
        );
    }

    #[test]
    fn guides_to_vendor_installers_and_never_offers_discover_only_tools() {
        let g = entry(Class::Guided, None, Some("https://example.org/get"));
        assert_eq!(
            offer_for(&g, &[]),
            Offer::Guided {
                url: "https://example.org/get".into()
            }
        );
        assert_eq!(
            offer_for(&entry(Class::DiscoverOnly, None, None), &["x".into()]),
            Offer::DiscoverOnly
        );
        let mut none = entry(Class::Download, Some("nodejs"), None);
        none.versions.clear();
        assert_eq!(offer_for(&none, &["nodejs".into()]), Offer::DiscoverOnly);
    }

    fn key() -> ide_core::toolchains::install::store::Key {
        ide_core::toolchains::install::store::Key {
            tool: "node".into(),
            version: "22.1.0".into(),
            arch: ide_core::toolchains::model::Arch::X86_64,
            libc: None,
        }
    }

    #[test]
    fn describes_jobs_in_words() {
        let mut job = JobView {
            id: 1,
            action: JobAction::Install,
            key: key(),
            stage: Some(ide_core::toolchains::install::Stage::Downloading),
            bytes: 12_000_000,
            total: 63_900_000,
            result: None,
        };
        assert_eq!(
            job_text(&job),
            "install node 22.1.0: downloading 12.0 MB of 63.9 MB"
        );
        job.result = Some(Err("checksum mismatch".into()));
        assert_eq!(
            job_text(&job),
            "install node 22.1.0 failed: checksum mismatch"
        );
        job.result = Some(Ok("installed".into()));
        assert_eq!(job_text(&job), "install node 22.1.0: installed");
        job.result = None;
        job.stage = None;
        assert_eq!(job_text(&job), "install node 22.1.0: starting…");
    }

    fn resolution(outcome: Outcome, problems: &[&str]) -> Resolution {
        Resolution {
            requirement: Requirement {
                tool: "node".into(),
                role: Role::Project,
                constraint: Constraint::Any,
                source: RequirementSource {
                    file: None,
                    line: None,
                    text: String::new(),
                },
                architecture: None,
                components: Vec::new(),
            },
            outcome,
            explanation: "because".into(),
            nearest: Vec::new(),
            problems: problems.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    #[test]
    fn states_each_requirement_with_the_shared_text() {
        let (state, text) = requirement_state(&resolution(Outcome::None, &[]));
        assert_eq!(state, State::Missing);
        assert!(text.starts_with("node ") && text.contains("was not found. because"));
        let (state, text) = requirement_state(&resolution(Outcome::Ambiguous(vec![]), &[]));
        assert_eq!(state, State::Ambiguous);
        assert!(text.contains("choose one"));
    }

    #[test]
    fn a_need_says_where_it_is_needed_and_what_can_be_done() {
        let need = |state, projects: &[&str]| SetupNeed {
            purpose: ide_core::project_setup::Purpose::Toolchain,
            tool: "node".into(),
            wanted: "≥ 22".into(),
            state,
            text: "Not here.".into(),
            projects: projects.iter().map(PathBuf::from).collect(),
            count: projects.len(),
        };
        let mut language = SetupLanguage {
            language: "javascript".into(),
            name: "JavaScript".into(),
            projects: 5,
            needs: vec![need(State::Missing, &["/ws", "/ws/a", "/ws/b", "/ws/c"])],
        };
        let managed = ManagedView {
            root: PathBuf::new(),
            installed: Vec::new(),
            jobs: Vec::new(),
            consent: Vec::new(),
            enabled: vec!["nodejs".into()],
            catalogue: vec![entry(Class::Download, Some("nodejs"), None)],
            downloads: 0,
            kept: Vec::new(),
        };
        assert_eq!(downloads_text(&managed), None);
        let roots = [PathBuf::from("/ws")];
        let line = &need_lines(&language, &roots, Some(&managed))[0];
        assert_eq!(line.title, "node ≥ 22 · toolchain");
        assert!(
            line.text
                .starts_with("Not here. Needed in the top folder, ")
        );
        assert!(line.text.ends_with(" and 1 more."), "{}", line.text);
        assert!(matches!(&line.offer, Some((t, Offer::Install { .. })) if t == "node"));
        // A tool that is there is not offered, and one every project
        // needs names none.
        language.projects = 4;
        language.needs = vec![need(State::Ready, &["/ws", "/ws/a", "/ws/b", "/ws/c"])];
        let line = &need_lines(&language, &roots, Some(&managed))[0];
        assert_eq!((line.text.as_str(), &line.offer), ("Not here.", &None));
    }

    #[test]
    fn removing_a_managed_tool_waits_for_the_persons_answer() {
        let dir = std::env::temp_dir().join(format!("nf-tc-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("config")),
        ));
        let mut t = Toolchains::default();
        let target = dir.join("managed/node-22");
        t.ask_remove(&target);
        assert_eq!(t.removing.as_deref(), Some(target.as_path()));
        assert_eq!(
            remove_text(&target),
            format!(
                "Sorite will delete the tool installed in {}.",
                target.display()
            )
        );
        // Cancelled: nothing asked of the core.
        t.removing = None;
        assert!(t.error.is_none());
        // Confirmed: the core is asked, and refuses what it did not install.
        t.ask_remove(&target);
        t.confirm_remove(&mut ide);
        assert!(t.removing.is_none());
        assert_eq!(t.error.as_deref(), Some("not installed by Sorite"));
        // An override names a tool Sorite knows and an existing file.
        t.set_override(&mut ide, "no-such-tool", &target);
        assert!(
            t.error
                .as_deref()
                .unwrap()
                .contains("not a tool Sorite knows")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
