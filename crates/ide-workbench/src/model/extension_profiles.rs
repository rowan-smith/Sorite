//! The Profiles page of the Extensions tool window (P4-035, ADR 0114): the
//! extensions that suit the open workspace with why, every profile, and
//! the person's own profile files. The core matches and explains; this
//! module keeps what is ticked and turns the core's answers into rows.
//! Nothing is turned on until the person presses the button.

use std::collections::BTreeSet;
use std::path::Path;

use ide_core::Ide;
use ide_core::extension_scopes::EnablementScope;
use ide_core::extension_suggestions::{
    Availability, Hidden, MatchSource, MatchedProfile, PlannedChange, SuggestedExtension,
};
use ide_core::extensions::profiles::{ExtensionProfile, Level, ProfileKind, ProfileOrigin};

use super::extension_packages::PackagePrompt;

/// The page's crumb.
pub const TITLE: &str = "Profiles";

/// One extension on the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    /// Its state and how much the profiles want it (`Off · Recommended`).
    pub summary: String,
    /// Why, one line each.
    pub reasons: Vec<String>,
    /// What turning it on would ask for, need or run into.
    pub notes: Vec<String>,
    /// It can be ticked: off, with nothing in the way.
    pub can_turn_on: bool,
    /// It waits for the person to allow what it asks for.
    pub awaiting: bool,
}

/// A profile and its extensions as they stand here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRows {
    pub id: String,
    pub name: String,
    pub purpose: String,
    /// `2 of 3 on`, with where it comes from when that is not Sorite.
    pub summary: String,
    pub rows: Vec<Row>,
}

/// What the page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfilesView {
    /// A folder is open.
    pub has_workspace: bool,
    pub reading: bool,
    pub ready: bool,
    /// What the person can act on.
    pub suggested: Vec<Row>,
    /// Named by a fitting profile and on, not installed, or optional.
    pub others: Vec<Row>,
    /// Suggestions the person put away here.
    pub put_away: Vec<Row>,
    /// Suggestions the repository asks not to make.
    pub excluded: Vec<String>,
    /// `Java: plugin (io.papermc.paper:paper-api 1.21)`.
    pub found: Vec<String>,
    /// What could not be read, and files that were not used.
    pub gaps: Vec<String>,
    /// Every profile, by kind.
    pub groups: Vec<(&'static str, Vec<ProfileRows>)>,
}

/// The page's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilesPage {
    pub view: ProfilesView,
    /// Ticked extension ids.
    pub chosen: BTreeSet<String>,
    /// Where the choice is kept.
    pub scope: EnablementScope,
    /// What the last press did, and whether something was refused.
    pub message: Option<(String, bool)>,
    /// A profile file the person picked, waiting for their answer.
    pub import: Option<(Vec<ExtensionProfile>, PackagePrompt)>,
}

impl Default for ProfilesPage {
    fn default() -> Self {
        Self {
            view: ProfilesView::default(),
            chosen: BTreeSet::new(),
            scope: EnablementScope::Workspace,
            message: None,
            import: None,
        }
    }
}

/// The line over the extension list when something suits the workspace.
pub fn banner(ide: &Ide) -> Option<String> {
    let suggestions = ide.extension_suggestions();
    let names: Vec<&str> = suggestions
        .open()
        .filter(|e| !e.weak)
        .map(|e| e.name.as_str())
        .collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!("{one} suits this workspace and is not on.")),
        many => Some(format!(
            "{} extensions suit this workspace and are not on.",
            many.len()
        )),
    }
}

fn state(availability: &Availability, level: Level) -> String {
    format!("{} \u{00b7} {}", availability.label(), level.label())
}

fn notes(plan: &PlannedChange) -> Vec<String> {
    let mut notes = Vec::new();
    if let Availability::Unavailable(reason) = &plan.availability {
        notes.push(reason.clone());
    }
    if plan.availability == Availability::NotInstalled {
        notes.push("Not installed. Sorite does not download extensions.".into());
    }
    if matches!(
        plan.availability,
        Availability::Off | Availability::AwaitingPermission
    ) {
        if !plan.permissions.is_empty() {
            notes.push(format!("Asks for: {}", plan.permissions.join(", ")));
        }
        if !plan.needs.is_empty() {
            notes.push(format!(
                "Needs {}, which is not on. Turn that on first.",
                plan.needs.join(", ")
            ));
        }
        if !plan.conflicts.is_empty() {
            notes.push(format!(
                "Cannot run beside {}, which is on.",
                plan.conflicts.join(", ")
            ));
        }
    }
    notes
}

fn row(level: Level, reasons: Vec<String>, plan: PlannedChange) -> Row {
    Row {
        summary: state(&plan.availability, level),
        reasons,
        notes: notes(&plan),
        can_turn_on: plan.can_turn_on(),
        awaiting: plan.availability == Availability::AwaitingPermission,
        id: plan.id,
        name: plan.name,
    }
}

fn suggested_row(ide: &Ide, e: &SuggestedExtension) -> Row {
    let reasons = e
        .reasons
        .iter()
        .map(|(source, reason)| {
            if reason.is_empty() {
                source.clone()
            } else {
                format!("{source}: {reason}")
            }
        })
        .collect();
    let mut row = row(e.level, reasons, ide.plan_extension(&e.id));
    if e.weak {
        row.notes.push(
            "Only file names say so. Sorite reads the project itself once its language \
             extension is on."
                .into(),
        );
    }
    row
}

fn found_line(p: &MatchedProfile) -> String {
    match p.source {
        MatchSource::Repository => format!("{}: named by this repository", p.name),
        MatchSource::ApplicationProfile => format!("{}: suggested everywhere", p.name),
        MatchSource::Detected => {
            let projects: Vec<String> = p
                .projects
                .iter()
                .map(|e| format!("{} ({})", e.project, e.evidence.join(", ")))
                .collect();
            format!("{}: {}", p.name, projects.join("; "))
        }
    }
}

fn origin(origin: &ProfileOrigin) -> Option<String> {
    match origin {
        ProfileOrigin::Bundled => None,
        ProfileOrigin::User(file) => Some(format!("from your file {file}")),
    }
}

fn view(ide: &Ide) -> ProfilesView {
    let now = ide.extension_suggestions();
    let mut view = ProfilesView {
        has_workspace: ide.workspace().is_some(),
        reading: now.reading,
        ready: now.ready,
        ..ProfilesView::default()
    };
    for e in &now.extensions {
        match e.hidden {
            Some(Hidden::Repository) => view.excluded.push(e.name.clone()),
            Some(Hidden::Dismissed | Hidden::Never) => view.put_away.push(suggested_row(ide, e)),
            None if e.is_suggestion() => view.suggested.push(suggested_row(ide, e)),
            None => view.others.push(suggested_row(ide, e)),
        }
    }
    view.found = now.profiles.iter().map(found_line).collect();
    view.gaps = now
        .unknown
        .iter()
        .map(|(name, why)| format!("{name} could not be decided: {why}"))
        .chain(now.problems.iter().cloned())
        .collect();
    let profiles = ide.extension_profiles();
    for kind in ProfileKind::ALL {
        let rows: Vec<ProfileRows> = profiles
            .iter()
            .filter(|(p, _)| p.kind == kind)
            .map(|(p, from)| {
                let plan = ide.extension_profile_plan(&p.id).unwrap_or_default();
                let on = plan
                    .iter()
                    .filter(|(_, c)| c.availability == Availability::On)
                    .count();
                let mut summary = format!("{on} of {} on", plan.len());
                if let Some(from) = origin(from) {
                    summary.push_str(", ");
                    summary.push_str(&from);
                }
                ProfileRows {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    purpose: p.purpose.clone(),
                    summary,
                    rows: plan
                        .into_iter()
                        .map(|(entry, change)| {
                            let reasons = entry
                                .reasons
                                .into_iter()
                                .map(|(_, reason)| reason)
                                .filter(|r| !r.is_empty())
                                .collect();
                            row(entry.level, reasons, change)
                        })
                        .collect(),
                }
            })
            .collect();
        if !rows.is_empty() {
            view.groups.push((kind.label(), rows));
        }
    }
    view
}

impl ProfilesPage {
    /// Read the page again. A tick on what can no longer be turned on goes.
    pub fn refresh(&mut self, ide: &Ide) {
        self.view = view(ide);
        if !self.view.has_workspace {
            self.scope = EnablementScope::Global;
        }
        self.chosen
            .retain(|id| ide.plan_extension(id).can_turn_on());
    }

    pub fn choose(&mut self, id: &str, on: bool) {
        if on {
            self.chosen.insert(id.to_owned());
        } else {
            self.chosen.remove(id);
        }
    }

    /// The button's text.
    pub fn confirm_label(&self) -> String {
        match self.chosen.len() {
            0 => "Turn On Selected".into(),
            n => format!("Turn On Selected ({n})"),
        }
    }

    /// Turn on what is ticked, in the scope shown. What is refused is said
    /// and stays ticked. Returns the first that now waits for permission.
    pub fn turn_on(&mut self, ide: &mut Ide) -> Option<String> {
        let ids: Vec<String> = self.chosen.iter().cloned().collect();
        if ids.is_empty() {
            return None;
        }
        let name = |ide: &Ide, id: &str| ide.plan_extension(id).name;
        let mut on = Vec::new();
        let mut refused = Vec::new();
        for (id, result) in ide.turn_on_extensions(&ids, self.scope) {
            match result {
                Ok(()) => {
                    self.chosen.remove(&id);
                    on.push(name(ide, &id));
                }
                Err(why) => refused.push(format!("{} {why}", name(ide, &id))),
            }
        }
        let place = match self.scope {
            EnablementScope::Workspace => "in this workspace",
            _ => "in all workspaces",
        };
        let mut text = Vec::new();
        if !on.is_empty() {
            text.push(format!("Turned on {place}: {}.", on.join(", ")));
        }
        if !refused.is_empty() {
            text.push(format!("Not turned on: {}.", refused.join("; ")));
        }
        self.message = Some((text.join(" "), !refused.is_empty()));
        ids.into_iter()
            .find(|id| ide.plan_extension(id).availability == Availability::AwaitingPermission)
    }

    /// Put a suggestion away, for good here or until something new names it.
    pub fn put_away(&mut self, ide: &mut Ide, id: &str, for_good: bool) {
        let result = if for_good {
            ide.never_suggest_extension(id)
        } else {
            ide.dismiss_extension_suggestion(id)
        };
        self.chosen.remove(id);
        self.message = result.err().map(|e| (e, true));
    }

    pub fn show_again(&mut self, ide: &mut Ide) {
        self.message = ide.reset_extension_suggestions().err().map(|e| (e, true));
    }

    /// Check a profile file the person picked and ask before keeping it.
    pub fn check_import(&mut self, ide: &Ide, file: &Path) {
        match ide.check_profile_file(file) {
            Ok(profiles) => {
                let prompt = import_prompt(ide, &profiles);
                self.import = Some((profiles, prompt));
                self.message = None;
            }
            Err(err) => {
                self.message = Some((format!("{} was not added: {err}", name_of(file)), true))
            }
        }
    }

    pub fn answer_import(&mut self, ide: &mut Ide, confirm: bool) {
        let Some((profiles, _)) = self.import.take() else {
            return;
        };
        if !confirm {
            return;
        }
        self.message = Some(match ide.import_extension_profiles(&profiles) {
            Ok(_) => (
                format!("Added {}. Nothing was turned on.", names(&profiles)),
                false,
            ),
            Err(err) => (err, true),
        });
    }

    /// Write what the person turned on as a profile file.
    pub fn export(&mut self, ide: &Ide, file: &Path) {
        let name = file.file_stem().map_or_else(
            || "My Extensions".into(),
            |n| n.to_string_lossy().into_owned(),
        );
        self.message = Some(match ide.export_extension_profile(file, &name) {
            Ok(n) => (
                format!(
                    "Wrote {n} extension {} to {}. It holds no settings and no permissions.",
                    if n == 1 { "name" } else { "names" },
                    name_of(file)
                ),
                false,
            ),
            Err(err) => (err, true),
        });
    }
}

fn name_of(file: &Path) -> String {
    file.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn names(profiles: &[ExtensionProfile]) -> String {
    profiles
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn import_prompt(ide: &Ide, profiles: &[ExtensionProfile]) -> PackagePrompt {
    let sections = profiles
        .iter()
        .map(|p| {
            let lines = p
                .baseline
                .iter()
                .chain(&p.recommended)
                .chain(&p.optional)
                .map(|c| {
                    let plan = ide.plan_extension(&c.id);
                    let state = plan.availability.label();
                    if c.reason.is_empty() {
                        format!("{} ({state})", plan.name)
                    } else {
                        format!("{} ({state}): {}", plan.name, c.reason)
                    }
                })
                .chain(p.includes.iter().map(|i| format!("Everything in {i}")))
                .collect();
            (p.name.clone(), lines)
        })
        .collect();
    PackagePrompt {
        title: format!("Add {}?", names(profiles)),
        intro: "The file names these extensions.".into(),
        sections,
        notes: vec![
            "Adding it turns nothing on and downloads nothing. You choose what to turn on \
             afterwards."
                .into(),
        ],
        refused: None,
        confirm: "Add",
    }
}
