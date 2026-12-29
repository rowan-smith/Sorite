//! What installing or removing an extension package asks and reports
//! (P4-035, ADR 0113). The core checks packages and changes files; this
//! turns its state into the text a native prompt shows.

use ide_core::Ide;
use ide_core::extension_disable::{DisableChoice, DisablePlan};
use ide_core::extension_packages::{PackageReview, PackageState};

/// Names listed for one kind before "and N more".
const MAX_NAMES: usize = 12;

/// The prompt before installing or removing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackagePrompt {
    pub title: String,
    pub intro: String,
    /// Headed groups of lines; empty groups are left out.
    pub sections: Vec<(String, Vec<String>)>,
    /// Said last, quietly.
    pub notes: Vec<String>,
    /// Why it cannot go on: no confirming button is shown.
    pub refused: Option<String>,
    /// The confirming button.
    pub confirm: &'static str,
}

fn some(names: &[String]) -> String {
    let mut text = names
        .iter()
        .take(MAX_NAMES)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > MAX_NAMES {
        text.push_str(&format!(" and {} more", names.len() - MAX_NAMES));
    }
    text
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else {
        format!("{} KiB", bytes.div_ceil(1024))
    }
}

/// What stopping the installed extension means, from its disable plan.
fn stops(plan: &DisablePlan, dependents: &str, sections: &mut Vec<(String, Vec<String>)>) {
    if !plan.dependents.is_empty() {
        sections.push((dependents.into(), plan.dependents.clone()));
    }
    if !plan.operations.is_empty() {
        sections.push((
            "Running work that stops".into(),
            plan.operations
                .iter()
                .map(|o| format!("{}: {}", capitalised(o.kind.label()), o.title))
                .collect(),
        ));
    }
}

/// The prompt for the package being reviewed, if one is.
pub fn install_prompt(ide: &Ide) -> Option<PackagePrompt> {
    let PackageState::Review(review) = ide.extension_package() else {
        return None;
    };
    Some(install_text(review, ide.extension_package_plan().as_ref()))
}

fn install_text(review: &PackageReview, plan: Option<&DisablePlan>) -> PackagePrompt {
    let mut sections = Vec::new();
    if !review.contributions.is_empty() {
        sections.push((
            "Adds".into(),
            review
                .contributions
                .iter()
                .map(|(kind, names)| format!("{}: {}", capitalised(kind), some(names)))
                .collect(),
        ));
    }
    if !review.permissions.is_empty() {
        sections.push((
            "Will ask for, in each workspace".into(),
            review
                .permissions
                .iter()
                .map(|p| format!("{} (reason given: {})", p.permission, p.reason))
                .collect(),
        ));
    }
    if !review.programs.is_empty() {
        sections.push((
            "Programs on this computer it would start".into(),
            review.programs.clone(),
        ));
    }
    if review.has_code {
        sections.push((
            "Code of its own".into(),
            vec![super::extensions::HAS_CODE.to_owned()],
        ));
    }
    if !review.missing.is_empty() {
        sections.push(("Needs, but not enabled here".into(), review.missing.clone()));
    }
    if let Some(plan) = plan {
        stops(
            plan,
            "Extensions that need it restart with it",
            &mut sections,
        );
    }
    if !review.notes.is_empty() {
        sections.push(("Problems in its manifest".into(), review.notes.clone()));
    }
    let publisher = if review.publisher.is_empty() {
        "names no publisher".to_owned()
    } else {
        format!("says it is from {}", review.publisher)
    };
    let mut intro = format!(
        "{} {} {publisher}. {} files, {}.",
        review.id,
        review.version,
        review.files,
        size(review.bytes)
    );
    if let Some(license) = &review.license {
        intro.push_str(&format!(" Licence {license}."));
    }
    let mut notes = Vec::new();
    let mut confirm = "Install";
    if let Some(replaced) = &review.replaces {
        confirm = if replaced.same {
            "Install Again"
        } else {
            "Replace"
        };
        notes.push(if replaced.same {
            "This package is installed already. Its permissions are kept.".into()
        } else {
            format!(
                "Replaces version {}{}. Permissions you gave that one do not carry over.",
                replaced.version,
                if replaced.downgrade {
                    ", which is newer"
                } else {
                    ""
                }
            )
        });
    }
    if review.stays_off {
        notes.push("It stays off after installing, because you turned it off.".into());
    }
    notes.push(
        "The package is complete and undamaged. It is not signed, so Sorite cannot tell who \
         made it."
            .into(),
    );
    PackagePrompt {
        title: if review.refused.is_some() {
            format!("{} Cannot Be Installed", review.name)
        } else {
            format!("Install {}?", review.name)
        },
        intro,
        sections,
        notes,
        refused: review.refused.clone(),
        confirm,
    }
}

/// The prompt before removing `id`, or why it cannot be removed.
pub fn remove_prompt(ide: &Ide, id: &str) -> Result<PackagePrompt, String> {
    let plan = ide.extension_removal_plan(id)?;
    let name = ide
        .extensions()
        .get(id)
        .and_then(|r| r.manifest.as_ref())
        .map_or_else(|| id.to_owned(), |m| m.name.clone());
    let mut sections = Vec::new();
    stops(&plan, "Extensions that need it stop working", &mut sections);
    if !plan.unsaved.is_empty() {
        sections.push((
            "Unsaved files stay open as plain text".into(),
            plan.unsaved
                .iter()
                .map(|p| {
                    p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                })
                .collect(),
        ));
    }
    Ok(PackagePrompt {
        title: format!("Remove {name}?"),
        intro: "Its files and permissions are removed. Your settings for it are kept.".into(),
        sections,
        notes: vec![
            "Files that did not come from a package, or that you changed, are moved to the \
             removed-extensions folder in Sorite's configuration, not deleted."
                .into(),
        ],
        refused: None,
        confirm: "Remove",
    })
}

/// The person confirmed what a prompt showed.
pub const CONFIRMED: DisableChoice = DisableChoice {
    disable_dependents: true,
    stop_operations: true,
};

/// The line the Extensions view shows while or after a change; whether it
/// is a problem, and whether it can be dismissed.
pub fn progress(ide: &Ide) -> Option<(String, bool, bool)> {
    match ide.extension_package() {
        PackageState::Idle | PackageState::Review(_) => None,
        PackageState::Checking(path) => Some((
            format!(
                "Checking {}…",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
            false,
            false,
        )),
        PackageState::Stopping(id) => Some((
            format!("Waiting for the work of {id} to end…"),
            false,
            false,
        )),
        PackageState::Working(name) => Some((format!("Changing {name}…"), false, false)),
        PackageState::Done(text) => Some((text.clone(), false, true)),
        PackageState::Failed(text) => Some((text.clone(), true, true)),
    }
}
